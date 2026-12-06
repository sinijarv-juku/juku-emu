//! CRT profiles (spec §6.9, frontends/macos/src/Profiles.m): the picture's
//! settings, all but CRT Effects, kept as small INI files that any platform's
//! Juku reads. The bundled ones are in the executable and are
//! read-only: choosing one always gives its own values. The user's own are
//! in `%LOCALAPPDATA%\Juku\CRT Profiles`, which Show Profiles in Explorer
//! opens; a file's name is its profile's. Default is the bundled profile the
//! CRT settings' defaults come from. The files' format is the core's
//! (`juku::crt::profile`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, GetObjectW, HDC, HFONT, HGDIOBJ, LOGFONTW, SetBkColor, SetTextColor};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    LIM_LARGE, LoadIconMetric, NM_CUSTOMDRAW, NMHDR, TASKDIALOG_BUTTON, TASKDIALOG_FLAGS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0,
    TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_HICON_MAIN, TaskDialogIndirect,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::disks::{self, Alert};
use crate::theme::{self, ControlKind};
use crate::renderer::ZOOM_LEVELS;
use crate::settings::{self, SECTION_SETTINGS};
use crate::strings::{format, localized};
use juku::crt::profile::{BASE, NUMBERS, number_text, parse};
pub use juku::crt::profile::Values;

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
    let folder = settings::folder()?.join("CRT Profiles");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// The user's profiles, read now, so files added or changed in Explorer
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
/// Zoom control does.
pub fn apply(profile: &Profile) {
    if profile.values.restore_zoom && profile.values.zoom != current_values().zoom {
        crate::emu_window::with_emu(|emu| emu.set_real_size(false));
    }

    set_values(&profile.values);
    settings::set_live(SECTION_SETTINGS, settings::CRT_PROFILE, Some(&profile.name));
    settings::flush();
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

/// Writes the current settings into `path`, the profile `name`, and makes it
/// the current profile; tells the user if it cannot be written.
fn write(owner: HWND, path: &Path, name: &str) -> bool {
    if let Err(e) = disks::write_atomically(path, juku::crt::profile::file_text(&current_values()).as_bytes()) {
        log!("saving {}: {e}", path.display());
        crate::show_alerts(owner, vec![Alert::named("The profile “%@” could not be saved.", name)]);
        return false;
    }

    settings::set(SECTION_SETTINGS, settings::CRT_PROFILE, Some(name));
    true
}

/// Save: the current settings into the current profile, which is the user's.
pub fn save_current(owner: HWND) {
    if let (Some(profile), _) = current()
        && !profile.bundled
        && let Some(folder) = folder()
    {
        write(owner, &folder.join(format!("{}.{EXTENSION}", profile.name)), &profile.name);
    }
}

/// A name a file can have on any platform: no path separators, no
/// characters Windows does not allow, no leading dot.
fn valid_name(name: &str) -> bool {
    let length = name.chars().count();
    (1..=100).contains(&length) && !name.starts_with('.') && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
}

/// Save As…: asks for a name and saves the current settings under it, as
/// the Mac does: the profile's folder is Juku's, and its name is all the
/// user chooses.
pub fn save_as(owner: HWND) {
    let mut name = match current().0 {
        Some(profile) if !profile.bundled => profile.name,
        _ => String::new(),
    };

    while let Some(answer) = ask_name(owner, &name) {
        name = answer.trim().to_string();

        if !valid_name(&name) {
            crate::show_alerts(owner, vec![Alert::named("“%@” cannot be a profile's name.", &name)]);
            continue;
        }

        if is_bundled_name(&name) {
            crate::show_alerts(owner, vec![Alert::named("“%@” is the name of a bundled profile. Choose another name.", &name)]);
            continue;
        }

        let Some(folder) = folder() else {
            crate::show_alerts(owner, vec![Alert::named("The profile “%@” could not be saved.", &name)]);
            return;
        };
        let path = folder.join(format!("{name}.{EXTENSION}"));

        if path.exists() && !ask_to_replace(owner, &name) {
            continue;
        }

        write(owner, &path, &name);
        return;
    }
}

/// The question before a profile is replaced, with the question mark: true
/// for Replace.
fn ask_to_replace(owner: HWND, name: &str) -> bool {
    const REPLACE: i32 = 100;
    let title = HSTRING::from(localized("Window"));
    let message = HSTRING::from(format(localized("A profile named “%@” already exists. Replace it?"), &[name]));
    let replace = HSTRING::from(localized("Replace"));
    let cancel = HSTRING::from(localized("Cancel"));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: REPLACE, pszButtonText: PCWSTR(replace.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: IDCANCEL.0, pszButtonText: PCWSTR(cancel.as_ptr()) },
    ];
    let icon = question_icon();
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | if icon.is_some() { TDF_USE_HICON_MAIN } else { TASKDIALOG_FLAGS(0) },
        Anonymous1: TASKDIALOGCONFIG_0 { hMainIcon: icon.unwrap_or_default() },
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(message.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: REPLACE,
        ..Default::default()
    };
    let mut pressed = IDCANCEL.0;
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) };

    if let Some(icon) = icon {
        let _ = unsafe { DestroyIcon(icon) };
    }

    shown.is_ok() && pressed == REPLACE
}

