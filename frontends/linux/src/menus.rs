//! The menu bar, its actions and their shortcuts (frontends/macos/src/Main.m,
//! spec §6.2, §13). The titles are the Mac's; Left Alt does what Cmd does
//! there, as on Windows (§11.3).

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use juku::crt::ZOOM_LEVELS;
use juku_frontend::drives::DRIVES;
use juku_frontend::roms::SYSTEM_ROMS;
use juku_frontend::settings_form::ZOOM_CHOICES;
use juku_frontend::settings::{self, EXPANSION_ROM, EXPANSION_ROM_FILE, SYSTEM_ROM, SYSTEM_ROM_FILE};
use juku_frontend::{profiles, recent_disks, snapshot_files};

use crate::WINDOW_HALVES;
use crate::keyboard_window::KeyboardWindow;
use crate::printer_window::PrinterWindow;
use crate::settings_window::rom_file;
use crate::strings::{localized, menu_text, menu_title};
use crate::{App, dialogs, disks, keymap, snapshots};

/// What the Disks menu shows of a drive.
#[derive(PartialEq)]
pub struct DriveState {
    pub label: Option<String>, // none for an empty drive
    pub status: Option<String>,
    pub write_protected: bool,
}

/// The menu bar's models. Those of submenus that depend on files and settings
/// are filled by `refresh`.
pub struct Menus {
    pub bar: gio::Menu,
    disks: gio::Menu,
    system_roms: gio::Menu,
    expansion_roms: gio::Menu,
    pub profiles: gio::Menu,
    /// The Zoom setting's levels, for the button in the header bar.
    pub zoom_levels: gio::Menu,
    /// Its item's title says what it does.
    full_screen: gio::Menu,
    recent: [gio::Menu; DRIVES],
    /// The images Recent Images stands for.
    recent_images: RefCell<Vec<PathBuf>>,
    drives: RefCell<Option<[DriveState; DRIVES]>>,
    /// Something the menus show may have changed since `refresh`.
    stale: Cell<bool>,
}

fn new_item(title: &str, action: &str, shortcut: Option<&str>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(&menu_title(title)), Some(&format!("win.{action}")));

    if let Some(shortcut) = shortcut {
        item.set_attribute_value("accel", Some(&shortcut.to_variant()));
    }

    item
}

/// An item for the window's action `action`. `shortcut` is only shown
/// there: the emulator's picture takes the keys (`shortcut`).
fn add_item(menu: &gio::Menu, title: &str, action: &str, shortcut: Option<&str>) {
    menu.append_item(&new_item(title, action, shortcut));
}

/// An item titled `title` that stands for `value` of the action, which has it
/// chosen when that is its state.
fn add_choice(menu: &gio::Menu, title: &str, action: &str, value: impl ToVariant) {
    let item = gio::MenuItem::new(Some(title), None);
    item.set_action_and_target_value(Some(&format!("win.{action}")), Some(&value.to_variant()));
    menu.append_item(&item);
}

/// A part of `menu` that a line sets apart.
fn section(menu: &gio::Menu) -> gio::Menu {
    let section = gio::Menu::new();
    menu.append_section(None, &section);
    section
}

fn submenu(menu: &gio::Menu, title: &str) -> gio::Menu {
    let submenu = gio::Menu::new();
    menu.append_submenu(Some(&menu_title(title)), &submenu);
    submenu
}

/// An action of the drive's own.
fn drive_action(name: &str, drive: usize) -> String {
    format!("{name}-{}", ["a", "b"][drive])
}

/// The action of a window size, which is its own since the size may not fit on
/// the screen. The state of each is the size the window has.
fn size_action(halves: u32) -> String {
    format!("size-{halves}")
}

