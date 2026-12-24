//! The Linux app: a GTK 4 window with a GtkGLArea that shows the Juku's
//! picture (spec §7). The machine runs on the main thread, driven by the
//! widget's frame clock, as the Mac's is by its display link (spec §6.1).

/// Writes a line to the terminal or the journal.
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("juku: {}", format_args!($($arg)*))
    };
}

mod adwaita;
mod audio;
mod canvas;
mod dialogs;
mod disks;
mod emu;
mod gl;
mod keyboard_picture;
mod keyboard_window;
mod keymap;
mod menus;
mod mouse;
mod platform;
mod printer_window;
mod renderer;
mod settings_window;
mod snapshots;
mod strings;
mod title_bar;
mod tool_window;

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use juku::Machine;
use juku::crt::{TubeMargins, ZOOM_LEVELS, content_size, halves};
use juku::mouse::{BUTTON_LEFT, BUTTON_RIGHT};
use juku_frontend::drives::{Alert, DRIVES, DiskDrives};
use juku_frontend::{printed_pages, profiles, settings, snapshot_files};

use emu::Emu;
use keyboard_window::KeyboardWindow;
use menus::Menus;
use mouse::Capture;
use printer_window::PrinterWindow;
use renderer::Renderer;
use settings_window::SettingsWindow;
use strings::localized;
use title_bar::TitleBar;

const APP_ID: &str = "io.github.sinijarv-juku.juku-emu";

/// The View menu's window sizes, 1× to 3× in steps of 0.5×, counted in half
/// steps.
const WINDOW_HALVES: RangeInclusive<u32> = 2..=6;

/// What the desktop's panels leave of the screen's height, for the first
/// size of the window, at least.
const SCREEN_SHARE: f64 = 0.9;

/// In full screen: the cursor hides when the mouse has been still this long,
/// and the menu bar shows with the cursor this near the top.
const CURSOR_IDLE: f64 = 3.0;
const TOP_EDGE: f64 = 4.0;

// A window that is not in view gets no frame clock ticks. A timer then runs
// the machine, when there has been no tick for this long.
const TIMER: Duration = Duration::from_millis(20);
const TICK_OVERDUE: f64 = 0.04;

/// The Juku's keys are let go of when the keyboard has been elsewhere this
/// long: it goes from the picture to the Keyboard window by way of nowhere.
const FOCUS_GRACE: Duration = Duration::from_millis(100);

/// The app's window and the emulator in it.
pub struct App {
    this: Weak<App>,
    application: gtk::Application,
    emu: RefCell<Emu>,
    window: gtk::ApplicationWindow,
    area: gtk::GLArea,
    header: gtk::HeaderBar,
    menu_bar: gtk::PopoverMenuBar,
    title_bar: TitleBar,
    /// The bar of full screen, where the header bar is hidden, and its menu
    /// bar and buttons.
    full_screen_bar: gtk::CenterBox,
    full_screen_menu_bar: gtk::PopoverMenuBar,
    full_screen_buttons: TitleBar,
    menus: Menus,
    capture: RefCell<Option<Capture>>, // the mouse, while it is captured
    /// The cursor's place in the picture, and when it last moved.
    cursor: Cell<(f64, f64)>,
    cursor_moved: Cell<f64>,
    cursor_shown: Cell<bool>,
    /// The largest window the desktop has room for, beside its panels.
    room: Cell<(i32, i32)>,
    /// View → Real Size: the monitor as large as it is, once in full screen.
    real_size: Cell<bool>,
    /// The desktop has been told that disks have unsaved changes.
    inhibited: Cell<Option<u32>>,
    // Made when they are first shown.
    settings_window: OnceCell<Rc<SettingsWindow>>,
    keyboard_window: OnceCell<Rc<KeyboardWindow>>,
    printer_window: OnceCell<Rc<PrinterWindow>>,
    /// The windows whose keys are the Juku's too (tool_window.rs).
    tool_windows: RefCell<Vec<gtk::Window>>,
    asking: Cell<bool>, // a command is running, which may have a dialog open
}

impl App {
    /// Calls `f` with the drives and the machine.
    fn with_disks<R>(&self, f: impl FnOnce(&mut DiskDrives, &mut Machine) -> R) -> R {
        let emu = &mut *self.emu.borrow_mut();
        f(&mut emu.disks, &mut emu.machine)
    }

    /// Runs a command that may ask the user something. Only one runs at a
    /// time: the disk being asked about must stay in its drive meanwhile.
    fn run(self: &Rc<Self>, command: impl AsyncFnOnce(&App) + 'static) {
        if self.asking.replace(true) {
            return;
        }

        let app = self.clone();
        glib::spawn_future_local(async move {
            command(&app).await;
            app.asking.set(false);
        });
    }

    /// The window the user is in, which a dialog belongs to.
    fn active_window(&self) -> gtk::Window {
        self.application.active_window().unwrap_or_else(|| self.window.clone().upcast())
    }

