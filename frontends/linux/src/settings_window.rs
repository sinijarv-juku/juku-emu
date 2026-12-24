//! The Settings window (frontends/macos/src/SettingsWindow.m, spec §6.7,
//! §13): the panes and rows of `settings_form`, made of GTK's controls.
//! Changes apply at once; the window and the menus stay in step through
//! `App::settings_changed`, which calls `refresh`.
//!
//! The window is hidden when it is closed, and opens again on the pane it
//! showed.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::glib;
use juku_frontend::profiles;
use juku_frontend::roms::{self, SYSTEM_ROMS};
use juku_frontend::settings::{self, *};
use juku_frontend::settings_form::*;

use crate::strings::localized;
use crate::{App, adwaita, dialogs};

/// The space round a pane, and between its rows.
const MARGIN: i32 = 24;
const ROW_SPACING: i32 = 8;
const NOTE_SPACING: i32 = 2;

/// The width of a pair's slider (`Place`).
const PAIRED_SLIDER_WIDTH: i32 = 150;

/// A slider's setting is written to the file this long after it last moved.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// GTK's settings for the theme, and for light or dark (since 4.20).
const THEME_NAME: &str = "gtk-theme-name";
const COLOR_SCHEME: &str = "gtk-interface-color-scheme";

struct RowWidgets {
    label: Option<gtk::Label>,
    control: gtk::Widget,
}

pub struct SettingsWindow {
    window: gtk::Window,
    stack: gtk::Stack,
    app: Weak<App>,
    rows: Vec<RowWidgets>,
    /// Save As…, beside Save.
    save_as: gtk::Button,
    /// The controls are being set from the settings, not by the user.
    refreshing: Cell<bool>,
    saving: RefCell<Option<glib::SourceId>>,
    system_roms: RefCell<Vec<RomItem>>,
    expansion_roms: RefCell<Vec<RomItem>>,
    /// The profiles the Profile list stands for, by name; None for Custom.
    profiles: RefCell<Vec<Option<String>>>,
}

/// Follows the desktop's appearance, or shows the one chosen.
pub fn init_appearance() {
    adwaita::init();

    if adwaita::apply_appearance(Appearance::chosen()) {
        return;
    }

    let Some(gtk_settings) = gtk::Settings::default() else {
        return;
    };

    // When one of these changes, GTK 4.20 and later read the theme again but
    // have by then let go of its gtk.gresource, where Yaru's styles are, and
    // the windows are left with none. The theme loaded anew has them.
    for name in [COLOR_SCHEME, "gtk-interface-contrast", "gtk-interface-reduced-motion"] {
        if gtk_settings.find_property(name).is_some() {
            gtk_settings.connect_notify_local(Some(name), |gtk_settings, _| {
                if gtk_settings.gtk_theme_name().is_some_and(|theme| has_files(&theme)) {
                    gtk_settings.notify(THEME_NAME);
                }
            });
        }
    }

    // For the desktop's appearance too: GTK's own theme can start light on a
    // dark desktop.
    apply_appearance();
}

/// Shows Light or Dark, or the desktop's choice. GTK's own theme has both, and
/// GTK 4.20 a setting that chooses; before it, only dark can be asked for. A
/// theme with files of its own has a dark variant, or is the dark one of two,
/// as Yaru and Yaru-dark are. libadwaita, where it is in use, sees to all of
/// that itself.
pub fn apply_appearance() {
    let appearance = Appearance::chosen();

    if adwaita::apply_appearance(appearance) {
        return;
    }

    let Some(gtk_settings) = gtk::Settings::default() else {
        return;
    };
    let scheme = gtk_settings.find_property(COLOR_SCHEME);
    gtk_settings.reset_property(THEME_NAME);
    let theme = gtk_settings.gtk_theme_name().unwrap_or_default();
    let own_files = has_files(&theme);

    if appearance == Appearance::Light
        && own_files
        && let Some(light) = theme.strip_suffix("-dark").filter(|light| has_files(light))
    {
        gtk_settings.set_gtk_theme_name(Some(light));
    }

    gtk_settings.set_gtk_application_prefer_dark_theme(appearance == Appearance::Dark && (own_files || scheme.is_none()));

    // Last, since GTK's own theme forgets the scheme when it is loaded.
    if let Some(scheme) = scheme {
        match appearance.setting_value().and_then(|nick| glib::EnumClass::with_type(scheme.value_type())?.to_value_by_nick(nick)) {
            Some(value) => gtk_settings.set_property_from_value(COLOR_SCHEME, &value),
            None => gtk_settings.reset_property(COLOR_SCHEME),
        }
    }
}

