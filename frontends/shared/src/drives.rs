//! The disks in the two drives (frontends/macos/src/Disks.m, spec §6.3,
//! §11.4), for the front-ends in Rust. A disk lives in memory, in the core:
//! its file is read when it goes in and written only when the user saves it.
//! What goes wrong comes back as an `Alert`; the front-end's `disks.rs` shows
//! it, and asks the user.

use std::path::{Path, PathBuf};

use juku::Machine;
use juku::floppy::Disk;

use crate::platform::{self, FileRef};
use crate::recent_disks;
use crate::settings::{self, SECTION_DRIVES};
use crate::strings::localized;

pub const DRIVES: usize = 2;

/// Something to tell the user about a file: a format from the strings, with
/// `%@` for the file's name.
#[derive(Debug)]
pub struct Alert {
    format: &'static str,
    name: String,
}

impl Alert {
    pub fn new(format: &'static str, path: &Path) -> Alert {
        Alert { format, name: file_name(path) }
    }

    /// An alert naming something other than a file: `%@` becomes `name`.
    pub fn named(format: &'static str, name: &str) -> Alert {
        Alert { format, name: name.to_string() }
    }

    pub fn message(&self) -> String {
        localized(self.format).replace("%@", &self.name)
    }
}

const CANNOT_READ: &str = "The disk image “%@” could not be read.";
const NOT_A_DISK: &str = "“%@” is not a Juku disk image (800 KB or 400 KB expected).";
const CANNOT_SAVE: &str = "Changes to “%@” could not be saved.";

/// The key of a drive's entries in the Drives section: A or B.
fn drive_key(drive: usize) -> &'static str {
    ["A", "B"][drive]
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The image in `path`, if it is one the drives take. The size is checked
/// before the file is read: an `.img` may be the image of a whole hard disk.
pub fn read_image(path: &Path) -> Result<Vec<u8>, Alert> {
    let size = std::fs::metadata(path).map_err(|_| Alert::new(CANNOT_READ, path))?.len();

    if !usize::try_from(size).is_ok_and(Disk::size_ok) {
        return Err(Alert::new(NOT_A_DISK, path));
    }

    let data = std::fs::read(path).map_err(|_| Alert::new(CANNOT_READ, path))?;
    if Disk::size_ok(data.len()) { Ok(data) } else { Err(Alert::new(NOT_A_DISK, path)) }
}

#[derive(Default)]
pub struct DiskDrives {
    paths: [Option<PathBuf>; DRIVES],
    names: [Option<String>; DRIVES], // for a disk without a file
    not_saved: [bool; DRIVES],       // a new disk or one from a snapshot, until it is saved
}

impl DiskDrives {
    pub fn new() -> DiskDrives {
        DiskDrives::default()
    }

    pub fn has_disk(m: &Machine, drive: usize) -> bool {
        m.disk(drive).is_some()
    }

    /// True if the running program has written to the disk since it was
    /// put in, saved or restored.
    pub fn changed(m: &Machine, drive: usize) -> bool {
        m.disk(drive).is_some_and(|d| d.dirty())
    }

    pub fn is_write_protected(m: &Machine, drive: usize) -> bool {
        m.disk(drive).is_some_and(|d| d.write_protect())
    }

    /// The disk's file; None for an empty drive or a disk from a snapshot
    /// whose file is not on this computer.
    pub fn path(&self, drive: usize) -> Option<&Path> {
        self.paths[drive].as_deref()
    }

    /// The disk's name: its file's, the one a snapshot gave it, or Disk A.juk.
    pub fn name(&self, drive: usize) -> String {
        match (&self.paths[drive], &self.names[drive]) {
            (Some(path), _) => file_name(path),
            (None, Some(name)) => name.clone(),
            (None, None) => localized("Disk %@.juk").replace("%@", drive_key(drive)),
        }
    }

