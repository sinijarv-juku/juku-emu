//! View → Printer (spec §6.10, §13), the counterpart of the Mac's
//! PrinterWindow.m: the sheet in the emulated Epson FX-800 coming out of it
//! as it is printed, with the head over the line, and on the right the
//! pages printed, which can be shown in the printer's place, exported as PDF
//! or PNG, and removed. The printing itself, and the pictures and files, are
//! the core's (`juku::printer`).
//!
//! The printer is the core's picture (`juku::printer::drawing`), replayed in
//! two layers with the keyboard's replayer (keyboard_picture.rs); the
//! sheet's picture goes between them, drawn by the core as it is printed.

use std::cell::RefCell;
use std::path::Path;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib, graphene, gsk};
use juku::Machine;
use juku::keyboard::drawing::{Op, draw_into, ops};
use juku::printer::drawing::{self, BEHIND, FRONT, Scene, WALL_LIGHT, WIDTH};
use juku::printer::render;
use juku_frontend::drives::Alert;
use juku_frontend::printed_pages::{self, CANNOT_EXPORT, Page, export_name, write_pdf, write_png};
use juku_frontend::settings::{self, PRINTER_NEWEST_FIRST, SECTION_PRINTER_WINDOW};

use crate::canvas::Canvas;
use crate::dialogs::{Filter, file_dialog, save_file, show_alert};
use crate::disks::with_extension;
use crate::keyboard_picture::{channels, replay};
use crate::strings::{localized, menu_text};
use crate::{App, tool_window};

// Sizes in GTK's logical pixels: the sidebar's width at first, the least
// width of its pictures, which are as wide as the sidebar allows, and the
// printer's least width and height; a page's buttons and its place among the
// pages have room over that width.
const SIDEBAR: i32 = 210;
const THUMBNAIL: i32 = 106;
const MIN_PRINTER: (i32, i32) = (380, 400);
/// The key of the sidebar's width in the window's section of `Juku.ini`.
const SIDEBAR_WIDTH: &str = "Sidebar";
/// The gray round a page shown, and its color in dark mode; in light mode it
/// is the printer's wall.
const PAGE_MARGIN: f32 = 16.0;
const PAGE_BACKGROUND_DARK: u32 = 0x4D4D4DFF;

/// A page shown is zoomed from a quarter of its real size to six times it.
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 6.0;
/// The pixels to an inch at a page's real size.
const REAL_SIZE_DPI: f32 = 96.0;
/// The resolution of a page shown.
const VIEWER_DPI: u32 = 200;
/// How far a step of the mouse wheel moves a page shown.
const WHEEL_STEP: f64 = 60.0;

/// The most frames a second the printer is drawn: the head crosses the sheet
/// at 20 inches a second, a third of an inch in a 60th of a second, so it
/// moves in jumps at lower rates. The interval has room for a display's
/// jitter.
const FRAME_INTERVAL: f64 = 1.0 / 120.0 - 0.001;

const PDF: Filter = ("PDF", &["pdf"]);
const PNG: Filter = ("PNG, 300 dpi", &["png"]);

/// What the zoom of a page shown follows as the window is sized.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
    /// Zoomed by hand.
    None,
}

/// A page shown in the printer's place.
struct PageView {
    page: Rc<Page>,
    texture: gdk::MemoryTexture,
    /// The view's size that the zoom was last fitted to.
    fitted: (f32, f32),
    /// The page's top left corner in the view.
    origin: (f32, f32),
}

/// The sheet in the printer, as it was last seen.
#[derive(Default)]
struct Sheet {
    /// Which sheet the picture is of, and its strikes drawn into it.
    loaded: Option<u32>,
    drawn: usize,
    /// Its size in the sheet's units, 1/1440" across and 1/432" down, and the
    /// head's place.
    width: i32,
    height: i32,
    head: (i32, i32),
    /// The picture at the screen's resolution: grey pixels, 255 the paper.
    dpi: u32,
    size: (usize, usize),
    pixels: Vec<u8>,
    texture: Option<gdk::MemoryTexture>,
}

struct State {
    sheet: Sheet,
    drawn_at: f64,
    /// Something of the printer changed since it was drawn.
    waiting: bool,
    /// The printer's picture, drawn into again at each draw.
    picture: Vec<u8>,
    /// The picture's back layer, and the size in pixels it was drawn for and
    /// whether in light mode: it changes only with these, and it is the
    /// larger part of the picture.
    behind: Option<((i32, i32), bool, gdk::MemoryTexture)>,
    /// The pages in the column, by id.
    tiles: Vec<(usize, Tile)>,
    /// The pages selected, by their ids, and the one last clicked, where a
    /// Shift-click's range starts.
    selected: Vec<usize>,
    anchor: Option<usize>,
    /// The page shown in the printer's place, or None for the printer.
    viewing: Option<PageView>,
    /// The fit and the zoom of the page shown last, which the next one takes.
    fit: Fit,
    zoom: f32,
    /// Where the page was when a drag of it, or a pinch, began.
    drag_from: (f32, f32),
    pinch_from: f32,
}

/// A page in the column.
struct Tile {
    widget: gtk::Box,
    label: gtk::Label,
}