    fn show_alerts(self: &Rc<Self>, alerts: Vec<Alert>) {
        if alerts.is_empty() {
            return;
        }

        let app = self.clone();
        glib::spawn_future_local(async move {
            for alert in alerts {
                dialogs::show_alert(&app, alert).await;
            }
        });
    }

    /// The settings changed: the machine, the picture, the menus and the
    /// Settings window follow them.
    fn settings_changed(&self) {
        let (alerts, port) = {
            let mut emu = self.emu.borrow_mut();
            (emu.apply_settings(), emu.apply_debugger())
        };
        self.menus.set_stale();

        if let Some(window) = self.settings_window.get() {
            window.refresh();
        }

        if let Some(app) = self.this.upgrade() {
            app.show_alerts(alerts);
            app.show_debugger_port_alert(port);
        }
    }

    /// The debug server could not listen on `port` (spec §12.3).
    fn show_debugger_port_alert(self: &Rc<Self>, port: Option<u16>) {
        if let Some(port) = port {
            let app = self.clone();
            glib::spawn_future_local(async move {
                let message = localized("The debugger cannot listen on port %d.").replace("%d", &port.to_string());
                dialogs::show_message(&app, &message, localized("Another program may be using it.")).await;
            });
        }
    }

    /// Opens the snapshot that a debugger's launch asks for, unless something
    /// is being asked.
    fn follow_debugger(self: &Rc<Self>) {
        let Some(path) = self.emu.borrow_mut().take_debug_snapshot() else {
            return;
        };

        if self.asking.get() {
            self.emu.borrow_mut().debug_snapshot_opened(false);
            return;
        }

        self.run(async move |app| {
            let opened = snapshots::open_for_debugger(app, &path).await;
            app.emu.borrow_mut().debug_snapshot_opened(opened);
        });
    }

    fn toggle_setting(&self, key: &str, default: bool) {
        settings::set_bool_setting(key, !settings::bool_setting(key, default));
        self.settings_changed();
    }

    /// Chooses the CRT profile named `name`.
    fn choose_profile(&self, name: &str) {
        let user = profiles::user_profiles();

        if let Some(profile) = profiles::bundled().iter().chain(&user).find(|p| p.name == name) {
            if profiles::apply(profile) {
                self.leave_real_size();
            }

            self.settings_changed();
        }
    }

    /// Steps through the Zoom setting's levels.
    fn zoom(&self, step: i32) {
        self.set_zoom(settings::crt_settings().zoom.saturating_add_signed(step).min(ZOOM_LEVELS - 1));
    }

    fn set_zoom(&self, zoom: u32) {
        self.leave_real_size();
        settings::set_u32_setting(settings::CRT_ZOOM, zoom);
        self.settings_changed();
    }

    // ---- The window ------------------------------------------------------------------

    /// The Zoom setting's view, not Real Size's.
    fn leave_real_size(&self) {
        self.real_size.set(false);
        self.apply_real_size();
    }

    /// View → Real Size: takes the window to full screen; chosen again, it
    /// goes back to the Zoom setting's view, still in full screen.
    fn toggle_real_size(&self) {
        self.real_size.set(!self.real_size.get());

        if self.real_size.get() && !self.window.is_fullscreen() {
            self.window.fullscreen();
        }

        self.apply_real_size();
    }

    fn apply_real_size(&self) {
        let shown = self.real_size.get() && self.window.is_fullscreen();
        let size = if shown { self.pixels_per_millimeter() } else { 0.0 };
        let mut emu = self.emu.borrow_mut();
        emu.real_size = size;
        emu.set_needs_redraw();
    }

    /// The monitor the window is on.
    fn monitor(&self) -> Option<gdk::Monitor> {
        let display = RootExt::display(&self.window);
        let on = self.window.surface().and_then(|surface| display.monitor_at_surface(&surface));
        on.or_else(|| display.monitors().item(0).and_downcast())
    }

    /// The picture's pixels to a millimeter of the monitor, from the size it
    /// reports, or 0 if it reports none.
    fn pixels_per_millimeter(&self) -> f32 {
        let Some(monitor) = self.monitor().filter(|m| m.width_mm() > 0) else {
            return 0.0;
        };
        (monitor.geometry().width() * self.area.scale_factor()) as f32 / monitor.width_mm() as f32
    }

