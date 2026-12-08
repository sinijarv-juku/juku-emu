//! Prints a file of printer data, or a sample of the FX-800's modes, on the
//! emulated printer, and writes each sheet as a PNG, to check the fonts and
//! the interpreter by eye.
//! Usage: cargo run --profile test --example printer_page -- [-i data.prn] [-d dpi] [out-prefix]
//! The sheets go to out-prefix-1.png, -2.png, ... (default `sheet`), and
//! all of them to out-prefix.pdf.

use juku::printer::escp::Fx800;
use juku::printer::export;

const ESC: u8 = 0x1B;

/// A line of each mode, the national sets, Cyrillic and graphics.
fn sample() -> Vec<u8> {
    let mut d = vec![ESC, b'@'];
    let line = |d: &mut Vec<u8>, on: &[u8], text: &str, off: &[u8]| {
        d.extend_from_slice(on);
        d.extend_from_slice(text.as_bytes());
        d.extend_from_slice(off);
        d.extend_from_slice(b"\r\n");
    };
    let abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz";
    line(&mut d, b"", abc, b"");
    line(&mut d, b"", " 0123456789 !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~", b"");
    line(&mut d, b"", "Draft: Juku E5104, MONIT Cold start, R/W floppy disk", b"");
    line(&mut d, &[ESC, b'x', 1], "NLQ: Juku E5104, MONIT Cold start, R/W floppy disk", &[ESC, b'x', 0]);
    line(&mut d, &[ESC, b'E'], "Emphasized: Juku E5104, MONIT Cold start", &[ESC, b'F']);
    line(&mut d, &[ESC, b'G'], "Double-strike: Juku E5104, MONIT Cold start", &[ESC, b'H']);
    line(&mut d, &[ESC, b'x', 1, ESC, b'E'], "NLQ emphasized: Juku E5104", &[ESC, b'F', ESC, b'x', 0]);
    line(&mut d, &[ESC, b'4'], "Italic: Juku E5104, MONIT Cold start", &[ESC, b'5']);
    line(&mut d, &[ESC, b'x', 1, ESC, b'4'], "NLQ italic: Juku E5104", &[ESC, b'5', ESC, b'x', 0]);
    line(&mut d, &[ESC, b'-', 1], "Underlined: Juku E5104", &[ESC, b'-', 0]);
    line(&mut d, &[ESC, b'W', 1], "Double wide", &[ESC, b'W', 0]);
    line(&mut d, &[ESC, b'!', 32 + 8], "Wide emphasized", &[ESC, b'!', 0]);
    line(&mut d, &[ESC, b'M'], "Elite, 12 cpi: Juku E5104, MONIT Cold start, R/W floppy disk", &[ESC, b'P']);
    line(&mut d, &[0x0F], "Condensed: Juku E5104, MONIT Cold start, R/W floppy disk, Loader <A> sect", &[0x12]);
    line(&mut d, &[ESC, b'p', 1], "Proportional: Juku E5104, MONIT Cold start, Willow", &[ESC, b'p', 0]);
    d.extend_from_slice(b"Normal ");
    line(&mut d, &[ESC, b'S', 0], "superscript", &[ESC, b'T']);
    d.extend_from_slice(b"Normal ");
    line(&mut d, &[ESC, b'S', 1], "subscript", &[ESC, b'T']);
    line(&mut d, &[ESC, b'w', 1], "Double high", &[ESC, b'w', 0]);
    d.extend_from_slice(b"\r\n");
    // Estonian as FX800.COM prints it: national sets around each letter.
    for (set, text) in [(2u8, "[\\]{|}"), (4, "\\|"), (11, "}"), (0, "")] {
        d.extend_from_slice(&[ESC, b'R', set]);
        d.extend_from_slice(text.as_bytes());
        d.push(b' ');
    }
    line(&mut d, b"", "(German, Denmark I, Spain II)", b"");
    let cyrillic: Vec<u8> = (0xB0..=0xEF).collect();
    d.extend_from_slice(&cyrillic);
    d.extend_from_slice(b"\r\n");
    // Graphics: a ramp in each density.
    for mode in 0..7u8 {
        let n = 120u16;
        d.extend_from_slice(&[ESC, b'*', mode, n as u8, (n >> 8) as u8]);
        d.extend((0..n).map(|i| [0x81, 0xC3, 0xFF, 0x18, 0x24, 0x42][i as usize % 6]));
        d.extend_from_slice(b"\r\n");
    }
    d
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut data, mut dpi, mut prefix) = (None, 200, "sheet".to_string());
    while let Some(a) = args.next() {
        match a.as_str() {
            "-i" => data = Some(std::fs::read(args.next().expect("-i FILE")).expect("cannot read the data")),
            "-d" => dpi = args.next().and_then(|d| d.parse().ok()).expect("-d DPI"),
            _ => prefix = a,
        }
    }
    let mut printer = Fx800::new();
    // As fast as the bytes can be taken: the mechanism's time is not waited for.
    for b in data.unwrap_or_else(sample).into_iter().chain(*b"\r") {
        printer.receive(b, printer.free_at());
    }
    printer.eject();
    let sheets = printer.take_printed();
    for (i, sheet) in sheets.iter().enumerate() {
        let name = format!("{prefix}-{}.png", i + 1);
        std::fs::write(&name, export::png(sheet, dpi)).expect("cannot write the picture");
        println!("{name}: {} strikes, {} characters", sheet.strikes.len(), sheet.text.len());
    }
    let name = format!("{prefix}.pdf");
    std::fs::write(&name, export::pdf(&sheets)).expect("cannot write the PDF");
    println!("{name}");
}
