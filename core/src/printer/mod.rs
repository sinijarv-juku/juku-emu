//! The printer on the user port (MD §4, §10.7): an Epson FX-800 on PPI #2,
//! its data on port A, STROBE from PC7, ACKNLG to PC6 and BUSY to PB1.
//!
//! [`Printer`] is its parallel interface: each byte the guest strobes in is
//! acknowledged on the interface's timing, kept for the host, which takes
//! it with [`Printer::take`], and put in the printer's 8 KB input buffer,
//! from which the mechanism, [`escp::Fx800`], takes it when it is free and
//! prints it, at the real printer's speed, on the sheet in the printer.
//! While the buffer is full, BUSY stays high, and a byte strobed in all
//! the same is acknowledged once there is room. The machine asks for the
//! lines' levels when the guest reads PPI #2, and the host's view of the
//! mechanism brings it up to the machine's time, so the printer needs no
//! events of its own.
//!
//! Printed dots are strikes of the head's 9 pins, placed in 1/1440" across
//! and 1/432" down the sheet: units that hold every pitch and density of
//! the printer, and its paper steps of 1/216".

pub mod drawing;
pub mod escp;
pub mod export;
pub mod font;
pub mod render;
pub mod sound;

use std::collections::VecDeque;

use crate::machine::CPU_HZ;
use crate::snapshot::{Reader, Writer};

/// Horizontal and vertical units per inch.
pub const X_PER_INCH: i32 = 1440;
pub const Y_PER_INCH: i32 = 432;

/// The head's pins are 1/72" apart.
pub const PIN_PITCH: i32 = Y_PER_INCH / 72;

/// Tenths of a millimetre in horizontal and vertical units.
pub fn mm_x(tenths: i32) -> i32 {
    (tenths * X_PER_INCH + 127) / 254
}
pub fn mm_y(tenths: i32) -> i32 {
    (tenths * Y_PER_INCH + 127) / 254
}

/// One firing of the head: bit k of `pins` is a dot k pin pitches below
/// `y`, the top pin's place. Positions are dot centres from the sheet's
/// top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strike {
    pub x: i32,
    pub y: i32,
    pub pins: u16,
}

/// A character printed: its cell, from the top of the line, and what it
/// is, for a text layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMark {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub ch: char,
}

/// A sheet of paper and what is printed on it, in the order printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub width: i32,
    pub height: i32,
    pub strikes: Vec<Strike>,
    pub text: Vec<TextMark>,
}

impl Sheet {
    /// A blank A4 sheet, 210 × 297 mm.
    pub fn a4() -> Sheet {
        Sheet { width: mm_x(2100), height: mm_y(2970), strikes: Vec::new(), text: Vec::new() }
    }
}

/// Epson's timing chart: ACKNLG is low for about 7 µs, and BUSY, high
/// from STROBE, falls about 5 µs into it. The chart gives no time from
/// STROBE to ACKNLG; 10 µs is assumed.
const ACK_AT: u64 = 10 * CPU_HZ / 1_000_000;
const ACK_WIDTH: u64 = 7 * CPU_HZ / 1_000_000;
const BUSY_END: u64 = ACK_AT + 5 * CPU_HZ / 1_000_000;

/// The input buffer (FX-850 manual, appendix A).
const BUFFER: usize = 8 * 1024;

/// The most bytes kept for the host before the oldest are dropped.
const MAX_RECEIVED: usize = 1 << 20;

/// What the printer drives into the PPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    /// ACKNLG went low since the last call: the PPI must see the edge even
    /// if the pulse is over.
    pub ack_fell: bool,
    /// ACKNLG's level now (high = idle).
    pub ack: bool,
    /// BUSY's level now (high = cannot take a byte).
    pub busy: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Printer {
    /// The cycle of the strobe being acknowledged, and whether its
    /// ACKNLG's falling edge has been reported.
    strobe: Option<(u64, bool)>,
    /// Bytes received and not yet taken by the host.
    received: Vec<u8>,
    /// Bytes received and not yet taken by the mechanism, with when they
    /// were, and one strobed in while the buffer was full.
    buffer: VecDeque<(u8, u64)>,
    waiting: Option<u8>,
    mechanism: escp::Fx800,
}

impl Printer {
    pub fn new() -> Printer {
        Printer::default()
    }

    /// STROBE fell at `now` with `data` on the data lines. A strobe while
    /// BUSY is high is not taken.
    pub fn strobe(&mut self, now: u64, data: u8) {
        if self.waiting.is_some() || self.strobe.is_some_and(|(at, _)| now < at + BUSY_END) {
            return;
        }
        if self.received.len() >= MAX_RECEIVED {
            self.received.drain(..MAX_RECEIVED / 2);
        }
        self.received.push(data);
        self.advance(now);
        if self.buffer.len() < BUFFER {
            self.buffer.push_back((data, now));
            self.strobe = Some((now, false));
            self.advance(now);
        } else {
            self.waiting = Some(data);
        }
    }

    /// The mechanism takes the bytes it has time for by `now`, and is shown
    /// at `now`.
    pub fn advance(&mut self, now: u64) {
        self.mechanism.advance(now);
        while self.mechanism.free_at() <= now
            && let Some((b, at)) = self.buffer.pop_front()
        {
            self.mechanism.receive(b, at);
            self.mechanism.advance(now);
        }
    }

