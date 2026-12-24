//! The settings (frontends/macos/src/Settings.m, spec §11.4), for the
//! front-ends in Rust: `Juku.ini`, the counterpart of NSUserDefaults, in the
//! file `Platform::settings_file` names.
//!
//! The file is UTF-8, read once at start-up and written whole on every
//! change, to a temporary file that then replaces it. The parser is the app's
//! own: the Windows profile functions do not read UTF-8. Keys have the names
//! of the Mac's defaults; a list is a section of its own with numbered keys.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use juku::crt::{CrtSettings, ZOOM_LEVELS};

use crate::{platform, profiles};

// Sections. The single settings are in Settings; lists (the drives, Recent
// Images) have sections of their own, written by their modules.
pub const SECTION_SETTINGS: &str = "Settings";
pub const SECTION_WINDOW: &str = "Window";
pub const SECTION_KEYBOARD_WINDOW: &str = "KeyboardWindow"; // its place, as the Window section's
pub const SECTION_PRINTER_WINDOW: &str = "PrinterWindow"; // its place, as the Window section's
pub const SECTION_DRIVES: &str = "Drives";
pub const SECTION_RECENT_DISKS: &str = "RecentDisks";

// Keys of the Settings section: the Mac's NSUserDefaults keys (Settings.m).
pub const CRT_EFFECTS: &str = "CRTEffects";
pub const CRT_PINCUSHION: &str = "CRTPincushion"; // the picture's bow, 0–2: in … straight (1) … out, as measured
pub const CRT_SCANLINES: &str = "CRTScanlines";
pub const CRT_GLOW: &str = "CRTGlow";
pub const CRT_MATERIAL: &str = "CRTMaterial"; // the monitor's plastic: renderer::MATERIAL_*
pub const CRT_ROOM: &str = "CRTRoom"; // the room light, 0–1
pub const CRT_ENVIRONMENT: &str = "CRTEnvironment"; // the room round the monitor: renderer::ROOM_*
pub const CRT_GLASS_REFLECTIONS: &str = "CRTGlassReflections"; // the glass mirrors the room in front of the monitor
pub const CRT_PROFILE: &str = "CRTProfile"; // the CRT profile last chosen or saved, by name (profiles.rs)
pub const CRT_RESTORE_ZOOM: &str = "CRTRestoreZoom"; // the CRT profile sets Zoom when chosen (profiles.rs)
/// Show Test Pattern (spec §7.3a): the test pattern in place of the Juku's
/// picture. It hides the picture, so `bool_setting` and `set_bool_setting`
/// keep it in memory, never in the file: it lasts until it is turned off or
/// Juku quits.
pub const CRT_TEST_PATTERN: &str = "CRTTestPattern";
pub const CRT_ZOOM: &str = "CRTZoom"; // how much of the monitor shows: 0 the glass alone … 4 all of it
pub const CRT_BRIGHTNESS: &str = "CRTBlackLevel"; // the control grid's voltage, 0–1: 0.5 is cutoff
pub const CRT_CONTRAST: &str = "CRTContrast"; // the video amplifier's gain, 0.25–1.3: 1 is nominal
pub const CRT_H_POSITION: &str = "CRTHPosition"; // the raster's place and size, 0–2: left … centered (1) … right (kPositionRange)
pub const CRT_V_POSITION: &str = "CRTVPosition"; // down … centered (1) … up
pub const CRT_H_SIZE: &str = "CRTHSize"; // narrower … nominal (1) … wider (kSizeRange)
pub const CRT_V_SIZE: &str = "CRTVSize"; // shorter … nominal (1) … taller
pub const CRT_H_LINEARITY: &str = "CRTHLinearity"; // edges magnified … even (1) … middle magnified (kLinearityRange)
pub const CRT_V_LINEARITY: &str = "CRTVLinearity"; // the same down
pub const MOUSE_SENSITIVITY: &str = "MouseSensitivity"; // Juku counts per mouse count
pub const KEY_CLICK: &str = "KeyClick"; // RomBios key click on/off
pub const DRIVE_SOUNDS: &str = "DriveSounds"; // floppy drive sounds on/off
pub const DRIVE_SOUNDS_VOLUME: &str = "DriveSoundsVolume"; // 0–2, 1 = the recordings' level halved
pub const DRIVE_SOUNDS_SPREAD: &str = "DriveSoundsSpread"; // 0–1: how far apart A: and B: are heard
pub const DRIVE_IDLE_MUTE: &str = "DriveIdleMute"; // the motor fades out 10 s after the last disk command
pub const PRINTER_SOUNDS: &str = "PrinterSounds"; // the printer's sounds on/off
pub const PRINTER_SOUNDS_VOLUME: &str = "PrinterSoundsVolume"; // 0–2, 1 = the recording's level halved
pub const PRINTER_SOUNDS_WIDTH: &str = "PrinterSoundsWidth"; // 0–1: how wide the head is heard along the line
pub const T32_FAST_CLOCK: &str = "T32FastClock"; // timer T3.2 at 1.23 MHz instead of the frame rate
pub const RAM_DISK: &str = "RAMDisk"; // the board has the RAM disk, EKDOS's drive C:
pub const SYSTEM_ROM: &str = "SystemROM"; // bundled ROM name or file path (roms.rs)
pub const SYSTEM_ROM_FILE: &str = "SystemROMFile"; // the user's last ROM file, a path
pub const EXPANSION_ROM: &str = "ExpansionROM"; // path of the plugged-in expansion ROM; absent = none
pub const EXPANSION_ROM_FILE: &str = "ExpansionROMFile"; // the user's last expansion ROM file
pub const ACCEPT_DEBUGGER: &str = "AcceptDebugger"; // the debug server listens (spec §12.3)
pub const DEBUGGER_PORT: &str = "DebuggerPort"; // its TCP port on 127.0.0.1; no control of its own
pub const LANGUAGE: &str = "Language"; // "en" or "et"; absent = the system's
pub const APPEARANCE: &str = "Appearance"; // "light" or "dark"; absent = Windows' setting (§11.5)
pub const KEYBOARD_TAGS: &str = "KeyboardTags"; // PC key tags in the Keyboard window: 0 where different, 1 all, 2 off
pub const PRINTER_NEWEST_FIRST: &str = "PrinterNewestFirst"; // the Printer window lists the pages newest first

