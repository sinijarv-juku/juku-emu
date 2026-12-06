//! CRT profiles' files (spec §6.9): the picture's settings, all but CRT
//! Effects, as small INI files that any platform's Juku reads. A file has a
//! `[Profile]` section of `key = value` lines; its numbers are written with
//! a point whatever the user's region, and lines starting with `;` or `#`
//! are comments. The front-ends keep the files, the bundled ones and the
//! user's, and map [`Values`] to their settings.

use super::{MATERIAL_GLOSSY, MATERIAL_MATTE, MATERIAL_SATIN, ROOM_HOME, ROOM_NIGHT, ROOM_SCHOOL};

/// The files' format, which each one names.
pub const FORMAT: u32 = 1;

/// A profile's number: its file's key and the setting's range, which a
/// file's value is held to.
pub struct Number {
    pub key: &'static str,
    pub min: f64,
    pub max: f64,
}

/// The numbers a profile holds, in [`Values::numbers`]' order, the Display
/// pane's: Brightness, Contrast, H-Position, V-Position, H-Size, V-Size,
/// H-Linearity, V-Linearity, Pincushion, Scanlines, Glow and Room Light.
pub const NUMBERS: [Number; 12] = [
    Number { key: "Brightness", min: 0.0, max: 1.0 },
    Number { key: "Contrast", min: 0.25, max: 1.3 },
    Number { key: "HPosition", min: 0.0, max: 2.0 },
    Number { key: "VPosition", min: 0.0, max: 2.0 },
    Number { key: "HSize", min: 0.0, max: 2.0 },
    Number { key: "VSize", min: 0.0, max: 2.0 },
    Number { key: "HLinearity", min: 0.0, max: 2.0 },
    Number { key: "VLinearity", min: 0.0, max: 2.0 },
    Number { key: "Pincushion", min: 0.0, max: 2.0 },
    Number { key: "Scanlines", min: 0.0, max: 1.0 },
    Number { key: "Glow", min: 0.0, max: 0.4 },
    Number { key: "RoomLight", min: 0.0, max: 1.0 },
];

/// The Zoom, Material and Room settings' values by their names in a file,
/// which do not change when the settings' numbers do.
const ZOOMS: [(&str, u32); 5] =
    [("tube-only", 0), ("screen", 1), ("screen-and-bezel", 2), ("screen-and-badge", 3), ("whole-monitor", 4)];
const MATERIALS: [(&str, u32); 3] = [("satin", MATERIAL_SATIN), ("glossy", MATERIAL_GLOSSY), ("matte", MATERIAL_MATTE)];
const ROOMS: [(&str, u32); 3] = [("home", ROOM_HOME), ("home-night", ROOM_NIGHT), ("school", ROOM_SCHOOL)];

/// The settings a profile sets.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub numbers: [f64; 12], // in NUMBERS' order
    pub zoom: u32,
    pub material: u32,
    pub environment: u32,
    pub glass_reflections: bool,
    /// Choosing the profile sets Zoom too. Zoom is always in the file, but
    /// without this it is left as it is, and does not count as a change.
    pub restore_zoom: bool,
}

/// The values the bundled Default profile is read over: its own, should the
/// file leave one out.
pub const BASE: Values = Values {
    numbers: [0.5, 0.873027, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.085, 0.34],
    zoom: 2,
    material: MATERIAL_SATIN,
    environment: ROOM_HOME,
    glass_reflections: true,
    restore_zoom: false,
};

impl Values {
    /// These settings differ from the profile values `other`: a number by
    /// more than its file keeps (six digits), anything else at all, but
    /// Zoom only if `other` restores it.
    pub fn differs(&self, other: &Values) -> bool {
        let numbers = self.numbers.iter().zip(&other.numbers).any(|(a, b)| (a - b).abs() > 1e-5 * b.abs().max(1.0));
        numbers
            || self.restore_zoom != other.restore_zoom
            || (other.restore_zoom && self.zoom != other.zoom)
            || self.material != other.material
            || self.environment != other.environment
            || self.glass_reflections != other.glass_reflections
    }
}

