//! Intel 8255A programmable peripheral interface (КР580ВВ55).
//!
//! Mode 0 (basic input and output) for all ports, and mode 1 (strobed
//! output) for port A, which the RomBios and the printer drivers use for
//! the printer on PPI #2 (MD §4). Mode 1 input and mode 2 are not
//! modelled: the Juku uses neither. The machine supplies the input pins'
//! levels on each read and looks at the output pins after each write.

use crate::snapshot::{Reader, Writer};

/// Port C's handshake lines for port A in mode 1 output.
const OBF_A: u8 = 0x80;
const ACK_A: u8 = 0x40;
const INTR_A: u8 = 0x08;

#[derive(Clone, Debug)]
pub struct Ppi {
    /// Output latches of ports A, B and C.
    pub a: u8,
    pub b: u8,
    pub c: u8,
    ctrl: u8,
    /// Mode 1 output: port A's buffer is full (OBF̅ low), set by a write to
    /// port A and cleared by the falling edge of ACK̅.
    obf: bool,
    /// The level on PC6, ACK̅ in mode 1, as last given by `set_ack`.
    ack: bool,
    /// Port A's interrupt enable, set and cleared through PC6's bit set and
    /// reset.
    inte_a: bool,
}

impl Default for Ppi {
    fn default() -> Ppi {
        Ppi::new()
    }
}

impl Ppi {
    pub fn new() -> Ppi {
        Ppi { a: 0, b: 0, c: 0, ctrl: 0x9B, obf: false, ack: true, inte_a: false }
    }

    /// RESET input: all ports become inputs, latches are cleared.
    pub fn reset(&mut self) {
        *self = Ppi { ack: self.ack, ..Ppi::new() };
    }

    /// Whether port A is in mode 1 as an output.
    fn a_strobed_out(&self) -> bool {
        self.ctrl & 0x70 == 0x20
    }

    /// INTRA: the buffer has been taken and ACK̅ is back high.
    fn intr_a(&self) -> bool {
        self.inte_a && !self.obf && self.ack
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg & 3 {
            0 => {
                self.a = v;
                if self.a_strobed_out() {
                    self.obf = true;
                }
            }
            1 => self.b = v,
            2 if self.a_strobed_out() => {
                // The handshake bits are not the latch's.
                self.c = (self.c & (OBF_A | ACK_A | INTR_A)) | (v & !(OBF_A | ACK_A | INTR_A));
            }
            2 => self.c = v,
            _ if v & 0x80 != 0 => {
                // Mode set: clears all output latches and the handshake.
                self.ctrl = v;
                self.a = 0;
                self.b = 0;
                self.c = 0;
                self.obf = false;
                self.inte_a = false;
            }
            _ => {
                // Port C bit set/reset. In mode 1 output, PC6's is INTE A.
                let n = (v >> 1) & 7;
                if n == 6 && self.a_strobed_out() {
                    self.inte_a = v & 1 != 0;
                    return;
                }
                let bit = 1 << n;
                if v & 1 != 0 {
                    self.c |= bit;
                } else {
                    self.c &= !bit;
                }
            }
        }
    }

    /// The level on PC6, ACK̅ of port A in mode 1. Its falling edge empties
    /// the output buffer.
    pub fn set_ack(&mut self, level: bool) {
        if self.ack && !level && self.a_strobed_out() {
            self.obf = false;
        }
        self.ack = level;
    }

    /// The level port A drives, all ones while it is an input.
    pub fn a_pins(&self) -> u8 {
        if self.ctrl & 0x10 != 0 { 0xFF } else { self.a }
    }

    /// The level on PC7: OBF̅ in mode 1, the latch while the upper half of
    /// port C is an output, high (pulled up) while it is an input.
    pub fn pc7(&self) -> bool {
        if self.a_strobed_out() {
            !self.obf
        } else {
            self.ctrl & 0x08 != 0 || self.c & 0x80 != 0
        }
    }

    /// Reads a register. `ext` gives the levels on the A, B and C pins, used
    /// for whichever ports (or port C halves) are inputs.
    pub fn read(&self, reg: u8, ext: [u8; 3]) -> u8 {
        let pick = |latch: u8, pins: u8, input_mask: u8| (latch & !input_mask) | (pins & input_mask);
        match reg & 3 {
            0 => pick(self.a, ext[0], if self.ctrl & 0x10 != 0 { 0xFF } else { 0 }),
            1 => pick(self.b, ext[1], if self.ctrl & 0x02 != 0 { 0xFF } else { 0 }),
            2 => {
                let mut m = 0;
                if self.ctrl & 0x08 != 0 {
                    m |= 0xF0;
                }
                if self.ctrl & 0x01 != 0 {
                    m |= 0x0F;
                }
                let v = pick(self.c, ext[2], m);
                if self.a_strobed_out() {
                    // The status word: OBF̅, INTE A and INTR A in place of
                    // the pins.
                    let status = if self.obf { 0 } else { OBF_A } | if self.inte_a { ACK_A } else { 0 } | if self.intr_a() { INTR_A } else { 0 };
                    (v & !(OBF_A | ACK_A | INTR_A)) | status
                } else {
                    v
                }
            }
            _ => 0xFF,
        }
    }
}

