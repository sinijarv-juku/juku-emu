//! What the Keyboard and Printer windows share (spec §13): they stay above the
//! emulator's window, and while one of them has the keyboard, typing still
//! goes to the Juku. They are hidden when closed, and keep their size.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use juku_frontend::settings;

use crate::App;
use crate::strings::localized;

/// The key of a window's size in its section of `Juku.ini`, `width,height`.
const SIZE: &str = "Size";

/// The size a window had when last used.
pub fn saved_size(section: &str) -> Option<(i32, i32)> {
    let saved = settings::get(section, SIZE)?;
    let (width, height) = saved.split_once(',')?;
    Some((width.parse().ok()?, height.parse().ok()?)).filter(|&(w, h)| w > 0 && h > 0)
}

/// GTK keeps the size a window goes back to from maximized and full screen as
/// its default size.
pub fn save_size(window: &impl IsA<gtk::Window>, section: &str) {
    let (width, height) = window.default_size();
    settings::set(section, SIZE, Some(&format!("{width},{height}")));
}

/// A window titled with the string `title`, as large as it was, or with
/// contents of `size` under `header`, which may be hidden.
/// None of its controls may take the keyboard focus.
pub fn new(app: &Rc<App>, title: &str, section: &'static str, size: (i32, i32), header: &impl IsA<gtk::Widget>) -> gtk::Window {
    let (width, height) = saved_size(section).unwrap_or_else(|| (size.0, size.1 + header.preferred_size().1.height()));
    let window = gtk::Window::builder()
        .application(&app.application)
        .title(localized(title))
        .titlebar(header)
        .transient_for(&app.window)
        .hide_on_close(true)
        .default_width(width)
        .default_height(height)
        .build();
    window.connect_hide(move |window| save_size(window, section));
    app.take_keys(&window);
    window
}

/// The app's own styles.
pub fn load_styles() {
    let styles = gtk::CssProvider::new();
    styles.load_from_string(include_str!("tool_window.css"));

    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &styles, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// Calls `f` on each frame while `widget` is shown, for as long as `owner`
/// lives.
pub fn on_tick<T: 'static>(widget: &impl IsA<gtk::Widget>, owner: &std::rc::Weak<T>, f: impl Fn(&Rc<T>) + 'static) {
    let owner = owner.clone();
    widget.add_tick_callback(move |_, _| match owner.upgrade() {
        Some(owner) => {
            f(&owner);
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
}