/// Whether the theme `name` is installed, and not one of GTK's own.
fn has_files(name: &str) -> bool {
    let file = std::path::Path::new("themes").join(name).join("gtk-4.0/gtk.css");
    let home = [glib::user_data_dir().join(&file), glib::home_dir().join(".themes").join(name).join("gtk-4.0/gtk.css")];
    home.into_iter().chain(glib::system_data_dirs().into_iter().map(|dir| dir.join(&file))).any(|path| path.exists())
}

/// Gives the list `titles` and selects one. The same titles again leave it
/// open if it is.
fn fill(list: &gtk::DropDown, titles: &[String], selected: usize) {
    let model = list.model().and_downcast::<gtk::StringList>().expect("a list of strings");
    let same = model.n_items() as usize == titles.len() && titles.iter().enumerate().all(|(i, t)| model.string(i as u32).is_some_and(|s| s == t.as_str()));

    if !same {
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        model.splice(0, model.n_items(), &titles);
    }

    list.set_selected(selected as u32);
}

/// The file of `key` (SystemROMFile, ExpansionROMFile): its name and path.
pub fn rom_file(key: &str) -> Option<(String, String)> {
    let path = settings::string_setting(key)?;
    let name = std::path::Path::new(&path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
    Some((name, path))
}

impl SettingsWindow {
    pub fn new(app: &Rc<App>) -> Rc<SettingsWindow> {
        let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        let header = gtk::HeaderBar::builder().title_widget(&gtk::StackSwitcher::builder().stack(&stack).build()).build();
        let window = gtk::Window::builder()
            .application(&app.application)
            .title(localized("Settings"))
            .titlebar(&header)
            .transient_for(&app.window)
            .hide_on_close(true)
            .resizable(false)
            .child(&stack)
            .build();
        dialogs::close_on_escape(&window);

        let settings_window = Rc::new_cyclic(|this: &Weak<SettingsWindow>| {
            let save_as = gtk::Button::with_label(localized("Save As…"));
            let mut rows = Vec::new();

            for (pane, name) in PANES.iter().enumerate() {
                let grid = gtk::Grid::builder().column_spacing(12).halign(gtk::Align::Center).build();
                grid.set_margin_top(MARGIN);
                grid.set_margin_bottom(MARGIN);
                grid.set_margin_start(MARGIN);
                grid.set_margin_end(MARGIN);
                stack.add_titled(&grid, Some(name), localized(name));
                let mut line = 0;

                for row in ROWS.iter().filter(|r| r.pane == pane) {
                    rows.push(add_row(&grid, &mut line, row, this, &save_as));
                }
            }

            SettingsWindow {
                window,
                stack,
                app: Rc::downgrade(app),
                rows,
                save_as,
                refreshing: Cell::new(false),
                saving: RefCell::new(None),
                system_roms: RefCell::default(),
                expansion_roms: RefCell::default(),
                profiles: RefCell::default(),
            }
        });

        settings_window.refresh();
        settings_window
    }

    pub fn show(&self) {
        self.refresh();
        self.window.present();
    }

    /// The window on the Display pane.
    pub fn show_display(&self) {
        self.stack.set_visible_child_name(PANES[DISPLAY]);
        self.show();
    }

    /// Runs `f` once the signal that asks for it has been handled: it may
    /// change the control the signal came from.
    fn later(&self, f: impl FnOnce(&Rc<App>) + 'static) {
        let app = self.app.clone();
        glib::idle_add_local_once(move || {
            if let Some(app) = app.upgrade() {
                f(&app);
            }
        });
    }

    /// Brings the controls in line with the settings.
    pub fn refresh(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let key_click = app.emu.borrow().roms.key_click_available();
        let crt = settings::bool_setting(CRT_EFFECTS, true);
        let drives = settings::bool_setting(DRIVE_SOUNDS, true);
        let printer = settings::bool_setting(PRINTER_SOUNDS, true);
        self.refreshing.set(true);

        for (row, widgets) in ROWS.iter().zip(&self.rows) {
            let widget = &widgets.control;
            let list = || widget.downcast_ref::<gtk::DropDown>().expect("a list");

            match row.control {
                Control::Check(key, _, default) => {
                    let check = widget.downcast_ref::<gtk::CheckButton>().expect("a checkbox");
                    check.set_active(settings::bool_setting(key, default_check(key, default)));
                }
                Control::Slider(key, ..) => {
                    let scale = widget.downcast_ref::<gtk::Scale>().expect("a slider");
                    scale.set_value(settings::f64_setting(key, default_value(key)));
                }
                Control::Choice(key, choices) => {
                    let value = settings::u32_setting(key, default_choice(key));
                    list().set_selected(choices.iter().position(|&(_, v)| v == value).unwrap_or(0) as u32);
                }
                Control::Profile => self.refresh_profiles(list()),
                Control::SystemRom => self.refresh_system_roms(list()),
                Control::ExpansionRom => self.refresh_expansion_roms(list()),
                Control::Language => {
                    // A value with a region ("et-EE") matches its language.
                    let language = settings::string_setting(LANGUAGE).unwrap_or_default();
                    let language = language.split('-').next();
                    list().set_selected(LANGUAGES.iter().position(|&(code, _)| code.is_some() && code == language).unwrap_or(0) as u32);
                }
                Control::Appearance => {
                    list().set_selected(Appearance::ALL.iter().position(|&a| a == Appearance::chosen()).unwrap_or(0) as u32);
                }
                Control::Note(KEY_CLICK_NOTE) => widget.set_visible(!key_click),
                Control::DebuggerNote => widget.downcast_ref::<gtk::Label>().expect("a note").set_label(&debugger_note()),
                Control::Note(_) | Control::Separator | Control::ProfileButtons => {}
            }

            // The profile and what frames the picture apply only with CRT
            // Effects on, and the sounds' settings only while they are on. Key
            // Click is for a ROM whose click code the patch can change (§4.3).
            let sensitive = match row.control {
                Control::Check(KEY_CLICK, ..) => key_click,
                Control::Check(DRIVE_IDLE_MUTE, ..) | Control::Slider(DRIVE_SOUNDS_VOLUME | DRIVE_SOUNDS_SPREAD, ..) => drives,
                Control::Slider(PRINTER_SOUNDS_VOLUME | PRINTER_SOUNDS_WIDTH, ..) => printer,
                control => crt || !needs_crt(control),
            };

            if let Control::ProfileButtons = row.control {
                // Save only into the user's own profile.
                widget.set_sensitive(crt && profiles::can_save());
                self.save_as.set_sensitive(crt);
            } else {
                widget.set_sensitive(sensitive);
            }

            // A checkbox grays its own title.
            if let (Some(label), false) = (&widgets.label, matches!(row.control, Control::Check(..))) {
                label.set_sensitive(sensitive);
            }
        }

        self.refreshing.set(false);
    }

    /// The bundled profiles, then the user's, read afresh, with the current
    /// one chosen and marked (modified) when the settings differ from it, or
    /// Custom first when it is gone.
    fn refresh_profiles(&self, list: &gtk::DropDown) {
        let (current, user) = profiles::current();
        let mut titles = Vec::new();
        let mut names = Vec::new();

        if current.is_none() {
            titles.push(localized("Custom").to_string());
            names.push(None);
        }

        for profile in profiles::bundled().iter().chain(user.iter()) {
            let chosen = current.as_ref().is_some_and(|c| c.name == profile.name);
            titles.push(if chosen { profiles::current_title() } else { profile.title() });
            names.push(Some(profile.name.clone()));
        }

        let name = current.map(|c| c.name);
        fill(list, &titles, names.iter().position(|n| *n == name).unwrap_or(0));
        self.profiles.replace(names);
    }

    /// The bundled ROMs, the user's last ROM file and Other…, as in Machine →
    /// System ROM.
    fn refresh_system_roms(&self, list: &gtk::DropDown) {
        let rom = roms::system_rom_setting();
        let bundled = SYSTEM_ROMS.iter().map(|r| (r.title(), Some(r.name.to_string())));
        let file = rom_file(SYSTEM_ROM_FILE).map(|(name, path)| (name, Some(path)));
        self.system_roms.replace(show_roms(list, bundled.chain(file), Some(rom)));
    }

    /// None, the user's last expansion ROM file and Other….
    fn refresh_expansion_roms(&self, list: &gtk::DropDown) {
        let none = [(localized("None").to_string(), None)].into_iter();
        let file = rom_file(EXPANSION_ROM_FILE).map(|(name, path)| (name, Some(path)));
        self.expansion_roms.replace(show_roms(list, none.chain(file), settings::string_setting(EXPANSION_ROM)));
    }

    /// The slider of `key` moved: its setting follows, saved a moment later.
    fn slider_moved(self: &Rc<Self>, key: &'static str, value: f64) {
        if self.refreshing.get() {
            return;
        }

        settings::set_live(SECTION_SETTINGS, key, Some(&((value * 1e5).round() / 1e5).to_string()));

        if let Some(saving) = self.saving.take() {
            saving.remove();
        }

        let this = self.clone();
        self.saving.replace(Some(glib::timeout_add_local_once(SAVE_DELAY, move || {
            this.saving.take();
            settings::flush();
        })));
        self.later(|app| app.settings_changed());
    }

    /// Item `index` of the list `control` was chosen.
    fn chosen(&self, control: Control, index: usize) {
        if self.refreshing.get() {
            return;
        }

        let rom = |items: &RefCell<Vec<RomItem>>| items.borrow().get(index).cloned();

        match control {
            Control::Choice(key, choices) => {
                let Some(&(_, value)) = choices.get(index) else {
                    return;
                };

                settings::set_u32_setting(key, value);
                self.later(move |app| {
                    if key == CRT_ZOOM {
                        app.leave_real_size();
                    }

                    app.settings_changed();
                });
            }
            Control::Profile => {
                if let Some(Some(name)) = self.profiles.borrow().get(index).cloned() {
                    self.later(move |app| app.choose_profile(&name));
                }
            }
            Control::SystemRom => match rom(&self.system_roms) {
                Some(RomItem::Rom(rom)) => {
                    settings::set_string_setting(SYSTEM_ROM, rom.as_deref());
                    self.later(|app| app.settings_changed());
                }
                // Other…: the list shows the ROM in use until a file is chosen.
                _ => self.later(|app| {
                    app.settings_changed();
                    app.run(async |app| dialogs::choose_system_rom(app).await);
                }),
            },
            Control::ExpansionRom => match rom(&self.expansion_roms) {
                Some(RomItem::Rom(rom)) => {
                    settings::set_string_setting(EXPANSION_ROM, rom.as_deref());
                    self.later(|app| app.settings_changed());
                }
                _ => self.later(|app| {
                    app.settings_changed();
                    app.run(async |app| dialogs::choose_expansion_rom(app).await);
                }),
            },
            Control::Language => settings::set_string_setting(LANGUAGE, LANGUAGES.get(index).and_then(|(code, _)| *code)),
            Control::Appearance => {
                let appearance = Appearance::ALL.get(index).copied().unwrap_or(Appearance::System);
                settings::set_string_setting(APPEARANCE, appearance.setting_value());
                self.later(|_| apply_appearance());
            }
            _ => {}
        }
    }
}

/// Fills a list of ROMs, each a title and the setting's value, with Other…
/// after them, and selects the one of `setting`. The list's tooltip is a ROM
/// file's path.
fn show_roms(list: &gtk::DropDown, roms: impl Iterator<Item = (String, Option<String>)>, setting: Option<String>) -> Vec<RomItem> {
    let (mut titles, mut items): (Vec<_>, Vec<_>) = roms.map(|(title, rom)| (title, RomItem::Rom(rom))).unzip();
    titles.push(localized("Other…").to_string());
    items.push(RomItem::Other);
    list.set_tooltip_text(setting.as_deref().filter(|rom| roms::is_rom_file(rom)));
    let selected = items.iter().position(|item| *item == RomItem::Rom(setting.clone())).unwrap_or(0);
    fill(list, &titles, selected);
    items
}

/// Adds a row of the form to its pane's grid, whose next line is `line`.
fn add_row(grid: &gtk::Grid, line: &mut i32, row: &Row, window: &Weak<SettingsWindow>, save_as: &gtk::Button) -> RowWidgets {
    let list = |titles: &[&str]| {
        let list = gtk::DropDown::from_strings(titles);
        let (window, control) = (window.clone(), row.control);
        list.connect_selected_notify(move |list| {
            if let Some(window) = window.upgrade() {
                window.chosen(control, list.selected() as usize);
            }
        });
        list
    };
    let note = |text: &str| {
        let note = gtk::Label::builder().label(text).wrap(true).xalign(0.0).max_width_chars(46).css_classes(["dim-label", "caption"]).build();
        note.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
        note
    };

    let control: gtk::Widget = match row.control {
        Control::Check(key, title, _) => {
            let check = gtk::CheckButton::with_label(localized(title));
            let window = window.clone();
            check.connect_toggled(move |check| {
                if let Some(window) = window.upgrade().filter(|w| !w.refreshing.get()) {
                    settings::set_bool_setting(key, check.is_active());
                    window.later(|app| app.settings_changed());
                }
            });
            check.upcast()
        }
        Control::Slider(key, min, max) => {
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, (max - min) / 100.0);
            scale.set_draw_value(false);
            let window = window.clone();
            scale.connect_value_changed(move |scale| {
                if let Some(window) = window.upgrade() {
                    window.slider_moved(key, scale.value());
                }
            });
            scale.upcast()
        }
        Control::Choice(_, choices) => list(&choices.iter().map(|(title, _)| localized(title)).collect::<Vec<_>>()).upcast(),
        Control::Language => list(&LANGUAGES.map(|(_, name)| localized(name))).upcast(),
        Control::Appearance => list(&Appearance::ALL.map(|a| localized(a.title()))).upcast(),
        Control::Profile | Control::SystemRom | Control::ExpansionRom => list(&[]).upcast(),
        Control::ProfileButtons => {
            let save = gtk::Button::with_label(localized("Save"));
            let show = gtk::Button::with_label(localized("Open Folder"));
            let command = |button: &gtk::Button, f: fn(&Rc<App>)| {
                let window = window.clone();
                button.connect_clicked(move |_| {
                    if let Some(app) = window.upgrade().and_then(|w| w.app.upgrade()) {
                        f(&app);
                    }
                });
            };
            command(&save, |app| app.run(async |app| dialogs::save_profile(app).await));
            command(save_as, |app| app.run(async |app| dialogs::save_profile_as(app).await));
            command(&show, |app| app.run(async |app| dialogs::show_profiles(app).await));
            let buttons = gtk::Box::builder().spacing(6).margin_top(ROW_SPACING).build();
            buttons.append(&save);
            buttons.append(save_as);
            buttons.append(&show);
            grid.attach(&buttons, 1, *line, 3, 1);
            *line += 1;
            return RowWidgets { label: None, control: save.upcast() };
        }
        Control::Note(text) => note(localized(text)).upcast(),
        Control::DebuggerNote => note("").upcast(),
        Control::Separator => gtk::Separator::new(gtk::Orientation::Horizontal).upcast(),
    };

    // A pair's second slider stands beside the first.
    let place = place(row.control);

    if place == Place::Second {
        *line -= 1;
    }

    let spacing = match (*line, place) {
        (0, _) => 0,
        (_, Place::Second) => grid.child_at(1, *line).map_or(ROW_SPACING, |first| first.margin_top()),
        _ if row.extra < 0 => NOTE_SPACING,
        _ => ROW_SPACING + row.extra,
    };
    let column = if place == Place::Second { 2 } else { 0 };
    let label = row.label.map(|text| gtk::Label::builder().label(localized(text)).xalign(1.0).margin_top(spacing).build());

    if let Some(label) = &label {
        grid.attach(label, column, *line, 1, 1);
        control.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    }

    control.set_margin_top(spacing);

    match (row.control, place) {
        (Control::Separator, _) => grid.attach(&control, 0, *line, 4, 1),
        (_, Place::Across) => grid.attach(&control, 1, *line, 3, 1),
        _ => {
            control.set_size_request(PAIRED_SLIDER_WIDTH, -1);
            grid.attach(&control, column + 1, *line, 1, 1);
        }
    }

    *line += 1;
    RowWidgets { label, control }
}