/// The system's question mark, which task dialogs have no constant for.
fn question_icon() -> Option<HICON> {
    unsafe { LoadIconMetric(None, IDI_QUESTION, LIM_LARGE) }.ok()
}

// ---- The name dialog ------------------------------------------------------------
// The Mac's alert with a text field: a dialog from a template built here, in
// dialog units, so it follows the font's size.

const ID_ICON: u16 = 9;
const ID_MESSAGE: u16 = 10;
const ID_NOTE: u16 = 11;
const ID_NAME: u16 = 12;
const EM_SETCUEBANNER: u32 = 0x1501;
const EM_SETSEL_MESSAGE: u32 = 0x00B1;

/// What the dialog's procedure works on: the name, in and out, and the
/// question mark and the bold font of the message, deleted with the dialog.
struct NameDialog {
    name: String,
    icon: Option<HICON>,
    bold: HFONT,
}

/// A dialog template's words: its header, then its items, each on a
/// four-byte boundary.
struct Template(Vec<u16>);

impl Template {
    fn word(&mut self, w: u16) {
        self.0.push(w);
    }

    fn long(&mut self, l: u32) {
        self.0.push(l as u16);
        self.0.push((l >> 16) as u16);
    }

    fn text(&mut self, s: &str) {
        self.0.extend(s.encode_utf16());
        self.0.push(0);
    }

    fn align(&mut self) {
        if self.0.len() % 2 == 1 {
            self.0.push(0);
        }
    }

    /// An item of the system class `class` (0x80 button, 0x81 edit, 0x82
    /// static) at x, y of cx × cy.
    fn item(&mut self, class: u16, text: &str, style: u32, id: u16, rect: [i16; 4]) {
        self.align();
        self.long(WS_CHILD.0 | WS_VISIBLE.0 | style);
        self.long(0);
        rect.iter().for_each(|&v| self.word(v as u16));
        self.word(id);
        self.word(0xFFFF);
        self.word(class);
        self.text(text);
        self.word(0);
    }
}

/// The name for Save As…, `name` filled in; None if the user cancels.
fn ask_name(owner: HWND, name: &str) -> Option<String> {
    let mut t = Template(Vec::new());
    let style = (DS_SETFONT | DS_MODALFRAME | DS_CENTER) as u32 | WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0;
    t.long(style);
    t.long(0);
    t.word(6);
    [0i16, 0, 270, 92].iter().for_each(|&v| t.word(v as u16));
    t.word(0); // no menu
    t.word(0); // the dialog class
    t.text(localized("Window"));
    t.word(9);
    t.text("Segoe UI");

    const SS_NOPREFIX: u32 = 0x80;
    const SS_ICON: u32 = 0x3;
    t.item(0x82, "", SS_ICON, ID_ICON, [10, 8, 21, 20]);
    t.item(0x82, localized("Save Profile As"), SS_NOPREFIX, ID_MESSAGE, [40, 8, 220, 10]);
    t.item(0x82, localized("The picture's settings, all but CRT Effects, become a profile of your own."), SS_NOPREFIX, ID_NOTE, [40, 22, 220, 20]);
    t.item(0x81, "", (ES_AUTOHSCROLL as u32) | WS_BORDER.0 | WS_TABSTOP.0, ID_NAME, [40, 47, 220, 13]);
    t.item(0x80, localized("Save"), BS_DEFPUSHBUTTON as u32 | WS_TABSTOP.0, IDOK.0 as u16, [156, 70, 50, 14]);
    t.item(0x80, localized("Cancel"), BS_PUSHBUTTON as u32 | WS_TABSTOP.0, IDCANCEL.0 as u16, [210, 70, 50, 14]);

    let mut dialog = NameDialog { name: name.to_string(), icon: question_icon(), bold: HFONT::default() };
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(None).ok().map(Into::into),
            t.0.as_ptr().cast(),
            Some(owner),
            Some(name_dialog_proc),
            LPARAM((&raw mut dialog) as isize),
        )
    };

    (result == IDOK.0 as isize).then_some(dialog.name)
}

