//! The RAM disk behind EKDOS's drive C: (MD §3.5), driven by the
//! RomBios's own code. The EKDOS test boots from jukprog1.juk in the
//! JUKU_TEST_DISKS directory, and is skipped without it.

mod common;

use common::*;
use juku::Machine;
use juku::machine::CPU_HZ;

/// The directory entry the RomBios writes first when it formats the disk.
const LABEL: [u8; 12] = [0x0F, b'R', b'a', b'm', b'D', b'i', b's', b'k', 0x00, 0xD3, 0xF9, 0x73];

const STUB: u16 = 0xC000;

/// Runs `code` at C000h in mode 1, as EKDOS runs, until it reaches its
/// last instruction, a `JMP $`.
fn run_stub(m: &mut Machine, code: &[u8]) {
    let mode_1 = [
        0xDB, 0x06, // in 06h
        0xE6, 0xFC, // ani 0fch
        0xF6, 0x01, // ori 1
        0xD3, 0x06, // out 06h
    ];
    let end = STUB + (mode_1.len() + code.len()) as u16;
    for (i, &b) in mode_1.iter().chain(code).chain(&[0xC3, end as u8, (end >> 8) as u8]).enumerate() {
        m.poke(STUB + i as u16, b);
    }
    m.cpu_mut().pc = STUB;
    let start = m.cycles();
    while m.cpu().pc != end {
        m.step();
        assert!(m.cycles() - start < CPU_HZ, "the stub did not finish");
    }
}

/// Calls the RomBios's RAM disk check, FF5C, and returns what it returns
/// in A: 0 for a disk, FFh for none.
fn check_ram_disk(m: &mut Machine) -> u8 {
    run_stub(m, &[
        0xCD, 0x5C, 0xFF, // call 0ff5ch
        0x32, 0x00, 0xC1, // sta 0c100h
    ]);
    m.peek(0xC100)
}

/// Clears byte 0 of the disk's second directory entry, through page 1 as
/// the RomBios opens it.
fn mark_entry_1(m: &mut Machine) {
    run_stub(m, &[
        0xF3, // di
        0xDB, 0x04, 0xE6, 0xF8, 0xF6, 0x21, 0xD3, 0x04, 0xE6, 0xDF, 0xD3, 0x04, // page 1
        0xAF, 0x32, 0x20, 0x40, // xra a / sta 4020h
        0xDB, 0x04, 0xF6, 0x27, 0xD3, 0x04, 0xE6, 0xDF, 0xD3, 0x04, // page 7
        0xFB, // ei
    ]);
}

#[test]
fn the_rombios_formats_the_ram_disk_once() {
    for name in ROMS {
        let rom = load_rom_named(name);
        let mut m = Machine::new(&rom).unwrap();
        m.set_ram_disk(true);
        run_to_prompt(&mut m, &rom, 10.0);
        m.poke(0x4000, 0xA5);
        assert_eq!(check_ram_disk(&mut m), 0x00, "{name}: a RAM disk");
        assert_eq!(m.ram()[0x4000], 0xA5, "{name}: the board's RAM is left as it was");
        let disk = m.ram_disk().unwrap();
        assert_eq!(disk[..12], LABEL, "{name}");
        assert!((1..64).all(|e| disk[e * 32] == 0xE5), "{name}: empty directory entries");

        // After a warm reset the check finds the label and keeps the disk.
        mark_entry_1(&mut m);
        assert_eq!(m.ram_disk().unwrap()[0x20], 0x00, "{name}");
        assert_eq!(m.ram()[0x4020], 0x00, "{name}: the board's RAM is left alone");
        m.reset(false);
        run_to_prompt(&mut m, &rom, 10.0);
        assert_eq!(check_ram_disk(&mut m), 0x00, "{name}");
        assert_eq!(m.ram_disk().unwrap()[0x20], 0x00, "{name}: not formatted again");

        // A cold start empties the RAM disk, and the check formats it again.
        m.reset(true);
        run_to_prompt(&mut m, &rom, 10.0);
        assert_eq!(check_ram_disk(&mut m), 0x00, "{name}");
        assert_eq!(m.ram_disk().unwrap()[0x20], 0xE5, "{name}: formatted again");
    }
}