pub struct PrinterWindow {
    this: Weak<PrinterWindow>,
    window: gtk::Window,
    app: Weak<App>,
    printer: Canvas,
    view: Canvas,
    stack: gtk::Stack,
    printer_tile: gtk::Box,
    pages: gtk::Box,
    column: gtk::ScrolledWindow,
    empty: gtk::Label,
    paned: gtk::Paned,
    export: gtk::MenuButton,
    actions: gio::SimpleActionGroup,
    /// The buttons for a page shown, in the header bar, and its place among
    /// the pages, under the window's title.
    turning: gtk::Box,
    sizing: gtk::Box,
    previous: gtk::Button,
    next: gtk::Button,
    place: gtk::Label,
    fits: [(Fit, gtk::ToggleButton); 2],
    state: RefCell<State>,
}

/// Grey pixels, 255 the paper, as a texture.
fn grey_texture(width: usize, height: usize, pixels: &[u8]) -> gdk::MemoryTexture {
    gdk::MemoryTexture::new(width as i32, height as i32, gdk::MemoryFormat::G8, &glib::Bytes::from(pixels), width)
}

/// An item of the list, for its picture and the text under it.
fn tile_box() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["tile"]).build()
}

/// Draws a page's picture on white paper.
fn draw_page(snapshot: &gtk::Snapshot, texture: &gdk::MemoryTexture, r: &graphene::Rect) {
    snapshot.append_color(&gdk::RGBA::WHITE, r);
    // From mipmaps, so that a page made smaller stays smooth.
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Trilinear, r);
}

fn icon_button(icon: &str, title: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).tooltip_text(localized(title)).css_classes(["flat"]).build()
}

/// The header bar of one side of the window, with the window's buttons that
/// belong at `side`. The desktop says which they are, and at which side.
fn header_bar(title: &impl IsA<gtk::Widget>, side: gtk::PackType) -> gtk::HeaderBar {
    let header = gtk::HeaderBar::builder().title_widget(title).show_title_buttons(false).css_classes(["side-header"]).build();
    let controls = gtk::WindowControls::new(side);

    match side {
        gtk::PackType::Start => header.pack_start(&controls),
        _ => header.pack_end(&controls),
    }

    header
}

fn title_label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(localized(text)).css_classes(["title"]).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// The states of the action for the pages' order.
const OLDEST: &str = "oldest";
const NEWEST: &str = "newest";

fn newest_first() -> bool {
    settings::bool_setting(PRINTER_NEWEST_FIRST, false)
}

/// What Export… offers, in the menu under it and the pages' own.
fn formats() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some("PDF"), Some("printer.export-pdf"));
    menu.append(Some(&menu_text(localized("PNG, 300 dpi"))), Some("printer.export-png"));
    menu
}

