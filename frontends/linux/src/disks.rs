//! The Disks menu's commands (frontends/macos/src/Disks.m, spec §6.3, §13):
//! the dialogs, and the alert for a changed disk, which asks to be saved
//! before it leaves its drive. `DiskDrives` (frontends/shared/src/drives.rs) keeps
//! the disks.

use std::path::{Path, PathBuf};

use gtk::{gio, glib};
use juku_frontend::drives::{DRIVES, DiskDrives, read_image};

use crate::App;
use crate::dialogs::{DISK_IMAGES, file_dialog, open_file, save_file, show_alert};
use crate::strings::{self, localized};

/// Puts the image at `path` in the drive, once the disk there may go.
pub async fn insert_file(app: &App, path: &Path, drive: usize) {
    match read_image(path) {
        Ok(data) => {
            if may_remove(app, drive).await {
                app.with_disks(|disks, m| disks.insert(m, path, data, drive));
            }
        }
        Err(alert) => show_alert(app, alert).await,
    }
}

/// Insert…: the open dialog, then the image goes in the drive.
pub async fn insert_disk(app: &App, drive: usize) {
    if let Some(path) = open_file(app, &file_dialog(["Insert in A:", "Insert in B:"][drive], DISK_IMAGES)).await {
        insert_file(app, &path, drive).await;
    }
}

/// New Disk: a formatted, empty disk, once the disk there may go.
pub async fn insert_new_disk(app: &App, drive: usize) {
    if may_remove(app, drive).await {
        app.with_disks(|disks, m| disks.insert_blank(m, drive));
    }
}

pub async fn eject_disk(app: &App, drive: usize) {
    if may_remove(app, drive).await {
        app.with_disks(|disks, m| disks.eject(m, drive));
    }
}

/// `path` with the first of `extensions` if it was typed without one of them.
/// The dialog has asked about replacing the file as typed only, so the name
/// stays as it is when that file exists, or when one with the extension does.
pub fn with_extension(path: PathBuf, extensions: &[&str]) -> PathBuf {
    if path.extension().is_some_and(|e| extensions.iter().any(|known| e.eq_ignore_ascii_case(known))) || path.exists() {
        return path;
    }

    let mut named = path.clone().into_os_string();
    named.push(".");
    named.push(extensions[0]);
    let named = PathBuf::from(named);
    if named.exists() { path } else { named }
}

/// Save Disk…: the save dialog, on the disk's own file, or on its name in
/// Documents.
pub async fn save_disk(app: &App, drive: usize) {
    let (name, folder) = app.with_disks(|disks, _| (disks.name(drive), disks.path(drive).and_then(Path::parent).map(Path::to_path_buf)));
    let dialog = file_dialog("Save Disk…", DISK_IMAGES);
    dialog.set_initial_name(Some(&name));

    if let Some(folder) = folder.or_else(|| glib::user_special_dir(glib::UserDirectory::Documents)) {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }

    let Some(path) = save_file(app, &dialog).await else {
        return;
    };
    let path = with_extension(path, DISK_IMAGES.1);

    if let Err(alert) = app.with_disks(|disks, m| disks.save(m, drive, &path)) {
        show_alert(app, alert).await;
    }
}

/// Asks before the disk in `drive` leaves it, if it is changed: Save…, Don't
/// Save or Cancel (Disks.m, mayRemoveDisk). True if it may go.
async fn may_remove(app: &App, drive: usize) -> bool {
    const CANCEL: i32 = 0;
    const DONT_SAVE: i32 = 1;
    const SAVE: i32 = 2;

    // Saved, or asked again.
    while app.with_disks(|_, m| DiskDrives::changed(m, drive)) {
        let name = app.with_disks(|disks, _| disks.name(drive));
        let dialog = gtk::AlertDialog::builder()
            .message(strings::format(localized("Do you want to save the changes to “%@” in %@?"), &[&name, ["A:", "B:"][drive]]))
            .detail(localized("Your changes are lost if you don't save them."))
            .buttons([localized("Cancel"), localized("Don't Save"), localized("Save…")])
            .cancel_button(CANCEL)
            .default_button(SAVE)
            .modal(true)
            .build();

        match dialog.choose_future(Some(&app.active_window())).await {
            Ok(SAVE) => save_disk(app, drive).await,
            Ok(DONT_SAVE) => return true,
            _ => return false,
        }
    }

    true
}

/// `may_remove` for both drives, A: first: on quit.
pub async fn may_remove_all(app: &App) -> bool {
    for drive in 0..DRIVES {
        if !may_remove(app, drive).await {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, which goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("juku-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_without_an_extension_gets_one_unless_a_file_has_it() {
        let folder = Folder::new("name");
        let path = folder.0.join("prog");
        assert_eq!(with_extension(path.clone(), DISK_IMAGES.1), folder.0.join("prog.juk"));
        assert_eq!(with_extension(folder.0.join("prog.img"), DISK_IMAGES.1), folder.0.join("prog.img"));
        std::fs::write(folder.0.join("prog.juk"), "").unwrap();
        assert_eq!(with_extension(path.clone(), DISK_IMAGES.1), path);
    }
}
