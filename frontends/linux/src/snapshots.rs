//! Snapshots (frontends/macos/src/Snapshots.m and the snapshot half of
//! Main.m, spec §6.8, §13): the Machine menu's commands, their dialogs and
//! the thumbnail. What the files hold is frontends/shared/src/snapshot_files.rs's.

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use juku_frontend::drives::Alert;
use juku_frontend::platform;
use juku_frontend::snapshot_files::{self, CANNOT_READ, CANNOT_SAVE, EXTENSION, error_format, quick_save_path, subfolder};

use crate::App;
use crate::dialogs::{Filter, file_dialog, open_file, save_file, show_alert};
use crate::disks::{self, with_extension};
use crate::renderer::{THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH};
use crate::strings::localized;

const SNAPSHOTS: Filter = ("Juku Snapshots", &[EXTENSION]);

/// The screen as the window shows it, as a PNG.
fn thumbnail_png(app: &App) -> Option<Vec<u8>> {
    app.area.make_current();
    let pixels = app.emu.borrow_mut().thumbnail()?;
    let (width, height) = (THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
    let texture = gdk::MemoryTexture::new(width, height, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(pixels), width as usize * 4);
    Some(texture.save_to_png_bytes().to_vec())
}

/// Writes the picture that the snapshot at `path` holds to `png`, at most
/// `size` pixels wide and high: the file manager's thumbnail of the file.
pub fn write_thumbnail(path: &Path, png: &Path, size: i32) -> Option<()> {
    let file = std::fs::read(path).ok()?;
    let picture = gdk::Texture::from_bytes(&glib::Bytes::from(juku::snapshot::thumbnail(&file)?)).ok()?;
    let (width, height) = (picture.width(), picture.height());
    let mut pixels = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).ok()?;
    let stride = pixels.stride() as usize;
    picture.download(&mut pixels.data().ok()?, stride);

    let scale = (f64::from(size) / f64::from(width.max(height))).min(1.0);
    let scaled = |length: i32| ((f64::from(length) * scale).round() as i32).max(1);
    let (width, height) = (scaled(width), scaled(height));
    let mut small = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).ok()?;
    {
        let ctx = cairo::Context::new(&small).ok()?;
        ctx.scale(scale, scale);
        ctx.set_source_surface(&pixels, 0.0, 0.0).ok()?;
        ctx.source().set_filter(cairo::Filter::Good);
        ctx.paint().ok()?;
    }

    let stride = small.stride() as usize;
    let data = glib::Bytes::from(&*small.data().ok()?);
    // Cairo's pixels are native 32-bit words, alpha first.
    gdk::MemoryTexture::new(width, height, gdk::MemoryFormat::B8g8r8a8Premultiplied, &data, stride).save_to_png(png).ok()
}

/// The machine as a snapshot file, with the picture the window shows.
fn snapshot_data(app: &App) -> Option<Vec<u8>> {
    let png = thumbnail_png(app);
    let emu = &mut *app.emu.borrow_mut();
    snapshot_files::data(&mut emu.machine, &emu.disks, &emu.roms, png)
}

/// Restores a snapshot file. The disks are the snapshot's, with their files
/// on this computer if they are still there. The error is the alert format
/// that says why the file could not be used.
fn restore(app: &App, file: &[u8]) -> Result<(), &'static str> {
    // The pages printed are the app's: they are taken before the snapshot
    // replaces the printer.
    app.collect_pages();
    let restored = {
        let emu = &mut *app.emu.borrow_mut();
        snapshot_files::restore(&mut emu.machine, &mut emu.roms, file)?
    };

    // The key click follows the setting, not the snapshot.
    app.settings_changed();
    app.with_disks(|disks, m| disks.attach_restored(m, restored.names, restored.paths));
    app.emu.borrow_mut().machine_restored();

    if let Some(window) = app.printer_window.get() {
        window.machine_restored();
    }

    Ok(())
}

/// Opens the snapshot file at `path`, after asking about each changed disk,
/// since the snapshot brings disks of its own. True once the snapshot is in.
async fn open(app: &App, path: &Path) -> bool {
    let Ok(file) = std::fs::read(path) else {
        show_alert(app, Alert::new(CANNOT_READ, path)).await;
        return false;
    };

    // A file that is not a snapshot is reported before anything is asked.
    if let Err(error) = juku::snapshot::section(&file, b"meta") {
        show_alert(app, Alert::new(error_format(error), path)).await;
        return false;
    }

    if !disks::may_remove_all(app).await {
        return false;
    }

    if let Err(format) = restore(app, &file) {
        show_alert(app, Alert::new(format, path)).await;
        return false;
    }

    true
}