extern "system" fn name_dialog_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    let dialog = || unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut NameDialog).as_mut() };

    match msg {
        WM_INITDIALOG => unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            let Some(d) = dialog() else {
                return 0;
            };
            let edit = GetDlgItem(Some(hwnd), ID_NAME as i32).unwrap_or_default();
            let _ = SetWindowTextW(edit, &HSTRING::from(d.name.as_str()));
            let cue = HSTRING::from(localized("Profile Name"));
            SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
            SendMessageW(edit, EM_SETSEL_MESSAGE, Some(WPARAM(0)), Some(LPARAM(-1)));

            if let Some(icon) = d.icon {
                SendMessageW(GetDlgItem(Some(hwnd), ID_ICON as i32).unwrap_or_default(), STM_SETICON, Some(WPARAM(icon.0 as usize)), None);
            }

            // The message in bold, as an alert's is.
            let message = GetDlgItem(Some(hwnd), ID_MESSAGE as i32).unwrap_or_default();
            let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut _);
            let mut logfont = LOGFONTW::default();

            if GetObjectW(HGDIOBJ(font.0), size_of::<LOGFONTW>() as i32, Some((&raw mut logfont).cast())) != 0 {
                logfont.lfWeight = 700;
                d.bold = CreateFontIndirectW(&logfont);
                SendMessageW(message, WM_SETFONT, Some(WPARAM(d.bold.0 as usize)), Some(LPARAM(1)));
            }

            theme::apply(hwnd);
            theme::apply_control(edit, ControlKind::Explorer);

            for id in [IDOK.0, IDCANCEL.0] {
                theme::apply_control(GetDlgItem(Some(hwnd), id).unwrap_or_default(), ControlKind::Explorer);
            }

            let _ = SetFocus(Some(edit));
            0 // the keyboard is given
        },
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;

            if id == IDOK.0 {
                if let Some(d) = dialog() {
                    let edit = unsafe { GetDlgItem(Some(hwnd), ID_NAME as i32) }.unwrap_or_default();
                    let mut text = vec![0u16; 512];
                    let len = unsafe { GetWindowTextW(edit, &mut text) }.max(0) as usize;
                    d.name = String::from_utf16_lossy(&text[..len]);
                }

                let _ = unsafe { EndDialog(hwnd, IDOK.0 as isize) };
                1
            } else if id == IDCANCEL.0 {
                let _ = unsafe { EndDialog(hwnd, IDCANCEL.0 as isize) };
                1
            } else {
                0
            }
        }
        WM_CTLCOLORDLG => theme::window_brush().0 as isize,
        WM_CTLCOLORSTATIC => unsafe {
            let dc = HDC(wparam.0 as *mut _);
            let note = GetDlgCtrlID(HWND(lparam.0 as *mut _)) == ID_NOTE as i32;
            SetTextColor(dc, if note { theme::gray_text_color() } else { theme::text_color() });
            SetBkColor(dc, theme::window_color());
            theme::window_brush().0 as isize
        },
        WM_CTLCOLOREDIT if theme::dark() => unsafe {
            let dc = HDC(wparam.0 as *mut _);
            SetTextColor(dc, theme::TEXT);
            SetBkColor(dc, theme::PAGE);
            theme::brush(theme::PAGE).0 as isize
        },
        WM_NOTIFY => {
            let header = unsafe { &*(lparam.0 as *const NMHDR) };

            if header.code == NM_CUSTOMDRAW
                && let Some(result) = theme::custom_draw(lparam)
            {
                unsafe { SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), result.0) };
                return 1;
            }

            0
        }
        WM_DESTROY => {
            if let Some(d) = dialog() {
                if !d.bold.is_invalid() {
                    let _ = unsafe { DeleteObject(HGDIOBJ(d.bold.0)) };
                }

                if let Some(icon) = d.icon.take() {
                    let _ = unsafe { DestroyIcon(icon) };
                }
            }

            0
        }
        _ => 0,
    }
}

/// Show Profiles in Explorer: opens the folder.
pub fn show_folder() {
    if let Some(folder) = folder() {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(folder.as_path()), None, None, SW_SHOWNORMAL) };
    }
}