    /// The lines' levels at `now`.
    pub fn lines(&mut self, now: u64) -> Lines {
        self.advance(now);
        // A byte waiting for room is taken, and acknowledged, once there is.
        if let Some(data) = self.waiting
            && self.buffer.len() < BUFFER
        {
            self.waiting = None;
            self.buffer.push_back((data, now));
            self.strobe = Some((now, false));
            self.advance(now);
        }
        let full = self.waiting.is_some() || self.buffer.len() >= BUFFER;
        let Some((at, reported)) = self.strobe.filter(|_| self.waiting.is_none()) else {
            return Lines { ack_fell: false, ack: true, busy: full };
        };
        let ack_fell = !reported && now >= at + ACK_AT;
        if now >= at + ACK_AT + ACK_WIDTH {
            self.strobe = None;
            return Lines { ack_fell, ack: true, busy: full };
        }
        if ack_fell {
            self.strobe = Some((at, true));
        }
        Lines { ack_fell, ack: now < at + ACK_AT, busy: full || now < at + BUSY_END }
    }

    /// The printer is switched off and on at `now`, as with the machine:
    /// the bytes in its buffer, and one waiting for room, are lost, and the
    /// mechanism starts again (`Fx800::power_cycle`). The bytes kept for
    /// the host stay.
    pub fn power_cycle(&mut self, now: u64) {
        self.strobe = None;
        self.buffer.clear();
        self.waiting = None;
        self.mechanism.power_cycle(now);
    }

    /// The bytes received since the last call.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.received)
    }

    /// The mechanism: the sheet in it, the printed ones, the paper release.
    /// Bring it up to the time first (`advance`).
    pub fn mechanism(&mut self) -> &mut escp::Fx800 {
        &mut self.mechanism
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        w.opt_u64(self.strobe.map(|(at, _)| at));
        w.bool(self.strobe.is_some_and(|(_, reported)| reported));
        w.blob(&self.received);
        w.blob(&self.buffer.iter().map(|&(b, _)| b).collect::<Vec<u8>>());
        for &(_, at) in &self.buffer {
            w.u64(at);
        }
        w.opt_u64(self.waiting.map(u64::from));
        self.mechanism.save(w);
    }

    pub(crate) fn load(r: &mut Reader) -> Option<Printer> {
        let at = r.opt_u64()?;
        let reported = r.bool()?;
        let received = r.blob()?.to_vec();
        let bytes = r.blob()?.to_vec();
        if received.len() > MAX_RECEIVED || bytes.len() > BUFFER {
            return None;
        }
        let mut buffer = VecDeque::new();
        for b in bytes {
            buffer.push_back((b, r.u64()?));
        }
        let waiting = r.opt_u64()?.map(|b| b as u8);
        let mechanism = escp::Fx800::load(r)?;
        Some(Printer { strobe: at.map(|at| (at, reported)), received, buffer, waiting, mechanism })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_is_acknowledged() {
        let mut p = Printer::new();
        assert_eq!(p.lines(0), Lines { ack_fell: false, ack: true, busy: false });
        p.strobe(100, b'A');
        assert_eq!(p.lines(100), Lines { ack_fell: false, ack: true, busy: true });
        assert_eq!(p.lines(100 + ACK_AT), Lines { ack_fell: true, ack: false, busy: true });
        assert_eq!(p.lines(100 + ACK_AT + 1), Lines { ack_fell: false, ack: false, busy: true });
        assert_eq!(p.lines(100 + BUSY_END), Lines { ack_fell: false, ack: false, busy: false });
        assert_eq!(p.lines(100 + ACK_AT + ACK_WIDTH), Lines { ack_fell: false, ack: true, busy: false });
        assert_eq!(p.take(), b"A");
        assert!(p.take().is_empty());
    }

    #[test]
    fn a_pulse_missed_whole_is_still_reported() {
        let mut p = Printer::new();
        p.strobe(0, 1);
        assert_eq!(p.lines(1000), Lines { ack_fell: true, ack: true, busy: false });
        assert_eq!(p.lines(1001), Lines { ack_fell: false, ack: true, busy: false });
    }

    #[test]
    fn a_full_buffer_holds_the_next_byte_until_there_is_room() {
        let mut p = Printer::new();
        let mut now = 0;
        // Lines of 80 characters keep the head busy while the buffer fills.
        let line: Vec<u8> = [b'x'; 80].into_iter().chain(*b"\r\n").collect();
        let (mut sent, mut last) = (0, 0);
        loop {
            if !p.lines(now).busy {
                p.strobe(now, line[sent % line.len()]);
                (sent, last) = (sent + 1, now);
            } else if now >= last + BUSY_END {
                break; // busy past the strobe's own BUSY: the buffer is full
            }
            now += BUSY_END;
        }
        assert!(sent > BUFFER && sent < BUFFER + 200, "{sent}");
        // Strobed while full: no ACKNLG until the head has printed a line.
        p.strobe(now, b'y');
        let full = now;
        while !p.lines(now).ack_fell {
            now += 1000;
        }
        assert!(now - full > CPU_HZ / 10);
        assert_eq!(p.take().len(), sent + 1);
    }

    #[test]
    fn a_strobe_while_busy_is_ignored() {
        let mut p = Printer::new();
        p.strobe(0, 1);
        p.strobe(BUSY_END - 1, 2);
        p.strobe(BUSY_END, 3);
        assert_eq!(p.take(), [1, 3]);
    }
}
