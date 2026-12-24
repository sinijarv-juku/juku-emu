//! CRT profiles (spec §6.9, frontends/macos/src/Profiles.m), for the
//! front-ends in Rust: the picture's settings, all but CRT Effects, kept as
//! small INI files that any platform's Juku reads. The bundled ones are in
//! the program and are read-only: choosing one always gives its own values.
//! The user's own are in `CRT Profiles` in the app's folder; a file's name is
//! its profile's. Default is the bundled profile the CRT settings' defaults
//! come from. The files' format is the core's (`juku::crt::profile`).

use std::path::PathBuf;
use std::sync::OnceLock;

use juku::crt::ZOOM_LEVELS;
pub use juku::crt::profile::Values;
use juku::crt::profile::{BASE, NUMBERS, number_text, parse};

use crate::drives::Alert;
use crate::platform;
use crate::settings::{self, SECTION_SETTINGS};
use crate::strings::{format, localized};

pub const EXTENSION: &str = "jukucrt";
const DEFAULT: &str = "Default";

/// The bundled profiles, by name, Default first, then the others in name
/// order, as the Mac lists its bundle's (resources/crt-profiles).
const BUNDLED: [(&str, &str); 4] = [
    (DEFAULT, include_str!("../../../resources/crt-profiles/Default.jukucrt")),
    ("Classroom", include_str!("../../../resources/crt-profiles/Classroom.jukucrt")),
    ("Night", include_str!("../../../resources/crt-profiles/Night.jukucrt")),
    ("Raster", include_str!("../../../resources/crt-profiles/Raster.jukucrt")),
];

/// The settings of a profile's numbers, in the core's `NUMBERS` order.
const NUMBER_SETTINGS: [&str; NUMBERS.len()] = [
    settings::CRT_BRIGHTNESS,
    settings::CRT_CONTRAST,
    settings::CRT_H_POSITION,
    settings::CRT_V_POSITION,
    settings::CRT_H_SIZE,
    settings::CRT_V_SIZE,
    settings::CRT_H_LINEARITY,
    settings::CRT_V_LINEARITY,
    settings::CRT_PINCUSHION,
    settings::CRT_SCANLINES,
    settings::CRT_GLOW,
    settings::CRT_ROOM,
];

/// The value of the number setting `setting` in `values`.
pub fn number(values: &Values, setting: &str) -> f64 {
    NUMBER_SETTINGS.iter().position(|&s| s == setting).map_or(0.0, |i| values.numbers[i])
}

pub struct Profile {
    pub name: String, // the file's name without its extension
    pub bundled: bool,
    pub values: Values,
}

impl Profile {
    /// The name to show: a bundled profile's in the UI's language.
    pub fn title(&self) -> String {
        if self.bundled { localized(&self.name).to_string() } else { self.name.clone() }
    }
}

/// The bundled profiles, Default first.
pub fn bundled() -> &'static [Profile] {
    static PROFILES: OnceLock<Vec<Profile>> = OnceLock::new();
    PROFILES.get_or_init(|| {
        let defaults = parse(BUNDLED[0].1, &BASE).unwrap_or(BASE);
        BUNDLED
            .iter()
            .filter_map(|&(name, text)| {
                let values = if name == DEFAULT { Some(defaults) } else { parse(text, &defaults) };
                values.map(|values| Profile { name: name.to_string(), bundled: true, values })
            })
            .collect()
    })
}

/// The Default profile's values: the CRT settings' defaults.
pub fn defaults() -> Values {
    bundled()[0].values
}

/// A bundled profile's name, in either of its forms, compared without case.
fn is_bundled_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    bundled().iter().any(|p| p.name.to_lowercase() == lower || p.title().to_lowercase() == lower)
}