/// A drive's submenu.
fn drive_menu(drive: usize, state: &DriveState, recent: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    let key = drive + 1;
    let action = |name| drive_action(name, drive);

    if let Some(status) = &state.status {
        section(&menu).append(Some(&menu_text(status)), Some("win.disk-status"));
    }

    let insert = section(&menu);
    add_item(&insert, "Insert…", &action("insert"), Some(&format!("<Alt>{key}")));
    add_item(&insert, "New Disk", &action("new-disk"), None);
    insert.append_submenu(Some(&menu_title("Recent Images")), recent);
    let save = section(&menu);
    add_item(&save, "Save Disk…", &action("save-disk"), None);
    add_item(&save, "Eject", &action("eject"), Some(&format!("<Alt><Shift>{key}")));
    add_item(&section(&menu), "Write Protect", &action("write-protect"), None);
    menu
}

impl Menus {
    pub fn new() -> Menus {
        let bar = gio::Menu::new();

        let app = submenu(&bar, "Juku");
        add_item(&section(&app), "About Juku", "about", None);
        add_item(&section(&app), "Settings…", "settings", Some("<Alt>comma"));
        add_item(&section(&app), "Quit Juku", "quit", None);

        let machine = submenu(&bar, "Machine");
        let hardware = section(&machine);
        add_item(&hardware, "Reset", "reset", Some("<Alt>r"));
        add_item(&hardware, "Power Cycle", "power-cycle", Some("<Alt><Shift>r"));
        let system_roms = submenu(&hardware, "System ROM");
        let expansion_roms = submenu(&hardware, "Expansion ROM");
        add_item(&hardware, "RAM Disk", "ram-disk", None);

        let running = section(&machine);
        add_item(&running, "Pause", "pause", Some("<Alt>p"));
        add_item(&running, "Warp Speed", "warp", Some("<Alt>w"));

        let snapshots = section(&machine);
        add_item(&snapshots, "Open Snapshot…", "open-snapshot", Some("<Alt>o"));
        add_item(&snapshots, "Save Snapshot…", "save-snapshot", Some("<Alt><Shift>s"));
        let quick = section(&machine);
        add_item(&quick, "Quick Save", "quick-save", Some("<Alt>s"));
        add_item(&quick, "Quick Load", "quick-load", Some("<Alt>l"));
        add_item(&quick, "Save Quick Save As…", "save-quick-save-as", None);

        let disks = submenu(&bar, "Disks");

        let input = submenu(&bar, "Input");
        let input = section(&input);
        add_item(&input, "Capture Mouse", "capture-mouse", Some("<Alt>m"));
        add_item(&input, "Keyboard", "keyboard", Some("<Alt>k"));

        let view = submenu(&bar, "View");
        let picture = section(&view);
        add_item(&picture, "CRT Effects", "crt-effects", Some("<Alt>e"));
        let profiles = submenu(&picture, "CRT Profile");
        add_item(&picture, "Zoom In", "zoom-in", Some("<Alt>plus"));
        add_item(&picture, "Zoom Out", "zoom-out", Some("<Alt>minus"));
        add_item(&picture, "Real Size", "real-size", Some("<Alt>0"));
        let zoom_levels = gio::Menu::new();

        for (title, level) in ZOOM_CHOICES {
            add_choice(&zoom_levels, &menu_text(localized(title)), "zoom-level", level as i32);
        }

        let sizes = section(&view);

        // 1.5× in English, 1,5× in Estonian: with the region's decimal mark.
        for halves in WINDOW_HALVES {
            let half = if halves % 2 == 0 { String::new() } else { format!("{}5", decimal_mark()) };
            add_choice(&sizes, &format!("{}{half}×", halves / 2), &size_action(halves), halves as i32);
        }

        add_item(&section(&view), "Printer", "printer", Some("<Alt><Shift>p"));
        let full_screen = section(&view);

        Menus {
            bar,
            disks,
            system_roms,
            expansion_roms,
            profiles,
            zoom_levels,
            full_screen,
            recent: [gio::Menu::new(), gio::Menu::new()],
            recent_images: RefCell::default(),
            drives: RefCell::new(None),
            stale: Cell::new(true),
        }
    }

    /// The menus are brought up to date on the next tick with none open.
    pub fn set_stale(&self) {
        self.stale.set(true);
    }