pub const DEFAULT_MOUSE_SENSITIVITY: f64 = 0.5;
pub const DEFAULT_DEBUGGER_PORT: u16 = 5104;

// A key of the Window section: whether the window is maximized. Its place and
// size are the front-end's own.
pub const WINDOW_MAXIMIZED: &str = "Maximized";

struct Ini {
    path: Option<PathBuf>,
    sections: Vec<(String, Vec<(String, String)>)>,
    /// Changed since it was last saved (set_live).
    dirty: bool,
}

thread_local! {
    static INI: RefCell<Ini> = RefCell::new(Ini::load());
}

fn parse(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();

    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.trim();

        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }

        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((name.trim().to_string(), Vec::new()));
        } else if let (Some((key, value)), Some(section)) = (line.split_once('='), sections.last_mut()) {
            section.1.push((key.trim().to_string(), value.trim().to_string()));
        }
    }

    sections
}

impl Ini {
    fn load() -> Ini {
        let path = platform::current().settings_file();
        let sections = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default();
        Ini { path, sections, dirty: false }
    }

    fn save(&mut self) {
        self.dirty = false;

        let Some(path) = &self.path else {
            return;
        };

        let mut text = String::from("; Juku settings. Juku rewrites this file; edit it while Juku is not running.\n");

        for (name, entries) in &self.sections {
            if entries.is_empty() {
                continue;
            }

            text.push_str(&format!("\n[{name}]\n"));

            for (key, value) in entries {
                text.push_str(&format!("{key}={value}\n"));
            }
        }

        // Written whole, then put in place: a crash leaves the old file.
        let temp = path.with_extension("ini.tmp");

        if let Err(e) = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path)) {
            log!("saving {}: {e}", path.display());
        }
    }

    fn section_mut(&mut self, name: &str) -> &mut Vec<(String, String)> {
        let at = match self.sections.iter().position(|(n, _)| n == name) {
            Some(at) => at,
            None => {
                self.sections.push((name.to_string(), Vec::new()));
                self.sections.len() - 1
            }
        };
        &mut self.sections[at].1
    }
}

/// The value of `key` in `section`.
pub fn get(section: &str, key: &str) -> Option<String> {
    INI.with_borrow(|ini| {
        let (_, entries) = ini.sections.iter().find(|(n, _)| n == section)?;
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    })
}

