//! The buttons in the header bar that open menus, and in full screen in the
//! bar over the picture (frontends/macos/src/TitleBar.m, spec §6.2, §13):
//! one for each drive, which lights up while the drive works, then CRT
//! Profile and Zoom.

use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gio};
use juku_frontend::drives::DRIVES;

use crate::menus::DriveState;
use crate::strings::localized;
use crate::{clear_highlight, connect_side_arrows};

mod imp {
    use super::*;

    /// Lays its widget's children side by side, at the right, and leaves out
    /// the last ones where there is no room for them all.
    #[derive(Default)]
    pub struct Fitting;

    #[glib::object_subclass]
    impl ObjectSubclass for Fitting {
        const NAME: &'static str = "JukuFitting";
        type Type = super::Fitting;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Fitting {}

    impl LayoutManagerImpl for Fitting {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let sizes = crate::children(widget).map(|child| child.measure(orientation, -1));

            match orientation {
                gtk::Orientation::Horizontal => (0, sizes.map(|s| s.1).sum(), -1, -1),
                _ => sizes.fold((0, 0, -1, -1), |size, s| (size.0.max(s.0), size.1.max(s.1), -1, -1)),
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _: i32) {
            let mut used = 0;
            let mut full = false;
            let children: Vec<_> = crate::children(widget)
                .map(|child| {
                    let natural = child.measure(gtk::Orientation::Horizontal, -1).1;
                    full |= used + natural > width;
                    used += if full { 0 } else { natural };
                    (child, natural, !full)
                })
                .collect();
            let mut x = width - used;

            for (child, natural, fits) in children {
                child.set_child_visible(fits);

                if fits {
                    child.size_allocate(&gtk::Allocation::new(x, 0, natural, height), -1);
                    x += natural;
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct Fitting(ObjectSubclass<imp::Fitting>)
        @extends gtk::LayoutManager;
}

/// What a drive's button shows.
#[derive(Clone, Copy, Default, PartialEq)]
struct Look {
    disk: bool,
    busy: bool,
}

struct DriveButton {
    button: gtk::MenuButton,
    front: gtk::DrawingArea,
    look: Rc<Cell<Look>>,
}

pub struct TitleBar {
    /// The buttons.
    pub widget: gtk::Box,
    /// The window's title above its subtitle, for a header bar.
    pub title: gtk::Box,
    labels: [gtk::Label; 2],
    drive_group: gtk::Box,
    drives: [DriveButton; DRIVES],
    profile: gtk::MenuButton,
    zoom: gtk::MenuButton,
}

/// A button that opens a menu. The keyboard stays the Juku's.
fn menu_button(title: &str) -> gtk::MenuButton {
    let menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
    menu.set_focusable(true);
    menu.connect_show(clear_highlight);
    connect_side_arrows(&menu);
    let button = gtk::MenuButton::builder().popover(&menu).has_frame(false).focusable(false).valign(gtk::Align::Center).build();
    set_title(&button, title);

    // The tooltip would lie over the menu.
    for (signal, shown) in [("show", false), ("closed", true)] {
        let button = button.downgrade();
        menu.connect_local(signal, false, move |_| {
            if let Some(button) = button.upgrade() {
                button.set_has_tooltip(shown);
            }

            None
        });
    }

    button
}

fn set_title(button: &gtk::MenuButton, title: &str) {
    button.set_tooltip_text(Some(title));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
}

fn set_menu(button: &gtk::MenuButton, menu: &gio::Menu) {
    if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
        popover.set_menu_model(Some(menu));
    }
}

/// The front of a 5.25″ drive, with a slot and a light, faint without a disk
/// in the drive.
fn draw_front(area: &gtk::DrawingArea, cr: &cairo::Context, look: Look) -> Result<(), cairo::Error> {
    let color = area.color();
    let alpha = color.alpha() as f64 * if look.disk { 1.0 } else { 0.4 };
    cr.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, alpha);

    // In one piece, so that no part shows through another.
    cr.push_group();
    let (left, top, right, bottom, radius) = (0.75, 0.75, 19.25, 11.25, 2.0);
    cr.arc(right - radius, top + radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(right - radius, bottom - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(left + radius, bottom - radius, radius, FRAC_PI_2, PI);
    cr.arc(left + radius, top + radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
    cr.set_line_width(1.5);
    cr.stroke()?;
    cr.rectangle(3.5, 4.0, 13.0, 1.5);
    cr.fill()?;
    cr.pop_group_to_source()?;
    cr.paint()?;

    if look.busy {
        cr.set_source_rgb(0.93, 0.2, 0.23);
    } else {
        cr.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, alpha);
    }

    cr.arc(4.6, 8.2, if look.busy { 1.75 } else { 1.0 }, 0.0, TAU);
    cr.fill()
}

impl DriveButton {
    fn new(drive: usize) -> DriveButton {
        let look = Rc::new(Cell::new(Look::default()));
        let front = gtk::DrawingArea::builder().content_width(20).content_height(12).valign(gtk::Align::Center).build();
        front.set_draw_func({
            let look = look.clone();
            move |area, cr, _, _| {
                if let Err(e) = draw_front(area, cr, look.get()) {
                    log!("drawing a drive: {e}");
                }
            }
        });
        let content = gtk::Box::builder().spacing(4).build();
        content.append(&gtk::Label::new(Some(["A", "B"][drive])));
        content.append(&front);
        let button = menu_button("");
        button.set_child(Some(&content));
        DriveButton { button, front, look }
    }

    fn set_look(&self, look: Look) {
        if self.look.replace(look) != look {
            self.front.queue_draw();
        }
    }
}

impl TitleBar {
    /// `profiles` and `levels` are the menus of CRT Profile and Zoom.
    pub fn new(profiles: &gio::Menu, levels: &gio::Menu) -> TitleBar {
        let drives = [DriveButton::new(0), DriveButton::new(1)];
        let profile = menu_button(localized("CRT Profile"));
        profile.set_icon_name("video-display-symbolic");
        set_menu(&profile, profiles);
        let zoom = menu_button(localized("Zoom Level"));
        zoom.set_icon_name("zoom-in-symbolic");
        set_menu(&zoom, levels);

        let drive_group = gtk::Box::builder().build();
        drives.iter().for_each(|d| drive_group.append(&d.button));
        let picture_group = gtk::Box::builder().margin_start(6).build();
        picture_group.append(&profile);
        picture_group.append(&zoom);
        let widget = gtk::Box::builder().layout_manager(&glib::Object::new::<Fitting>()).build();
        widget.append(&drive_group);
        widget.append(&picture_group);

        let labels = ["title", "subtitle"].map(|class| gtk::Label::builder().css_classes([class]).ellipsize(gtk::pango::EllipsizeMode::End).build());
        let title = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).css_classes(["window-title"]).build();
        labels.iter().for_each(|label| title.append(label));
        TitleBar { widget, title, labels, drive_group, drives, profile, zoom }
    }

    pub fn set_title(&self, title: &str, subtitle: &str) {
        for (label, text) in self.labels.iter().zip([title, subtitle]) {
            if label.label() != text {
                label.set_label(text);
            }

            label.set_visible(!text.is_empty());
        }
    }

    /// A disk went in or out, or something else in the drive's menu changed.
    pub fn set_drive(&self, drive: usize, state: &DriveState, menu: &gio::Menu) {
        let button = &self.drives[drive];
        let letter = ["A:", "B:"][drive];
        set_title(&button.button, &format!("{letter} {}", state.label.as_deref().unwrap_or(localized("No Disk"))));
        set_menu(&button.button, menu);
        button.set_look(Look { disk: state.label.is_some(), ..button.look.get() });
    }

    /// The drives at work.
    pub fn set_busy(&self, busy: [bool; DRIVES]) {
        for (button, busy) in self.drives.iter().zip(busy) {
            button.set_look(Look { busy, ..button.look.get() });
        }
    }

    /// CRT Profile and Zoom are of the CRT picture.
    pub fn set_crt_effects(&self, on: bool) {
        self.profile.set_sensitive(on);
        self.zoom.set_sensitive(on);
    }

    /// Whether there is room for the drives.
    pub fn shows_drives(&self) -> bool {
        self.drive_group.is_child_visible()
    }

    pub fn buttons(&self) -> impl Iterator<Item = gtk::Widget> {
        self.drives.iter().map(|d| &d.button).chain([&self.profile, &self.zoom]).map(|b| b.clone().upcast())
    }

    pub fn menu_open(&self) -> bool {
        self.buttons().any(|button| crate::menu_open_in(&button))
    }
}