/// Snapshot state (spec §4.6).
impl Ppi {
    pub(crate) fn save(&self, w: &mut Writer) {
        w.bytes(&[self.a, self.b, self.c, self.ctrl]);
        w.u8(self.obf as u8 | (self.ack as u8) << 1 | (self.inte_a as u8) << 2);
    }

    /// Release 0.6.0's files have no handshake byte. Its PPI took every
    /// mode for mode 0, so a bit set of PC6 that was INTE A went into the
    /// latch, and the buffer was never full.
    pub(crate) fn load(r: &mut Reader) -> Option<Ppi> {
        let [a, b, mut c, ctrl] = r.array()?;
        let flags = match r.u8() {
            Some(f) => f,
            None => {
                let mut f = 0x02;
                if ctrl & 0x70 == 0x20 && c & ACK_A != 0 {
                    c &= !ACK_A;
                    f |= 0x04;
                }
                f
            }
        };
        (flags < 8).then_some(Ppi { a, b, c, ctrl, obf: flags & 1 != 0, ack: flags & 2 != 0, inte_a: flags & 4 != 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_word_sets_directions_and_clears_latches() {
        let mut p = Ppi::new();
        p.write(0, 0x55);
        p.write(3, 0x82); // A out, B in, C out
        assert_eq!(p.a, 0);
        p.write(0, 0x27);
        assert_eq!(p.read(0, [0xFF; 3]), 0x27);
        assert_eq!(p.read(1, [0x3C, 0x5A, 0xFF]), 0x5A);
        assert_eq!(p.read(2, [0xFF; 3]), 0x00);
    }

    #[test]
    fn port_c_bit_set_reset() {
        let mut p = Ppi::new();
        p.write(3, 0x82);
        p.write(3, 0x0F); // set PC7
        assert_eq!(p.c, 0x80);
        p.write(3, 0x0E); // reset PC7
        assert_eq!(p.c, 0x00);
        p.write(3, 0x03); // set PC1
        assert_eq!(p.c, 0x02);
    }

    /// The RomBios's printer setup (ROM 06B0h): mode 1 output on port A,
    /// INTE A on, PC5 high.
    fn printer_port() -> Ppi {
        let mut p = Ppi::new();
        for v in [0xA2, 0x0D, 0x0B] {
            p.write(3, v);
        }
        p
    }

    #[test]
    fn mode_1_output_handshake() {
        let mut p = printer_port();
        assert_eq!(p.read(2, [0xFF; 3]) & 0xE8, 0xE8, "OBF̅ high, INTE A, INTR A");
        assert!(p.pc7());
        p.write(0, b'A');
        assert_eq!(p.a_pins(), b'A');
        assert!(!p.pc7(), "OBF̅ is the strobe");
        assert_eq!(p.read(2, [0xFF; 3]) & 0x88, 0, "buffer full, no INTR");
        p.set_ack(false);
        assert!(p.pc7(), "ACK̅ empties the buffer");
        assert_eq!(p.read(2, [0xFF; 3]) & 0x08, 0, "no INTR while ACK̅ is low");
        p.set_ack(true);
        assert_eq!(p.read(2, [0xFF; 3]) & 0x08, 0x08);
    }

    #[test]
    fn mode_1_keeps_the_handshake_bits_out_of_the_latch() {
        let mut p = printer_port();
        assert_eq!(p.c, 0x20, "PC5 set, PC6's bit set went to INTE A");
        p.write(2, 0xFF);
        assert_eq!(p.c, 0x37);
        p.write(3, 0x0C); // INTE A off
        assert_eq!(p.read(2, [0xFF; 3]) & 0x48, 0);
        p.write(3, 0x82);
        assert!(!p.pc7(), "mode 0 with PC upper out: the latch, cleared");
        p.write(3, 0x0F);
        assert!(p.pc7());
        p.write(3, 0x0E);
        assert!(!p.pc7());
    }

    #[test]
    fn snapshot_round_trip_and_version_5() {
        let mut p = printer_port();
        p.write(0, 1);
        let mut w = Writer::new();
        p.save(&mut w);
        let bytes = w.into_bytes();
        let q = Ppi::load(&mut Reader::new(&bytes)).unwrap();
        assert_eq!((q.obf, q.ack, q.inte_a, q.c), (true, true, true, 0x20));

        // Release 0.6.0 put the bit set of PC6 into the latch.
        let q = Ppi::load(&mut Reader::new(&[0, 0, 0x60, 0xA2])).unwrap();
        assert_eq!((q.obf, q.ack, q.inte_a, q.c), (false, true, true, 0x20));
    }

    #[test]
    fn inputs_after_reset() {
        let p = Ppi::new();
        assert_eq!(p.read(0, [0x12, 0x34, 0x56]), 0x12);
        assert_eq!(p.read(2, [0x12, 0x34, 0x56]), 0x56);
    }
}