#[test]
fn without_a_ram_disk_the_check_fails() {
    for name in ROMS {
        let rom = load_rom_named(name);
        let mut m = Machine::new(&rom).unwrap();
        run_to_prompt(&mut m, &rom, 10.0);
        m.poke(0x4000, 0xA5);
        assert_eq!(check_ram_disk(&mut m), 0xFF, "{name}");
        assert_eq!(m.ram()[0x4000], 0xA5, "{name}: the board's RAM is put back");
    }
}

/// EKDOS 2.30 lists drive C: when the board has the RAM disk, and a file saved
/// there is still there after the RESET button.
#[test]
fn ekdos_keeps_a_file_on_drive_c_across_a_warm_reset() {
    let Some(image) = test_file(PROGRAMS_DISK) else { return };
    let rom = load_rom();
    let ram_disk = |l: &String| l.contains("RAM disk 192K");

    let mut m = Machine::new(&rom).unwrap();
    m.insert_disk(0, image.clone(), true).unwrap();
    boot_ekdos(&mut m, &rom);
    assert!(!screen_text(&m, &rom).iter().any(ram_disk), "no RAM disk, no C:");

    let mut m = Machine::new(&rom).unwrap();
    m.set_ram_disk(true);
    m.insert_disk(0, image, true).unwrap();
    boot_ekdos(&mut m, &rom);
    let text = screen_text(&m, &rom);
    assert!(text.iter().any(ram_disk), "{}", text.join("\n"));
    command(&mut m, &rom, "SAVE 1 C:X.COM");
    let text = command(&mut m, &rom, "DIR C:");
    assert!(text.iter().any(|l| l == "C:X       .COM"), "{}", text.join("\n"));

    m.reset(false);
    boot_ekdos(&mut m, &rom);
    let text = command(&mut m, &rom, "DIR C:");
    assert!(text.iter().any(|l| l == "C:X       .COM"), "{}", text.join("\n"));
}

/// A snapshot holds the RAM disk's pages and its open page; one without
/// the RAM disk takes it away.
#[test]
fn snapshots_hold_the_ram_disk() {
    use juku::snapshot::{Sections, SnapshotError, SnapshotWriter};
    let rom = load_rom();
    let mut a = Machine::new(&rom).unwrap();
    a.set_ram_disk(true);
    run_to_prompt(&mut a, &rom, 10.0);
    check_ram_disk(&mut a);
    mark_entry_1(&mut a);
    // Page 1 left open.
    run_stub(&mut a, &[0xF3, 0xDB, 0x04, 0xE6, 0xF8, 0xF6, 0x21, 0xD3, 0x04, 0xE6, 0xDF, 0xD3, 0x04]);
    assert_eq!(a.peek(0x4000), 0x0F);
    let file = a.save_snapshot(None, &[]).unwrap();

    let mut b = Machine::new(&rom).unwrap();
    b.load_snapshot(&file).unwrap();
    assert_eq!(b.save_snapshot(None, &[]).unwrap(), file);
    assert_eq!(b.ram_disk(), a.ram_disk());
    assert_eq!(b.peek(0x4000), 0x0F, "page 1 is open");

    let mut c = Machine::new(&rom).unwrap();
    run_to_prompt(&mut c, &rom, 10.0);
    b.load_snapshot(&c.save_snapshot(None, &[]).unwrap()).unwrap();
    assert!(b.ram_disk().is_none(), "no RAM disk in the snapshot");

    // A page that is not 0–7 makes the file damaged.
    let sections = Sections::parse(&file).unwrap();
    let mut w = SnapshotWriter::new();
    for (tag, data) in sections.iter() {
        let data = if &tag == b"RDSK" { [&[8], &data[1..]].concat() } else { data.to_vec() };
        w.section(tag, &data);
    }
    assert_eq!(b.load_snapshot(&w.finish()), Err(SnapshotError::Damaged));
    assert!(b.ram_disk().is_none(), "nothing changed");
}
