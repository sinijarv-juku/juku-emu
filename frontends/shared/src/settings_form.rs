//! What the Settings window holds (frontends/macos/src/SettingsWindow.m, spec
//! §6.7, §11.4), for the front-ends in Rust: its panes' rows, the settings
//! they change, and those settings' ranges and defaults. The front-end's
//! `settings_window.rs` makes its controls from them.

use juku::crt::{MATERIAL_GLOSSY, MATERIAL_MATTE, MATERIAL_SATIN, ROOM_HOME, ROOM_NIGHT, ROOM_SCHOOL};

use crate::settings::{self, *};
use crate::strings::localized;
use crate::{platform, profiles};

/// What a row of the form holds.
#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    /// A setting on or off, with its default; a CRT setting's is the Default
    /// profile's (`default_check`).
    Check(&'static str, &'static str, bool),
    /// A setting from `min` to `max`.
    Slider(&'static str, f64, f64),
    /// A setting that is one of a list's values, each with its title.
    Choice(&'static str, &'static [(&'static str, u32)]),
    /// The CRT profile (profiles.rs), and the buttons under it: Save, with
    /// Save As… and Show in Explorer beside it (`profile_buttons`).
    Profile,
    ProfileButtons,
    SystemRom,
    ExpansionRom,
    Language,
    /// Light, dark or as the system is set (not on the Mac).
    Appearance,
    Note(&'static str),
    /// A line across the form between sections (the Display pane's).
    Separator,
    /// Register File Types (Windows only), and the note that says whether
    /// they open in this copy of Juku.
    #[cfg(windows)]
    RegisterFiles,
    #[cfg(windows)]
    FilesNote,
    /// The note under Accept Connections, which names the port.
    DebuggerNote,
}

#[cfg(windows)]
pub const FILES_NOTE: &str = "Lets Explorer open .juk images and .jukusnap snapshots in Juku, and show snapshots' pictures.";
#[cfg(windows)]
pub const FILES_REGISTERED_NOTE: &str = "Explorer opens .juk images and .jukusnap snapshots in this copy of Juku.";
pub const DEBUGGER_NOTE: &str = "VS Code and other DAP clients connect on port %ld, from this PC only.";

pub struct Row {
    pub pane: usize,
    pub label: Option<&'static str>,
    pub control: Control,
    /// Space above the row on top of the usual, in device-independent
    /// pixels: groups stand apart, a note keeps close to its control.
    pub extra: i32,
}

/// The panes, in the order of the Mac's toolbar; their names are the tabs'.
pub const PANES: [&str; 4] = ["General", "Display", "Sound", "Machine"];
pub const GENERAL: usize = 0;
pub const DISPLAY: usize = 1;
pub const SOUND: usize = 2;
pub const MACHINE: usize = 3;

// Zoom's levels in order (juku::crt::ZOOM_MARGINS); the plastics and the
// rooms in the Mac's order, which is not their values'.
pub const ZOOM_CHOICES: [(&str, u32); 5] = [("Tube Only", 0), ("Screen", 1), ("Screen and Bezel", 2), ("Screen and Badge", 3), ("Whole Monitor", 4)];
pub const MATERIAL_CHOICES: [(&str, u32); 3] = [("Satin Black", MATERIAL_SATIN), ("Glossy Brown", MATERIAL_GLOSSY), ("Matte Light Gray", MATERIAL_MATTE)];
pub const ROOM_CHOICES: [(&str, u32); 3] = [("At Home", ROOM_HOME), ("At Home at Night", ROOM_NIGHT), ("At School", ROOM_SCHOOL)];

/// The CRT settings that apply only with CRT Effects on: the profile and
/// what frames the picture, as on the Mac. The sliders stay on.
pub fn needs_crt(control: Control) -> bool {
    matches!(control, Control::Profile | Control::Choice(..) | Control::Check(CRT_GLASS_REFLECTIONS | CRT_RESTORE_ZOOM, ..))
}

pub const KEY_CLICK_NOTE: &str = "This ROM's key click cannot be changed.";
pub const SPREAD_NOTE: &str = "The two drives sat side by side in the disk unit under the monitor, A: on the left. The default places them as heard from in front of the monitor.";
pub const WIDTH_NOTE: &str = "The sounds follow the print head along the line, left to right. The default is as wide as the line sounds from in front of the printer.";

// The rows of SettingsWindow.m's panes, in its order, with the rows
// the Mac does not have at the end of General. The Display pane's paired sliders are a row each, the
// second beside the first (`place`).
pub const ROWS: &[Row] = &[
    Row { pane: GENERAL, label: Some("Mouse Speed:"), control: Control::Slider(MOUSE_SENSITIVITY, 0.1, 2.0), extra: 0 },
    Row { pane: GENERAL, label: Some("Language:"), control: Control::Language, extra: 12 },
    Row { pane: GENERAL, label: None, control: Control::Note("Takes effect the next time Juku opens."), extra: -4 },
    Row { pane: GENERAL, label: Some("Appearance:"), control: Control::Appearance, extra: 12 },
    #[cfg(windows)]
    Row { pane: GENERAL, label: Some("Files:"), control: Control::RegisterFiles, extra: 12 },
    #[cfg(windows)]
    Row { pane: GENERAL, label: None, control: Control::FilesNote, extra: -4 },
    Row { pane: DISPLAY, label: None, control: Control::Check(CRT_EFFECTS, "CRT Effects", true), extra: 0 },
    // The profile; the monitor's controls, its knobs and its geometry; the
    // CRT's emulation, the tube's look; and the monitor and the room round
    // it: all a profile holds but CRT Effects, its sections parted by lines,
    // as on the Mac.
    Row { pane: DISPLAY, label: Some("Profile:"), control: Control::Profile, extra: 12 },
    Row { pane: DISPLAY, label: None, control: Control::ProfileButtons, extra: 0 },
    Row { pane: DISPLAY, label: None, control: Control::Separator, extra: 4 },
    Row { pane: DISPLAY, label: Some("Brightness:"), control: Control::Slider(CRT_BRIGHTNESS, 0.0, 1.0), extra: 4 },
    Row { pane: DISPLAY, label: Some("Contrast:"), control: Control::Slider(CRT_CONTRAST, 0.25, 1.3), extra: 0 },
    Row { pane: DISPLAY, label: Some("H-Position:"), control: Control::Slider(CRT_H_POSITION, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("V-Position:"), control: Control::Slider(CRT_V_POSITION, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("H-Size:"), control: Control::Slider(CRT_H_SIZE, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("V-Size:"), control: Control::Slider(CRT_V_SIZE, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("H-Linearity:"), control: Control::Slider(CRT_H_LINEARITY, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("V-Linearity:"), control: Control::Slider(CRT_V_LINEARITY, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: Some("Pincushion:"), control: Control::Slider(CRT_PINCUSHION, 0.0, 2.0), extra: 0 },
    Row { pane: DISPLAY, label: None, control: Control::Check(CRT_TEST_PATTERN, "Show Test Pattern", false), extra: 0 },
    Row { pane: DISPLAY, label: None, control: Control::Separator, extra: 4 },
    Row { pane: DISPLAY, label: Some("Scanlines:"), control: Control::Slider(CRT_SCANLINES, 0.0, 1.0), extra: 4 },
    Row { pane: DISPLAY, label: Some("Glow:"), control: Control::Slider(CRT_GLOW, 0.0, 0.4), extra: 0 },
    Row { pane: DISPLAY, label: None, control: Control::Separator, extra: 4 },
    Row { pane: DISPLAY, label: Some("Zoom:"), control: Control::Choice(CRT_ZOOM, &ZOOM_CHOICES), extra: 4 },
    Row { pane: DISPLAY, label: None, control: Control::Check(CRT_RESTORE_ZOOM, "Restore Zoom with Profile", false), extra: 0 },
    Row { pane: DISPLAY, label: Some("Material:"), control: Control::Choice(CRT_MATERIAL, &MATERIAL_CHOICES), extra: 0 },
    Row { pane: DISPLAY, label: Some("Room:"), control: Control::Choice(CRT_ENVIRONMENT, &ROOM_CHOICES), extra: 0 },
    Row { pane: DISPLAY, label: Some("Room Light:"), control: Control::Slider(CRT_ROOM, 0.0, 1.0), extra: 0 },
    Row { pane: DISPLAY, label: None, control: Control::Check(CRT_GLASS_REFLECTIONS, "Reflections on the Glass", true), extra: 0 },
    Row { pane: SOUND, label: Some("Keyboard:"), control: Control::Check(KEY_CLICK, "Key Click", true), extra: 0 },
    Row { pane: SOUND, label: None, control: Control::Note(KEY_CLICK_NOTE), extra: -4 },
    Row { pane: SOUND, label: Some("Disk Drives:"), control: Control::Check(DRIVE_SOUNDS, "Drive Sounds", true), extra: 12 },
    Row { pane: SOUND, label: Some("Drive Volume:"), control: Control::Slider(DRIVE_SOUNDS_VOLUME, 0.0, 2.0), extra: 0 },
    Row { pane: SOUND, label: Some("Drive Separation:"), control: Control::Slider(DRIVE_SOUNDS_SPREAD, 0.0, 1.0), extra: 0 },
    Row { pane: SOUND, label: None, control: Control::Note(SPREAD_NOTE), extra: -4 },
    // The note goes with the slider above it, not with the checkbox below.
    Row { pane: SOUND, label: None, control: Control::Check(DRIVE_IDLE_MUTE, "Fade Out the Motor When Idle for 10 s", false), extra: 4 },
    Row { pane: SOUND, label: Some("Printer:"), control: Control::Check(PRINTER_SOUNDS, "Printer Sounds", true), extra: 12 },
    Row { pane: SOUND, label: Some("Printer Volume:"), control: Control::Slider(PRINTER_SOUNDS_VOLUME, 0.0, 2.0), extra: 0 },
    Row { pane: SOUND, label: Some("Printer Width:"), control: Control::Slider(PRINTER_SOUNDS_WIDTH, 0.0, 1.0), extra: 0 },
    Row { pane: SOUND, label: None, control: Control::Note(WIDTH_NOTE), extra: -4 },
    Row { pane: MACHINE, label: Some("System ROM:"), control: Control::SystemRom, extra: 0 },
    Row { pane: MACHINE, label: None, control: Control::Note("Changing the ROM restarts the machine."), extra: -4 },
    Row { pane: MACHINE, label: Some("Expansion ROM:"), control: Control::ExpansionRom, extra: 12 },
    Row { pane: MACHINE, label: None, control: Control::Note("Start it with A at the * prompt. Changing it restarts the machine."), extra: -4 },
    Row { pane: MACHINE, label: Some("RAM Disk:"), control: Control::Check(RAM_DISK, "192 KB Extra RAM", false), extra: 12 },
    Row { pane: MACHINE, label: None, control: Control::Note("EKDOS 2.29 and 2.30 use it as drive C:. Changing it restarts the machine."), extra: -4 },
    Row { pane: MACHINE, label: Some("Timer T3.2:"), control: Control::Check(T32_FAST_CLOCK, "Clock at 1.23 MHz", false), extra: 12 },
    Row { pane: MACHINE, label: None, control: Control::Note("RDEM needs it, but the RomBios stopwatch then runs too fast."), extra: -4 },
    Row { pane: MACHINE, label: Some("Debugger:"), control: Control::Check(ACCEPT_DEBUGGER, "Accept Connections", false), extra: 12 },
    Row { pane: MACHINE, label: None, control: Control::DebuggerNote, extra: -4 },
];

/// The note under Accept Connections, with the port that `DebuggerPort`
/// sets (spec §12.3).
pub fn debugger_note() -> String {
    let port = settings::debugger_port().map_or_else(String::new, |p| p.to_string());
    localized(DEBUGGER_NOTE).replace("%ld", &port)
}

/// Where a row's control stands in the column: across it, or as one of a
/// pair of sliders side by side, horizontal and vertical, as on a monitor's
/// panel (the Display pane's sliders, all as wide). A pair's second row
/// stands beside the first, its label before it; Pincushion and Room Light
/// have the first's place alone.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Across,
    First,
    Second,
}

pub fn place(control: Control) -> Place {
    match control {
        Control::Slider(CRT_BRIGHTNESS | CRT_H_POSITION | CRT_H_SIZE | CRT_H_LINEARITY | CRT_SCANLINES | CRT_PINCUSHION | CRT_ROOM, ..) => Place::First,
        Control::Slider(CRT_CONTRAST | CRT_V_POSITION | CRT_V_SIZE | CRT_V_LINEARITY | CRT_GLOW, ..) => Place::Second,
        _ => Place::Across,
    }
}

/// Language codes in the Language list; None is "System Default". The
/// languages are named in their own language, as Windows and macOS do.
pub const LANGUAGES: [(Option<&str>, &str); 3] = [(None, "System Default"), (Some("en"), "English"), (Some("et"), "Eesti")];

/// A setting's default, for the sliders: the CRT's are the Default
/// profile's.
pub fn default_value(key: &str) -> f64 {
    let d = profiles::defaults();

    match key {
        CRT_BRIGHTNESS | CRT_CONTRAST | CRT_H_POSITION | CRT_V_POSITION | CRT_H_SIZE | CRT_V_SIZE | CRT_H_LINEARITY | CRT_V_LINEARITY
        | CRT_PINCUSHION | CRT_SCANLINES | CRT_GLOW | CRT_ROOM => profiles::number(&d, key),
        DRIVE_SOUNDS_VOLUME | PRINTER_SOUNDS_VOLUME => 1.0,
        DRIVE_SOUNDS_SPREAD => juku::floppy::sound::SPREAD as f64,
        PRINTER_SOUNDS_WIDTH => juku::printer::sound::WIDTH as f64,
        _ => DEFAULT_MOUSE_SENSITIVITY,
    }
}

/// A checkbox's default: the CRT's are the Default profile's, the others'
/// `default`.
pub fn default_check(key: &str, default: bool) -> bool {
    let d = profiles::defaults();

    match key {
        CRT_GLASS_REFLECTIONS => d.glass_reflections,
        CRT_RESTORE_ZOOM => d.restore_zoom,
        _ => default,
    }
}

/// A list setting's default.
pub fn default_choice(key: &str) -> u32 {
    let d = profiles::defaults();

    match key {
        CRT_MATERIAL => d.material,
        CRT_ENVIRONMENT => d.environment,
        _ => d.zoom,
    }
}

/// What an item of the System ROM or Expansion ROM list stands for.
#[derive(Clone, PartialEq)]
pub enum RomItem {
    /// The ROM named so (a bundled ROM's name or a path); None for no
    /// expansion ROM.
    Rom(Option<String>),
    /// Other…: the open dialog.
    Other,
}

/// Settings → Appearance.
#[derive(Clone, Copy, PartialEq)]
pub enum Appearance {
    /// The system's setting.
    System,
    Light,
    Dark,
}

impl Appearance {
    /// In the order of the Appearance list.
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn title(self) -> &'static str {
        match self {
            Appearance::System => platform::current().system_appearance(),
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// The value in Juku.ini; None for the system's.
    pub fn setting_value(self) -> Option<&'static str> {
        match self {
            Appearance::System => None,
            Appearance::Light => Some("light"),
            Appearance::Dark => Some("dark"),
        }
    }

    pub fn chosen() -> Appearance {
        match settings::string_setting(settings::APPEARANCE).as_deref() {
            Some("light") => Appearance::Light,
            Some("dark") => Appearance::Dark,
            _ => Appearance::System,
        }
    }
}
