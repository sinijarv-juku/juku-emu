//! The keyboard of a PC on Windows: the shared table of scan codes
//! (frontends/shared/src/keymap.rs), and what each key types in the current
//! layout. A scan code is bits 16–23 of a key message's lParam, with the
//! extended-key flag (bit 24) as `EXT`.

use juku::keyboard::layout::Keycap;
use juku_frontend::keymap::{self, tag_text};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, HKL, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, ToUnicodeEx, VK_ADD, VK_DECIMAL, VK_DIVIDE, VK_MULTIPLY, VK_NUMPAD0,
    VK_SUBTRACT,
};

pub use juku_frontend::keymap::{EXT, HostKey, LEFT_ALT, LEFT_CTRL, LEFT_SHIFT, RIGHT_ALT, RIGHT_CTRL, RIGHT_SHIFT, SEMICOLON_PLUS, juku_key};

/// The keypad's keys and the virtual key each types, whatever
/// Num Lock's state: their characters come from the layout, which may give
/// `,` for the decimal key.
const KEYPAD: [(u16, u16); 15] = [
    (0x52, VK_NUMPAD0.0),
    (0x4F, VK_NUMPAD0.0 + 1),
    (0x50, VK_NUMPAD0.0 + 2),
    (0x51, VK_NUMPAD0.0 + 3),
    (0x4B, VK_NUMPAD0.0 + 4),
    (0x4C, VK_NUMPAD0.0 + 5),
    (0x4D, VK_NUMPAD0.0 + 6),
    (0x47, VK_NUMPAD0.0 + 7),
    (0x48, VK_NUMPAD0.0 + 8),
    (0x49, VK_NUMPAD0.0 + 9),
    (0x4E, VK_ADD.0),
    (0x4A, VK_SUBTRACT.0),
    (0x37, VK_MULTIPLY.0),
    (EXT | 0x35, VK_DIVIDE.0),
    (0x53, VK_DECIMAL.0),
];

/// The character the key at `scan` types without modifiers in `layout`, upper
/// case for a letter, or None. A dead key gives its accent. The keyboard
/// state is left as it is.
fn layout_character(scan: u16, layout: HKL) -> Option<String> {
    let code = (scan & 0xFF) as u32 | if scan & EXT != 0 { 0xE000 } else { 0 };
    let vk = match KEYPAD.iter().find(|(s, _)| *s == scan) {
        Some(&(_, vk)) => vk as u32,
        None => unsafe { MapVirtualKeyExW(code, MAPVK_VSC_TO_VK_EX, Some(layout)) },
    };

    if vk == 0 {
        return None;
    }

    let state = [0u8; 256];
    let mut chars = [0u16; 8];
    // Flag 4: leaves the keyboard state, a dead key's too, unchanged.
    let n = unsafe { ToUnicodeEx(vk, code, &state, &mut chars, 4, Some(layout)) };
    let n = if n < 0 { 1 } else { n as usize };
    tag_text(&String::from_utf16_lossy(&chars[..n.min(chars.len())]))
}

/// The PC keys that reach a Juku keycap, in the current keyboard layout.
pub fn host_keys(keycap: &Keycap) -> Vec<HostKey> {
    let layout = unsafe { GetKeyboardLayout(0) };
    keymap::host_keys(keycap, |scan| layout_character(scan, layout))
}