/// The entries of `section`, in the file's order.
pub fn section(section: &str) -> Vec<(String, String)> {
    INI.with_borrow(|ini| ini.sections.iter().find(|(n, _)| n == section).map(|(_, e)| e.clone()).unwrap_or_default())
}

/// Sets `key` in `section`, or removes it for None; true if that changed it.
fn change(section: &str, key: &str, value: Option<&str>) -> bool {
    INI.with_borrow_mut(|ini| {
        let entries = ini.section_mut(section);
        let at = entries.iter().position(|(k, _)| k == key);

        match (at, value) {
            (Some(at), Some(value)) if entries[at].1 != value => entries[at].1 = value.to_string(),
            (None, Some(value)) => entries.push((key.to_string(), value.to_string())),
            (Some(at), None) => {
                entries.remove(at);
            }
            _ => return false,
        }

        ini.dirty = true;
        true
    })
}

/// Sets `key` in `section`, or removes it for None, and saves the file.
pub fn set(section: &str, key: &str, value: Option<&str>) {
    if change(section, key, value) {
        flush();
    }
}

/// Like `set` but leaves the file to `flush`, for a slider being dragged,
/// which changes its setting many times a second.
pub fn set_live(section: &str, key: &str, value: Option<&str>) {
    change(section, key, value);
}

/// Saves the file if a change has not been saved yet.
pub fn flush() {
    INI.with_borrow_mut(|ini| {
        if ini.dirty {
            ini.save();
        }
    });
}

/// A setting of the Settings section.
pub fn string_setting(key: &str) -> Option<String> {
    get(SECTION_SETTINGS, key).filter(|v| !v.is_empty())
}

pub fn set_string_setting(key: &str, value: Option<&str>) {
    set(SECTION_SETTINGS, key, value);
}

thread_local! {
    static TEST_PATTERN: Cell<bool> = const { Cell::new(false) };
}

