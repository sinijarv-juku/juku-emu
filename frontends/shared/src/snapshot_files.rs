//! What a snapshot file holds besides the machine (frontends/macos/src/Snapshots.m,
//! spec §6.8, §11.4), for the front-ends in Rust: a `meta` section from the
//! app, and a section with the files the snapshot came from, sealed so that
//! only this installation can read it (`Platform::sealed_section`). ROMs in a
//! snapshot are matched to the bundled ROMs and the user's files by their
//! bytes; a ROM this computer does not have is kept in `ROMs` in the app's
//! folder, so the settings can name it.

use std::path::{Path, PathBuf};

use juku::snapshot::SnapshotError;
use juku::snapshot::meta::Meta;
use juku::{Machine, expansion};

use crate::drives::{DRIVES, DiskDrives};
use crate::platform;
use crate::roms::{self, InstalledRoms, SYSTEM_ROMS, is_rom_file};
use crate::settings::{self, EXPANSION_ROM, EXPANSION_ROM_FILE, SYSTEM_ROM, SYSTEM_ROM_FILE};

pub const EXTENSION: &str = "jukusnap";

pub const CANNOT_READ: &str = "The snapshot “%@” could not be read.";
pub const CANNOT_SAVE: &str = "The snapshot could not be saved as “%@”.";

