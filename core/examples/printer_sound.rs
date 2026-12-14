//! Prints a file of printer data, or some lines of text, at the printer's
//! speed and writes what it sounds like as a WAV file, 44.1 kHz stereo,
//! the head heard as wide as the app has it by default (spec §4.5).
//!
//! `cargo run -p juku --profile test --example printer_sound -- [-i data] [out.wav]`

use juku::machine::CPU_HZ;
use juku::printer::escp::Fx800;
use juku::printer::sound::PrinterSounds;

/// A page like the one in the video the sounds were fitted to: lines of a
/// name, a leader of periods and a value, some 50 characters, in NLQ at
/// 10 cpi from a left margin of 5, as the video prints them, each line in
/// two passes at 10" a second.
fn sample() -> Vec<u8> {
    let items = [
        ("Computer", "Juku E5104"),
        ("Processor", "KR580VM80A, 2 MHz"),
        ("Memory", "64 KB"),
        ("ROM", "EKTA 3.7"),
        ("Operating system", "EKDOS 2.30"),
        ("Drive A", "800 KB"),
        ("Drive B", "800 KB"),
        ("RAM disk", "NONE"),
        ("Screen", "320 x 240"),
        ("Characters", "53 x 24"),
        ("Keyboard", "ESTONIAN"),
        ("Printer", "EPSON FX-800"),
        ("Printer port", "PPI 2, MODE 1"),
        ("Network", "NONE"),
        ("Sound", "TIMER 2"),
        ("Mouse", "NOT CONNECTED"),
        ("Clock", "NOT SET"),
        ("Files on A", "37"),
        ("Free on A", "212 KB"),
        ("Free on B", "640 KB"),
    ];
    let mut d = b"\x1bx\x01\x1bl\x05".to_vec();
    for (name, value) in items {
        d.extend(format!("{name:.<40} {value}\r\n").bytes());
    }
    d
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut data, mut out) = (None, "printer.wav".to_string());
    while let Some(a) = args.next() {
        match a.as_str() {
            "-i" => data = Some(std::fs::read(args.next().expect("-i FILE")).expect("cannot read the data")),
            _ => out = a,
        }
    }
    let fs = 44_100u64;
    let mut printer = Fx800::new();
    let mut sounds = PrinterSounds::new(fs as f32);
    sounds.set_on(true);
    // The bytes come as fast as the mechanism takes them, from 0.1 s on.
    let start = CPU_HZ / 10;
    for b in data.unwrap_or_else(sample) {
        let at = printer.free_at().max(start);
        printer.receive(b, at);
        sounds.add(printer.take_sounds());
    }
    let end = printer.free_at() + CPU_HZ / 2;
    let n = end * fs / CPU_HZ;
    let mut pcm = Vec::with_capacity(n as usize * 4);
    for i in 1..=n {
        let (left, right) = sounds.sample(i * CPU_HZ / fs);
        for s in [left, right] {
            pcm.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for v in [16u32, 1 | 2 << 16, fs as u32, fs as u32 * 4, 4 | 16 << 16] {
        wav.extend(v.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    std::fs::write(&out, wav).expect("cannot write the WAV file");
    println!("{out}: {:.1} s", n as f64 / fs as f64);
}