    /// Brings the menus and their actions up to date, if anything they show
    /// has changed.
    pub fn show(&self, app: &App, drives: [DriveState; DRIVES]) {
        if self.drives.borrow().as_ref() != Some(&drives) {
            self.show_drives(app, drives);
            self.set_stale(); // Recent Images
        }

        if self.stale.replace(false) {
            self.refresh(app);
        }

        let (paused, warp, captured, zoom) = {
            let emu = app.emu.borrow();
            (emu.paused(), emu.warp(), emu.mouse_captured(), emu.crt.zoom as i32)
        };
        let states = [
            ("pause", paused.to_variant()),
            ("warp", warp.to_variant()),
            ("capture-mouse", captured.to_variant()),
            ("keyboard", app.keyboard_window.get().is_some_and(|w| w.visible()).to_variant()),
            ("printer", app.printer_window.get().is_some_and(|w| w.visible()).to_variant()),
            ("real-size", app.real_size.get().to_variant()),
            // None of the levels while Real Size is shown.
            ("zoom-level", if app.real_size.get() { -1 } else { zoom }.to_variant()),
        ];

        for (name, state) in states {
            let action = action(&app.window, name);

            if action.state().as_ref() != Some(&state) {
                action.set_state(&state);
            }
        }

        // None of the sizes in full screen, and none that the screen has no
        // room for.
        let current = (app.window_halves() as i32).to_variant();
        let full_screen = app.window.is_fullscreen();

        for halves in WINDOW_HALVES {
            let action = action(&app.window, &size_action(halves));
            action.set_enabled(!full_screen && app.size_fits(halves));

            if action.state().as_ref() != Some(&current) {
                action.set_state(&current);
            }
        }
    }

    fn show_drives(&self, app: &App, states: [DriveState; DRIVES]) {
        let window = &app.window;
        self.disks.remove_all();

        for (drive, state) in states.iter().enumerate() {
            let letter = ["_A:", "_B:"][drive];
            let title = state.label.as_ref().map_or_else(|| letter.to_string(), |label| format!("{letter} {}", menu_text(label)));
            let menu = drive_menu(drive, state, &self.recent[drive]);
            self.disks.append_submenu(Some(&title), &menu);
            app.title_bars().iter().for_each(|bar| bar.set_drive(drive, state, &menu));

            for name in ["save-disk", "eject", "write-protect"] {
                action(window, &drive_action(name, drive)).set_enabled(state.label.is_some());
            }

            action(window, &drive_action("write-protect", drive)).set_state(&state.write_protected.to_variant());
        }

        add_item(&section(&self.disks), "Swap Disks", "swap-disks", None);
        action(window, "swap-disks").set_enabled(states.iter().any(|s| s.label.is_some()));
        self.drives.replace(Some(states));
    }

