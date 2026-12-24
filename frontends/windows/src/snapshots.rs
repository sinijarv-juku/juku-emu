//! Snapshots (frontends/macos/src/Snapshots.m and the snapshot half of
//! Main.m, spec §6.8, §11.4): the Machine menu's commands, their dialogs and
//! the thumbnail. What the files hold is frontends/shared/src/snapshot_files.rs's.

use std::path::{Path, PathBuf};

use juku_frontend::drives::Alert;
use juku_frontend::platform;
use juku_frontend::snapshot_files::{self, CANNOT_READ, CANNOT_SAVE, EXTENSION, error_format, quick_save_path, subfolder};
use windows::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::disks;
use crate::emu_window::{self, Emu};
use crate::file_dialogs::{self, Folder, SNAPSHOTS};
use crate::renderer::{THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH};
use crate::strings::localized;
use crate::{settings_window, show_alerts};

// ---- The thumbnail -------------------------------------------------------------------

/// BGRA pixels as a PNG, with WIC.
fn encode_png(bgra: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = SHCreateMemStream(None)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        let mut options = None;
        encoder.CreateNewFrame(&mut frame, &mut options).ok()?;
        let frame = frame?;
        frame.Initialize(options.as_ref()).ok()?;
        frame.SetSize(width, height).ok()?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format).ok()?;

        if format != GUID_WICPixelFormat24bppBGR {
            return None;
        }

        let bgr: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        frame.WritePixels(height, width * 3, &bgr).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;

        let mut size = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size)).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut png = vec![0u8; size as usize];
        let mut read = 0u32;
        stream.Read(png.as_mut_ptr().cast(), size as u32, Some(&mut read)).ok().ok()?;
        png.truncate(read as usize);
        Some(png)
    }
}

/// The screen as the window shows it, as a PNG for a snapshot's thumbnail.
fn thumbnail_png(emu: &mut Emu) -> Option<Vec<u8>> {
    let pixels = emu.thumbnail()?;
    encode_png(&pixels, THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT)
}

// ---- Saving and restoring --------------------------------------------------------------

/// The machine as a snapshot file, with the picture the window shows.
fn snapshot_data(emu: &mut Emu) -> Option<Vec<u8>> {
    let png = thumbnail_png(emu);
    emu.with_parts(|m, disks, roms| snapshot_files::data(m, disks, roms, png))
}

/// Restores a snapshot file. The disks are the snapshot's, with their files
/// on this computer if they are still there. Returns what went wrong on the
/// way, or the alert format that says why the file could not be used.
fn restore(emu: &mut Emu, file: &[u8]) -> Result<Vec<Alert>, &'static str> {
    // The pages printed are the app's: they are taken before the snapshot
    // replaces the printer.
    crate::printer_window::collect(emu.machine());
    let restored = emu.with_parts(|m, _, roms| snapshot_files::restore(m, roms, file))?;
    // The key click follows the setting, not the snapshot.
    let alerts = emu.apply_settings();
    emu.with_disks(|disks, m| disks.attach_restored(m, restored.names, restored.paths));
    emu.machine_restored();
    crate::printer_window::machine_restored();
    Ok(alerts)
}

/// Opens a snapshot file (`file`, read from `path`), after asking about each
/// changed disk, since the snapshot brings disks of its own. True once the
/// snapshot is in.
fn open(owner: HWND, file: Option<Vec<u8>>, path: &Path) -> bool {
    let Some(file) = file else {
        show_alerts(owner, vec![Alert::new(CANNOT_READ, path)]);
        return false;
    };

    // A file that is not a snapshot is reported before anything is asked.
    if let Err(error) = juku::snapshot::section(&file, b"meta") {
        show_alerts(owner, vec![Alert::new(error_format(error), path)]);
        return false;
    }

    if !disks::may_remove_all(owner) {
        return false;
    }

    let alerts = match emu_window::with_emu(|emu| restore(emu, &file)) {
        Some(Ok(alerts)) => alerts,
        Some(Err(format)) => {
            show_alerts(owner, vec![Alert::new(format, path)]);
            return false;
        }
        None => return false,
    };

    settings_window::refresh();
    show_alerts(owner, alerts);
    true
}

/// Opens the snapshot at `path`: from Explorer, a drop, or the dialog.
/// A debugger's launch asks for the snapshot (spec §12.7): it is opened as
/// one from Explorer is, but not added to the jump list. True if it opened.
pub fn open_for_debugger(owner: HWND, path: &Path) -> bool {
    open(owner, std::fs::read(path).ok(), path)
}