/// A yes-or-no setting, written 1 or 0; Show Test Pattern is not written.
pub fn bool_setting(key: &str, default: bool) -> bool {
    if key == CRT_TEST_PATTERN {
        return TEST_PATTERN.get();
    }

    get(SECTION_SETTINGS, key).map_or(default, |v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn set_bool_setting(key: &str, value: bool) {
    if key == CRT_TEST_PATTERN {
        TEST_PATTERN.set(value);
    } else {
        set(SECTION_SETTINGS, key, Some(if value { "1" } else { "0" }));
    }
}

pub fn f64_setting(key: &str, default: f64) -> f64 {
    get(SECTION_SETTINGS, key).and_then(|v| v.parse().ok()).filter(|v: &f64| v.is_finite()).unwrap_or(default)
}

fn f32_setting(key: &str, default: f32) -> f32 {
    f64_setting(key, default as f64) as f32
}

/// A whole number setting; `default` if it is not one.
pub fn u32_setting(key: &str, default: u32) -> u32 {
    get(SECTION_SETTINGS, key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

pub fn set_u32_setting(key: &str, value: u32) {
    set(SECTION_SETTINGS, key, Some(&value.to_string()));
}

/// The picture settings. Those a CRT profile holds default to the bundled
/// Default profile's (profiles.rs), as the Mac's do.
pub fn crt_settings() -> CrtSettings {
    let d = profiles::defaults();
    let number = |key| f64_setting(key, profiles::number(&d, key)) as f32;

    CrtSettings {
        crt_effects: bool_setting(CRT_EFFECTS, true),
        brightness: number(CRT_BRIGHTNESS),
        contrast: number(CRT_CONTRAST),
        scanlines: number(CRT_SCANLINES),
        glow: number(CRT_GLOW),
        pincushion: number(CRT_PINCUSHION),
        h_position: number(CRT_H_POSITION),
        v_position: number(CRT_V_POSITION),
        h_size: number(CRT_H_SIZE),
        v_size: number(CRT_V_SIZE),
        h_linearity: number(CRT_H_LINEARITY),
        v_linearity: number(CRT_V_LINEARITY),
        material: u32_setting(CRT_MATERIAL, d.material),
        environment: u32_setting(CRT_ENVIRONMENT, d.environment),
        room: number(CRT_ROOM),
        glass_reflections: bool_setting(CRT_GLASS_REFLECTIONS, d.glass_reflections),
        zoom: u32_setting(CRT_ZOOM, d.zoom).min(ZOOM_LEVELS - 1),
    }
}

/// `DebuggerPort`, 5104 by default; None if it is not a port.
pub fn debugger_port() -> Option<u16> {
    get(SECTION_SETTINGS, DEBUGGER_PORT).map_or(Some(DEFAULT_DEBUGGER_PORT), |v| v.parse().ok().filter(|&p| p > 0))
}

/// Hands the drive and printer sounds' settings to the machine (spec §4.5).
pub fn apply_sounds(m: &mut juku::Machine) {
    m.set_drive_sounds(bool_setting(DRIVE_SOUNDS, true));
    m.set_drive_sounds_volume(f32_setting(DRIVE_SOUNDS_VOLUME, 1.0));
    m.set_drive_sounds_spread(f32_setting(DRIVE_SOUNDS_SPREAD, juku::floppy::sound::SPREAD));
    m.set_drive_idle_mute(bool_setting(DRIVE_IDLE_MUTE, false));
    m.set_printer_sounds(bool_setting(PRINTER_SOUNDS, true));
    m.set_printer_sounds_volume(f32_setting(PRINTER_SOUNDS_VOLUME, 1.0));
    m.set_printer_sounds_width(f32_setting(PRINTER_SOUNDS_WIDTH, juku::printer::sound::WIDTH));
}

/// Fits the RAM disk to the board or takes it off as the setting says
/// (MD §3.5). A change cold-starts the machine; the same setting again does
/// nothing.
pub fn apply_ram_disk(m: &mut juku::Machine) {
    m.set_ram_disk(bool_setting(RAM_DISK, false));
}

/// Hands the T3.2 clock to the machine (MD §10.2).
pub fn apply_t32_clock(m: &mut juku::Machine) {
    m.set_t32_fast_clock(bool_setting(T32_FAST_CLOCK, false));
}

/// Replaces the whole of `section` and saves the file.
pub fn set_section(section: &str, entries: Vec<(String, String)>) {
    INI.with_borrow_mut(|ini| {
        *ini.section_mut(section) = entries;
        ini.save();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn settings_last_until_the_next_launch() {
        let folder = Folder::new("settings");
        set_bool_setting(KEY_CLICK, false);
        set_string_setting(SYSTEM_ROM, Some("/roms/täht=1.bin"));
        set_string_setting(LANGUAGE, Some("et"));
        set_string_setting(LANGUAGE, None);
        set_bool_setting(CRT_TEST_PATTERN, true);
        assert!(bool_setting(CRT_TEST_PATTERN, false));

        folder.relaunch(|| {
            assert!(!bool_setting(KEY_CLICK, true));
            assert_eq!(string_setting(SYSTEM_ROM).as_deref(), Some("/roms/täht=1.bin"));
            assert_eq!(string_setting(LANGUAGE), None);
            assert!(!bool_setting(CRT_TEST_PATTERN, false));
        });
    }

    #[test]
    fn a_live_change_is_saved_by_flush() {
        let folder = Folder::new("live");
        let saved = || folder.relaunch(|| f64_setting(MOUSE_SENSITIVITY, DEFAULT_MOUSE_SENSITIVITY));
        set_live(SECTION_SETTINGS, MOUSE_SENSITIVITY, Some("1.5"));
        assert_eq!((f64_setting(MOUSE_SENSITIVITY, 0.0), saved()), (1.5, DEFAULT_MOUSE_SENSITIVITY));
        flush();
        assert_eq!(saved(), 1.5);
    }

    #[test]
    fn the_file_is_read_as_people_write_it() {
        let sections = parse("\u{FEFF}lost=1\n; a comment\n[ Settings ]\r\n KeyClick = 0 \r\nnonsense\n\n[Drives]\nA=x=y\n");
        let entry = |key: &str, value: &str| (key.to_string(), value.to_string());
        assert_eq!(sections, [("Settings".to_string(), vec![entry("KeyClick", "0")]), ("Drives".to_string(), vec![entry("A", "x=y")])]);
    }

    #[test]
    fn a_port_out_of_range_is_none() {
        let _folder = Folder::new("port");
        assert_eq!(debugger_port(), Some(DEFAULT_DEBUGGER_PORT));

        for (text, port) in [("6000", Some(6000)), ("0", None), ("70000", None), ("x", None)] {
            set_string_setting(DEBUGGER_PORT, Some(text));
            assert_eq!(debugger_port(), port, "{text}");
        }
    }
}