impl PrinterWindow {
    pub fn new(app: &Rc<App>) -> Rc<PrinterWindow> {
        // The two sides have a header bar each, in the window's contents.
        let no_header = gtk::Box::builder().visible(false).build();
        // Most of the screen's height, so that much of the sheet shows.
        let height = app.monitor().map_or(900, |m| m.geometry().height() * 82 / 100);
        let window = tool_window::new(app, "Printer", SECTION_PRINTER_WINDOW, (height * 119 / 100, height), &no_header);

        let printer_window = Rc::new_cyclic(|this: &Weak<PrinterWindow>| {
            let draw = |f: fn(&PrinterWindow, &Canvas, &gtk::Snapshot)| {
                let this = this.clone();
                move |canvas: &Canvas, snapshot: &gtk::Snapshot| {
                    if let Some(this) = this.upgrade() {
                        f(&this, canvas, snapshot);
                    }
                }
            };
            let printer = Canvas::new(MIN_PRINTER.0, MIN_PRINTER.1, draw(PrinterWindow::draw_printer));
            let view = Canvas::new(MIN_PRINTER.0, 100, draw(PrinterWindow::draw_view));
            view.set_vexpand(true);

            // The list: the printer's tile and the pages.
            let printer_tile = tile_box();
            let icon = gtk::Image::builder().icon_name("printer-symbolic").pixel_size(40).width_request(THUMBNAIL).height_request(100).build();
            icon.add_css_class("printer-icon");
            printer_tile.append(&icon);
            printer_tile.append(&gtk::Label::builder().label(localized("Printer")).css_classes(["caption"]).build());

            let empty = gtk::Label::builder()
                .label(localized("Printed pages come here."))
                .css_classes(["dim-label"])
                .wrap(true)
                .justify(gtk::Justification::Center)
                .vexpand(true)
                .build();
            let pages = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(6).margin_bottom(12).margin_start(24).margin_end(24).build();
            let column = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&pages).build();

            PrinterWindow {
                this: this.clone(),
                window,
                app: Rc::downgrade(app),
                printer,
                view,
                stack: gtk::Stack::builder().hexpand(true).build(),
                printer_tile,
                pages,
                column,
                empty,
                paned: gtk::Paned::builder().orientation(gtk::Orientation::Horizontal).shrink_start_child(false).shrink_end_child(false).resize_end_child(false).build(),
                export: gtk::MenuButton::builder().icon_name("document-save-symbolic").menu_model(&formats()).has_frame(false).build(),
                actions: gio::SimpleActionGroup::new(),
                turning: gtk::Box::builder().spacing(6).build(),
                sizing: gtk::Box::builder().spacing(6).build(),
                previous: icon_button("go-previous-symbolic", "Previous Page"),
                next: icon_button("go-next-symbolic", "Next Page"),
                place: gtk::Label::builder().css_classes(["subtitle"]).ellipsize(gtk::pango::EllipsizeMode::End).build(),
                fits: [(Fit::Page, "zoom-fit-best-symbolic", "Fit Page"), (Fit::Width, "juku-fit-width-symbolic", "Fit Width")]
                    .map(|(fit, icon, title)| (fit, gtk::ToggleButton::builder().icon_name(icon).tooltip_text(localized(title)).css_classes(["flat"]).build())),
                state: RefCell::new(State {
                    sheet: Sheet::default(),
                    drawn_at: f64::NEG_INFINITY,
                    waiting: false,
                    picture: Vec::new(),
                    behind: None,
                    tiles: Vec::new(),
                    selected: Vec::new(),
                    anchor: None,
                    viewing: None,
                    fit: Fit::Width,
                    zoom: 1.0,
                    drag_from: (0.0, 0.0),
                    pinch_from: 1.0,
                }),
            }
        });
        printer_window.build();
        printer_window.show_pages();
        printer_window.show_place();
        printer_window
    }

    /// `f` for a signal, called while the window is there.
    fn handler<A>(&self, f: impl Fn(&PrinterWindow, A) + 'static) -> impl Fn(A) + 'static {
        let this = self.this.clone();
        move |a| {
            if let Some(this) = this.upgrade() {
                f(&this, a);
            }
        }
    }

    /// Puts the widgets in their places and connects them.
    fn build(&self) {
        let vertical = gtk::Orientation::Vertical;

        // The buttons for a page shown.
        let zoom_out = icon_button("zoom-out-symbolic", "Zoom Out");
        let zoom_in = icon_button("zoom-in-symbolic", "Zoom In");
        self.turning.append(&self.previous);
        self.turning.append(&self.next);
        self.sizing.append(&zoom_out);
        self.sizing.append(&zoom_in);

        for (fit, toggle) in &self.fits {
            let fit = *fit;
            self.sizing.append(toggle);
            let clicked = self.handler(move |this, ()| this.fit_to(fit));
            toggle.connect_clicked(move |_| clicked(()));
        }

        for (button, by) in [(&self.previous, -1), (&self.next, 1)] {
            let clicked = self.handler(move |this, ()| this.turn(by));
            button.connect_clicked(move |_| clicked(()));
        }

        for (button, factor) in [(&zoom_out, 0.8), (&zoom_in, 1.25)] {
            let clicked = self.handler(move |this, ()| this.zoom_by(factor));
            button.connect_clicked(move |_| clicked(()));
        }

        // The printer, or a page in its place.
        self.stack.add_named(&self.printer, Some("printer"));
        self.stack.add_named(&self.view, Some("page"));
        let titles = gtk::Box::builder().orientation(vertical).valign(gtk::Align::Center).build();
        titles.append(&title_label("Printer"));
        titles.append(&self.place);
        let header = header_bar(&titles, gtk::PackType::Start);
        header.pack_start(&self.turning);
        header.pack_end(&self.sizing);
        let main = gtk::Box::new(vertical, 0);
        main.append(&header);
        main.append(&self.stack);

        let show_printer = self.handler(|this, ()| this.select_and_show(None));
        let click = gtk::GestureClick::new();
        click.connect_pressed(move |_, _, _, _| show_printer(()));
        self.printer_tile.add_controller(click);

        // The sidebar: the pages' order in its header bar, and the buttons
        // under the list.
        let orders = gio::Menu::new();
        orders.append(Some(localized("Oldest First")), Some(&format!("printer.order::{OLDEST}")));
        orders.append(Some(localized("Newest First")), Some(&format!("printer.order::{NEWEST}")));
        let order = gtk::MenuButton::builder()
            .icon_name("view-sort-descending-symbolic")
            .tooltip_text(localized("Sort Order"))
            .menu_model(&orders)
            .has_frame(false)
            .build();
        let header = header_bar(&title_label("Pages"), gtk::PackType::End);
        header.pack_start(&order);

        let eject = gtk::Button::builder().label(localized("Eject Sheet")).hexpand(true).build();
        let clicked = self.handler(|this, ()| this.eject());
        eject.connect_clicked(move |_| clicked(()));
        let remove = icon_button("user-trash-symbolic", "Remove");
        remove.set_action_name(Some("printer.remove"));
        let buttons = gtk::Box::builder().spacing(6).margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
        buttons.append(&eject);
        buttons.append(&self.export);
        buttons.append(&remove);

        let sidebar = gtk::Box::builder().orientation(vertical).css_classes(["printer-sidebar"]).build();
        sidebar.append(&header);
        sidebar.append(&self.column);
        sidebar.append(&buttons);

        self.paned.set_start_child(Some(&main));
        self.paned.set_end_child(Some(&sidebar));
        let width = settings::get(SECTION_PRINTER_WINDOW, SIDEBAR_WIDTH).and_then(|w| w.parse().ok()).unwrap_or(SIDEBAR);
        self.paned.set_position(self.window.default_width() - width);
        self.window.set_child(Some(&self.paned));
        let hidden = self.handler(|this, ()| {
            let width = this.paned.width() - this.paned.position();
            settings::set(SECTION_PRINTER_WINDOW, SIDEBAR_WIDTH, Some(&width.to_string()));
        });
        self.window.connect_hide(move |_| hidden(()));

        // What the buttons and the pages' menu do.
        self.add_action("remove", |this| this.remove_selected());
        self.add_action("export-pdf", |this| this.export(PDF, write_pdf));
        self.add_action("export-png", |this| this.export(PNG, write_png));
        let order = gio::SimpleAction::new_stateful("order", Some(glib::VariantTy::STRING), &(if newest_first() { NEWEST } else { OLDEST }).to_variant());
        let chosen = self.handler(|this, newest: bool| {
            settings::set_bool_setting(PRINTER_NEWEST_FIRST, newest);
            this.show_pages();
            this.scroll_to_shown();
        });
        order.connect_activate(move |order, to| {
            if let Some(to) = to {
                order.set_state(to);
                chosen(to.str() == Some(NEWEST));
            }
        });
        self.actions.add_action(&order);
        self.window.insert_action_group("printer", Some(&self.actions));

        self.connect_view();
        tool_window::on_tick(&self.printer, &self.this, |this| {
            if let Some(app) = this.app.upgrade() {
                let emu = &mut *app.emu.borrow_mut();
                let now = emu.now();
                this.poll(&mut emu.machine, now);
            }
        });
    }

    fn add_action(&self, name: &str, f: fn(&PrinterWindow)) {
        let action = gio::SimpleAction::new(name, None);
        let activated = self.handler(move |this, ()| f(this));
        action.connect_activate(move |_, _| activated(()));
        self.actions.add_action(&action);
    }

    /// A page shown is moved by a drag, the wheel or a touchpad, and zoomed
    /// by a pinch or Ctrl with the wheel.
    fn connect_view(&self) {
        let drag = gtk::GestureDrag::new();
        let begin = self.handler(|this, ()| {
            let state = &mut *this.state.borrow_mut();
            state.drag_from = state.viewing.as_ref().map_or((0.0, 0.0), |v| v.origin);
        });
        drag.connect_drag_begin(move |_, _, _| begin(()));
        let update = self.handler(|this, (dx, dy): (f64, f64)| {
            let from = this.state.borrow().drag_from;
            this.move_page_to((from.0 + dx as f32, from.1 + dy as f32));
        });
        drag.connect_drag_update(move |_, dx, dy| update((dx, dy)));
        self.view.add_controller(drag);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let scrolled = self.handler(|this, (dx, dy, zooms): (f64, f64, bool)| {
            if zooms {
                this.zoom_by(1.1f32.powf(-(dy / WHEEL_STEP) as f32));
                return;
            }

            let origin = this.state.borrow().viewing.as_ref().map_or((0.0, 0.0), |v| v.origin);
            this.move_page_to((origin.0 - dx as f32, origin.1 - dy as f32));
        });
        scroll.connect_scroll(move |scroll, dx, dy| {
            // The wheel gives steps, a touchpad pixels.
            let step = if scroll.unit() == gdk::ScrollUnit::Wheel { WHEEL_STEP } else { 1.0 };
            scrolled((dx * step, dy * step, scroll.current_event_state().contains(gdk::ModifierType::CONTROL_MASK)));
            glib::Propagation::Stop
        });
        self.view.add_controller(scroll);

        let pinch = gtk::GestureZoom::new();
        let begin = self.handler(|this, ()| {
            let state = &mut *this.state.borrow_mut();
            state.pinch_from = state.zoom;
        });
        pinch.connect_begin(move |_, _| begin(()));
        let changed = self.handler(|this, scale: f64| {
            let zoom = this.state.borrow().pinch_from * scale as f32;
            this.zoom_to(zoom);
        });
        pinch.connect_scale_changed(move |_, scale| changed(scale));
        self.view.add_controller(pinch);
    }

    /// Shows the window, or closes it if it is shown.
    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.window.close();
        } else {
            self.window.present();
            // Typing is the Juku's: no widget shows that it has the keyboard.
            GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
        }
    }

    /// Whether the window is shown, for the View menu's tick.
    pub fn visible(&self) -> bool {
        self.window.is_visible()
    }

    /// After a snapshot is opened: the sheet in the printer is another, and
    /// is drawn again.
    pub fn machine_restored(&self) {
        self.state.borrow_mut().sheet.loaded = None;
    }

    // ---- Following the printer ------------------------------------------------

    /// On each frame: draws what the printer has printed since into the
    /// sheet's picture, and has the window drawn if anything moved.
    fn poll(&self, machine: &mut Machine, now: f64) {
        let state = &mut *self.state.borrow_mut();
        let printer = machine.printer();
        let (head, loaded, strikes) = (printer.head(), printer.sheets_loaded(), printer.strikes_printed());
        let sheet = printer.sheet();
        let s = &mut state.sheet;
        let mut changed = (head, sheet.width, sheet.height) != (s.head, s.width, s.height);
        (s.head, s.width, s.height) = (head, sheet.width, sheet.height);

        // The sheet at the screen's resolution: pixels to an inch.
        let pixels = self.printer.size().0 / WIDTH * self.printer.pixel_scale();
        let dpi = ((25.4 * pixels).round() as u32).max(30);

        if s.loaded != Some(loaded) || dpi != s.dpi {
            let (w, h) = render::size(sheet, dpi);
            s.loaded = Some(loaded);
            s.dpi = dpi;
            s.size = (w as usize, h as usize);
            s.pixels = vec![255; w as usize * h as usize];
            s.drawn = 0;
            s.texture = None;
            changed = true;
        }

        if strikes > s.drawn {
            render::draw(&sheet.strikes[s.drawn..strikes], dpi, &mut s.pixels, s.size.0, s.size.1);
            s.drawn = strikes;
            s.texture = None;
            changed = true;
        }

        state.waiting |= changed;

        if state.waiting && now - state.drawn_at >= FRAME_INTERVAL {
            state.waiting = false;
            state.drawn_at = now;
            self.printer.queue_draw();
        }
    }

    // ---- The pages --------------------------------------------------------------

    /// The pages as the column lists them: in the order printed, or the
    /// newest first.
    fn listed(&self) -> Vec<Rc<Page>> {
        let mut pages = printed_pages::all();

        if newest_first() {
            pages.reverse();
        }

        pages
    }

    /// The pages selected, in the order printed.
    fn selected_pages(&self) -> Vec<Rc<Page>> {
        let state = self.state.borrow();
        printed_pages::all().into_iter().filter(|page| state.selected.contains(&page.id)).collect()
    }

    /// Pages were printed: the column scrolls to the newest, at its end or its
    /// top.
    pub fn pages_added(&self) {
        self.show_pages();
        self.show_place();
        let end = !newest_first();
        self.later(move |this| {
            let adjustment = this.column.vadjustment();
            adjustment.set_value(if end { adjustment.upper() } else { 0.0 });
        });
    }

    /// Runs `f` once the column has its new size.
    fn later(&self, f: impl Fn(&PrinterWindow) + 'static) {
        let f = self.handler(move |this, ()| f(this));
        glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || f(()));
    }

    /// Scrolls the column to the page shown, or to its top.
    fn scroll_to_shown(&self) {
        self.later(|this| {
            let state = this.state.borrow();
            let shown = state.viewing.as_ref().map(|v| v.page.id);
            let tile = state.tiles.iter().find(|(id, _)| Some(*id) == shown).map(|(_, tile)| &tile.widget);
            let bounds = tile.and_then(|tile| tile.compute_bounds(&this.pages));
            let adjustment = this.column.vadjustment();

            match bounds {
                Some(b) => adjustment.clamp_page(b.y() as f64, (b.y() + b.height()) as f64 + 16.0),
                None => adjustment.set_value(0.0),
            }
        });
    }

    /// Puts the printer and the pages in the column, with their numbers.
    fn show_pages(&self) {
        let listed = self.listed();

        while let Some(child) = self.pages.first_child() {
            self.pages.remove(&child);
        }

        self.pages.append(&self.printer_tile);

        if listed.is_empty() {
            self.pages.append(&self.empty);
        }

        {
            let tiles = &mut self.state.borrow_mut().tiles;
            tiles.retain(|(id, _)| listed.iter().any(|page| page.id == *id));

            for page in &listed {
                if !tiles.iter().any(|(id, _)| *id == page.id) {
                    tiles.push((page.id, self.new_tile(page)));
                }

                if let Some((_, tile)) = tiles.iter().find(|(id, _)| *id == page.id) {
                    tile.label.set_text(&page.title());
                    self.pages.append(&tile.widget);
                }
            }
        }

        self.show_selection();
    }

    /// A page's picture and its number under it.
    fn new_tile(&self, page: &Page) -> Tile {
        let (width, height, pixels) = page.thumbnail();
        let texture = grey_texture(*width as usize, *height as usize, pixels);
        let picture = Canvas::with_shape(THUMBNAIL, *height as f32 / *width as f32, move |canvas, snapshot| {
            let (w, h) = canvas.size();
            draw_page(snapshot, &texture, &graphene::Rect::new(0.0, 0.0, w, h));
        });
        picture.add_css_class("page-picture");
        let label = gtk::Label::builder().css_classes(["caption"]).build();
        let widget = tile_box();
        widget.append(&picture);
        widget.append(&label);

        let id = page.id;
        let click = gtk::GestureClick::builder().button(0).build();
        let pressed = self.handler(move |this, (button, keys, x, y): (u32, gdk::ModifierType, f64, f64)| match button {
            gdk::BUTTON_PRIMARY => this.click_page(id, keys),
            gdk::BUTTON_SECONDARY => this.open_menu(id, x, y),
            _ => {}
        });
        click.connect_pressed(move |click, _, x, y| pressed((click.current_button(), click.current_event_state(), x, y)));
        widget.add_controller(click);
        Tile { widget, label }
    }

    /// The pages' menu, for a right click: on a page that is not selected,
    /// it selects and shows that page alone first.
    fn open_menu(&self, id: usize, x: f64, y: f64) {
        if !self.state.borrow().selected.contains(&id) {
            self.select_and_show(Some(id));
        }

        let menu = gio::Menu::new();
        menu.append_submenu(Some(&menu_text(localized("Export…"))), &formats());
        // Not in a section of its own: GTK then makes the menu too low by the
        // line between them.
        menu.append(Some(&menu_text(localized("Remove"))), Some("printer.remove"));
        let popover = gtk::PopoverMenu::from_model_full(&menu, gtk::PopoverMenuFlags::NESTED);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        let Some(tile) = self.state.borrow().tiles.iter().find(|(n, _)| *n == id).map(|(_, tile)| tile.widget.clone()) else {
            return;
        };
        let at = tile.compute_point(&self.column, &graphene::Point::new(x as f32, y as f32)).unwrap_or(graphene::Point::zero());
        popover.set_parent(&self.column);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(at.x() as i32, at.y() as i32, 1, 1)));
        // Once the item chosen has done its work.
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    }

    /// Marks the pages selected and what is shown, and the buttons for them.
    fn show_selection(&self) {
        let state = self.state.borrow();
        let mark = |widget: &gtk::Box, on: bool| if on { widget.add_css_class("selected") } else { widget.remove_css_class("selected") };

        for (id, tile) in &state.tiles {
            mark(&tile.widget, state.selected.contains(id));
        }

        mark(&self.printer_tile, state.viewing.is_none());
        let any = !state.selected.is_empty();
        let pages = !state.tiles.is_empty();
        self.export.set_tooltip_text(Some(localized(if any { "Export…" } else { "Export All…" })));
        self.export.set_sensitive(pages);

        for (name, enabled) in [("remove", any), ("export-pdf", pages), ("export-png", pages)] {
            if let Some(action) = self.actions.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                action.set_enabled(enabled);
            }
        }
    }

    fn select(&self, ids: Vec<usize>) {
        self.state.borrow_mut().selected = ids;
        self.show_selection();
    }

    /// A click on a page, as in the file manager: a click selects that page
    /// alone, Ctrl-click adds a page or takes it away, and Shift-click selects
    /// the pages from the one last clicked to this one; the page clicked is
    /// shown.
    fn click_page(&self, id: usize, keys: gdk::ModifierType) {
        let listed: Vec<usize> = self.listed().iter().map(|page| page.id).collect();
        let (mut selected, anchor) = {
            let state = self.state.borrow();
            (state.selected.clone(), state.anchor)
        };
        let place = |id: usize| listed.iter().position(|&n| n == id);

        if keys.contains(gdk::ModifierType::CONTROL_MASK) {
            self.state.borrow_mut().anchor = Some(id);

            if let Some(at) = selected.iter().position(|&n| n == id) {
                selected.remove(at);
                // The page shown taken away: another selected one, or the
                // printer.
                let shown = self.state.borrow().viewing.as_ref().is_some_and(|v| v.page.id == id);
                let other = listed.iter().copied().find(|n| selected.contains(n));
                self.select(selected);

                if shown {
                    self.show(other);
                }
            } else {
                selected.push(id);
                self.select(selected);
                self.show(Some(id));
            }
        } else if let (true, Some(from), Some(to)) = (keys.contains(gdk::ModifierType::SHIFT_MASK), anchor.and_then(place), place(id)) {
            self.select(listed[from.min(to)..=from.max(to)].to_vec());
            self.show(Some(id));
        } else {
            self.select_and_show(Some(id));
        }
    }

    /// Selects a page alone and shows it, or with None the printer.
    fn select_and_show(&self, id: Option<usize>) {
        self.state.borrow_mut().anchor = id;
        self.select(id.into_iter().collect());
        self.show(id);
    }

    /// Takes the selected pages out, the others numbered again in order.
    /// When the page shown goes, the one printed after it, or the last,
    /// takes its place, or with none left the printer.
    fn remove_selected(&self) {
        let (selected, shown) = {
            let mut state = self.state.borrow_mut();
            (std::mem::take(&mut state.selected), state.viewing.as_ref().map(|v| v.page.id))
        };
        let next = printed_pages::remove(&selected, shown);
        self.show_pages();
        self.select_and_show(next);
    }

    /// Eject Sheet: the printer is shown, the sheet going out and a new one in.
    fn eject(&self) {
        if let Some(app) = self.app.upgrade() {
            app.emu.borrow_mut().machine.printer().eject();
            app.collect_pages();
        }

        self.select_and_show(None);
    }

    /// Export: the pages selected, or with none selected all of them, to a
    /// file the user names.
    fn export(&self, format: Filter, write: fn(&[Rc<Page>], &Path) -> bool) {
        let selected = self.selected_pages();
        let pages = if selected.is_empty() { printed_pages::all() } else { selected };
        let Some(app) = self.app.upgrade().filter(|_| !pages.is_empty()) else {
            return;
        };

        app.run(async move |app| {
            let dialog = file_dialog("Export…", format);
            dialog.set_initial_name(Some(&format!("{}.{}", export_name(&pages), format.1[0])));

            if let Some(folder) = glib::user_special_dir(glib::UserDirectory::Documents) {
                dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
            }

            let Some(path) = save_file(app, &dialog).await else {
                return;
            };
            let path = with_extension(path, format.1);

            if !write(&pages, &path) {
                show_alert(app, Alert::new(CANNOT_EXPORT, &path)).await;
            }
        });
    }

    // ---- A page shown -----------------------------------------------------------

    /// Shows a page in the printer's place, or with None the printer. A page
    /// shown again stays as it is; another takes the fit and the zoom of the
    /// last one shown, and is shown from its top left corner.
    fn show(&self, id: Option<usize>) {
        let page = id.and_then(|n| printed_pages::all().into_iter().find(|page| page.id == n));
        self.stack.set_visible_child_name(if page.is_some() { "page" } else { "printer" });

        {
            let state = &mut *self.state.borrow_mut();
            let shown = state.viewing.as_ref().map(|v| v.page.id);

            if shown != page.as_ref().map(|page| page.id) {
                state.viewing = page.map(|page| {
                    let (w, h, pixels) = render::render(&page.sheet, VIEWER_DPI);
                    let texture = grey_texture(w as usize, h as usize, &pixels);
                    PageView { page, texture, fitted: (0.0, 0.0), origin: (PAGE_MARGIN, PAGE_MARGIN) }
                });
            }
        }

        self.view.queue_draw();
        self.show_place();
        self.show_selection();
    }

    /// Which page is shown, of how many, and the buttons for it, which are
    /// there only while one is shown.
    fn show_place(&self) {
        let pages = printed_pages::all();
        let state = self.state.borrow();
        let at = state.viewing.as_ref().and_then(|v| pages.iter().position(|page| page.id == v.page.id));
        self.turning.set_visible(at.is_some());
        self.sizing.set_visible(at.is_some());
        self.place.set_visible(at.is_some());
        self.previous.set_sensitive(at.is_some_and(|i| i > 0));
        self.next.set_sensitive(at.is_some_and(|i| i + 1 < pages.len()));

        if let Some(i) = at {
            let place = localized("Page %ld of %ld").replacen("%ld", &(i + 1).to_string(), 1).replacen("%ld", &pages.len().to_string(), 1);
            self.place.set_text(&place);
        }

        for (fit, toggle) in &self.fits {
            toggle.set_active(*fit == state.fit);
        }
    }

    /// Previous and Next: the page printed before or after the one shown,
    /// selected alone.
    fn turn(&self, by: isize) {
        let pages = printed_pages::all();
        let shown = self.state.borrow().viewing.as_ref().map(|v| v.page.id);
        let at = pages.iter().position(|page| Some(page.id) == shown);

        if let Some(page) = at.and_then(|i| pages.get(i.checked_add_signed(by)?)) {
            self.select_and_show(Some(page.id));
            self.scroll_to_shown();
        }
    }

    fn fit_to(&self, fit: Fit) {
        {
            let state = &mut *self.state.borrow_mut();
            state.fit = fit;

            if let Some(v) = &mut state.viewing {
                v.fitted = (0.0, 0.0);
            }
        }

        self.show_place();
        self.view.queue_draw();
    }

    fn zoom_by(&self, factor: f32) {
        let zoom = self.state.borrow().zoom * factor;
        self.zoom_to(zoom);
    }

    /// Zooms by hand, about the middle of the view.
    fn zoom_to(&self, zoom: f32) {
        let (width, height) = self.view.size();
        let state = &mut *self.state.borrow_mut();
        state.fit = Fit::None;
        state.set_zoom(zoom, (width / 2.0, height / 2.0));
        self.view.queue_draw();

        for (_, toggle) in &self.fits {
            toggle.set_active(false);
        }
    }

    fn move_page_to(&self, origin: (f32, f32)) {
        if let Some(v) = &mut self.state.borrow_mut().viewing {
            v.origin = origin;
        }

        self.view.queue_draw();
    }

    // ---- Drawing --------------------------------------------------------------------

    fn draw_view(&self, canvas: &Canvas, snapshot: &gtk::Snapshot) {
        let state = &mut *self.state.borrow_mut();
        state.place_page(canvas.size());
        let (width, height) = canvas.size();
        let background = if canvas.is_light() { WALL_LIGHT } else { PAGE_BACKGROUND_DARK };
        let (r, g, b, a) = channels(background);
        let background = gdk::RGBA::new(r as f32, g as f32, b as f32, a as f32);
        snapshot.append_color(&background, &graphene::Rect::new(0.0, 0.0, width, height));

        if let Some(v) = &state.viewing {
            let (width, height) = page_size(&v.texture, state.zoom);
            let page = graphene::Rect::new(v.origin.0, v.origin.1, width, height);
            let shadow = gsk::RoundedRect::from_rect(page, 0.0);
            snapshot.append_outset_shadow(&shadow, &gdk::RGBA::new(0.0, 0.0, 0.0, 0.5), 0.0, 2.0, 0.0, 6.0);
            draw_page(snapshot, &v.texture, &page);
        }
    }

    /// The printer, with the sheet between the picture's two layers.
    fn draw_printer(&self, canvas: &Canvas, snapshot: &gtk::Snapshot) {
        let state = &mut *self.state.borrow_mut();
        let (width, height) = canvas.size();
        let scale = width / WIDTH;
        let sheet = &mut state.sheet;
        let scene = Scene {
            height: height / scale,
            sheet_width: sheet.width as f32,
            sheet_height: sheet.height as f32,
            head_x: sheet.head.0 as f32,
            head_y: sheet.head.1 as f32,
            light: canvas.is_light(),
        };
        let view = graphene::Rect::new(0.0, 0.0, width, height);

        // The back layer, drawn again only when the size or the mode, light
        // or dark, changes.
        let pixels = canvas.pixel_scale();
        let size = ((width * pixels).ceil() as i32, (height * pixels).ceil() as i32);

        if state.behind.as_ref().is_none_or(|(drawn_for, light, _)| (*drawn_for, *light) != (size, scene.light)) {
            let length = draw_into(&mut state.picture, |out| drawing::picture(&scene, BEHIND, out));
            let drawn = layer(canvas, &state.picture[..length], size, scale * pixels);
            state.behind = drawn.inspect_err(|e| log!("drawing the printer: {e}")).ok().map(|texture| (size, scene.light, texture));
        }

        if let Some((_, _, texture)) = &state.behind {
            snapshot.append_texture(texture, &view);
        }

        // The sheet, white where nothing is printed yet.
        let paper = drawing::paper(&scene);
        let texture = sheet.texture.get_or_insert_with(|| grey_texture(sheet.size.0.max(1), sheet.size.1.max(1), if sheet.pixels.is_empty() { &[255] } else { &sheet.pixels }));
        draw_page(snapshot, texture, &graphene::Rect::new(paper.x * scale, paper.y * scale, paper.w * scale, paper.h * scale));

        let length = draw_into(&mut state.picture, |out| drawing::picture(&scene, FRONT, out));
        let front = &state.picture[..length];
        let top = (picture_top(front) * scale).floor().max(0.0);
        let ctx = snapshot.append_cairo(&graphene::Rect::new(0.0, top, width, (height - top).max(1.0)));
        ctx.scale(scale as f64, scale as f64);

        if let Err(e) = replay(&ctx, canvas.upcast_ref(), front, &|_| None) {
            log!("drawing the printer: {e}");
        }
    }
}

