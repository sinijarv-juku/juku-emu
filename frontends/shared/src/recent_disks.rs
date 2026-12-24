//! Disk images inserted lately, newest first (frontends/macos/src/RecentDisks.m,
//! spec §6.2, §11.4), for the front-ends in Rust. The system's own list of
//! recent files is `Platform`'s, and `FileRef` finds a file again.

use std::path::{Path, PathBuf};

use crate::platform::{self, FileRef};
use crate::settings::{self, SECTION_RECENT_DISKS};

/// Longest list in Disks → Recent Images.
const MAX_RECENT_DISKS: usize = 10;

/// The stored list, as references, newest first.
fn stored() -> Vec<FileRef> {
    let entries = settings::section(SECTION_RECENT_DISKS);
    (1..=MAX_RECENT_DISKS).filter_map(|n| FileRef::from_entries(&entries, &n.to_string())).collect()
}

fn store(list: &[FileRef]) {
    let entries = list.iter().enumerate().flat_map(|(n, r)| r.to_entries(&(n + 1).to_string())).collect();
    settings::set_section(SECTION_RECENT_DISKS, entries);
}

/// Puts `path` at the top of the list, and on the system's.
pub fn note(path: &Path) {
    let mut list = vec![FileRef::new(path)];

    for old in stored() {
        if let Some(found) = old.resolve()
            && !platform::current().same_file(&found, path)
            && list.len() < MAX_RECENT_DISKS
        {
            list.push(old.at(found));
        }
    }

    store(&list);
    platform::current().add_to_recent_files(path);
}

/// Empties the list. The system's is left alone: Windows can clear only
/// every app's recent documents at once.
pub fn clear() {
    store(&[]);
}

/// The images in the list that can still be found, newest first.
pub fn images() -> Vec<PathBuf> {
    stored().iter().filter_map(FileRef::resolve).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, recent_files};

    #[test]
    fn the_newest_comes_first_and_only_once() {
        let folder = Folder::new("recent");
        let disk = |n: usize| folder.join(&format!("{n}.juk"));

        for n in 0..12 {
            std::fs::write(disk(n), vec![0; n + 1]).unwrap();
            note(&disk(n));
        }

        assert_eq!(images(), (2..12).rev().map(disk).collect::<Vec<_>>());
        note(&disk(5));
        assert_eq!(images()[..3], [disk(5), disk(11), disk(10)]);
        assert_eq!((images().len(), recent_files().len()), (10, 13));

        // One that has gone is left out, one that was renamed is not.
        std::fs::remove_file(disk(11)).unwrap();
        std::fs::rename(disk(10), folder.join("renamed.juk")).unwrap();
        assert_eq!(folder.relaunch(images)[..3], [disk(5), folder.join("renamed.juk"), disk(9)]);

        clear();
        assert!(images().is_empty());
    }
}
