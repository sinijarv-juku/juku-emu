//! The files the build makes. A file is written only when it changes, since
//! writing one that is the same wears the disk and fills backups: a build
//! with nothing changed writes nothing.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::{env, fs, io};

use crate::Result;

/// Where `make` keeps its records.
pub const RECORDS: &str = "target/made";

fn at(path: &Path) -> impl Fn(io::Error) -> String {
    move |e| format!("{}: {e}", path.display())
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    fs::read(&path).map_err(at(path.as_ref()))
}

pub fn read_text(path: impl AsRef<Path>) -> Result<String> {
    fs::read_to_string(&path).map_err(at(path.as_ref()))
}

/// Writes `data`, unless the file has it already.
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> Result<()> {
    let (path, data) = (path.as_ref(), data.as_ref());
    if fs::read(path).is_ok_and(|old| old == data) {
        return Ok(());
    }
    make_folder_of(path)?;
    fs::write(path, data).map_err(at(path))
}

/// Makes `to` a hard link to `from`, unless it is one. An editor that saves
/// by replacing the file makes `from` another file.
pub fn link(from: &Path, to: &Path) -> Result<()> {
    if same_file(from, to) {
        return Ok(());
    }
    make_folder_of(to)?;
    remove(to)?;
    fs::hard_link(from, to).map_err(at(from))
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |path| fs::metadata(path).map(|m| (m.dev(), m.ino())).ok();
    id(a).is_some() && id(a) == id(b)
}

/// Only the Mac app has links.
#[cfg(not(unix))]
fn same_file(_: &Path, _: &Path) -> bool {
    false
}

pub fn copy(from: &Path, to: &Path) -> Result<()> {
    make_folder_of(to)?;
    fs::copy(from, to).map(|_| ()).map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
}

/// Removes a file, or a folder and what is in it, if it is there.
pub fn remove(path: &Path) -> Result<()> {
    let removed = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match removed {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(at(path)(e)),
        _ => Ok(()),
    }
}

fn make_folder_of(path: &Path) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(folder).map_err(at(folder))
}

