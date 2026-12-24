//! What the crate juku-frontend (frontends/shared) asks of Windows: the app's
//! folder, files that are replaced and found again, and the cryptography of a
//! snapshot's sealed section (spec §11.4).
//!
//! A file's identity (`Platform::file_id`) is its volume's serial number and
//! its 128-bit NTFS file ID, the counterpart of the Mac's bookmarks.

use std::io;
use std::path::{Path, PathBuf};

use juku_frontend::platform::Platform;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::Cryptography::{
    BCRYPT_AES_CBC_ALG_HANDLE, BCRYPT_BLOCK_PADDING, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    BCryptDecrypt, BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey, BCryptHash,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ExtendedFileIdType, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_128, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_ID_INFO,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdInfo,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, OPEN_EXISTING, OpenFileById, REPLACEFILE_WRITE_THROUGH, ReplaceFileW,
};
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::Win32::UI::Shell::{SHARD_PATHW, SHAddToRecentDocs};
use windows::core::{HSTRING, PCWSTR};

pub struct Windows;

impl Platform for Windows {
    fn version(&self) -> &'static str {
        env!("JUKU_VERSION")
    }

    fn system_appearance(&self) -> &'static str {
        "Same as Windows"
    }

    fn log(&self, line: &str) {
        crate::log_line(line);
    }

    /// `%LOCALAPPDATA%\Juku`.
    fn data_folder(&self) -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        let folder = PathBuf::from(base).join("Juku");
        std::fs::create_dir_all(&folder).ok()?;
        Some(folder)
    }

    /// In the same folder.
    fn settings_file(&self) -> Option<PathBuf> {
        self.data_folder().map(|f| f.join("Juku.ini"))
    }

    /// ReplaceFileW keeps the old file's attributes and permissions.
    fn write_atomically(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".juku-tmp");
        let temp = path.with_file_name(name);
        std::fs::write(&temp, data)?;

        let replaced = unsafe { ReplaceFileW(&HSTRING::from(path), &HSTRING::from(temp.as_path()), PCWSTR::null(), REPLACEFILE_WRITE_THROUGH, None, None) };

        if replaced.is_err() && std::fs::rename(&temp, path).is_err() {
            let _ = std::fs::remove_file(&temp);
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }

    /// The list is the taskbar's jump list (the Mac's recent documents), which
    /// shows the file once the file types are registered.
    fn add_to_recent_files(&self, path: &Path) {
        let wide = HSTRING::from(path);
        unsafe { SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(PCWSTR(wide.as_ptr()).0.cast())) };
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        match (FileId::of(a), FileId::of(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        }
    }

    fn file_id(&self, path: &Path) -> Option<String> {
        FileId::of(path).map(|id| id.encode())
    }

    /// The file's path is its last known one. `id` finds it wherever it was
    /// moved or renamed on the same volume.
    fn find_file(&self, path: &Path, id: &str) -> Option<PathBuf> {
        let id = FileId::decode(id)?;
        // Any handle on the volume will do: the root of the old path's one.
        let root = path.ancestors().last()?;
        let volume = open_for_attributes(root)?;
        let found = (FileId::of_handle(volume).map(|v| v.volume) == Some(id.volume)).then(|| open_by_id(volume, id)).flatten().and_then(|file| {
            let path = final_path(file);
            let _ = unsafe { CloseHandle(file) };
            path
        });
        let _ = unsafe { CloseHandle(volume) };
        found
    }

    fn utc_now(&self) -> String {
        let t = unsafe { GetSystemTime() };
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }

    fn sealed_section(&self) -> [u8; 4] {
        *b"win "
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.0 >= 0
    }

    fn hmac_sha256(&self, key: &[u8], data: &[u8]) -> Option<[u8; 32]> {
        let mut mac = [0u8; 32];
        let status = unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), data, &mut mac) };
        (status.0 >= 0).then_some(mac)
    }

    /// AES-256-CBC with PKCS#7 padding, one way or the other. From BCrypt, as the
    /// HMAC is, which is part of Windows. Not DPAPI: its output names the user's
    /// master key.
    fn cipher(&self, key: &[u8], iv: &[u8], input: &[u8], encrypt: bool) -> Option<Vec<u8>> {
        let mut handle = BCRYPT_KEY_HANDLE::default();

        if unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_CBC_ALG_HANDLE, &mut handle, None, key, 0) }.0 < 0 {
            return None;
        }

        let mut output = vec![0u8; input.len() + 16];
        let mut len = 0u32;
        // BCrypt moves the IV on as it goes.
        let mut iv = iv.to_vec();

        let status = unsafe {
            if encrypt {
                BCryptEncrypt(handle, Some(input), None, Some(&mut iv), Some(&mut output), &mut len, BCRYPT_BLOCK_PADDING)
            } else {
                BCryptDecrypt(handle, Some(input), None, Some(&mut iv), Some(&mut output), &mut len, BCRYPT_BLOCK_PADDING)
            }
        };

        let _ = unsafe { BCryptDestroyKey(handle) };

        if status.0 < 0 {
            return None;
        }

        output.truncate(len as usize);
        Some(output)
    }
}

// ---- Files found again ----------------------------------------------------------

/// A file's identity: the volume's serial number and the file's ID on it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileId {
    volume: u64,
    id: [u8; 16],
}

impl FileId {
    fn of_handle(handle: HANDLE) -> Option<FileId> {
        let mut info = FILE_ID_INFO::default();
        unsafe { GetFileInformationByHandleEx(handle, FileIdInfo, (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32).ok()? };
        Some(FileId { volume: info.VolumeSerialNumber, id: info.FileId.Identifier })
    }

    /// The identity of the file or folder at `path`.
    fn of(path: &Path) -> Option<FileId> {
        let handle = open_for_attributes(path)?;
        let id = FileId::of_handle(handle);
        let _ = unsafe { CloseHandle(handle) };
        id
    }

    /// As stored: the volume serial and the ID in hex, `volume:id`.
    fn encode(&self) -> String {
        let id: String = self.id.iter().map(|b| format!("{b:02X}")).collect();
        format!("{:016X}:{id}", self.volume)
    }

    fn decode(text: &str) -> Option<FileId> {
        let (volume, id) = text.split_once(':')?;
        let volume = u64::from_str_radix(volume, 16).ok()?;
        let mut bytes = [0u8; 16];

        if id.len() != 32 {
            return None;
        }

        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&id[2 * i..2 * i + 2], 16).ok()?;
        }

        Some(FileId { volume, id: bytes })
    }
}

/// A handle for reading a file's or folder's attributes only.
fn open_for_attributes(path: &Path) -> Option<HANDLE> {
    unsafe {
        CreateFileW(
            &HSTRING::from(path),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .ok()
}

/// The path of an open file, without the `\\?\` prefix.
fn final_path(handle: HANDLE) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 1024];
    let len = unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, FILE_NAME_NORMALIZED) } as usize;

    if len == 0 || len >= buffer.len() {
        return None;
    }

    let path = String::from_utf16_lossy(&buffer[..len]);
    let path = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(&path).to_string(),
    };
    Some(PathBuf::from(path))
}

/// The file with the identity `id`, on the volume that `volume` is on.
fn open_by_id(volume: HANDLE, id: FileId) -> Option<HANDLE> {
    let descriptor = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: ExtendedFileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 { ExtendedFileId: FILE_ID_128 { Identifier: id.id } },
    };
    unsafe {
        OpenFileById(volume, &descriptor, FILE_READ_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FILE_FLAG_BACKUP_SEMANTICS)
    }
    .ok()
}