pub fn open_path(owner: HWND, path: &Path) {
    if open(owner, std::fs::read(path).ok(), path) {
        platform::current().add_to_recent_files(path);
    }
}

/// Machine → Open Snapshot… (Alt+O).
pub fn choose_and_open(owner: HWND) {
    let folder = subfolder("Snapshots");

    if let Some(path) = file_dialogs::open_file(owner, "Open Snapshot…", &SNAPSHOTS, folder.as_deref().map(Folder::Default)) {
        open_path(owner, &path);
    }
}

/// Machine → Save Snapshot… (Alt+Shift+S). The snapshot is taken when the
/// item is chosen, not when the dialog closes, and the machine is paused
/// while the dialog is open, so that it goes on from the moment saved; a
/// machine paused already stays paused.
pub fn save(owner: HWND) {
    let Some((was_paused, data)) = emu_window::with_emu(|emu| {
        let was_paused = emu.paused();

        if !was_paused {
            emu.set_paused(true);
        }

        (was_paused, snapshot_data(emu))
    }) else {
        return;
    };
    let resume = || {
        if !was_paused {
            emu_window::with_emu(|emu| emu.set_paused(false));
        }
    };
    let Some(data) = data else {
        resume();
        return;
    };

    let path = choose_save_path(owner, unsafe { GetLocalTime() });
    resume();

    if let Some(path) = path {
        write_snapshot(owner, &path, &data);
    }
}

/// Machine → Save Quick Save As…: the Quick Save file copied to a snapshot
/// file of its own, offered with the time it was saved in its name.
pub fn save_quick_save_as(owner: HWND) {
    let Some(source) = quick_save_path() else {
        return;
    };

    let Ok(data) = std::fs::read(&source) else {
        show_alerts(owner, vec![Alert::new(CANNOT_READ, &source)]);
        return;
    };

    if let Some(path) = choose_save_path(owner, modified_local_time(&source)) {
        write_snapshot(owner, &path, &data);
    }
}

/// The save dialog for a snapshot taken at `t`, which it offers as
/// `Juku <date time>`. It opens in `Snapshots` the first time, then in the
/// folder used last.
fn choose_save_path(owner: HWND, t: SYSTEMTIME) -> Option<PathBuf> {
    let stamp = format!("{:04}-{:02}-{:02} {:02}.{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
    let name = localized("Juku %@").replace("%@", &stamp);
    let folder = subfolder("Snapshots");
    file_dialogs::save_file(owner, "Save Snapshot…", &SNAPSHOTS, EXTENSION, folder.as_deref().map(Folder::Default), &name)
}

fn write_snapshot(owner: HWND, path: &Path, data: &[u8]) {
    if platform::current().write_atomically(path, data).is_ok() {
        platform::current().add_to_recent_files(path);
    } else {
        show_alerts(owner, vec![Alert::new(CANNOT_SAVE, path)]);
    }
}

/// The local time `path` was last written, or now if it cannot be had.
fn modified_local_time(path: &Path) -> SYSTEMTIME {
    use std::os::windows::fs::MetadataExt;

    let now = unsafe { GetLocalTime() };
    let Ok(written) = std::fs::metadata(path).map(|m| m.last_write_time()) else {
        return now;
    };
    let file_time = FILETIME { dwLowDateTime: written as u32, dwHighDateTime: (written >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());

    unsafe {
        if FileTimeToSystemTime(&file_time, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() {
            local
        } else {
            now
        }
    }
}

/// Machine → Quick Save (Alt+S).
pub fn quick_save(owner: HWND) {
    let Some(data) = emu_window::with_emu(snapshot_data) else {
        return;
    };

    let path = quick_save_path();

    match (data, &path) {
        (Some(data), Some(path)) if platform::current().write_atomically(path, &data).is_ok() => {
            emu_window::with_emu(|emu| emu.show_note(localized("Snapshot Saved")));
        }
        _ => show_alerts(owner, vec![Alert::new(CANNOT_SAVE, path.as_deref().unwrap_or(Path::new("Quick Save.jukusnap")))]),
    }
}

/// Machine → Quick Load (Alt+L), disabled until there is a Quick Save file.
pub fn quick_load(owner: HWND) {
    let Some(path) = quick_save_path() else {
        return;
    };

    if open(owner, std::fs::read(&path).ok(), &path) {
        emu_window::with_emu(|emu| emu.show_note(localized("Snapshot Loaded")));
    }
}