/// The user's profiles folder, made if needed; None if it cannot be.
pub fn folder() -> Option<PathBuf> {
    let folder = platform::current().data_folder()?.join("CRT Profiles");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// The user's profiles, read now, so files added or changed by other means
/// count at once, in name order. Unreadable files and those with a bundled
/// profile's name are left out.
pub fn user_profiles() -> Vec<Profile> {
    let Some(entries) = folder().and_then(|f| std::fs::read_dir(f).ok()) else {
        return Vec::new();
    };
    let defaults = defaults();
    let mut list: Vec<Profile> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let extension = path.extension()?.to_str()?;
            let name = path.file_stem()?.to_str()?.to_string();

            if !extension.eq_ignore_ascii_case(EXTENSION) || name.starts_with('.') || is_bundled_name(&name) {
                return None;
            }

            let values = parse(&std::fs::read_to_string(&path).ok()?, &defaults)?;
            Some(Profile { name, bundled: false, values })
        })
        .collect();
    list.sort_by_key(|p| p.name.to_lowercase());
    list
}

/// The current settings, as a profile holds them.
pub fn current_values() -> Values {
    let d = defaults();
    let numbers = std::array::from_fn(|i| settings::f64_setting(NUMBER_SETTINGS[i], d.numbers[i]));

    Values {
        numbers,
        zoom: settings::u32_setting(settings::CRT_ZOOM, d.zoom).min(ZOOM_LEVELS - 1),
        material: settings::u32_setting(settings::CRT_MATERIAL, d.material),
        environment: settings::u32_setting(settings::CRT_ENVIRONMENT, d.environment),
        glass_reflections: settings::bool_setting(settings::CRT_GLASS_REFLECTIONS, d.glass_reflections),
        restore_zoom: settings::bool_setting(settings::CRT_RESTORE_ZOOM, d.restore_zoom),
    }
}

/// The name of the profile last chosen or saved.
fn current_name() -> String {
    settings::string_setting(settings::CRT_PROFILE).unwrap_or_else(|| DEFAULT.to_string())
}

/// The profile last chosen or saved, None if it is gone, and the user's
/// profiles, read for it.
pub fn current() -> (Option<Profile>, Vec<Profile>) {
    let name = current_name();
    let mut user = user_profiles();

    if let Some(profile) = bundled().iter().find(|p| p.name == name) {
        return (Some(Profile { name: profile.name.clone(), bundled: true, values: profile.values }), user);
    }

    let found = user.iter().position(|p| p.name == name).map(|i| user.remove(i));
    let profile = found.map(|p| {
        let copy = Profile { name: p.name.clone(), bundled: false, values: p.values };
        user.push(p);
        copy
    });
    user.sort_by_key(|p| p.name.to_lowercase());
    (profile, user)
}

/// The settings differ from `profile`'s, Zoom only if it restores it.
pub fn modified(profile: &Profile) -> bool {
    current_values().differs(&profile.values)
}

/// Sets the settings of `values`, Zoom only if they restore it, without
/// saving the file.
fn set_values(values: &Values) {
    for (setting, &value) in NUMBER_SETTINGS.iter().zip(&values.numbers) {
        settings::set_live(SECTION_SETTINGS, setting, Some(&number_text(value)));
    }

    if values.restore_zoom {
        settings::set_live(SECTION_SETTINGS, settings::CRT_ZOOM, Some(&values.zoom.to_string()));
    }

    settings::set_live(SECTION_SETTINGS, settings::CRT_RESTORE_ZOOM, Some(if values.restore_zoom { "1" } else { "0" }));
    settings::set_live(SECTION_SETTINGS, settings::CRT_MATERIAL, Some(&values.material.to_string()));
    settings::set_live(SECTION_SETTINGS, settings::CRT_ENVIRONMENT, Some(&values.environment.to_string()));
    settings::set_live(SECTION_SETTINGS, settings::CRT_GLASS_REFLECTIONS, Some(if values.glass_reflections { "1" } else { "0" }));
}

/// Chooses `profile`: writes its settings, Zoom only if it restores it. A
/// change of Zoom shows the Zoom setting's view, not Real Size's, as the
/// Zoom control does: true if there is one.
pub fn apply(profile: &Profile) -> bool {
    let zoomed = profile.values.restore_zoom && profile.values.zoom != current_values().zoom;
    set_values(&profile.values);
    settings::set_live(SECTION_SETTINGS, settings::CRT_PROFILE, Some(&profile.name));
    settings::flush();
    zoomed
}