    fn toggle_full_screen(&self) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }

    /// The window entered or left full screen.
    fn full_screen_changed(&self) {
        let full_screen = self.window.is_fullscreen();
        self.show_full_screen_bar(false);
        self.full_screen_bar.set_visible(full_screen);

        if !full_screen {
            self.real_size.set(false);
        }

        self.cursor_moved.set(self.emu.borrow().now());
        self.apply_real_size();
        self.menus.set_stale();
    }

    /// Only transparent when it is not shown, since GTK opens menus with F10
    /// and Left Alt from a menu bar that is there.
    fn show_full_screen_bar(&self, shown: bool) {
        self.full_screen_bar.set_opacity(if shown { 1.0 } else { 0.0 });
        self.full_screen_bar.set_can_target(shown);
    }

    /// In full screen, shows the menu bar while the cursor is at the top or
    /// a menu is open, and hides a cursor that has been still.
    fn follow_cursor(&self, now: f64, menu_open: bool) {
        let full_screen = self.window.is_fullscreen();

        if full_screen {
            let height = if self.full_screen_bar.can_target() { self.full_screen_bar.height() as f64 } else { TOP_EDGE };
            self.show_full_screen_bar(menu_open || self.cursor.get().1 < height);
        }

        let idle = full_screen && !menu_open && now - self.cursor_moved.get() > CURSOR_IDLE;
        let shown = self.capture.borrow().is_none() && !idle;

        if shown != self.cursor_shown.replace(shown) {
            self.area.set_cursor_from_name((!shown).then_some("none"));
        }
    }

    /// The View size, in half steps, the tube is drawn at in the window, or 0
    /// if it is at none of them, or in full screen.
    fn window_halves(&self) -> u32 {
        if self.window.is_fullscreen() {
            return 0;
        }

        let margins = self.emu.borrow().crt.tube_margins();
        let halves = halves(self.area.width() as f32, self.area.height() as f32, margins, 1.0);
        if WINDOW_HALVES.contains(&halves) { halves } else { 0 }
    }

    /// The window's size for View size `halves`, its header bar included.
    fn window_size(&self, halves: u32) -> (i32, i32) {
        let (width, height) = content_size(halves, self.emu.borrow().crt.tube_margins());
        (width as i32, height as i32 + self.header.preferred_size().1.height())
    }

    /// Whether a window at View size `halves` fits on the screen: GTK would
    /// make a larger one only as large as there is room for.
    fn size_fits(&self, halves: u32) -> bool {
        let (width, height) = self.window_size(halves);
        let room = self.room.get();
        width <= room.0 && height <= room.1
    }

    fn set_window_halves(&self, halves: u32) {
        let (width, height) = self.window_size(halves);
        self.window.unmaximize();
        self.window.set_default_size(width, height);
    }

    /// The size the window had when last used, or the first time the largest
    /// of the View menu's sizes that fits on the screen. Wayland does not
    /// tell where a window is, so its place is the desktop's to choose.
    fn restore_window(&self) {
        let screen = self.monitor().map_or((i32::MAX, i32::MAX), |m| (m.geometry().width(), m.geometry().height()));
        let fits = |&(w, h): &(i32, i32)| w <= screen.0 && h as f64 <= screen.1 as f64 * SCREEN_SHARE;
        let largest = || WINDOW_HALVES.rev().map(|halves| self.window_size(halves)).find(fits).unwrap_or_else(|| self.window_size(*WINDOW_HALVES.start()));
        let (width, height) = tool_window::saved_size(settings::SECTION_WINDOW).unwrap_or_else(largest);
        self.window.set_default_size(width, height);

        if settings::get(settings::SECTION_WINDOW, settings::WINDOW_MAXIMIZED).is_some_and(|v| v == "1") {
            self.window.maximize();
        }
    }

    fn save_window(&self) {
        tool_window::save_size(&self.window, settings::SECTION_WINDOW);
        settings::set(settings::SECTION_WINDOW, settings::WINDOW_MAXIMIZED, Some(if self.window.is_maximized() { "1" } else { "0" }));
    }

    // ---- The mouse -------------------------------------------------------------------

    /// Input → Capture Mouse (Alt+M).
    fn toggle_mouse_capture(&self) {
        if self.capture.borrow().is_some() {
            self.release_mouse();
            return;
        }

        // Chosen in a tool window.
        if !self.window.is_active() {
            self.window.present();
        }

        let capture = Capture::new(&self.window, &self.area);

        if capture.is_none() {
            log!("the display server cannot hold the mouse");
            return;
        }

        self.capture.replace(capture);
        self.emu.borrow_mut().set_mouse_captured(true);
    }

    /// Gives the mouse back to the desktop: Alt+M, or the picture lost the
    /// keyboard, to a menu too.
    fn release_mouse(&self) {
        if self.capture.take().is_some() {
            self.cursor_moved.set(self.emu.borrow().now());
            self.emu.borrow_mut().set_mouse_captured(false);
        }
    }

    // ---- Files -----------------------------------------------------------------------

    /// A file from the command line, the file manager or a drop: a snapshot is
    /// opened, a disk image goes in `drive`. Not while something is being
    /// asked.
    fn open_path(self: &Rc<Self>, path: PathBuf, drive: usize) {
        self.run(async move |app| {
            if snapshot_files::is_snapshot(&path) {
                snapshots::open_path(app, &path).await;
            } else {
                disks::insert_file(app, &path, drive).await;
            }
        });
    }

    /// While a disk has unsaved changes, the desktop asks before it logs out.
    fn follow_changes(&self) {
        let changed = self.with_disks(|_, m| (0..DRIVES).any(|drive| DiskDrives::changed(m, drive)));

        match (changed, self.inhibited.get()) {
            (true, None) => {
                let reason = localized("Disks have unsaved changes.");
                let cookie = self.application.inhibit(Some(&self.window), gtk::ApplicationInhibitFlags::LOGOUT, Some(reason));
                self.inhibited.set(Some(cookie));
            }
            (false, Some(cookie)) => {
                if cookie != 0 {
                    self.application.uninhibit(cookie);
                }

                self.inhibited.set(None);
            }
            _ => {}
        }
    }

    // ---- Running ---------------------------------------------------------------------

    /// Takes the pages the Juku has printed, for the Printer window.
    fn collect_pages(&self) {
        let added = {
            let emu = &mut *self.emu.borrow_mut();
            let now = emu.now();
            printed_pages::collect(&mut emu.machine, now)
        };

        if let Some(window) = self.printer_window.get().filter(|_| added) {
            window.pages_added();
        }
    }

    fn show_settings(self: &Rc<Self>) {
        self.settings_window.get_or_init(|| SettingsWindow::new(self)).show();
    }

    fn show_display_settings(self: &Rc<Self>) {
        self.settings_window.get_or_init(|| SettingsWindow::new(self)).show_display();
    }

    /// The buttons in the header bar, and those of full screen.
    fn title_bars(&self) -> [&TitleBar; 2] {
        [&self.title_bar, &self.full_screen_buttons]
    }

    /// Runs and shows the machine, on each tick of the frame clock.
    fn tick(&self) {
        // The guest Caps Lock follows the host's (spec §6.4).
        let keyboard = self.area.display().default_seat().and_then(|seat| seat.keyboard());
        let caps = keyboard.is_some_and(|k| k.is_caps_locked());

        // GTK is called with the emulator let go: it may call back.
        let movement = self.capture.borrow_mut().as_mut().map(Capture::take_movement);
        let drives_shown = self.title_bar.shows_drives();
        let (now, draw, busy, (title, subtitle), drives) = {
            let mut emu = self.emu.borrow_mut();

            if let Some(movement) = movement {
                emu.mouse_moved(movement);
            }

            emu.machine.set_caps_lock(caps);
            let draw = emu.tick();
            let busy = emu.busy_drives();
            // The title has the lights where the buttons have no room.
            let title = emu.title(if drives_shown { [false; DRIVES] } else { busy });
            (emu.now(), draw, busy, title, [0, 1].map(|drive| emu.drive_state(drive)))
        };
        self.title_bars().iter().for_each(|bar| bar.set_busy(busy));

        if draw {
            self.area.queue_render();
        }

        self.title_bar.set_title(&title, &subtitle);
        // The desktop shows it in its list of windows.
        let title = if subtitle.is_empty() { title } else { format!("{title} — {subtitle}") };

        if self.window.title().is_none_or(|t| t != title) {
            self.window.set_title(Some(&title));
        }

        // An open menu has the keyboard, and stays as it is until it closes.
        // GTK then leaves the keyboard with the menu bar.
        let menu_open = self.menu_open();
        self.follow_cursor(now, menu_open);
        self.follow_changes();

        if !menu_open {
            self.menus.show(self, drives);

            if !self.area.is_focus() {
                self.area.grab_focus();
            }
        }
    }

    /// True while a menu of a menu bar or of a button beside it is open.
    fn menu_open(&self) -> bool {
        menu_open(self.menu_bar.upcast_ref())
            || menu_open(self.full_screen_menu_bar.upcast_ref())
            || self.title_bars().iter().any(|bar| bar.menu_open())
    }

    /// The buttons and the menu bars' items that open a menu.
    fn menu_openers(&self) -> Vec<gtk::Widget> {
        let bars = [&self.menu_bar, &self.full_screen_menu_bar];
        let items = bars.into_iter().flat_map(|bar| children(bar.upcast_ref()));
        items.chain(self.title_bars().into_iter().flat_map(TitleBar::buttons)).collect()
    }

    /// The menu of `closed` has closed. If a click on another button or title
    /// closed it, that one's menu opens: GTK takes the click for closing the
    /// menu alone.
    fn open_clicked_menu(&self, closed: &gtk::Widget) {
        let Some((seat, surface)) = RootExt::display(&self.window).default_seat().zip(self.window.surface()) else {
            return;
        };

        if self.menu_open() || last_used(seat.keyboard()) > last_used(seat.pointer()) {
            return;
        }

        let Some((x, y, _)) = seat.pointer().and_then(|pointer| surface.device_position(&pointer)) else {
            return;
        };
        let (left, top) = self.window.surface_transform();
        let clicked = self.window.pick(x - left, y - top, gtk::PickFlags::DEFAULT);
        let opener = clicked.and_then(|w| self.menu_openers().into_iter().find(|opener| w == *opener || w.is_ancestor(opener)));

        match opener.filter(|opener| opener != closed) {
            Some(opener) if opener.is::<gtk::MenuButton>() => opener.downcast_ref::<gtk::MenuButton>().unwrap().popup(),
            Some(opener) => _ = opener.activate(),
            None => {}
        }
    }

    /// Ends the app, whichever of its other windows are open.
    fn quit(&self) {
        for window in self.tool_windows.borrow().iter() {
            window.set_visible(false); // which saves its size
        }

        settings::flush();
        self.application.quit();
    }

    /// The window is to close, and the app with it. A changed disk is asked
    /// about first, and the app ends once each has been saved or let go
    /// (spec §6.3).
    fn close_request(self: &Rc<Self>) -> glib::Propagation {
        if self.asking.get() {
            return glib::Propagation::Stop;
        }

        self.save_window();

        if !self.with_disks(|_, m| (0..DRIVES).any(|drive| DiskDrives::changed(m, drive))) {
            self.quit();
            return glib::Propagation::Stop;
        }

        self.run(async |app| {
            if disks::may_remove_all(app).await {
                app.quit();
            }
        });
        glib::Propagation::Stop
    }

    /// A key went down: a shortcut with Left Alt, or a Juku key.
    fn key_pressed(&self, keyval: gdk::Key, code: u16) -> glib::Propagation {
        let (taken, shortcut) = {
            let mut emu = self.emu.borrow_mut();
            let shift = emu.is_held(keymap::LEFT_SHIFT) || emu.is_held(keymap::RIGHT_SHIFT);
            let shortcut = emu.is_held(keymap::LEFT_ALT).then(|| menus::shortcut(keyval, code, shift)).flatten();
            let repeat = emu.is_held(code);
            (emu.key(code, true) || shortcut.is_some(), shortcut.filter(|_| !repeat))
        };

        if let Some(action) = shortcut {
            gio::prelude::ActionGroupExt::activate_action(&self.window, action, None);
        }

        if taken {
            return glib::Propagation::Stop;
        }

        // F10, or Left Alt with a menu's letter, goes on to the menu bar.
        glib::Propagation::Proceed
    }

    /// Gives the keys typed in `widget` to the Juku, but not those for a menu
    /// open in it.
    fn connect_keys(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed({
            let app = self.clone();
            move |keys, keyval, code, _| {
                let focus = keys.widget().and_then(|w| w.root()).and_then(|root| root.focus());

                if focus.is_some_and(|w| w.ancestor(gtk::Popover::static_type()).is_some()) {
                    return glib::Propagation::Proceed;
                }

                app.key_pressed(keyval, keymap::scan_code(code))
            }
        });
        keys.connect_key_released({
            let app = self.clone();
            move |_, _, code, _| {
                app.emu.borrow_mut().key(keymap::scan_code(code), false);
            }
        });
        widget.add_controller(keys);
    }

    /// The keys typed in a tool window are the Juku's too.
    fn take_keys(self: &Rc<Self>, window: &gtk::Window) {
        self.connect_keys(window);
        self.tool_windows.borrow_mut().push(window.clone());
        let app = self.clone();
        window.connect_is_active_notify(move |_| app.keyboard_moved());
    }

    /// The keyboard focus has moved: the Juku's keys are let go of, unless it
    /// went to another place whose keys are the Juku's.
    fn keyboard_moved(self: &Rc<Self>) {
        let app = self.clone();
        glib::timeout_add_local_once(FOCUS_GRACE, move || {
            if !app.area.has_focus() && !app.tool_windows.borrow().iter().any(|w| w.is_active()) {
                app.emu.borrow_mut().release_keys();
            }
        });
    }
}

fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> + use<> {
    std::iter::successors(widget.first_child(), |child| child.next_sibling())
}

/// True while a menu of `bar` is open: each of its items holds its menu as a
/// popover.
fn menu_open(bar: &gtk::Widget) -> bool {
    children(bar).any(|item| menu_open_in(&item))
}

fn menu_open_in(item: &gtk::Widget) -> bool {
    children(item).any(|w| w.is::<gtk::Popover>() && w.is_visible())
}

/// When a device of the seat was last used.
fn last_used(device: Option<gdk::Device>) -> u32 {
    device.map_or(0, |d| d.timestamp())
}

/// Has a click on another button or title, while a menu is open, open that
/// one's.
fn connect_clicked_menus(app: &Rc<App>) {
    for opener in app.menu_openers() {
        for menu in children(&opener).filter_map(|w| w.downcast::<gtk::Popover>().ok()) {
            let (app, opener) = (Rc::downgrade(app), opener.downgrade());
            menu.connect_closed(move |_| {
                // Once GTK is done with closing it.
                let (app, opener) = (app.clone(), opener.clone());
                glib::idle_add_local_once(move || {
                    if let (Some(app), Some(opener)) = (app.upgrade(), opener.upgrade()) {
                        app.open_clicked_menu(&opener);
                    }
                });
            });
        }
    }
}

