//! The printer on PPI #2 (MD §10.7), driven by the RomBios's driver and by
//! FX800.COM, the Epson FX-800 driver on the programs disk. The EKDOS test
//! boots from jukprog1.juk in the JUKU_TEST_DISKS directory, and is skipped
//! without it.

mod common;

use common::*;
use juku::Machine;
use juku::machine::CPU_HZ;

const ESC: u8 = 0x1B;

/// Runs `code` at `at` in mode 1, as EKDOS runs, until it reaches its last
/// instruction, a `JMP $`.
fn run_stub(m: &mut Machine, at: u16, code: &[u8]) {
    let mode_1 = [
        0xDB, 0x06, // in 06h
        0xE6, 0xFC, // ani 0fch
        0xF6, 0x01, // ori 1
        0xD3, 0x06, // out 06h
    ];
    let end = at + (mode_1.len() + code.len()) as u16;
    for (i, &b) in mode_1.iter().chain(code).chain(&[0xC3, end as u8, (end >> 8) as u8]).enumerate() {
        m.poke(at + i as u16, b);
    }
    m.cpu_mut().pc = at;
    let start = m.cycles();
    while m.cpu().pc != end {
        m.step();
        assert!(m.cycles() - start < CPU_HZ, "the stub did not finish");
    }
}

/// Prints `text` through the RomBios's PRINTCHAR, FFEEh, with code at `at`.
fn print(m: &mut Machine, at: u16, text: &[u8]) {
    let mut code = Vec::new();
    for &b in text {
        code.extend_from_slice(&[0x3E, b, 0xCD, 0xEE, 0xFF]); // mvi a, b / call 0ffeeh
    }
    run_stub(m, at, &code);
}

/// Presses CTRL+P, which turns the echo to the printer on or off. The
/// first press also sets the printer port up (ROM 05EEh).
fn ctrl_p(m: &mut Machine) {
    let (col, row, _) = key_for('p').unwrap();
    let hold = CPU_HZ * 6 / 100;
    m.set_key(juku::keyboard::KEY_CTRL, true);
    m.set_key(juku::keyboard::key_id(col, row), true);
    m.run_cycles(hold);
    m.set_key(juku::keyboard::key_id(col, row), false);
    m.set_key(juku::keyboard::KEY_CTRL, false);
    m.run_cycles(hold);
}

#[test]
fn the_rombios_driver_prints_through_the_handshake() {
    for name in ROMS {
        let rom = load_rom_named(name);
        let mut m = Machine::new(&rom).unwrap();
        run_to_prompt(&mut m, &rom, 10.0);
        // With the echo on, the monitor prints what it shows: CTRL+P's own
        // code, and the error for it.
        ctrl_p(&mut m);
        assert_eq!(m.take_printer_output(), b"\x10\r\n?\r\n*", "{name}");
        ctrl_p(&mut m);
        let text = b"Juku E5104\r\n";
        let start = m.cycles();
        print(&mut m, 0xC000, text);
        assert_eq!(m.take_printer_output(), text, "{name}");
        // Each byte waits for the end of its ACKNLG, 17 µs after the strobe.
        assert!(m.cycles() - start >= text.len() as u64 * 34, "{name}: {} cycles", m.cycles() - start);
    }
}

/// Before CTRL+P sets the port up, PPI #2's ports are inputs: the driver
/// finds PC3 high and writes into port A's latch, which drives nothing.
#[test]
fn nothing_is_printed_before_the_port_is_set_up() {
    let rom = load_rom();
    let mut m = Machine::new(&rom).unwrap();
    run_to_prompt(&mut m, &rom, 10.0);
    print(&mut m, 0xC000, b"lost");
    assert!(m.take_printer_output().is_empty());
}

#[test]
fn a_snapshot_keeps_the_handshake() {
    let rom = load_rom();
    let mut m = Machine::new(&rom).unwrap();
    run_to_prompt(&mut m, &rom, 10.0);
    ctrl_p(&mut m);
    ctrl_p(&mut m);
    m.take_printer_output();
    let file = m.save_snapshot(None, &[]).unwrap();
    let mut b = Machine::new(&rom).unwrap();
    b.load_snapshot(&file).unwrap();
    print(&mut b, 0xC000, b"OK");
    assert_eq!(b.take_printer_output(), b"OK");

    // The sheet in the printer, and the line not printed yet, are kept:
    // the sheet has the first CTRL+P's echo, its ? and the prompt.
    print(&mut m, 0xC000, b"Juku\r\nE5104");
    let file = m.save_snapshot(None, &[]).unwrap();
    let mut b = Machine::new(&rom).unwrap();
    b.load_snapshot(&file).unwrap();
    print(&mut b, 0xC000, b"\r");
    // The bytes wait in the buffer while the head prints the line before,
    // and the paper feeds; the head then takes its time over this one.
    let text = |m: &mut Machine| m.printer().sheet().text.iter().map(|t| t.ch).collect::<String>();
    let before = text(&mut b);
    assert!(before.len() < 11 && "?*JukuE5104".starts_with(&before), "{before}");
    let start = b.cycles();
    while b.printer().strikes_printed() < b.printer().sheet().strikes.len() || text(&mut b).len() < 11 {
        b.run_cycles(CPU_HZ / 100);
        assert!(b.cycles() - start < CPU_HZ, "not printed in a second");
    }
    assert_eq!(text(&mut b), "?*JukuE5104");
    assert!(b.cycles() - start > CPU_HZ / 20);
}