/// The title of the current profile, as the menu and the Display pane show
/// it: with (modified) after it when the settings differ, or Custom when it
/// is gone.
pub fn current_title() -> String {
    match current().0 {
        None => localized("Custom").to_string(),
        Some(profile) if modified(&profile) => format(localized("%@ (modified)"), &[&profile.title()]),
        Some(profile) => profile.title(),
    }
}

/// Save is enabled: the current profile is the user's and the settings
/// differ from it.
pub fn can_save() -> bool {
    matches!(current().0, Some(profile) if !profile.bundled && modified(&profile))
}

/// The file of the user's profile `name`.
pub fn path(name: &str) -> Option<PathBuf> {
    folder().map(|f| f.join(format!("{name}.{EXTENSION}")))
}

/// Writes the current settings as the user's profile `name` and makes it the
/// current profile.
pub fn save(name: &str) -> Result<(), Alert> {
    let error = || Alert::named("The profile “%@” could not be saved.", name);
    let path = path(name).ok_or_else(error)?;

    if let Err(e) = platform::current().write_atomically(&path, juku::crt::profile::file_text(&current_values()).as_bytes()) {
        log!("saving {}: {e}", path.display());
        return Err(error());
    }

    settings::set(SECTION_SETTINGS, settings::CRT_PROFILE, Some(name));
    Ok(())
}

/// Save: the current settings into the current profile, which is the user's.
pub fn save_current() -> Result<(), Alert> {
    match current().0 {
        Some(profile) if !profile.bundled => save(&profile.name),
        _ => Ok(()),
    }
}

/// A name a file can have on any platform: no path separators, no
/// characters Windows does not allow, no leading dot.
fn valid_name(name: &str) -> bool {
    let length = name.chars().count();
    (1..=100).contains(&length) && !name.starts_with('.') && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
}

/// Why a profile cannot be named `name`, if it cannot.
pub fn name_error(name: &str) -> Option<Alert> {
    if !valid_name(name) {
        Some(Alert::named("“%@” cannot be a profile's name.", name))
    } else if is_bundled_name(name) {
        Some(Alert::named("“%@” is the name of a bundled profile. Choose another name.", name))
    } else {
        None
    }
}

/// The name Save As… offers: the current profile's, if it is the user's.
pub fn proposed_name() -> String {
    current().0.filter(|p| !p.bundled).map(|p| p.name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_saved_profile_gives_its_settings_back() {
        let folder = Folder::new("profiles");
        assert_eq!((bundled().len(), current_title().as_str()), (BUNDLED.len(), "Default"));

        settings::set_string_setting(settings::CRT_GLOW, Some("0.25"));
        assert_eq!((current_title().as_str(), can_save()), ("Default (modified)", false));
        save("Mine").unwrap();
        assert_eq!((current_title().as_str(), can_save()), ("Mine", false));

        apply(&bundled()[0]);
        assert_eq!(number(&current_values(), settings::CRT_GLOW), number(&defaults(), settings::CRT_GLOW));

        folder.relaunch(|| {
            let user = user_profiles();
            assert_eq!(user.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
            apply(&user[0]);
            assert_eq!(settings::f64_setting(settings::CRT_GLOW, 0.0), 0.25);
            std::fs::remove_file(path("Mine").unwrap()).unwrap();
            assert_eq!(current_title(), "Custom");
        });
    }

    #[test]
    fn a_profile_that_cannot_be_written_is_an_alert() {
        let folder = Folder::new("noprofiles");
        std::fs::write(folder.join("app/CRT Profiles"), "a file in the folder's place").unwrap();
        assert_eq!(save("Mine").unwrap_err().message(), "The profile “Mine” could not be saved.");
        assert_eq!(current_title(), "Default");
    }

    #[test]
    fn names_no_file_can_have_are_refused() {
        assert!(name_error("Kodus öösel 2").is_none());

        for name in ["", ".hidden", "a/b", "a:b", "default"] {
            assert!(name_error(name).is_some(), "{name}");
        }
    }
}