pub fn is_snapshot(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// A folder in the app's, made if needed.
pub fn subfolder(name: &str) -> Option<PathBuf> {
    let folder = platform::current().data_folder()?.join(name);
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// Machine → Quick Save and Quick Load use one snapshot file.
pub fn quick_save_path() -> Option<PathBuf> {
    platform::current().data_folder().map(|f| f.join("Quick Save.jukusnap"))
}

/// Why a snapshot could not be opened, as an alert format.
pub fn error_format(error: SnapshotError) -> &'static str {
    match error {
        SnapshotError::NotSnapshot => "“%@” is not a Juku snapshot.",
        SnapshotError::Damaged => "The snapshot “%@” is damaged.",
        SnapshotError::Version => "“%@” was made by a newer version of Juku.",
        SnapshotError::Old => "“%@” was made by an older version of Juku.",
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Section `tag` of a snapshot file.
fn section<'a>(file: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    juku::snapshot::section(file, tag).ok().flatten()
}

/// A ROM's name for `meta`: a bundled ROM's own name, or the file's name.
fn rom_meta_name(setting: &str) -> String {
    if is_rom_file(setting) { file_name(setting) } else { setting.to_string() }
}

// ---- The sealed section -----------------------------------------------------------
// The files a snapshot came from, as `key=value` lines: disk0 and disk1, and
// the paths of ROM files in SystemROM and ExpansionROM. They are encrypted
// (`Platform::cipher`) and authenticated with HMAC-SHA256. The keys are 64
// random bytes in SnapshotKey in Juku.ini: the first half encrypts, the
// second authenticates. Another computer, or this one after Juku.ini was
// deleted, cannot read the section, and it cannot even tell whose it is: the
// file holds no identifier, only `version, IV, ciphertext, MAC`.

const SEAL_VERSION: u8 = 1;
const SEAL_KEY: usize = 32;
const SEAL_IV: usize = 16;
const SEAL_MAC: usize = 32;
const SNAPSHOT_KEY: &str = "SnapshotKey";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn parse_lines(data: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(data)
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// The installation's keys, made on first use.
fn snapshot_key() -> Option<Vec<u8>> {
    if let Some(key) = settings::string_setting(SNAPSHOT_KEY).and_then(|k| unhex(&k)).filter(|k| k.len() == 2 * SEAL_KEY) {
        return Some(key);
    }

    let mut key = vec![0u8; 2 * SEAL_KEY];

    if !platform::current().random(&mut key) {
        return None;
    }

    settings::set_string_setting(SNAPSHOT_KEY, Some(&hex(&key)));
    Some(key)
}

/// The sealed section for `plain`, or None if it cannot be made.
fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    let key = snapshot_key()?;
    let mut sealed = vec![SEAL_VERSION];
    let mut iv = [0u8; SEAL_IV];

    if !platform::current().random(&mut iv) {
        return None;
    }

    sealed.extend_from_slice(&iv);
    sealed.extend(platform::current().cipher(&key[..SEAL_KEY], &iv, plain, true)?);
    let mac = platform::current().hmac_sha256(&key[SEAL_KEY..], &sealed)?;
    sealed.extend_from_slice(&mac);
    Some(sealed)
}

/// What a sealed section holds, or None if it is missing, damaged or was
/// sealed by another installation.
fn open_sealed(sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 1 + SEAL_IV + SEAL_MAC || sealed[0] != SEAL_VERSION {
        return None;
    }

    let key = snapshot_key()?;
    let body = sealed.len() - SEAL_MAC;
    let mac = platform::current().hmac_sha256(&key[SEAL_KEY..], &sealed[..body])?;
    // Compared in constant time.
    let differs = mac.iter().zip(&sealed[body..]).fold(0u8, |acc, (a, b)| acc | (a ^ b));

    if differs != 0 {
        return None;
    }

    platform::current().cipher(&key[..SEAL_KEY], &sealed[1..1 + SEAL_IV], &sealed[1 + SEAL_IV..body], false)
}

// ---- ROMs --------------------------------------------------------------------------

/// The path of a ROM file that `matches`: one of `candidates`, one kept
/// before, or else `contents` written to a new file in `ROMs` named after
/// `name`. None if that cannot be written.
fn kept_rom_file(contents: &[u8], name: &str, candidates: &[Option<String>], matches: impl Fn(&[u8]) -> bool) -> Option<String> {
    let folder = subfolder("ROMs");
    let mut paths: Vec<PathBuf> = candidates.iter().flatten().filter(|p| is_rom_file(p)).map(PathBuf::from).collect();

    if let Some(entries) = folder.as_ref().and_then(|f| std::fs::read_dir(f).ok()) {
        paths.extend(entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()));
    }

    for path in &paths {
        if std::fs::read(path).is_ok_and(|file| matches(&file)) {
            return Some(path.to_string_lossy().into_owned());
        }
    }

    let folder = folder?;
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let base: String = stem.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '-' } else { c }).collect();
    let base = base.trim_matches(['.', ' ']);
    let base = if base.is_empty() { "ROM" } else { base };

    for n in 1..100 {
        let file = if n == 1 { format!("{base}.bin") } else { format!("{base} {n}.bin") };
        let path = folder.join(file);

        if path.exists() {
            continue;
        }

        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| {
            use std::io::Write;
            f.write_all(contents)
        });
        return written.is_ok().then(|| path.to_string_lossy().into_owned());
    }

    None
}

/// The SystemROM setting for a snapshot's ROM: the bundled ROM or the
/// user's file with the same bytes, or a kept copy. `name` is the ROM's name
/// in the snapshot, and `path` the file it came from, if this installation
/// knows it.
fn system_rom_setting(rom: &[u8], name: Option<&str>, path: Option<&str>) -> Option<String> {
    for bundled in &SYSTEM_ROMS {
        if roms::load_system_rom(bundled.name).is_some_and(|image| *image == *rom) {
            return Some(bundled.name.to_string());
        }
    }

    let candidates = [path.map(str::to_string), settings::string_setting(SYSTEM_ROM), settings::string_setting(SYSTEM_ROM_FILE)];
    kept_rom_file(rom, name.unwrap_or("ROM"), &candidates, |file| file == rom)
}

/// The ExpansionROM setting for a snapshot's expansion window (not empty):
/// the user's file with the same program, or a kept copy.
fn expansion_rom_setting(window: &[u8], name: Option<&str>, path: Option<&str>) -> Option<String> {
    let candidates = [path.map(str::to_string), settings::string_setting(EXPANSION_ROM), settings::string_setting(EXPANSION_ROM_FILE)];
    kept_rom_file(&expansion::file(window), name.unwrap_or("Expansion ROM"), &candidates, |file| expansion::matches(file, window))
}

