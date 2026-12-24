//! Alerts, file dialogs, the CRT profiles' dialogs (frontends/macos/src/Profiles.m)
//! and About. GTK's dialogs are asynchronous, so these are too: the machine
//! runs on behind a dialog, and `App::run` keeps a second command from
//! starting meanwhile. Each belongs to the window the user is in.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use futures_channel::oneshot;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use juku_frontend::drives::Alert;
use juku_frontend::settings::{self, EXPANSION_ROM, EXPANSION_ROM_FILE, SYSTEM_ROM, SYSTEM_ROM_FILE};
use juku_frontend::{profiles, roms};

use crate::strings::{format, localized};
use crate::{APP_ID, App};

/// What a file dialog shows: a string key, and the files' extensions.
pub type Filter = (&'static str, &'static [&'static str]);

pub const DISK_IMAGES: Filter = ("Disk Images", &["juk", "img", "dsk", "cpm"]);
const ROM_IMAGES: Filter = ("ROM Images", &["bin", "rom"]);

pub async fn show_message(app: &App, message: &str, detail: &str) {
    let dialog = gtk::AlertDialog::builder().message(message).detail(detail).buttons(["OK"]).modal(true).build();
    let _ = dialog.choose_future(Some(&app.active_window())).await;
}

pub async fn show_alert(app: &App, alert: Alert) {
    show_message(app, &alert.message(), "").await;
}

/// A file dialog titled with the string `title`.
pub fn file_dialog(title: &str, (name, extensions): Filter) -> gtk::FileDialog {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(localized(name)));

    for extension in extensions {
        filter.add_suffix(extension);
    }

    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    gtk::FileDialog::builder().title(localized(title).trim_end_matches('…')).filters(&filters).modal(true).build()
}

/// The file the user opens, or None for Cancel.
pub async fn open_file(app: &App, dialog: &gtk::FileDialog) -> Option<PathBuf> {
    dialog.open_future(Some(&app.active_window())).await.ok()?.path()
}

/// The file the user saves to, or None for Cancel.
pub async fn save_file(app: &App, dialog: &gtk::FileDialog) -> Option<PathBuf> {
    dialog.save_future(Some(&app.active_window())).await.ok()?.path()
}

// ---- ROMs -------------------------------------------------------------------------

/// Machine → System ROM → Other…, and the same item in Settings. The file is
/// checked here, so a wrong one never reaches the setting.
pub async fn choose_system_rom(app: &App) {
    let Some(path) = open_file(app, &file_dialog("System ROM", ROM_IMAGES)).await else {
        return;
    };
    let text = path.to_string_lossy();

    if roms::load_system_rom(&text).is_none() {
        show_alert(app, Alert::new(roms::NOT_A_ROM, &path)).await;
        return;
    }

    settings::set_string_setting(SYSTEM_ROM_FILE, Some(&text));
    app.emu.borrow_mut().roms.reload_system(&text);
    settings::set_string_setting(SYSTEM_ROM, Some(&text));
    app.settings_changed();
}

/// Machine → Expansion ROM → Other…, likewise.
pub async fn choose_expansion_rom(app: &App) {
    let Some(path) = open_file(app, &file_dialog("Expansion ROM", ROM_IMAGES)).await else {
        return;
    };
    let text = path.to_string_lossy();

    if let Err(format) = roms::load_expansion_rom(&text) {
        show_alert(app, Alert::new(format, &path)).await;
        return;
    }

    settings::set_string_setting(EXPANSION_ROM_FILE, Some(&text));
    app.emu.borrow_mut().roms.reload_expansion(&text);
    settings::set_string_setting(EXPANSION_ROM, Some(&text));
    app.settings_changed();
}

// ---- CRT profiles --------------------------------------------------------------------

/// Save Profile: the current settings into the current profile, the user's.
pub async fn save_profile(app: &App) {
    if let Err(alert) = profiles::save_current() {
        show_alert(app, alert).await;
    }

    app.settings_changed();
}

/// Save Profile As…: asks for a name and saves the current settings under it.
/// The profiles' folder is Juku's; the name is all the user chooses.
pub async fn save_profile_as(app: &App) {
    let mut name = profiles::proposed_name();

    while let Some(answer) = ask_profile_name(app, &name).await {
        name = answer.trim().to_string();

        if let Some(alert) = profiles::name_error(&name) {
            show_alert(app, alert).await;
            continue;
        }

        if profiles::path(&name).is_some_and(|p| p.exists()) && !ask_to_replace(app, &name).await {
            continue;
        }

        if let Err(alert) = profiles::save(&name) {
            show_alert(app, alert).await;
        }

        break;
    }

    app.settings_changed();
}

async fn ask_to_replace(app: &App, name: &str) -> bool {
    let dialog = gtk::AlertDialog::builder()
        .message(format(localized("A profile named “%@” already exists. Replace it?"), &[name]))
        .buttons([localized("Cancel"), localized("Replace")])
        .cancel_button(0)
        .default_button(1)
        .modal(true)
        .build();
    dialog.choose_future(Some(&app.active_window())).await == Ok(1)
}

/// The name typed for a profile, or None for Cancel.
async fn ask_profile_name(app: &App, name: &str) -> Option<String> {
    let label = |text, class| gtk::Label::builder().label(localized(text)).css_classes([class]).wrap(true).max_width_chars(40).build();
    let entry = gtk::Entry::builder().text(name).placeholder_text(localized("Profile Name")).activates_default(true).margin_top(6).build();
    let cancel = gtk::Button::with_label(localized("Cancel"));
    let save = gtk::Button::builder().label(localized("Save")).css_classes(["suggested-action"]).build();
    let buttons = gtk::Box::builder().spacing(12).homogeneous(true).margin_top(12).build();
    buttons.append(&cancel);
    buttons.append(&save);

    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    content.append(&label("Save Profile As", "title-4"));
    content.append(&label("The picture's settings, all but CRT Effects, become a profile of your own.", "dim-label"));
    content.append(&entry);
    content.append(&buttons);

    for set_margin in [WidgetExt::set_margin_top, WidgetExt::set_margin_bottom, WidgetExt::set_margin_start, WidgetExt::set_margin_end] {
        set_margin(&content, 24);
    }

    // A dialog without a title bar, as GtkAlertDialog's.
    let window = gtk::Window::builder()
        .title(localized("Save Profile As"))
        .titlebar(&gtk::Box::builder().visible(false).build())
        .transient_for(&app.active_window())
        .modal(true)
        .resizable(false)
        .default_widget(&save)
        .child(&content)
        .build();

    let (sender, answer) = oneshot::channel();
    let sender = Rc::new(RefCell::new(Some(sender)));
    save.connect_clicked({
        let (sender, window, entry) = (sender.clone(), window.clone(), entry.clone());
        move |_| {
            if let Some(sender) = sender.take() {
                let _ = sender.send(entry.text().to_string());
            }

            window.close();
        }
    });
    cancel.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    close_on_escape(&window);
    // Closed without Save: nothing is sent.
    window.connect_close_request(move |_| {
        sender.take();
        glib::Propagation::Proceed
    });
    window.present();
    answer.await.ok()
}

/// Esc closes the window.
pub fn close_on_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    let closed = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| match closed.upgrade() {
        Some(window) if key == gdk::Key::Escape => {
            window.close();
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    window.add_controller(keys);
}

/// Opens the user's profiles' folder in the file manager.
pub async fn show_profiles(app: &App) {
    if let Some(folder) = profiles::folder() {
        let _ = gtk::FileLauncher::new(Some(&gio::File::for_path(folder))).launch_future(Some(&app.active_window())).await;
    }
}

// ---- About -----------------------------------------------------------------------------

pub fn show_about(app: &App) {
    let about = gtk::AboutDialog::builder()
        .program_name(localized("Window"))
        .version(format(localized("Version %@"), &[env!("JUKU_VERSION")]))
        .copyright(env!("JUKU_COPYRIGHT"))
        .license_type(gtk::License::MitX11)
        .logo_icon_name(APP_ID)
        .transient_for(&app.active_window())
        .modal(true)
        .build();
    about.present();

    // The name's label has taken the focus, which selects its text.
    if let Some(name) = gtk::prelude::GtkWindowExt::focus(&about).and_downcast::<gtk::Label>() {
        name.select_region(0, 0);
        gtk::prelude::GtkWindowExt::set_focus(&about, None::<&gtk::Widget>);
    }
}