/// The keys and values of an INI file's [Profile] section, the keys in
/// lower case.
fn profile_section(text: &str) -> Vec<(String, &str)> {
    let mut entries = Vec::new();
    let mut in_profile = false;

    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.trim();

        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }

        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_profile = section.trim().eq_ignore_ascii_case("Profile");
        } else if let Some((key, value)) = line.split_once('=')
            && in_profile
        {
            entries.push((key.trim().to_ascii_lowercase(), value.trim()));
        }
    }

    entries
}

fn bool_value(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// The value named `text` in `names`, compared without case.
fn named(names: &[(&str, u32)], text: &str) -> Option<u32> {
    names.iter().find(|(name, _)| text.eq_ignore_ascii_case(name)).map(|&(_, value)| value)
}

/// The settings a profile file's text sets, held to their ranges; what it
/// leaves out, or gives in a form not understood, takes `fallback`'s value.
/// None if it has no [Profile] section with a known key.
pub fn parse(text: &str, fallback: &Values) -> Option<Values> {
    let entries = profile_section(text);
    let entry = |key: &str| entries.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|&(_, v)| v);
    let mut values = *fallback;
    let mut known = false;

    for (i, number) in NUMBERS.iter().enumerate() {
        if let Some(n) = entry(number.key).and_then(|v| v.parse::<f64>().ok()).filter(|n| n.is_finite()) {
            values.numbers[i] = n.clamp(number.min, number.max);
            known = true;
        }
    }

    if let Some(zoom) = entry("Zoom").and_then(|v| named(&ZOOMS, v)) {
        values.zoom = zoom;
        known = true;
    }

    if let Some(restore) = entry("RestoreZoom").and_then(bool_value) {
        values.restore_zoom = restore;
        known = true;
    }

    if let Some(material) = entry("Material").and_then(|v| named(&MATERIALS, v)) {
        values.material = material;
        known = true;
    }

    if let Some(room) = entry("Room").and_then(|v| named(&ROOMS, v)) {
        values.environment = room;
        known = true;
    }

    if let Some(glass) = entry("GlassReflections").and_then(bool_value) {
        values.glass_reflections = glass;
        known = true;
    }

    known.then_some(values)
}

/// `x` with six significant digits and no trailing zeros, as C's `%.6g`
/// writes the numbers a profile holds: with a point, whatever the user's
/// region.
pub fn number_text(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".to_string();
    }

    let decimals = (5 - x.abs().log10().floor() as i32).max(0) as usize;
    let text = format!("{x:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    if text == "-0" { "0".to_string() } else { text.to_string() }
}

