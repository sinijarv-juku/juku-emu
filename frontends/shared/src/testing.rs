//! The system the tests run on: files are the real ones, in a folder of the
//! test's own, and the rest is made up.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};

use juku::Machine;

use crate::platform::{self, Platform};
use crate::roms::{DEFAULT_SYSTEM_ROM, load_system_rom};

thread_local! {
    /// The app's folder. Each test has a thread of its own, and so its own
    /// folder and settings.
    static FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static RECENT: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static LAST_RANDOM: Cell<u8> = const { Cell::new(0) };
}

struct Fake;

impl Platform for Fake {
    fn version(&self) -> &'static str {
        "1.2.3"
    }

    fn system_appearance(&self) -> &'static str {
        "Same as System"
    }

    fn log(&self, line: &str) {
        eprintln!("{line}");
    }

    fn data_folder(&self) -> Option<PathBuf> {
        FOLDER.with_borrow(Clone::clone)
    }

    fn settings_file(&self) -> Option<PathBuf> {
        self.data_folder().map(|f| f.join("Juku.ini"))
    }

    fn write_atomically(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        std::fs::write(path, data)
    }

    fn add_to_recent_files(&self, path: &Path) {
        RECENT.with_borrow_mut(|r| r.push(path.to_path_buf()));
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        a == b
    }

    /// The file's length, which is enough to tell a test's files apart.
    fn file_id(&self, path: &Path) -> Option<String> {
        std::fs::metadata(path).ok().map(|m| m.len().to_string())
    }

    /// Looks in the folder the file was in.
    fn find_file(&self, path: &Path, id: &str) -> Option<PathBuf> {
        let files = std::fs::read_dir(path.parent()?).ok()?;
        files.filter_map(|f| f.ok().map(|f| f.path())).find(|f| self.file_id(f).as_deref() == Some(id))
    }

    fn utc_now(&self) -> String {
        "2026-01-31T12:00:00Z".to_string()
    }

    fn sealed_section(&self) -> [u8; 4] {
        *b"test"
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        for byte in bytes {
            LAST_RANDOM.set(LAST_RANDOM.get().wrapping_add(41));
            *byte = LAST_RANDOM.get();
        }

        true
    }

    /// No HMAC, but it depends on every byte of the key and the data.
    fn hmac_sha256(&self, key: &[u8], data: &[u8]) -> Option<[u8; 32]> {
        let hash = key.iter().chain(data).fold(0xCBF2_9CE4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        let mut mac = [0; 32];
        mac[..8].copy_from_slice(&hash.to_le_bytes());
        Some(mac)
    }

    fn cipher(&self, key: &[u8], iv: &[u8], input: &[u8], _encrypt: bool) -> Option<Vec<u8>> {
        Some(input.iter().enumerate().map(|(i, b)| b ^ key[i % key.len()] ^ iv[i % iv.len()]).collect())
    }
}

/// A folder of the test's own, which goes with it. It holds the app's folder,
/// `app`.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("juku-{name}-{}", std::process::id()));
        std::fs::create_dir_all(path.join("app")).unwrap();
        platform::install(&Fake);
        FOLDER.set(Some(path.join("app")));
        Folder(path)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Runs `f` as the next launch of the app: the settings are read from
    /// their file again.
    pub fn relaunch<T: Send>(&self, f: impl FnOnce() -> T + Send) -> T {
        let app = self.join("app");
        std::thread::scope(|scope| {
            let launch = scope.spawn(move || {
                FOLDER.set(Some(app));
                f()
            });
            launch.join().unwrap()
        })
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The files put in the system's list of recent files.
pub fn recent_files() -> Vec<PathBuf> {
    RECENT.with_borrow(Clone::clone)
}

pub fn machine() -> Machine {
    Machine::new(&load_system_rom(DEFAULT_SYSTEM_ROM).unwrap()).unwrap()
}
