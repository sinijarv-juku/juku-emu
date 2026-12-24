//! What the Keyboard window says of the Juku's keys (spec §6.4, §11.3), for the
//! front-ends in Rust: the PC keys that reach each, their tags, and the info
//! strip's lines.

use juku::keyboard::layout::{KEYCAPS, Keycap, Legend};
use juku::keyboard::{KEY_CAPS, KEY_CTRL, KEY_SHIFT};

use crate::keymap::{HostKey, tag_key};
use crate::settings::{self, KEYBOARD_TAGS};
use crate::strings::{format, localized};

/// How PC key tags are shown on the keys (`KeyboardTags`).
#[derive(Clone, Copy, PartialEq)]
pub enum TagMode {
    WhereDifferent = 0,
    All = 1,
    Off = 2,
}

pub const TAG_MODES: [(TagMode, &str); 3] = [(TagMode::WhereDifferent, "Where Different"), (TagMode::All, "All"), (TagMode::Off, "Off")];

pub fn tag_mode_setting() -> TagMode {
    match settings::string_setting(KEYBOARD_TAGS).as_deref() {
        Some("1") => TagMode::All,
        Some("2") => TagMode::Off,
        _ => TagMode::WhereDifferent,
    }
}

/// Each keycap's PC keys in the current keyboard layout.
#[derive(Default)]
pub struct PcKeys(Vec<Vec<HostKey>>);

impl PcKeys {
    /// `host_keys` is the app's own keymap's.
    pub fn new(host_keys: impl Fn(&Keycap) -> Vec<HostKey>) -> PcKeys {
        PcKeys(KEYCAPS.iter().map(host_keys).collect())
    }

    fn keys(&self, index: usize) -> &[HostKey] {
        self.0.get(index).map_or(&[], Vec::as_slice)
    }

    /// A keycap's tag, if a PC key reaches it.
    pub fn tag(&self, index: usize) -> Option<String> {
        tag_key(self.keys(index)).map(|k| k.tag.clone())
    }

    pub fn tag_shown(&self, index: usize, mode: TagMode) -> bool {
        tag_key(self.keys(index)).is_some_and(|key| match mode {
            TagMode::All => true,
            TagMode::WhereDifferent => !key.natural,
            TagMode::Off => false,
        })
    }

    /// The info strip's three lines for a keycap, or for none.
    pub fn describe(&self, shown: Option<usize>) -> [String; 3] {
        let Some(index) = shown else {
            return [
                localized("Juku E5101 keyboard").into(),
                localized("Click a key to press it. SHIFT and CTRL stay down until the next key.").into(),
                localized("Keys go down as you type, too.").into(),
            ];
        };
        let k = &KEYCAPS[index];
        let name = match k.legend {
            Legend::Pair | Legend::TwoLines => format!("{} {}", k.top, k.bottom),
            Legend::Blank => localized("Space bar").into(),
            _ => k.top.into(),
        };
        let names: Vec<&str> = self.keys(index).iter().map(|k| k.name.as_str()).collect();
        let names = if names.is_empty() { "—".to_string() } else { names.join(", ") };
        let meta = match k.id {
            KEY_CAPS => localized("It follows your PC’s Caps Lock, so it cannot be clicked.").into(),
            KEY_SHIFT | KEY_CTRL => localized("A click holds it down until the next key.").into(),
            id => localized("Column %d, row %d of the key matrix").replacen("%d", &(id >> 3).to_string(), 1).replacen("%d", &(id & 7).to_string(), 1),
        };
        [name, format(localized("On your PC: %@"), &[&names]), meta]
    }
}
