//! The UI strings in the user's language (`frontends/shared/src/strings.rs`,
//! spec §11.1), and menu titles as Windows takes them.

pub use juku_frontend::strings::{format, localized};

use juku_frontend::strings::{load, marked_title};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::core::PWSTR;

/// Picks the language: `language` ("en", "et") if given, else the first of
/// the user's preferred UI languages that the app has, else English.
pub fn init(language: Option<&str>) {
    let language = language.map(str::to_string).or_else(preferred_language).unwrap_or_default();
    load(&language);
}

/// A menu item's title with its underlined letter (§11.3), which `&` marks,
/// or else the plain title with no letter underlined.
pub fn menu_title(key: &str) -> String {
    marked_title(key).map_or_else(|| menu_text(localized(key)), str::to_string)
}

/// `text` as a menu shows it, with no letter underlined: a file name may
/// hold `&`.
pub fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// The first language in the user's list that is English or Estonian.
fn preferred_language() -> Option<String> {
    let mut count = 0;
    let mut len = 0;

    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).ok()? };
    let mut buffer = vec![0u16; len as usize];
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut len).ok()? };

    // A list of names ("et-EE", "en-US"), each ending in NUL.
    buffer
        .split(|&c| c == 0)
        .map(String::from_utf16_lossy)
        .map(|name| name.split('-').next().unwrap_or_default().to_ascii_lowercase())
        .find(|lang| lang == "en" || lang == "et")
}
