//! The UI strings in the user's language (`frontends/shared/src/strings.rs`,
//! spec §13), and menu titles as GTK takes them.

pub use juku_frontend::strings::{format, localized};

use gtk::glib;
use juku_frontend::strings::{load, marked_title};

/// Picks the language of the Language setting, or the first of the user's
/// locale settings that the app has, else English.
pub fn init(setting: Option<&str>) {
    let names = glib::language_names();
    let languages = setting.into_iter().chain(names.iter().map(|name| name.as_str())).filter_map(|name| name.split(['_', '-', '.', '@']).next());
    load(languages.into_iter().find(|l| matches!(*l, "en" | "et")).unwrap_or("en"));
}

/// A menu item's title with its underlined letter, which GTK marks with `_`,
/// or else the plain title with no letter underlined.
pub fn menu_title(key: &str) -> String {
    match marked_title(key) {
        Some(title) => menu_text(title).replace('&', "_"),
        None => menu_text(localized(key)),
    }
}

/// `text` as a menu shows it, with no letter underlined: a file name may
/// hold `_`.
pub fn menu_text(text: &str) -> String {
    text.replace('_', "__")
}