/// The files in a folder and in those in it, in order.
pub fn all_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(at(folder))? {
        let entry = entry.map_err(at(folder))?;
        if entry.file_type().map_err(at(folder))?.is_dir() {
            files.extend(all_files(&entry.path())?);
        } else {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// `all_files`, but for the hidden ones: a Mac leaves a .DS_Store.
pub fn sources(folder: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
    let mut files = all_files(folder.as_ref())?;
    files.retain(|path| !path.file_name().unwrap_or_default().to_string_lossy().starts_with('.'));
    Ok(files)
}

/// Calls `build` to make the files `outputs` from the files `inputs`, unless
/// neither have changed since it last did, nor `how`, which says what else
/// they depend on, such as the compiler's flags. A change of this program
/// makes everything anew. `name` is the record's: what the files were,
/// by their sizes and modification times.
pub fn make(name: &str, how: &str, inputs: &[PathBuf], outputs: &[PathBuf], build: impl FnOnce() -> Result<()>) -> Result<()> {
    let program = env::current_exe().map_err(|e| e.to_string())?;
    let mut before = format!("{how}\n");
    describe(&mut before, &program)?;
    for path in inputs {
        describe(&mut before, path)?;
    }
    let state = || -> Result<String> {
        let mut state = before.clone();
        for path in outputs {
            describe(&mut state, path)?;
        }
        Ok(state)
    };

    let record = Path::new(RECORDS).join(name);
    if fs::read_to_string(&record).is_ok_and(|old| state().is_ok_and(|now| now == old)) {
        return Ok(());
    }
    // None until they are made: `build` may fail.
    remove(&record)?;
    for path in outputs {
        make_folder_of(path)?;
    }
    build()?;
    write(record, state()?)
}

/// Adds a line that tells whether the file has changed.
fn describe(state: &mut String, path: &Path) -> Result<()> {
    let meta = fs::metadata(path).map_err(at(path))?;
    let time = meta.modified().map_err(at(path))?.duration_since(UNIX_EPOCH).unwrap_or_default();
    _ = writeln!(state, "{} {} {}", path.display(), meta.len(), time.as_nanos());
    Ok(())
}

/// A folder that the build fills. It gives each file's path in it, and at
/// the end removes what it did not give: what an earlier build made and this
/// one does not.
pub struct Tree {
    folder: PathBuf,
    kept: BTreeSet<PathBuf>,
}

impl Tree {
    pub fn new(folder: impl Into<PathBuf>) -> Tree {
        Tree { folder: folder.into(), kept: BTreeSet::new() }
    }

    /// The path of a file of the tree, or of a folder to be kept whole.
    pub fn path(&mut self, name: impl AsRef<Path>) -> PathBuf {
        let path = self.folder.join(name);
        self.kept.insert(path.clone());
        path
    }

    /// The files given so far.
    pub fn files(&self) -> Vec<PathBuf> {
        self.kept.iter().cloned().collect()
    }

    pub fn remove_the_rest(&self) -> Result<()> {
        self.clean(&self.folder).map(|_| ())
    }

    /// Whether anything is left in the folder.
    fn clean(&self, folder: &Path) -> Result<bool> {
        let mut left = false;
        for entry in fs::read_dir(folder).map_err(at(folder))? {
            let path = entry.map_err(at(folder))?.path();
            if self.kept.contains(&path) || path.is_dir() && self.clean(&path)? {
                left = true;
            } else {
                remove(&path)?;
            }
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::slice;
    use std::time::Duration;

    fn folder(test: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("juku-xtask-{}-{test}", std::process::id()));
        remove(&folder).unwrap();
        folder
    }

    fn set_time(path: &Path, seconds: u64) {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn makes_what_has_changed() {
        let folder = folder("make");
        let (from, to, record) = (folder.join("from"), folder.join("a/to"), folder.join("record"));
        let made = Cell::new(0);
        let make = |how: &str| {
            // A record outside target/made: `join` takes an absolute path as it is.
            make(record.to_str().unwrap(), how, slice::from_ref(&from), slice::from_ref(&to), || {
                made.set(made.get() + 1);
                fs::copy(&from, &to).map(|_| ()).map_err(at(&from))
            })
        };
        assert!(make("x").is_err(), "no input");
        write(&from, "one").unwrap();
        make("x").unwrap();
        make("x").unwrap();
        assert_eq!(made.get(), 1);
        // The input is another, newer or older; the flags; the output.
        set_time(&from, 1_000_000);
        make("x").unwrap();
        assert_eq!(made.get(), 2);
        make("y").unwrap();
        assert_eq!(made.get(), 3);
        write(&to, "changed").unwrap();
        make("y").unwrap();
        assert_eq!((made.get(), read_text(&to).unwrap()), (4, "one".into()));
        remove(&to).unwrap();
        make("y").unwrap();
        make("y").unwrap();
        assert_eq!(made.get(), 5);
        remove(&folder).unwrap();
    }

    #[test]
    fn writes_what_has_changed() {
        let folder = folder("write");
        let path = folder.join("file");
        write(&path, "one").unwrap();
        set_time(&path, 1_000_000);
        let kept = || fs::metadata(&path).unwrap().modified().unwrap() == UNIX_EPOCH + Duration::from_secs(1_000_000);
        write(&path, "one").unwrap();
        assert!(kept());
        write(&path, "two").unwrap();
        assert!(!kept());
        remove(&folder).unwrap();
    }

    #[test]
    fn a_tree_has_what_was_put_in_it() {
        let folder = folder("tree");
        for name in ["kept", "old", "a/kept", "a/old", "b/old", "whole/x/y"] {
            write(folder.join(name), "").unwrap();
        }
        let mut tree = Tree::new(&folder);
        for name in ["kept", "a/kept", "whole"] {
            tree.path(name);
        }
        tree.remove_the_rest().unwrap();
        let left = all_files(&folder).unwrap();
        assert_eq!(left, ["a/kept", "kept", "whole/x/y"].map(|name| folder.join(name)));
        assert!(!folder.join("b").exists());
        remove(&folder).unwrap();
    }
}