impl State {
    /// Zooms to `zoom`, within the limits, keeping the point `at` of the view
    /// over the same place of the page.
    fn set_zoom(&mut self, zoom: f32, at: (f32, f32)) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);

        if let Some(v) = &mut self.viewing {
            let k = zoom / self.zoom;
            v.origin = (at.0 - (at.0 - v.origin.0) * k, at.1 - (at.1 - v.origin.1) * k);
        }

        self.zoom = zoom;
    }

    /// Fits the page shown to a view of `size` when that has changed, keeping
    /// the line at the top in view, and keeps it in its place: centered across
    /// or down while it is smaller than the view, otherwise with no more than
    /// the margin at its edges.
    fn place_page(&mut self, size: (f32, f32)) {
        let Some(v) = &mut self.viewing else {
            return;
        };

        if v.fitted != size {
            v.fitted = size;
            let (width, height) = page_size(&v.texture, 1.0);
            let across = (size.0 - 2.0 * PAGE_MARGIN) / width;
            let down = (size.1 - 2.0 * PAGE_MARGIN) / height;

            match self.fit {
                Fit::Width => self.set_zoom(across, (0.0, 0.0)),
                Fit::Page => self.set_zoom(across.min(down), (0.0, 0.0)),
                Fit::None => {}
            }
        }

        let zoom = self.zoom;

        if let Some(v) = &mut self.viewing {
            let (width, height) = page_size(&v.texture, zoom);
            let place = |origin: f32, length: f32, view: f32| {
                if length + 2.0 * PAGE_MARGIN <= view { ((view - length) / 2.0).round() } else { origin.clamp(view - PAGE_MARGIN - length, PAGE_MARGIN) }
            };
            v.origin = (place(v.origin.0, width, size.0), place(v.origin.1, height, size.1));
        }
    }
}