    /// The submenus and check marks that follow the settings and files.
    fn refresh(&self, app: &App) {
        let (system, expansion, ram_disk) = {
            let emu = app.emu.borrow();
            (emu.roms.system().to_string(), emu.roms.expansion().unwrap_or_default().to_string(), emu.machine.ram_disk().is_some())
        };
        let crt = settings::crt_settings();
        let action = |name: &str| action(&app.window, name);

        // The bundled ROMs, the user's last ROM file and Other….
        self.system_roms.remove_all();
        let bundled = section(&self.system_roms);

        for rom in &SYSTEM_ROMS {
            add_choice(&bundled, &menu_text(&rom.title()), "system-rom", rom.name);
        }

        self.expansion_roms.remove_all();
        add_choice(&section(&self.expansion_roms), &menu_title("None"), "expansion-rom", "");

        for (menu, name, key) in [(&self.system_roms, "system-rom", SYSTEM_ROM_FILE), (&self.expansion_roms, "expansion-rom", EXPANSION_ROM_FILE)] {
            let user = section(menu);

            if let Some((title, path)) = rom_file(key) {
                add_choice(&user, &menu_text(&title), name, path);
            }

            add_item(&user, "Other…", &format!("other-{name}"), None);
        }

        action("system-rom").set_state(&system.to_variant());
        action("expansion-rom").set_state(&expansion.to_variant());
        action("ram-disk").set_state(&ram_disk.to_variant());

        // The profiles, the current one marked, with (modified) after it when
        // the settings differ. They are chosen and saved only with CRT Effects
        // on.
        self.profiles.remove_all();
        let (current, user) = profiles::current();
        let name = current.map(|c| c.name).unwrap_or_default();

        for list in [profiles::bundled(), user.as_slice()] {
            let group = section(&self.profiles);

            for profile in list {
                let title = if profile.name == name { profiles::current_title() } else { profile.title() };
                add_choice(&group, &menu_text(&title), "crt-profile", &profile.name);
            }
        }

        let files = section(&self.profiles);
        add_item(&files, "Save Profile", "save-profile", None);
        add_item(&files, "Save Profile As…", "save-profile-as", None);
        add_item(&files, "Open Profiles Folder", "show-profiles", None);
        add_item(&section(&self.profiles), "Display Settings…", "display-settings", None);
        action("crt-profile").set_state(&name.to_variant());
        action("crt-profile").set_enabled(crt.crt_effects);
        action("save-profile").set_enabled(crt.crt_effects && profiles::can_save());
        action("save-profile-as").set_enabled(crt.crt_effects);

        app.title_bars().iter().for_each(|bar| bar.set_crt_effects(crt.crt_effects));

        // Zoom frames the CRT picture.
        action("crt-effects").set_state(&crt.crt_effects.to_variant());
        action("zoom-level").set_enabled(crt.crt_effects);
        action("zoom-in").set_enabled(crt.crt_effects && crt.zoom > 0);
        action("zoom-out").set_enabled(crt.crt_effects && crt.zoom < ZOOM_LEVELS - 1);

        let title = if app.window.is_fullscreen() { "Exit Full Screen" } else { "Enter Full Screen" };
        self.full_screen.remove_all();
        add_item(&self.full_screen, title, "full-screen", Some("<Alt>Return"));
        action("real-size").set_enabled(crt.crt_effects && app.pixels_per_millimeter() > 0.0);

        let quick_load = snapshot_files::can_quick_load();
        action("quick-load").set_enabled(quick_load);
        action("save-quick-save-as").set_enabled(quick_load);

        let images = recent_disks::images();

        for (drive, menu) in self.recent.iter().enumerate() {
            menu.remove_all();
            let list = section(menu);

            for (i, image) in images.iter().enumerate() {
                let name = image.file_name().unwrap_or(image.as_os_str()).to_string_lossy();
                add_choice(&list, &menu_text(&name), &drive_action("recent", drive), i as i32);
            }

            add_item(&section(menu), "Clear Menu", "clear-recent", None);
        }

        action("clear-recent").set_enabled(!images.is_empty());
        self.recent_images.replace(images);
    }
}

/// The decimal mark of the user's region.
fn decimal_mark() -> String {
    const RADIXCHAR: c_int = 0x10000; // glibc's and musl's

    unsafe extern "C" {
        fn nl_langinfo(item: c_int) -> *const c_char;
    }

    unsafe { CStr::from_ptr(nl_langinfo(RADIXCHAR)) }.to_string_lossy().into_owned()
}

fn action(window: &gtk::ApplicationWindow, name: &str) -> gio::SimpleAction {
    window.lookup_action(name).and_downcast().expect("an action of the window")
}