// ---- Saving and restoring --------------------------------------------------------------

/// The machine as a snapshot file, as it is now, its disks as they are in
/// memory, with the picture the window shows, a PNG.
pub fn data(m: &mut Machine, disks: &DiskDrives, roms: &InstalledRoms, png: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let app = format!("Juku {}", platform::current().version());
    let saved = platform::current().utc_now();
    let rom = rom_meta_name(roms.system());
    let expansion = roms.expansion().map(file_name);
    let names: [_; DRIVES] = std::array::from_fn(|drive| DiskDrives::has_disk(m, drive).then(|| disks.name(drive)));
    let meta = Meta {
        app: Some(&app),
        saved: Some(&saved),
        rom: Some(&rom),
        expansion: expansion.as_deref(),
        disks: names.each_ref().map(Option::as_deref),
    }
    .section();

    // Where the files are on this computer, readable only here.
    let mut links = Vec::new();

    for (drive, key) in ["disk0", "disk1"].into_iter().enumerate() {
        if let Some(path) = disks.path(drive) {
            links.push((key.to_string(), path.display().to_string()));
        }
    }

    if is_rom_file(roms.system()) {
        links.push(("SystemROM".to_string(), roms.system().to_string()));
    }

    if let Some(expansion) = roms.expansion() {
        links.push(("ExpansionROM".to_string(), expansion.to_string()));
    }

    let links: String = links.iter().map(|(key, value)| format!("{key}={value}\n")).collect();
    let sealed = seal(links.as_bytes());
    let mut sections: Vec<([u8; 4], &[u8])> = vec![(*b"meta", &meta)];

    if let Some(sealed) = &sealed {
        sections.push((platform::current().sealed_section(), sealed));
    }

    let mut file = m.save_snapshot(png.as_deref(), &sections);

    if file.is_none() && png.is_some() {
        file = m.save_snapshot(None, &sections);
    }

    file
}

/// The snapshot's names for the disks and the paths of their files on this
/// computer, for `DiskDrives::attach_restored`.
pub struct RestoredDisks {
    pub names: [Option<String>; DRIVES],
    pub paths: [Option<String>; DRIVES],
}

/// Restores a snapshot file into the machine. The settings are pointed at its
/// ROMs, so that applying them, which is the caller's next step, does not
/// start the machine again. The error is the alert format that says why the
/// file could not be used.
pub fn restore(m: &mut Machine, roms: &mut InstalledRoms, file: &[u8]) -> Result<RestoredDisks, &'static str> {
    m.load_snapshot(file).map_err(error_format)?;
    // The RAM disk is the snapshot's, and the setting follows it, so that
    // applying the settings leaves the RAM disk, and the machine, as they
    // are.
    settings::set_bool_setting(settings::RAM_DISK, m.ram_disk().is_some());

    let meta = Meta::parse(section(file, b"meta").unwrap_or_default());
    // Empty for a snapshot from another computer.
    let links = section(file, &platform::current().sealed_section()).and_then(open_sealed).map(|plain| parse_lines(&plain)).unwrap_or_default();
    let link = |key: &str| links.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());

    // The ROMs as the snapshot put them in the machine, matched by their bytes.
    let rom = m.system_rom();

    if let Some(name) = system_rom_setting(&rom, meta.rom, link("SystemROM").as_deref()) {
        roms.set_system(&name);

        if is_rom_file(&name) {
            settings::set_string_setting(SYSTEM_ROM_FILE, Some(&name));
        }

        settings::set_string_setting(SYSTEM_ROM, Some(&name));
    }

    let window = m.expansion_rom().to_vec();
    let expansion =
        if window.is_empty() { None } else { expansion_rom_setting(&window, meta.expansion, link("ExpansionROM").as_deref()) };

    if window.is_empty() || expansion.is_some() {
        roms.set_expansion(expansion.as_deref());

        if let Some(path) = &expansion {
            settings::set_string_setting(EXPANSION_ROM_FILE, Some(path));
        }

        settings::set_string_setting(EXPANSION_ROM, expansion.as_deref());
    }

    Ok(RestoredDisks { names: meta.disks.map(|name| name.map(str::to_string)), paths: [link("disk0"), link("disk1")] })
}