/// A page's size in the view at `zoom`, 1 its real size.
fn page_size(texture: &gdk::MemoryTexture, zoom: f32) -> (f32, f32) {
    let k = zoom * REAL_SIZE_DPI / VIEWER_DPI as f32;
    (texture.width() as f32 * k, texture.height() as f32 * k)
}

/// The top of what `picture` draws, in its units, with room for a stroke.
fn picture_top(picture: &[u8]) -> f32 {
    const STROKE: f32 = 1.0;
    let top = |op| match op {
        Op::Background(_) => 0.0,
        Op::Move(_, y) | Op::Line(_, y) => y,
        Op::Quad(_, cy, _, y) => cy.min(y),
        Op::Cubic(_, ay, _, by, _, y) => ay.min(by).min(y),
        _ => f32::MAX,
    };
    ops(picture).map(top).fold(f32::MAX, f32::min) - STROKE
}

/// `picture` at `scale`, as a texture of `size` pixels.
fn layer(canvas: &Canvas, picture: &[u8], size: (i32, i32), scale: f32) -> Result<gdk::MemoryTexture, String> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, size.0.max(1), size.1.max(1)).map_err(|e| e.to_string())?;

    {
        let ctx = cairo::Context::new(&surface).map_err(|e| e.to_string())?;
        ctx.scale(scale as f64, scale as f64);
        replay(&ctx, canvas.upcast_ref(), picture, &|_| None).map_err(|e| e.to_string())?;
    }

    let (width, height, stride) = (surface.width(), surface.height(), surface.stride() as usize);
    let data = surface.data().map_err(|e| e.to_string())?;
    // Cairo's pixels are native-endian words, alpha highest.
    let format = if cfg!(target_endian = "little") { gdk::MemoryFormat::B8g8r8a8Premultiplied } else { gdk::MemoryFormat::A8r8g8b8Premultiplied };
    Ok(gdk::MemoryTexture::new(width, height, format, &glib::Bytes::from(&*data), stride))
}