    /// The disk's name for the Disks menu, in square brackets for a disk
    /// that is not saved to a file, with a dot for one the running program
    /// has written to. None for an empty drive.
    pub fn label(&self, m: &Machine, drive: usize) -> Option<String> {
        let name = self.name(drive);
        let name = if self.not_saved[drive] { format!("[{name}]") } else { name };
        let edited = if Self::changed(m, drive) { " •" } else { "" };
        Self::has_disk(m, drive).then(|| format!("{name}{edited}"))
    }

    /// The status line at the top of the drive's submenu: Not saved to a
    /// file, for a new disk or one from a snapshot, and Edited, for one the
    /// running program has written to. None when neither is so.
    pub fn status(&self, m: &Machine, drive: usize) -> Option<String> {
        let parts: Vec<&str> = [(self.not_saved[drive], "Not saved to a file"), (Self::changed(m, drive), "Edited")]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, key)| localized(key))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Puts `data`, read from `path`, in the drive in place of the disk there.
    fn put(&mut self, m: &mut Machine, path: &Path, data: Vec<u8>, drive: usize, write_protect: bool) {
        if m.insert_disk(drive, data, write_protect).is_ok() {
            self.paths[drive] = Some(path.to_path_buf());
            self.names[drive] = None;
            self.not_saved[drive] = false;
        }
    }

    pub fn insert(&mut self, m: &mut Machine, path: &Path, data: Vec<u8>, drive: usize) {
        self.put(m, path, data, drive, false);
        recent_disks::note(path);
        self.save_drives(m);
    }

    /// A formatted, empty disk without a file, in place of the disk there.
    pub fn insert_blank(&mut self, m: &mut Machine, drive: usize) {
        m.insert_blank_disk(drive);
        self.paths[drive] = None;
        self.names[drive] = Some(localized("Untitled.juk").to_string());
        self.not_saved[drive] = true;
        self.save_drives(m);
    }

    pub fn eject(&mut self, m: &mut Machine, drive: usize) {
        m.eject_disk(drive);
        self.paths[drive] = None;
        self.names[drive] = None;
        self.not_saved[drive] = false;
        self.save_drives(m);
    }

    /// Swap Disks: the disks change drives, each with its file, its name
    /// and its changes, which stay in memory: nothing is asked or saved.
    pub fn swap(&mut self, m: &mut Machine) {
        m.swap_disks();
        self.paths.swap(0, 1);
        self.names.swap(0, 1);
        self.not_saved.swap(0, 1);
        self.save_drives(m);
    }

    /// Writes the disk to `path`, which becomes its file.
    pub fn save(&mut self, m: &mut Machine, drive: usize, path: &Path) -> Result<(), Alert> {
        let Some(disk) = m.disk_mut(drive) else {
            return Ok(());
        };

        platform::current().write_atomically(path, disk.data()).map_err(|_| Alert::new(CANNOT_SAVE, path))?;
        disk.clear_dirty();
        self.paths[drive] = Some(path.to_path_buf());
        self.names[drive] = None;
        self.not_saved[drive] = false;
        recent_disks::note(path);
        // The new file has a new ID.
        self.save_drives(m);
        Ok(())
    }

    pub fn toggle_write_protect(&mut self, m: &mut Machine, drive: usize) {
        if let Some(disk) = m.disk_mut(drive) {
            disk.set_write_protect(!disk.write_protect());
        }

        self.save_drives(m);
    }

    /// The files in the drives and their Write Protect go to the Drives
    /// section, so the next launch starts with them (spec §6.3).
    pub fn save_drives(&self, m: &Machine) {
        let mut entries = Vec::new();

        for (drive, path) in self.paths.iter().enumerate() {
            if let Some(path) = path {
                let key = drive_key(drive);
                entries.extend(FileRef::new(path).to_entries(key));
                entries.push((format!("{key}.WriteProtected"), (Self::is_write_protected(m, drive) as u8).to_string()));
            }
        }

        settings::set_section(SECTION_DRIVES, entries);
    }

    /// After a snapshot is restored, which brings its own disks (Disks.m,
    /// attachRestoredDisks): per drive, `names` holds the snapshot's name
    /// for the disk and `paths` the path of its file on this computer. A
    /// path with no file at it is left out.
    pub fn attach_restored(&mut self, m: &Machine, names: [Option<String>; DRIVES], paths: [Option<String>; DRIVES]) {
        for (drive, (name, path)) in names.into_iter().zip(paths).enumerate() {
            let disk = Self::has_disk(m, drive);
            self.paths[drive] = path.map(PathBuf::from).filter(|p| disk && p.is_file());
            self.names[drive] = name.filter(|_| disk);
            self.not_saved[drive] = disk;
        }

        self.save_drives(m);
    }

    /// Called at launch, before the machine runs, so it boots from the disk
    /// in A:. An image that has gone or no longer loads is reported, and its
    /// drive is left empty.
    pub fn restore_drives(&mut self, m: &mut Machine) -> Vec<Alert> {
        let entries = settings::section(SECTION_DRIVES);
        let mut alerts = Vec::new();

        for drive in 0..DRIVES {
            let key = drive_key(drive);
            let Some(saved) = FileRef::from_entries(&entries, key) else {
                continue;
            };
            let protect = settings::get(SECTION_DRIVES, &format!("{key}.WriteProtected")).is_some_and(|v| v == "1");

            match saved.resolve() {
                Some(path) => match read_image(&path) {
                    Ok(data) => self.put(m, &path, data, drive, protect),
                    Err(alert) => alerts.push(alert),
                },
                None => alerts.push(Alert::new(CANNOT_READ, &saved.path)),
            }
        }

        self.save_drives(m);
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, machine};

    #[test]
    fn a_new_disk_takes_the_name_of_the_file_it_is_saved_to() {
        let folder = Folder::new("save");
        let path = folder.join("my_disk.juk");
        let (mut m, mut disks) = (machine(), DiskDrives::new());
        assert_eq!((disks.label(&m, 0), disks.status(&m, 0)), (None, None));

        disks.insert_blank(&mut m, 0);
        assert_eq!(disks.label(&m, 0).as_deref(), Some("[Untitled.juk]"));
        assert_eq!(disks.status(&m, 0).as_deref(), Some("Not saved to a file"));

        disks.save(&mut m, 0, &path).unwrap();
        assert_eq!((disks.label(&m, 0).as_deref(), disks.status(&m, 0)), (Some("my_disk.juk"), None));
        assert_eq!(read_image(&path).unwrap(), m.disk(0).unwrap().data());

        disks.swap(&mut m);
        assert_eq!((disks.label(&m, 0), disks.label(&m, 1).as_deref()), (None, Some("my_disk.juk")));

        // The next launch has the disk in B: again.
        disks.toggle_write_protect(&mut m, 1);
        folder.relaunch(|| {
            let (mut m, mut disks) = (machine(), DiskDrives::new());
            assert!(disks.restore_drives(&mut m).is_empty());
            assert_eq!((disks.path(0), disks.path(1)), (None, Some(path.as_path())));
            assert!(DiskDrives::is_write_protected(&m, 1));
        });
    }

    #[test]
    fn a_save_that_fails_leaves_the_disk_as_it_was() {
        let folder = Folder::new("fail");
        let (mut m, mut disks) = (machine(), DiskDrives::new());
        disks.insert_blank(&mut m, 1);
        assert!(disks.save(&mut m, 1, &folder.join("none/disk.juk")).is_err());
        assert_eq!(disks.label(&m, 1).as_deref(), Some("[Untitled.juk]"));
    }

    #[test]
    fn only_images_of_a_disks_size_are_read() {
        let folder = Folder::new("read");
        let path = folder.join("small.img");
        std::fs::write(&path, [0; 1000]).unwrap();
        assert_eq!(read_image(&path).unwrap_err().message(), "“small.img” is not a Juku disk image (800 KB or 400 KB expected).");
        assert_eq!(read_image(&folder.join("gone.juk")).unwrap_err().message(), "The disk image “gone.juk” could not be read.");
    }
}
