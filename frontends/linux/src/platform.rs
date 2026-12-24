//! What the crate juku-frontend (frontends/shared) asks of Linux (spec §13):
//! the app's folders, writing a file whole, and the cryptography of a
//! snapshot's sealed section. Linux has no way to find a file that was moved,
//! so files have no identity (`Platform::file_id`).

use std::io;
use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{gio, glib};
use juku_frontend::platform::Platform;

pub struct Linux;

impl Platform for Linux {
    fn version(&self) -> &'static str {
        env!("JUKU_VERSION")
    }

    fn system_appearance(&self) -> &'static str {
        "Same as System"
    }

    fn log(&self, line: &str) {
        log!("{line}");
    }

    /// `$XDG_DATA_HOME/juku`, `~/.local/share/juku` by default.
    fn data_folder(&self) -> Option<PathBuf> {
        let folder = glib::user_data_dir().join("juku");
        std::fs::create_dir_all(&folder).ok()?;
        Some(folder)
    }

    /// In `$XDG_CONFIG_HOME/juku`, `~/.config/juku` by default.
    fn settings_file(&self) -> Option<PathBuf> {
        let folder = glib::user_config_dir().join("juku");
        std::fs::create_dir_all(&folder).ok()?;
        Some(folder.join("Juku.ini"))
    }

    /// GIO's replacement keeps the old file's permissions and follows a link.
    fn write_atomically(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        let file = gio::File::for_path(path);
        file.replace_contents(data, None, false, gio::FileCreateFlags::NONE, gio::Cancellable::NONE).map(|_| ()).map_err(io::Error::other)
    }

    fn add_to_recent_files(&self, path: &Path) {
        if gtk::is_initialized() {
            gtk::RecentManager::default().add_item(&gio::File::for_path(path).uri());
        }
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let id = |path| std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));

        match (id(a), id(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        }
    }

    fn utc_now(&self) -> String {
        glib::DateTime::now_utc().and_then(|now| now.format("%Y-%m-%dT%H:%M:%SZ")).map(Into::into).unwrap_or_default()
    }

    fn sealed_section(&self) -> [u8; 4] {
        *b"lnx "
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        use std::io::Read;
        std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(bytes)).is_ok()
    }

    /// From GLib, which gives it in hex.
    fn hmac_sha256(&self, key: &[u8], data: &[u8]) -> Option<[u8; 32]> {
        let hex = glib::compute_hmac_for_data(glib::ChecksumType::Sha256, key, data);
        let mut mac = [0u8; 32];

        for (i, byte) in mac.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }

        Some(mac)
    }

    /// A stream cipher: `input` XOR the HMAC-SHA256 of the IV and a counter, so
    /// encrypting and decrypting are the same. GLib has the HMAC but no cipher.
    /// The IV is random for each section, so no part of the stream is used twice.
    fn cipher(&self, key: &[u8], iv: &[u8], input: &[u8], _encrypt: bool) -> Option<Vec<u8>> {
        let mut output = Vec::with_capacity(input.len());

        for (counter, block) in input.chunks(32).enumerate() {
            let stream = self.hmac_sha256(key, &[iv, &(counter as u64).to_le_bytes()].concat())?;
            output.extend(block.iter().zip(stream).map(|(a, b)| a ^ b));
        }

        Some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_is_rfc_4231s() {
        let mac = Linux.hmac_sha256(b"Jefe", b"what do ya want for nothing?").unwrap();
        assert_eq!(mac[..8], [0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e]);
    }

    #[test]
    fn the_cipher_undoes_itself() {
        let (key, iv) = ([7u8; 32], [9u8; 16]);
        let text = b"disk0=/home/juku/a disk whose path is longer than a block.juk\n";
        let sealed = Linux.cipher(&key, &iv, text, true).unwrap();
        assert_ne!(sealed[..], text[..]);
        assert_ne!(sealed[..32], Linux.cipher(&key, &[8u8; 16], text, true).unwrap()[..32]);
        assert_eq!(Linux.cipher(&key, &iv, &sealed, false).unwrap(), text);
    }
}