/// Has the open menu of `bar` follow the pointer to every other item. GTK
/// does this itself, but not for the item whose menu a command was last
/// chosen from: it takes the pointer as still in that menu, which is part of
/// the item, and so does not see it come back. Here the item and its title
/// are watched each on its own, without the menu.
fn connect_menu_bar(bar: &gtk::PopoverMenuBar) {
    for item in children(bar.upcast_ref()) {
        for menu in children(&item).filter_map(|w| w.downcast::<gtk::PopoverMenu>().ok()) {
            menu.set_focusable(true);
            menu.connect_show(clear_highlight);
            connect_side_arrows(&menu);
        }

        for part in children(&item).filter(|w| !w.is::<gtk::Popover>()).chain([item.clone()]) {
            let motion = gtk::EventControllerMotion::new();
            let item = item.downgrade();
            motion.connect_is_pointer_notify(move |motion| {
                if !motion.is_pointer() {
                    return;
                }

                // Once GTK is done with the pointer's move: a menu opened in
                // the middle of it opens before the other one has closed, and
                // the desktop refuses it.
                let (motion, item) = (motion.downgrade(), item.clone());
                glib::idle_add_local_once(move || {
                    let (Some(motion), Some(item)) = (motion.upgrade(), item.upgrade()) else {
                        return;
                    };

                    if motion.is_pointer() && !menu_open_in(&item) && item.parent().is_some_and(|bar| menu_open(&bar)) {
                        item.activate(); // closes the other menu
                    }
                });
            });
            part.add_controller(motion);
        }
    }
}