/// True if Quick Load has a file to load.
pub fn can_quick_load() -> bool {
    quick_save_path().is_some_and(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roms::DEFAULT_SYSTEM_ROM;
    use crate::testing::{Folder, machine};

    /// A machine with a disk of the user's in A: and a ROM file, a copy of a
    /// bundled ROM with its last byte changed, and its snapshot.
    fn snapshot(folder: &Folder) -> (Vec<u8>, PathBuf, PathBuf) {
        let (disk, rom) = (folder.join("my disk.juk"), folder.join("my rom.bin"));
        let mut image = roms::load_system_rom(DEFAULT_SYSTEM_ROM).unwrap().into_owned();
        *image.last_mut().unwrap() ^= 0xFF;
        std::fs::write(&rom, &image).unwrap();
        settings::set_string_setting(SYSTEM_ROM, Some(rom.to_str().unwrap()));

        let (mut m, mut disks) = (machine(), DiskDrives::new());
        let mut installed = InstalledRoms::new(DEFAULT_SYSTEM_ROM.to_string());
        assert!(installed.apply(&mut m).is_empty());
        disks.insert_blank(&mut m, 0);
        disks.save(&mut m, 0, &disk).unwrap();
        (data(&mut m, &disks, &installed, None).unwrap(), disk, rom)
    }

    fn restored(file: &[u8]) -> (RestoredDisks, String) {
        let mut installed = InstalledRoms::new(DEFAULT_SYSTEM_ROM.to_string());
        let disks = restore(&mut machine(), &mut installed, file).unwrap();
        (disks, installed.system().to_string())
    }

    #[test]
    fn this_installation_finds_a_snapshots_files() {
        let folder = Folder::new("snapshot");
        let (file, disk, rom) = snapshot(&folder);
        let meta = String::from_utf8(section(&file, b"meta").unwrap().to_vec()).unwrap();
        assert_eq!(meta, "app=Juku 1.2.3\ndisk0=my disk.juk\nrom=my rom.bin\nsaved=2026-01-31T12:00:00Z\n");

        settings::set_string_setting(SYSTEM_ROM, None);
        let (disks, system) = restored(&file);
        assert_eq!(disks.names, [Some("my disk.juk".to_string()), None]);
        assert_eq!(disks.paths, [Some(disk.display().to_string()), None]);
        assert_eq!(system, rom.display().to_string());
        assert_eq!(settings::string_setting(SYSTEM_ROM), Some(system));
    }

    #[test]
    fn another_installation_keeps_the_rom_and_learns_no_paths() {
        let folder = Folder::new("elsewhere");
        let (file, _, rom) = snapshot(&folder);
        let image = std::fs::read(&rom).unwrap();
        std::fs::remove_file(&rom).unwrap();
        settings::set_section(settings::SECTION_SETTINGS, Vec::new()); // the key too

        let (disks, system) = restored(&file);
        assert_eq!((disks.names[0].as_deref(), &disks.paths), (Some("my disk.juk"), &[None, None]));
        assert_eq!(system, subfolder("ROMs").unwrap().join("my rom.bin").display().to_string());
        assert_eq!(std::fs::read(&system).unwrap(), image);
        // Kept once: the same ROM again is that file.
        assert_eq!(restored(&file).1, system);
    }

    #[test]
    fn a_changed_sealed_section_is_not_read() {
        let _folder = Folder::new("seal");
        let sealed = seal(b"disk0=/a").unwrap();
        assert_eq!(open_sealed(&sealed).as_deref(), Some(&b"disk0=/a"[..]));

        for i in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[i] ^= 1;
            assert_eq!(open_sealed(&changed), None, "byte {i}");
        }

        assert_eq!(open_sealed(&sealed[..sealed.len() - 1]), None);
    }
}
