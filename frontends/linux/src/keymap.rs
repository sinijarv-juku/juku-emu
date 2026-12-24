//! The keyboard of a PC on Linux: the shared table of scan codes
//! (frontends/shared/src/keymap.rs), found from the kernel's key codes, and what
//! each key types in the user's layout.

use gtk::gdk;
use gtk::gdk::prelude::*;
use juku::keyboard::layout::Keycap;

pub use juku_frontend::keymap::{EXT, HostKey, LEFT_ALT, LEFT_CTRL, LEFT_SHIFT, RIGHT_ALT, RIGHT_CTRL, RIGHT_SHIFT, SEMICOLON_PLUS, juku_key};
use juku_frontend::keymap::{self, tag_text};

/// What GDK adds to the kernel's key codes, as X11 does.
const XKB_OFFSET: u32 = 8;

// The scan codes of keys in shortcuts.
pub const DIGIT_1: u16 = 2;
pub const DIGIT_2: u16 = 3;
pub const DIGIT_0: u16 = 11;
pub const ENTER: u16 = 28;

/// The last of the kernel's codes that are the scan codes of a PC's original
/// keyboard: F12.
const LAST_SAME: u16 = 88;

/// The kernel's codes (linux/input-event-codes.h) of the other keys.
const EXTENDED: [(u16, u16); 14] = [
    (96, EXT | 0x1C),  // keypad Enter
    (97, RIGHT_CTRL),
    (98, EXT | 0x35),  // keypad /
    (100, RIGHT_ALT),
    (102, EXT | 0x47), // Home
    (103, EXT | 0x48), // ↑
    (104, EXT | 0x49), // Page Up
    (105, EXT | 0x4B), // ←
    (106, EXT | 0x4D), // →
    (107, EXT | 0x4F), // End
    (108, EXT | 0x50), // ↓
    (109, EXT | 0x51), // Page Down
    (110, EXT | 0x52), // Insert
    (111, EXT | 0x53), // Delete
];

/// The scan code of the key GDK numbers `keycode`, or 0 for one that this app
/// has no use for.
pub fn scan_code(keycode: u32) -> u16 {
    let code = u16::try_from(keycode.wrapping_sub(XKB_OFFSET)).unwrap_or(0);

    match EXTENDED.iter().find(|(c, _)| *c == code) {
        Some(&(_, scan)) => scan,
        None if code <= LAST_SAME => code,
        None => 0,
    }
}

fn keycode(scan: u16) -> u32 {
    let code = EXTENDED.iter().find(|(_, s)| *s == scan).map_or(scan, |&(c, _)| c);
    u32::from(code) + XKB_OFFSET
}

/// The accent a dead key types.
fn accent(key: gdk::Key) -> Option<char> {
    Some(match key {
        gdk::Key::dead_acute => '´',
        gdk::Key::dead_breve => '˘',
        gdk::Key::dead_caron => 'ˇ',
        gdk::Key::dead_cedilla => '¸',
        gdk::Key::dead_circumflex => '^',
        gdk::Key::dead_diaeresis => '¨',
        gdk::Key::dead_grave => '`',
        gdk::Key::dead_tilde => '~',
        _ => return None,
    })
}

/// Which of the keyboard layouts the user has set up is in use. GDK has told
/// it since 4.18; before, it is taken for the first.
pub fn layout(display: &gdk::Display) -> u32 {
    const LAYOUT: &str = "active-layout-index";
    let keyboard = display.default_seat().and_then(|seat| seat.keyboard()).filter(|k| k.find_property(LAYOUT).is_some());
    keyboard.map_or(0, |k| k.property::<i32>(LAYOUT)).try_into().unwrap_or(0)
}

/// The PC keys that reach a Juku keycap, in the keyboard layout `layout` of
/// those the user has set up.
pub fn host_keys(display: &gdk::Display, layout: u32, keycap: &Keycap) -> Vec<HostKey> {
    keymap::host_keys(keycap, |scan| {
        let keys = display.map_keycode(keycode(scan))?;
        // Without modifiers; but a keypad key's digit is its second level.
        let level = |level| keys.iter().find(|(k, _)| k.group() == layout as i32 && k.level() == level).map(|&(_, key)| key);
        let digit = level(1).filter(|key| key.name().is_some_and(|n| n.starts_with("KP_")));
        let key = digit.or(level(0))?;
        tag_text(&accent(key).or(key.to_unicode())?.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_codes_are_scan_codes() {
        assert_eq!(scan_code(30 + XKB_OFFSET), 0x1E); // A
        assert_eq!(scan_code(100 + XKB_OFFSET), RIGHT_ALT);
        assert_eq!(scan_code(125 + XKB_OFFSET), 0); // Super
        assert_eq!(scan_code(0), 0);

        for (code, scan) in EXTENDED {
            assert_eq!(scan_code(keycode(scan)), scan, "{code}");
        }
    }
}