/// Takes the highlight off the first item of `menu`, which has just been
/// opened, unless a key opened it. GTK puts it there for the arrow keys, and
/// takes it off when the button that opened the menu is let go, which is
/// seen as a flash.
fn clear_highlight(menu: &gtk::PopoverMenu) {
    let Some(seat) = menu.display().default_seat() else {
        return;
    };

    if last_used(seat.keyboard()) > last_used(seat.pointer()) {
        return;
    }

    // The menu takes the keyboard focus from the item, which would be
    // highlighted again when the desktop gives the menu the keyboard. The
    // arrow keys then start from the first item.
    menu.grab_focus();

    // An item without the pointer takes the menu's highlight off when told
    // that this has changed. The item last chosen may still believe that it
    // has the pointer, so any other will do.
    if let Some(motion) = item_without_pointer(menu.upcast_ref()) {
        motion.notify("contains-pointer");
    }
}

/// Has Left and Right do what they do from the first item of `menu`, which is
/// to go to the menu beside or open a submenu, also while the menu itself has
/// the keyboard (`clear_highlight`). They would only go to that item.
fn connect_side_arrows(menu: &gtk::PopoverMenu) {
    let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    keys.connect_key_pressed(|keys, keyval, _, _| {
        if let Some(menu) = keys.widget().filter(|menu| menu.has_focus() && matches!(keyval, gdk::Key::Left | gdk::Key::Right)) {
            menu.child_focus(gtk::DirectionType::TabForward);
        }

        glib::Propagation::Proceed
    });
    menu.add_controller(keys);
}

/// What follows the pointer in an item of a menu, here one that is not under
/// it. `widget` is the menu or a part of it.
fn item_without_pointer(widget: &gtk::Widget) -> Option<gtk::EventControllerMotion> {
    if widget.type_().name() == "GtkModelButton" {
        let controllers = widget.observe_controllers();
        return (0..controllers.n_items())
            .filter_map(|i| controllers.item(i).and_downcast::<gtk::EventControllerMotion>())
            .find(|motion| !motion.contains_pointer());
    }

    children(widget).find_map(|child| item_without_pointer(&child))
}

/// Shows `message` in place of the picture.
fn fail(area: &gtk::GLArea, message: &str) {
    log!("{message}");
    area.set_error(Some(&glib::Error::new(gdk::GLError::NotAvailable, message)));
}

