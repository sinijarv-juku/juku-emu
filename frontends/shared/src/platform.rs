//! What this crate asks of the system, for each front-end to give
//! (`Platform`, in its own platform.rs), and a file remembered across
//! launches (`FileRef`), which is built on it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The system, as a front-end gives it.
pub trait Platform: Sync {
    /// The app's version, as it shows it.
    fn version(&self) -> &'static str;

    /// Settings → Appearance's title for the system's own setting, a string
    /// key.
    fn system_appearance(&self) -> &'static str;

    /// Writes a line to the app's log.
    fn log(&self, line: &str);

    /// The app's folder for profiles, ROMs and the quick snapshot, created if
    /// it is not there; None if it cannot be.
    fn data_folder(&self) -> Option<PathBuf>;

    /// `Juku.ini`, its folder created if it is not there; None if it cannot
    /// be, and the settings then last until the app quits.
    fn settings_file(&self) -> Option<PathBuf>;

    /// Writes `data` to a new file that then replaces the one at `path`, so a
    /// crash leaves the old one whole.
    fn write_atomically(&self, path: &Path, data: &[u8]) -> io::Result<()>;

    /// Puts `path` in the system's list of recent files.
    fn add_to_recent_files(&self, path: &Path);

    /// True if `a` and `b` are the same file, whatever paths name them.
    fn same_file(&self, a: &Path, b: &Path) -> bool;

    /// An identity by which `find_file` finds the file at `path` after it has
    /// moved, as Juku.ini stores it: one line. None if the system has none.
    fn file_id(&self, _path: &Path) -> Option<String> {
        None
    }

    /// Where the file with the identity `id`, once at `path`, is now.
    fn find_file(&self, _path: &Path, _id: &str) -> Option<PathBuf> {
        None
    }

    /// The time now in UTC, ISO 8601: `2026-01-31T12:00:00Z`.
    fn utc_now(&self) -> String;

    /// The tag of a snapshot's section with the files on this computer. Each
    /// system has its own, since each has its own `cipher`.
    fn sealed_section(&self) -> [u8; 4];

    /// Random bytes for keys and IVs; false if there are none.
    fn random(&self, bytes: &mut [u8]) -> bool;

    fn hmac_sha256(&self, key: &[u8], data: &[u8]) -> Option<[u8; 32]>;

    /// Encrypts `input`, or decrypts it, with a key of 32 bytes and an IV of
    /// 16.
    fn cipher(&self, key: &[u8], iv: &[u8], input: &[u8], encrypt: bool) -> Option<Vec<u8>>;
}

static PLATFORM: OnceLock<&'static dyn Platform> = OnceLock::new();

/// Sets the system for the whole program, once, first thing in `main`.
pub fn install(platform: &'static dyn Platform) {
    let _ = PLATFORM.set(platform);
}

/// The system that `install` set.
pub fn current() -> &'static dyn Platform {
    *PLATFORM.get().expect("platform::install comes first")
}

/// A file remembered across launches, by its path and, where the system has
/// one, its identity (`Platform::file_id`). The path is tried first: saving a
/// disk replaces its image file with a new one, which has a new identity (the
/// drives are saved again afterwards).
#[derive(Clone)]
pub struct FileRef {
    pub path: PathBuf,
    id: Option<String>,
}

impl FileRef {
    pub fn new(path: &Path) -> FileRef {
        FileRef { path: path.to_path_buf(), id: current().file_id(path) }
    }

    /// The same file, found at `path`.
    pub fn at(self, path: PathBuf) -> FileRef {
        FileRef { path, ..self }
    }

    /// The entries `<key>` (the path) and `<key>.FileID` of a section.
    pub fn to_entries(&self, key: &str) -> Vec<(String, String)> {
        let mut entries = vec![(key.to_string(), self.path.display().to_string())];

        if let Some(id) = &self.id {
            entries.push((format!("{key}.FileID"), id.clone()));
        }

        entries
    }

    pub fn from_entries(entries: &[(String, String)], key: &str) -> Option<FileRef> {
        let value = |k: &str| entries.iter().find(|(name, _)| name == k).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
        let path = PathBuf::from(value(key)?);
        Some(FileRef { path, id: value(&format!("{key}.FileID")).map(str::to_string) })
    }

    /// Where the file is now: at its path, or else where the system finds it
    /// by its identity. None if it has gone.
    pub fn resolve(&self) -> Option<PathBuf> {
        if self.path.is_file() {
            return Some(self.path.clone());
        }

        current().find_file(&self.path, self.id.as_deref()?).filter(|p| p.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_file_that_moved_is_found_by_its_id() {
        let folder = Folder::new("fileref");
        let (old, new) = (folder.join("old.juk"), folder.join("new.juk"));
        std::fs::write(&old, "disk").unwrap();
        let entries = FileRef::new(&old).to_entries("A");
        assert_eq!(entries, [("A".to_string(), old.display().to_string()), ("A.FileID".to_string(), "4".to_string())]);

        std::fs::rename(&old, &new).unwrap();
        assert_eq!(FileRef::from_entries(&entries, "A").unwrap().resolve(), Some(new.clone()));
        // Without an identity there is only the path.
        assert_eq!(FileRef::from_entries(&entries[..1], "A").unwrap().resolve(), None);

        std::fs::remove_file(&new).unwrap();
        assert_eq!(FileRef::from_entries(&entries, "A").unwrap().resolve(), None);
        assert!(FileRef::from_entries(&entries, "B").is_none());
    }
}