/// The name of `value` in `names`, or `default`'s.
fn name_of(names: &[(&'static str, u32)], value: u32, default: &'static str) -> &'static str {
    names.iter().find(|&&(_, v)| v == value).map_or(default, |&(name, _)| name)
}

/// The file for `values`.
pub fn file_text(values: &Values) -> String {
    let mut text = String::from(
        "; A Juku CRT profile: the picture's settings, for the Juku emulator on any\n\
         ; platform. Each number is its setting's own, as its slider sets it.\n\
         [Profile]\n",
    );
    text.push_str(&format!("Format = {FORMAT}\n"));

    for (i, number) in NUMBERS.iter().enumerate() {
        // Zoom, the plastic, the room and its light, in the Display pane's
        // order.
        if number.key == "RoomLight" {
            text.push_str(&format!("Zoom = {}\n", name_of(&ZOOMS, values.zoom, "screen-and-bezel")));
            text.push_str(&format!("RestoreZoom = {}\n", values.restore_zoom as u8));
            text.push_str(&format!("Material = {}\n", name_of(&MATERIALS, values.material, "satin")));
            text.push_str(&format!("Room = {}\n", name_of(&ROOMS, values.environment, "home")));
        }

        text.push_str(&format!("{} = {}\n", number.key, number_text(values.numbers[i])));
    }

    text.push_str(&format!("GlassReflections = {}\n", values.glass_reflections as u8));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_gives_back_its_values() {
        let values = Values {
            numbers: [0.25, 1.125, 0.5, 1.5, 0.875, 2.0, 1.5, 0.25, 2.0, 0.0, 0.4, 0.333333],
            zoom: 4,
            material: MATERIAL_MATTE,
            environment: ROOM_NIGHT,
            glass_reflections: false,
            restore_zoom: true,
        };
        assert_eq!(parse(&file_text(&values), &BASE), Some(values));
    }

    #[test]
    fn zoom_counts_only_in_a_profile_that_restores_it() {
        assert!(!Values { zoom: 0, ..BASE }.differs(&BASE));
        let restoring = Values { restore_zoom: true, ..BASE };
        assert!(Values { zoom: 0, ..restoring }.differs(&restoring));
        assert!(!restoring.differs(&restoring));
        assert!(restoring.differs(&BASE));
        let raster = parse(include_str!("../../../resources/crt-profiles/Raster.jukucrt"), &BASE).unwrap();
        assert!(raster.restore_zoom && raster.zoom == 0);
        assert!(!parse("[Profile]\nZoom = screen\n", &BASE).unwrap().restore_zoom);
    }

    #[test]
    fn a_file_is_read_over_the_fallback_and_held_to_the_ranges() {
        let text = "\u{FEFF}; comment\r\n[Other]\r\nGlow = 0.2\r\n[profile]\r\nglow = 9\r\nROOM = School\r\nZoom = wide\r\n";
        let values = parse(text, &BASE).unwrap();
        assert_eq!(values.numbers[10], 0.4);
        assert_eq!(values.environment, ROOM_SCHOOL);
        assert_eq!(values.zoom, BASE.zoom);
        assert_eq!(parse("[Profile]\nZoom = wide\n", &BASE), None);
    }

    #[test]
    fn a_file_without_the_geometry_keeps_it_straight() {
        let values = parse("[Profile]\nFormat = 1\nContrast = 0.9\n", &BASE).unwrap();
        assert_eq!(values.numbers[1], 0.9);
        assert_eq!(values.numbers[2..9], [1.0; 7]);
    }

    #[test]
    fn the_default_profile_is_the_base() {
        let text = include_str!("../../../resources/crt-profiles/Default.jukucrt");
        assert_eq!(parse(text, &BASE), Some(BASE));
        assert!(parse(text, &Values { zoom: 0, ..BASE }).is_some_and(|v| !v.differs(&BASE)));
    }

    #[test]
    fn the_room_profiles_are_default_in_their_rooms() {
        let room = |text: &str| parse(text, &BASE).unwrap();
        let classroom = room(include_str!("../../../resources/crt-profiles/Classroom.jukucrt"));
        let night = room(include_str!("../../../resources/crt-profiles/Night.jukucrt"));
        assert_eq!(classroom.environment, ROOM_SCHOOL);
        assert_eq!(night.environment, ROOM_NIGHT);
        assert!(classroom.numbers[1] > BASE.numbers[1] && night.numbers[1] < BASE.numbers[1]);
        assert_eq!(classroom.numbers[2..], BASE.numbers[2..]);
        assert_eq!(night.numbers[2..], BASE.numbers[2..]);
        assert!(!classroom.restore_zoom && !night.restore_zoom);
    }

    #[test]
    fn numbers_are_written_as_c_writes_them() {
        assert_eq!(number_text(0.085), "0.085");
        assert_eq!(number_text(1.0), "1");
        assert_eq!(number_text(0.1234567), "0.123457");
        assert_eq!(number_text(0.0), "0");
    }
}