/// Makes the window, the machine and the app that holds them.
fn build_app(application: &gtk::Application) -> Rc<App> {
    let menus = Menus::new();
    let area = gtk::GLArea::builder().auto_render(false).focusable(true).hexpand(true).vexpand(true).build();
    area.set_allowed_apis(gdk::GLAPI::GL);
    area.set_required_version(4, 3); // the scene's shader has arrays of arrays
    let (width, height) = content_size(*WINDOW_HALVES.start(), TubeMargins::even(0.0));
    area.set_size_request(width as i32, height as i32);

    let header = gtk::HeaderBar::new();
    let menu_bar = gtk::PopoverMenuBar::from_model(Some(&menus.bar));
    header.pack_start(&menu_bar);
    let title_bar = TitleBar::new(&menus.profiles, &menus.zoom_levels);
    header.pack_end(&title_bar.widget);
    header.set_title_widget(Some(&title_bar.title));
    // In full screen too, GNOME keeps menus off the place of its top panel
    // and Ubuntu's of its dock at the side: it moves a menu that would be
    // there, and makes it lower. So the bar is as high as a header bar, which
    // is more than the panel, and its menus are in the middle.
    let full_screen_menu_bar = gtk::PopoverMenuBar::from_model(Some(&menus.bar));
    let full_screen_buttons = TitleBar::new(&menus.profiles, &menus.zoom_levels);
    let full_screen_controls = gtk::Box::builder().spacing(12).build();
    full_screen_controls.append(&full_screen_menu_bar);
    full_screen_controls.append(&full_screen_buttons.widget);
    let full_screen_bar = gtk::CenterBox::builder().center_widget(&full_screen_controls).valign(gtk::Align::Start).visible(false).build();
    full_screen_bar.add_css_class("background");
    connect_menu_bar(&menu_bar);
    connect_menu_bar(&full_screen_menu_bar);
    let content = gtk::Overlay::builder().child(&area).build();
    content.add_overlay(&full_screen_bar);
    let window =
        gtk::ApplicationWindow::builder().application(application).title(localized("Window")).titlebar(&header).child(&content).build();
    full_screen_bar.set_height_request(header.preferred_size().1.height());

    let (emu, alerts) = Emu::new();
    let app = Rc::new_cyclic(|this| App {
        this: this.clone(),
        application: application.clone(),
        emu: RefCell::new(emu),
        window,
        area,
        header,
        menu_bar,
        title_bar,
        full_screen_bar,
        full_screen_menu_bar,
        full_screen_buttons,
        menus,
        capture: RefCell::new(None),
        cursor: Cell::new((0.0, f64::MAX)),
        cursor_moved: Cell::new(0.0),
        cursor_shown: Cell::new(true),
        room: Cell::new((i32::MAX, i32::MAX)),
        real_size: Cell::new(false),
        inhibited: Cell::new(None),
        settings_window: OnceCell::new(),
        keyboard_window: OnceCell::new(),
        printer_window: OnceCell::new(),
        tool_windows: RefCell::default(),
        asking: Cell::new(false),
    });
    menus::add_actions(&app);
    app.restore_window();
    connect_area(&app);
    connect_keyboard(&app);
    connect_mouse(&app);
    connect_drop(&app);
    connect_clicked_menus(&app);

    // The desktop tells how much room it has each time it sizes the window.
    app.window.connect_realize({
        let app = Rc::downgrade(&app);
        move |window| {
            let app = app.clone();

            if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
                toplevel.connect_compute_size(move |_, size| {
                    if let Some(app) = app.upgrade() {
                        app.room.set(size.bounds());
                    }
                });
            }
        }
    });

    app.window.connect_close_request({
        let app = app.clone();
        move |_| app.close_request()
    });

    app.window.connect_fullscreened_notify({
        let app = app.clone();
        move |_| app.full_screen_changed()
    });

    glib::timeout_add_local(TIMER, {
        let app = Rc::downgrade(&app);
        move || {
            let Some(app) = app.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = app.emu.borrow().now();

            if now - app.emu.borrow().last_tick > TICK_OVERDUE {
                app.emu.borrow_mut().run_until(now);
            }

            if printed_pages::due(now) {
                app.collect_pages();
            }

            app.follow_debugger();

            glib::ControlFlow::Continue
        }
    });

    // The user may have changed files the menus show in another program.
    app.window.connect_is_active_notify({
        let app = app.clone();
        move |_| app.menus.set_stale()
    });

    app.area.grab_focus();
    app.window.present();
    app.show_alerts(alerts);
    let taken = app.emu.borrow_mut().apply_debugger();
    app.show_debugger_port_alert(taken);
    app
}

/// The picture: its OpenGL objects, drawing and the frame clock.
fn connect_area(app: &Rc<App>) {
    app.area.connect_realize({
        let app = app.clone();
        move |area| {
            area.make_current();

            if let Some(error) = area.error() {
                log!("{error}"); // the widget shows it
                return;
            }

            if cfg!(debug_assertions) {
                log!("{}", renderer::driver());
            }

            match Renderer::new() {
                Ok(renderer) => app.emu.borrow_mut().renderer = Some(renderer),
                Err(e) => fail(area, &e),
            }
        }
    });

    // The context goes with the widget, and the renderer's objects with it.
    app.area.connect_unrealize({
        let app = app.clone();
        move |_| app.emu.borrow_mut().renderer = None
    });

    app.area.connect_render({
        let app = app.clone();
        move |area, _| {
            let scale = area.scale_factor();
            let drawn = app.emu.borrow_mut().draw(area.width() * scale, area.height() * scale);

            if let Err(e) = drawn {
                app.emu.borrow_mut().renderer = None;
                fail(area, &e);
            }

            glib::Propagation::Stop
        }
    });

    app.area.connect_resize({
        let app = app.clone();
        move |_, _, _| app.emu.borrow_mut().set_needs_redraw()
    });

    app.area.add_tick_callback({
        let app = app.clone();
        move |_, _| {
            app.tick();
            glib::ControlFlow::Continue
        }
    });
}