/// Opens the snapshot at `path`: from the file manager, a drop or the dialog.
pub async fn open_path(app: &App, path: &Path) {
    if open(app, path).await {
        platform::current().add_to_recent_files(path);
    }
}

/// A debugger's launch asks for the snapshot (spec §12.7): it is opened as
/// one from the file manager is, but not added to the recent files. True if
/// it opened.
pub async fn open_for_debugger(app: &App, path: &Path) -> bool {
    open(app, path).await
}

/// Machine → Open Snapshot… (Alt+O).
pub async fn choose_and_open(app: &App) {
    let dialog = file_dialog("Open Snapshot…", SNAPSHOTS);
    open_in_snapshots(&dialog);

    if let Some(path) = open_file(app, &dialog).await {
        open_path(app, &path).await;
    }
}

/// Machine → Save Snapshot… (Alt+Shift+S). The snapshot is taken when the
/// item is chosen, not when the dialog closes, and the machine is paused
/// while the dialog is open, so that it goes on from the moment saved; a
/// machine paused already stays paused.
pub async fn save(app: &App) {
    let Some(data) = snapshot_data(app) else {
        return;
    };
    let was_paused = app.emu.borrow().paused();
    app.emu.borrow_mut().set_paused(true);
    let path = choose_save_path(app, glib::DateTime::now_local().ok()).await;
    app.emu.borrow_mut().set_paused(was_paused);

    if let Some(path) = path {
        write_snapshot(app, &path, &data).await;
    }
}

/// Machine → Save Quick Save As…: the Quick Save file copied to a snapshot
/// file of its own, offered with the time it was saved in its name.
pub async fn save_quick_save_as(app: &App) {
    let Some(source) = quick_save_path() else {
        return;
    };

    let Ok(data) = std::fs::read(&source) else {
        show_alert(app, Alert::new(CANNOT_READ, &source)).await;
        return;
    };

    let saved = std::fs::metadata(&source).and_then(|m| m.modified()).ok();
    let seconds = saved.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    let time = seconds.and_then(|s| glib::DateTime::from_unix_local(s).ok()).or_else(|| glib::DateTime::now_local().ok());

    if let Some(path) = choose_save_path(app, time).await {
        write_snapshot(app, &path, &data).await;
    }
}

/// Opens the dialog in the app's `Snapshots` folder.
fn open_in_snapshots(dialog: &gtk::FileDialog) {
    if let Some(folder) = subfolder("Snapshots") {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
}

/// The save dialog for a snapshot taken at `time`, which it offers as
/// `Juku <date time>`.
async fn choose_save_path(app: &App, time: Option<glib::DateTime>) -> Option<PathBuf> {
    let stamp = time.and_then(|t| t.format("%Y-%m-%d %H.%M").ok()).unwrap_or_default();
    let dialog = file_dialog("Save Snapshot…", SNAPSHOTS);
    dialog.set_initial_name(Some(&format!("{}.{EXTENSION}", localized("Juku %@").replace("%@", &stamp))));
    open_in_snapshots(&dialog);
    Some(with_extension(save_file(app, &dialog).await?, SNAPSHOTS.1))
}

async fn write_snapshot(app: &App, path: &Path, data: &[u8]) {
    if platform::current().write_atomically(path, data).is_ok() {
        platform::current().add_to_recent_files(path);
    } else {
        show_alert(app, Alert::new(CANNOT_SAVE, path)).await;
    }
}

/// Machine → Quick Save (Alt+S).
pub async fn quick_save(app: &App) {
    let Some(path) = quick_save_path() else {
        return;
    };

    if snapshot_data(app).is_some_and(|data| platform::current().write_atomically(&path, &data).is_ok()) {
        app.emu.borrow_mut().show_note(localized("Snapshot Saved"));
        app.menus.set_stale(); // Quick Load
    } else {
        show_alert(app, Alert::new(CANNOT_SAVE, &path)).await;
    }
}

/// Machine → Quick Load (Alt+L), disabled until there is a Quick Save file.
pub async fn quick_load(app: &App) {
    if let Some(path) = quick_save_path()
        && open(app, &path).await
    {
        app.emu.borrow_mut().show_note(localized("Snapshot Loaded"));
    }
}