#[test]
fn fx800_com_prints_estonian_letters_with_national_sets() {
    let Some(image) = test_file(PROGRAMS_DISK) else { return };
    let rom = load_rom();
    let mut m = Machine::new(&rom).unwrap();
    m.insert_disk(0, image, true).unwrap();
    boot_ekdos(&mut m, &rom);

    // FX800.COM asks for the character set, resets the printer and exits.
    type_text(&mut m, "fx800\r");
    run_until(&mut m, &rom, 10.0, |l| l.contains("Estonian"));
    type_text(&mut m, "2");
    run_until(&mut m, &rom, 5.0, |l| l.starts_with("A>") && l.len() == 2);
    assert_eq!(m.take_printer_output(), [ESC, b'@']);

    // Juku's @ and ` are Ö and Õ: the German Ö, and Ø from Denmark I.
    // Cyrillic from C0h goes to the printer's upper half: КОИ-8's а is
    // C1h, ISO 8859-5's D0h.
    print(&mut m, 0x9000, b"A@`\xC1\r");
    let expected = [b'A', ESC, b'R', 2, 0x5C, ESC, b'R', 0, ESC, b'R', 4, 0x5C, ESC, b'R', 0, 0xD0, b'\r'];
    assert_eq!(m.take_printer_output(), expected);
    // On paper: the line is printed by its CR.
    let text: String = m.printer().sheet().text.iter().map(|t| t.ch).collect();
    assert_eq!(text, "AÖØа");
}

/// With the printer's sounds on, printing is heard, where the head is, and
/// the machine runs as it does with them off.
#[test]
fn printing_is_heard() {
    use juku::audio::AudioRing;
    use std::sync::Arc;
    let rom = load_rom();
    let rate = 48_000;
    /// A machine, its audio, and the left and right channels pulled.
    type Rig = (Machine, Arc<AudioRing>, Vec<f32>, Vec<f32>);
    let mut rigs: Vec<Rig> = [true, false]
        .map(|on| {
            let ring = Arc::new(AudioRing::new(rate, 0));
            let mut m = Machine::with_audio(&rom, Some(ring.clone())).unwrap();
            m.set_printer_sounds(on);
            run_to_prompt(&mut m, &rom, 10.0);
            ctrl_p(&mut m);
            ctrl_p(&mut m);
            print(&mut m, 0xC000, b"Juku E5104\r\n");
            let mut drain = vec![0.0; 8192];
            ring.pull(&mut drain.clone(), &mut drain);
            (m, ring, Vec::new(), Vec::new())
        })
        .into();
    for (m, ring, left, right) in &mut rigs {
        for _ in 0..50 {
            m.run_cycles(CPU_HZ / 50);
            let (start, n) = (left.len(), ring.fill());
            left.resize(start + n, 0.0);
            right.resize(start + n, 0.0);
            ring.pull(&mut left[start..], &mut right[start..]);
        }
    }
    let (on, off) = (&rigs[0], &rigs[1]);
    // "Juku E5104" is printed at the line's left end: heard more on the left.
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let (left, right) = (rms(&on.2), rms(&on.3));
    assert!(left > 1.1 * right, "{left} {right}");
    let n = on.2.len().min(off.2.len());
    let added = (on.2[..n].iter().zip(&off.2[..n]).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / n as f32).sqrt();
    assert!(added > 0.002, "{added}");
    assert!(on.0.save_snapshot(None, &[]).unwrap() == off.0.save_snapshot(None, &[]).unwrap(), "the machines went apart");
}

/// ESC L with the boot's line feeds after it, as the monitor's echo sends
/// when T clears the screen, makes the printer take the next 2570 bytes for
/// graphics. Power cycling the machine switches the printer off and on too.
#[test]
fn a_power_cycle_resets_the_printer() {
    let rom = load_rom();
    let mut m = Machine::new(&rom).unwrap();
    run_to_prompt(&mut m, &rom, 10.0);
    ctrl_p(&mut m);
    ctrl_p(&mut m);
    print(&mut m, 0xC000, b"page\r\nJuku\x1bL\n\nlost");
    m.run_cycles(CPU_HZ / 2);
    m.reset(true);
    run_to_prompt(&mut m, &rom, 10.0);
    ctrl_p(&mut m);
    ctrl_p(&mut m);
    print(&mut m, 0xC000, b"E5104\r");
    m.run_cycles(CPU_HZ / 2);
    let text: String = m.printer().sheet().text.iter().map(|t| t.ch).collect();
    // Juku was on the line the printer lost; the echo prints ? and * again.
    assert_eq!(text, "?*page?*E5104");
}