/// The keyboard is the Juku's while the picture has it, or a tool window: not
/// while a menu is open, nor in another window.
fn connect_keyboard(app: &Rc<App>) {
    app.connect_keys(&app.area);
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave({
        let app = app.clone();
        move |_| {
            app.release_mouse();
            app.keyboard_moved();
        }
    });
    app.area.add_controller(focus);
}

/// The cursor over the picture, and the captured mouse's buttons, left to
/// left and right to right.
fn connect_mouse(app: &Rc<App>) {
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion({
        let app = app.clone();
        move |_, x, y| {
            if let Some(capture) = app.capture.borrow_mut().as_mut() {
                capture.cursor_at(x, y);
            }

            // GTK repeats the cursor's place after a redraw.
            if app.cursor.replace((x, y)) != (x, y) {
                app.cursor_moved.set(app.emu.borrow().now());
            }
        }
    });
    app.area.add_controller(motion);

    for (gdk_button, juku_button) in [(gdk::BUTTON_PRIMARY, BUTTON_LEFT), (gdk::BUTTON_SECONDARY, BUTTON_RIGHT)] {
        let click = gtk::GestureClick::builder().button(gdk_button).build();
        click.connect_pressed({
            let app = app.clone();
            move |_, _, _, _| app.emu.borrow_mut().mouse_button(juku_button, true)
        });
        click.connect_unpaired_release({
            let app = app.clone();
            move |_, _, _, _, _| app.emu.borrow_mut().mouse_button(juku_button, false)
        });
        click.connect_released({
            let app = app.clone();
            move |_, _, _, _| app.emu.borrow_mut().mouse_button(juku_button, false)
        });
        app.area.add_controller(click);
    }
}

/// A file dropped on the window: a snapshot, or a disk image for A:, or for
/// B: with Alt held.
fn connect_drop(app: &Rc<App>) {
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.connect_drop({
        let app = app.clone();
        move |target, value, _, _| {
            let path = value.get::<gdk::FileList>().ok().and_then(|list| list.files().first()?.path());
            let drive = usize::from(target.current_event_state().contains(gdk::ModifierType::ALT_MASK));

            if let Some(path) = path {
                app.open_path(path, drive);
                return true;
            }

            false
        }
    });
    app.window.add_controller(drop);
}

/// What a start of Juku asks for: a file to open, and the port of
/// `--debug-server` or `--debug-server=<port>` (spec §12.3), or 0. Without a
/// port of its own, `--debug-server` takes the setting's.
fn command_line(line: &gio::ApplicationCommandLine) -> (Option<PathBuf>, u16) {
    // A relative path is of the folder that Juku was started in, which may be
    // another than this one's.
    let folder = line.cwd().unwrap_or_default();
    let mut file = None;
    let mut port = 0;

    for arg in line.arguments().into_iter().skip(1) {
        match arg.to_str() {
            Some("--debug-server") => port = settings::debugger_port().unwrap_or(0),
            Some(a) if a.starts_with("--debug-server=") => port = a["--debug-server=".len()..].parse().unwrap_or(0),
            _ if file.is_none() => file = Some(folder.join(Path::new(&arg))),
            _ => {}
        }
    }

    (file, port)
}

fn main() -> glib::ExitCode {
    juku_frontend::platform::install(&platform::Linux);

    // `juku --thumbnail <snapshot> <png> <size>`, as the file manager's
    // thumbnailer entry has it: no window, and no Juku that runs is asked.
    let args: Vec<_> = std::env::args_os().skip(1).collect();

    if let [flag, snapshot, png, size] = &args[..]
        && flag == "--thumbnail"
    {
        let size = size.to_str().and_then(|size| size.parse().ok());
        let written = size.and_then(|size| snapshots::write_thumbnail(Path::new(snapshot), Path::new(png), size));
        return if written.is_some() { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
    }

    strings::init(settings::string_setting(settings::LANGUAGE).as_deref());
    // The app's own icons, which GTK looks for under its resource path.
    if let Err(e) = gio::resources_register_include!("icons.gresource") {
        log!("the app's icons: {e}");
    }

    let application = gtk::Application::builder().application_id(APP_ID).resource_base_path("/juku/").flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    application.connect_startup(|_| {
        settings_window::init_appearance();
        tool_window::load_styles();
    });

    // A second start hands its command line to the first, and ends.
    let app: OnceCell<Rc<App>> = OnceCell::new();
    application.connect_command_line(move |application, line| {
        let app = app.get_or_init(|| build_app(application));
        app.window.present();
        let (file, port) = command_line(line);

        if port != 0 {
            let taken = app.emu.borrow_mut().set_debug_server_argument(port);
            app.show_debugger_port_alert(taken);
        }

        if let Some(path) = file {
            app.open_path(path, 0);
        }

        glib::ExitCode::SUCCESS
    });
    application.run()
}