/// Adds the menus' actions to the window.
pub fn add_actions(app: &Rc<App>) {
    // An action, with a parameter of the type or none, and a state or none.
    let add = |name: &str, parameter: Option<&glib::VariantTy>, state: Option<glib::Variant>, f: Box<dyn Fn(&Rc<App>, Option<&glib::Variant>)>| {
        let action = match state {
            Some(state) => gio::SimpleAction::new_stateful(name, parameter, &state),
            None => gio::SimpleAction::new(name, parameter),
        };
        let app_ref = Rc::downgrade(app);
        action.connect_activate(move |_, parameter| {
            if let Some(app) = app_ref.upgrade() {
                f(&app, parameter);
            }
        });
        app.window.add_action(&action);
    };
    let command = |name: &str, f: fn(&Rc<App>)| add(name, None, None, Box::new(move |app, _| f(app)));
    let toggle = |name: &str, f: fn(&Rc<App>)| add(name, None, Some(false.to_variant()), Box::new(move |app, _| f(app)));
    // One of several strings, the state.
    let choice = |name: &str, f: fn(&Rc<App>, &str)| {
        let choose = move |app: &Rc<App>, value: Option<&glib::Variant>| f(app, value.and_then(|v| v.str()).unwrap_or_default());
        add(name, Some(glib::VariantTy::STRING), Some("".to_variant()), Box::new(choose));
    };

    command("about", |app| dialogs::show_about(app));
    command("settings", |app| app.show_settings());
    command("display-settings", |app| app.show_display_settings());
    command("quit", |app| app.window.close());

    // Warm, like the hardware button, and cold.
    command("reset", |app| app.emu.borrow_mut().machine.reset(false));
    command("power-cycle", |app| app.emu.borrow_mut().machine.reset(true));
    choice("system-rom", |app, rom| {
        settings::set_string_setting(SYSTEM_ROM, Some(rom));
        app.settings_changed();
    });
    command("other-system-rom", |app| app.run(async |app| dialogs::choose_system_rom(app).await));
    choice("expansion-rom", |app, rom| {
        settings::set_string_setting(EXPANSION_ROM, Some(rom).filter(|r| !r.is_empty()));
        app.settings_changed();
    });
    command("other-expansion-rom", |app| app.run(async |app| dialogs::choose_expansion_rom(app).await));
    toggle("ram-disk", |app| app.toggle_setting(settings::RAM_DISK, false));

    toggle("pause", |app| {
        let mut emu = app.emu.borrow_mut();
        let paused = emu.paused();
        emu.set_paused(!paused);
    });
    toggle("warp", |app| {
        let mut emu = app.emu.borrow_mut();
        let warp = emu.warp();
        emu.set_warp(!warp);
    });

    command("open-snapshot", |app| app.run(async |app| snapshots::choose_and_open(app).await));
    command("save-snapshot", |app| app.run(async |app| snapshots::save(app).await));
    command("quick-save", |app| app.run(async |app| snapshots::quick_save(app).await));
    command("quick-load", |app| app.run(async |app| snapshots::quick_load(app).await));
    command("save-quick-save-as", |app| app.run(async |app| snapshots::save_quick_save_as(app).await));

    command("swap-disks", |app| app.run(async |app| app.with_disks(|disks, m| disks.swap(m))));
    command("clear-recent", |app| {
        recent_disks::clear();
        app.menus.set_stale();
    });

    for drive in 0..DRIVES {
        let add = |name, parameter, state, f| add(&drive_action(name, drive), parameter, state, f);
        add("insert", None, None, Box::new(move |app, _| app.run(async move |app| disks::insert_disk(app, drive).await)));
        add("new-disk", None, None, Box::new(move |app, _| app.run(async move |app| disks::insert_new_disk(app, drive).await)));
        add("save-disk", None, None, Box::new(move |app, _| app.run(async move |app| disks::save_disk(app, drive).await)));
        add("eject", None, None, Box::new(move |app, _| app.run(async move |app| disks::eject_disk(app, drive).await)));
        let protect = move |app: &Rc<App>, _: Option<&_>| app.run(async move |app| app.with_disks(|disks, m| disks.toggle_write_protect(m, drive)));
        add("write-protect", None, Some(false.to_variant()), Box::new(protect));
        let recent = move |app: &Rc<App>, place: Option<&glib::Variant>| {
            let place = place.and_then(|p| p.get::<i32>()).unwrap_or(-1);
            let image = app.menus.recent_images.borrow().get(place as usize).cloned();

            if let Some(image) = image {
                app.run(async move |app| disks::insert_file(app, &image, drive).await);
            }
        };
        add("recent", Some(glib::VariantTy::INT32), None, Box::new(recent));
    }

    // The status line of a drive's submenu is an item that is always gray.
    let status = gio::SimpleAction::new("disk-status", None);
    status.set_enabled(false);
    app.window.add_action(&status);

    toggle("capture-mouse", |app| app.toggle_mouse_capture());
    toggle("keyboard", |app| app.keyboard_window.get_or_init(|| KeyboardWindow::new(app)).toggle());

    toggle("crt-effects", |app| app.toggle_setting(settings::CRT_EFFECTS, true));
    choice("crt-profile", |app, name| app.choose_profile(name));
    command("save-profile", |app| app.run(async |app| dialogs::save_profile(app).await));
    command("save-profile-as", |app| app.run(async |app| dialogs::save_profile_as(app).await));
    command("show-profiles", |app| app.run(async |app| dialogs::show_profiles(app).await));
    // Zoom In shows less of the monitor round the tube, Zoom Out more.
    command("zoom-in", |app| app.zoom(-1));
    command("zoom-out", |app| app.zoom(1));
    let level = |app: &Rc<App>, level: Option<&glib::Variant>| {
        if let Some(level) = level.and_then(|l| l.get::<i32>()) {
            app.set_zoom(level as u32);
        }
    };
    add("zoom-level", Some(glib::VariantTy::INT32), Some(0.to_variant()), Box::new(level));
    toggle("real-size", |app| app.toggle_real_size());

    for halves in WINDOW_HALVES {
        add(&size_action(halves), Some(glib::VariantTy::INT32), Some(0.to_variant()), Box::new(move |app, _| app.set_window_halves(halves)));
    }

    toggle("printer", |app| app.printer_window.get_or_init(|| PrinterWindow::new(app)).toggle());
    command("full-screen", |app| app.toggle_full_screen());
}

