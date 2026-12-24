//! The disks in the two drives (frontends/macos/src/Disks.m, spec §6.3,
//! §11.4). A disk lives in memory, in the core: its file is read when it
//! goes in and written only when the user saves it, always through the save
//! dialog. A changed disk asks to be saved before it leaves its drive.
//!
//! `DiskDrives` (frontends/shared/src/drives.rs) keeps them. The functions here
//! ask the user, and take the window's state only around their dialogs.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use juku_frontend::drives::{DRIVES, DiskDrives, read_image};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::{
    LIM_LARGE, LoadIconMetric, TASKDIALOG_BUTTON, TASKDIALOG_FLAGS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_USE_HICON_MAIN, TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, IDCANCEL, IDI_QUESTION};
use windows::core::{HSTRING, PCWSTR};

use crate::emu_window;
use crate::file_dialogs::{self, DISK_IMAGES, Folder};
use crate::show_alerts;
use crate::strings::{self, localized};

// ---- Asking the user ----------------------------------------------------------------

thread_local! {
    // The save alert or the save dialog is open: a file from Explorer or
    // another start must not change the drives meanwhile.
    static ASKING: Cell<bool> = const { Cell::new(false) };
}

pub fn asking() -> bool {
    ASKING.get()
}

/// Runs a dialog with `ASKING` set.
fn ask<R>(f: impl FnOnce() -> R) -> R {
    let outer = ASKING.replace(true);
    let result = f();
    ASKING.set(outer);
    result
}

/// The Insert dialog: an image file, or None if the user cancels.
pub fn choose_disk(owner: HWND, drive: usize) -> Option<PathBuf> {
    let title = if drive == 0 { "Insert in A:" } else { "Insert in B:" };
    file_dialogs::open_file(owner, title, &DISK_IMAGES, None)
}

/// Puts the image in `path` in the drive, once the disk there may go: from
/// Insert…, Recent Images, a drop or Explorer.
pub fn insert_file(owner: HWND, path: &Path, drive: usize) {
    let data = match read_image(path) {
        Ok(data) => data,
        Err(alert) => return show_alerts(owner, vec![alert]),
    };

    if may_remove(owner, drive) {
        emu_window::with_emu(|emu| emu.with_disks(|disks, m| disks.insert(m, path, data, drive)));
    }
}

/// New Disk: a formatted, empty disk, once the disk there may go.
pub fn insert_new_disk(owner: HWND, drive: usize) {
    if may_remove(owner, drive) {
        emu_window::with_emu(|emu| emu.with_disks(|disks, m| disks.insert_blank(m, drive)));
    }
}

pub fn eject_disk(owner: HWND, drive: usize) {
    if may_remove(owner, drive) {
        emu_window::with_emu(|emu| emu.with_disks(|disks, m| disks.eject(m, drive)));
    }
}

/// Save Disk…: the save dialog, on the disk's own file, or on its name in
/// Documents. True if the disk was saved.
pub fn save_disk(owner: HWND, drive: usize) -> bool {
    let Some(Some((name, folder))) = emu_window::with_emu(|emu| {
        DiskDrives::has_disk(emu.machine(), drive).then(|| (emu.disks().name(drive), emu.disks().path(drive).and_then(Path::parent).map(Path::to_path_buf)))
    }) else {
        return false;
    };

    let folder = folder.or_else(file_dialogs::documents_folder);

    let Some(path) = ask(|| file_dialogs::save_file(owner, "Save Disk…", &DISK_IMAGES, "juk", folder.as_deref().map(Folder::Always), &name)) else {
        return false;
    };

    match emu_window::with_emu(|emu| emu.with_disks(|disks, m| disks.save(m, drive, &path))) {
        Some(Ok(())) => true,
        Some(Err(alert)) => {
            show_alerts(owner, vec![alert]);
            false
        }
        None => false,
    }
}

/// Asks before the disk in `drive` leaves it, if it is changed: Save…, Don't
/// Save or Cancel (Disks.m, mayRemoveDisk). True if it may go.
pub fn may_remove(owner: HWND, drive: usize) -> bool {
    loop {
        let Some((changed, name)) = emu_window::with_emu(|emu| (DiskDrives::changed(emu.machine(), drive), emu.disks().name(drive))) else {
            return false;
        };

        if !changed {
            return true;
        }

        match ask(|| ask_to_save(owner, &name, drive)) {
            // Saved, or asked again.
            Answer::Save => {
                save_disk(owner, drive);
            }
            Answer::DontSave => return true,
            Answer::Cancel => return false,
        }
    }
}

/// `may_remove` for both drives, A: first: on quit and before a snapshot
/// is opened.
pub fn may_remove_all(owner: HWND) -> bool {
    (0..DRIVES).all(|drive| may_remove(owner, drive))
}

enum Answer {
    Save,
    DontSave,
    Cancel,
}

/// The save alert: a task dialog with the Mac's message and note, and the
/// system's question mark icon. Its buttons are in the app's language,
/// Cancel included, and Esc cancels.
fn ask_to_save(owner: HWND, name: &str, drive: usize) -> Answer {
    const SAVE: i32 = 100;
    const DONT_SAVE: i32 = 101;

    let title = HSTRING::from(localized("Window"));
    let message = HSTRING::from(strings::format(localized("Do you want to save the changes to “%@” in %@?"), &[name, ["A:", "B:"][drive]]));
    let note = HSTRING::from(localized("Your changes are lost if you don't save them."));
    let save = HSTRING::from(localized("Save…"));
    let dont_save = HSTRING::from(localized("Don't Save"));
    let cancel = HSTRING::from(localized("Cancel"));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: SAVE, pszButtonText: PCWSTR(save.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: DONT_SAVE, pszButtonText: PCWSTR(dont_save.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: IDCANCEL.0, pszButtonText: PCWSTR(cancel.as_ptr()) },
    ];
    // Task dialogs have no question mark of their own (TD_*_ICON).
    let icon = unsafe { LoadIconMetric(None, IDI_QUESTION, LIM_LARGE) }.ok();
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | if icon.is_some() { TDF_USE_HICON_MAIN } else { TASKDIALOG_FLAGS(0) },
        Anonymous1: TASKDIALOGCONFIG_0 { hMainIcon: icon.unwrap_or_default() },
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(message.as_ptr()),
        pszContent: PCWSTR(note.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: SAVE,
        ..Default::default()
    };
    let mut pressed = IDCANCEL.0;
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) };

    if let Some(icon) = icon {
        let _ = unsafe { DestroyIcon(icon) };
    }

    if shown.is_err() {
        return Answer::Cancel;
    }

    match pressed {
        SAVE => Answer::Save,
        DONT_SAVE => Answer::DontSave,
        _ => Answer::Cancel,
    }
}