/// The scan codes of the letters in `SHORTCUTS`, for a layout without
/// Latin letters.
const LETTERS: [(u16, char); 9] =
    [(17, 'w'), (18, 'e'), (19, 'r'), (24, 'o'), (25, 'p'), (31, 's'), (37, 'k'), (38, 'l'), (50, 'm')];

/// The shortcuts of Left Alt with a letter, and with Shift.
const SHORTCUTS: [(char, bool, &str); 12] = [
    ('r', false, "reset"),
    ('r', true, "power-cycle"),
    ('o', false, "open-snapshot"),
    ('s', true, "save-snapshot"),
    ('s', false, "quick-save"),
    ('l', false, "quick-load"),
    ('p', false, "pause"),
    ('p', true, "printer"),
    ('k', false, "keyboard"),
    ('w', false, "warp"),
    ('m', false, "capture-mouse"),
    ('e', false, "crt-effects"),
];

/// The action of the shortcut that is Left Alt with the key `keyval`, at the
/// scan code `code`. A letter is the layout's, or on a layout without
/// Latin letters the one at its place; the digits are the digit row's keys;
/// Zoom In and Out are the keys that type + and −, wherever the layout has
/// them, and the = key of a layout that has + above it.
pub fn shortcut(keyval: gdk::Key, code: u16, shift: bool) -> Option<&'static str> {
    match (code, shift) {
        (keymap::DIGIT_1, false) => return Some("insert-a"),
        (keymap::DIGIT_2, false) => return Some("insert-b"),
        (keymap::DIGIT_1, true) => return Some("eject-a"),
        (keymap::DIGIT_2, true) => return Some("eject-b"),
        (keymap::DIGIT_0, false) => return Some("real-size"),
        (keymap::ENTER, false) => return Some("full-screen"),
        _ => {}
    }

    match keyval.to_unicode() {
        Some('+') => return Some("zoom-in"),
        Some('=') if !shift => return Some("zoom-in"),
        Some('-') => return Some("zoom-out"),
        Some(',') if !shift => return Some("settings"),
        _ => {}
    }

    let typed = keyval.to_unicode().filter(char::is_ascii);
    let letter = typed.or_else(|| LETTERS.iter().find(|(c, _)| *c == code).map(|&(_, letter)| letter))?.to_ascii_lowercase();
    SHORTCUTS.iter().find(|&&(l, s, _)| l == letter && s == shift).map(|&(.., action)| action)
}
