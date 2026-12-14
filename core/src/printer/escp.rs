//! The FX-800's command interpreter (ESC/P, as the FX-850's manual has it)
//! and its paper: what each byte received does to the print line, the
//! head's position and the sheet in the printer (MD §10.7).
//!
//! The printer is modelled as fed with A4 single sheets: one is loaded at
//! the top of its printable area, and goes to the stack of printed sheets
//! when the paper-out sensor finds its end, or when it runs out of the
//! printer, and the next is loaded.
//!
//! The mechanism is timed in machine cycles. A byte is taken when the
//! mechanism is free ([`Fx800::free_at`]); what it does to the sheet is
//! worked out at once, and the motions it starts, a pass of the head or a
//! feed of the paper, keep the mechanism busy for as long as the real one
//! takes. The sheet, its strikes and the head are shown as they are at the
//! time [`Fx800::advance`] was last given: a line appears as the head
//! crosses it.

use std::cmp::Reverse;

use super::font::{self, CELL, Draft};
use super::sound::Event;
use super::{PIN_PITCH, Sheet, Strike, TextMark, X_PER_INCH, Y_PER_INCH, mm_x, mm_y};
use crate::machine::CPU_HZ;
use crate::snapshot::{Reader, Writer};

const ESC: u8 = 0x1B;

/// Single sheets: the printable area starts 8.5 mm from the top, and the
/// paper-out sensor stops printing 22 mm from the bottom (FX-850 manual,
/// appendix A).
pub fn top() -> i32 {
    mm_y(85)
}
pub fn bottom() -> i32 {
    mm_y(220)
}

/// The head's column 0 on the sheet: the edge guide set so that 80
/// columns at 10 cpi are centred on A4.
pub fn left() -> i32 {
    (mm_x(2100) - 80 * 144) / 2
}

/// Horizontal units of a draft column: 1/120" at 10 cpi, 1/144" at 12 cpi,
/// and condensed, 12 columns in 7/120" or 6/120".
const PICA: i32 = 12;
const ELITE: i32 = 10;
const PICA_CONDENSED: i32 = 7;
const ELITE_CONDENSED: i32 = 6;

/// Superscript and subscript rows are 2/3 of the pin pitch apart, printed
/// in passes, and subscripts begin three pins down.
const SCRIPT_PITCH: i32 = PIN_PITCH * 2 / 3;

/// Graphics densities of ESC * m, as units per column: 60, 120, 120
/// (high speed), 240, 80, 72, 90 and 144 dots per inch.
const GRAPHICS_UNIT: [i32; 8] = [24, 12, 12, 6, 18, 20, 16, 10];

/// The mechanism's speeds. The head prints draft at 20" a second, 200
/// characters a second at 10 cpi and 240 at 12, as Epson's FX-86e manual
/// has it (appendix F; the FX-86e is the FX-800's North American model,
/// which Epson's service manual covers with it), and as a video of an
/// FX-86e's self-test has it: 80 characters in 0.4 s, the carriage motor
/// stepping at 2400 Hz. NLQ prints a line in two passes, one each way, at
/// 10" a second, as a video of an FX-800 printing NLQ has it: characters
/// at 100 Hz, the motor stepping at 1200 Hz; the manual's 40 characters a
/// second at 10 cpi is about what the two passes and their turns make.
/// Double-strike draft prints a line in two passes too, at draft speed.
/// The head moves to where a line starts at draft speed. Emphasized draft
/// prints at half speed, as does ESC s 1, and the graphics densities that
/// put dots closer than draft's. Paper feeds at 3.6" a second (single
/// sheets, 48 ms a line of 1/6"), the FX-850 manual's figure (appendix A),
/// as the FX-86e's gives none. In 1/1440" or 1/432" a second.
const DRAFT_SPEED: i32 = 20 * X_PER_INCH;
const NLQ_SPEED: i32 = 10 * X_PER_INCH;
const FEED_SPEED: i32 = 36 * Y_PER_INCH / 10;

/// A step of the carriage motor, 1/120", and of the paper feed's, 1/216".
const CARRIAGE_STEP: i32 = X_PER_INCH / 120;
const FEED_STEP: i32 = Y_PER_INCH / 216;
/// The most sound events kept until the speaker takes them.
const MAX_SOUNDS: usize = 1 << 15;

/// The head's stop, and its start, at the ends of a pass, in machine
/// cycles: the paper feeds while the head stops. In a video of an FX-86e
/// printing its self-test both ways, a line's last dot and the next
/// line's first are 0.15 s apart, the line feed between them, as an
/// FX-800's passes are in another.
const TURN: u64 = 75 * CPU_HZ / 1000;
/// How long motions are kept after they end, in machine cycles: the
/// mechanism may be shown at a time behind the bytes it has taken, by as
/// long as the machine has run ahead of real time in one instruction, its
/// longest wait for the floppy disk controller being 1.2 s
/// (`Machine::printer`).
const KEEP: u64 = 2 * CPU_HZ;

/// Marks a strike of the line being collected that the head prints on its
/// second pass: NLQ's rows between the pins' and double-strike's second
/// line. Pins use the low nine bits.
const SECOND: u16 = 1 << 15;

/// Machine cycles to cover `units` at `speed` units a second.
fn cycles(units: i32, speed: i32) -> u64 {
    units.unsigned_abs() as u64 * CPU_HZ / speed.max(1) as u64
}

/// Where something moving from `a` to `b` between `from` and `to` is at
/// `now`.
fn between(a: i32, b: i32, from: u64, to: u64, now: u64) -> i32 {
    if to <= from {
        return b;
    }
    let done = (now.clamp(from, to) - from) as i64;
    a + ((b - a) as i64 * done / (to - from) as i64) as i32
}

/// A motion of the mechanism, in machine cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    /// The head goes from `from` to `start` by `print`, then prints across
    /// to `end` by `until`: strikes `first..last` of sheet `loaded`, which
    /// are in the order printed. `y` is the top pin's place.
    Pass { loaded: u32, y: i32, from: i32, start: i32, end: i32, at: u64, print: u64, until: u64, first: u32, last: u32 },
    /// The paper moves the top pin's place from `from` to `to`, the head at
    /// `x`.
    Feed { x: i32, from: i32, to: i32, at: u64, until: u64 },
    /// The sheet that went out goes to the stack, and the next is shown.
    Load { at: u64 },
}

/// The print modes and settings ESC @ resets.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Modes {
    elite: bool,
    condensed: bool,
    proportional: bool,
    emphasized: bool,
    double_strike: bool,
    double_wide: bool,
    /// SO's double width, to the end of the line.
    double_wide_line: bool,
    double_high: bool,
    italic: bool,
    underline: bool,
    /// 0 none, 1 superscript, 2 subscript.
    script: u8,
    nlq: bool,
    nlq_font: u8,
    national: u8,
    table: u8,
    user_set: bool,
    /// ESC 6: codes 80h-9Fh print.
    upper_printable: bool,
    /// ESC I 1: the codes it names print.
    controls_printable: bool,
    /// ESC = and ESC >: the MSB of incoming data, if set.
    msb: Option<bool>,
    /// Line spacing and page length in 1/432".
    spacing: i32,
    page_length: i32,
    skip_perforation: i32,
    /// Margins in 1/1440" from column 0.
    left: i32,
    right: i32,
    /// Added after each character, 1/1440".
    extra_space: i32,
    /// 0 left, 1 centred, 2 right, 3 full (printed as left).
    justify: u8,
    unidirectional: bool,
    half_speed: bool,
    sensor: bool,
    /// The modes ESC K, L, Y and Z select.
    graphics: [u8; 4],
    /// Horizontal tabs from the left margin, 1/1440"; vertical tabs from the
    /// top of form, 1/432", by channel.
    htabs: Vec<i32>,
    vtabs: [Vec<i32>; 8],
    channel: u8,
}

impl Default for Modes {
    fn default() -> Modes {
        Modes {
            elite: false,
            condensed: false,
            proportional: false,
            emphasized: false,
            double_strike: false,
            double_wide: false,
            double_wide_line: false,
            double_high: false,
            italic: false,
            underline: false,
            script: 0,
            nlq: false,
            nlq_font: 0,
            national: 0,
            table: 0,
            user_set: false,
            upper_printable: false,
            controls_printable: false,
            msb: None,
            spacing: 72,
            // DIP switch 2-1 on: 12", the setting for A4.
            page_length: 12 * 432,
            skip_perforation: 0,
            left: 0,
            right: 80 * 144,
            extra_space: 0,
            justify: 0,
            unidirectional: false,
            half_speed: false,
            sensor: true,
            graphics: [0, 1, 2, 3],
            htabs: (1..=32).map(|k| k * 8 * 144).collect(),
            vtabs: Default::default(),
            channel: 0,
        }
    }
}

/// What has been put on the print line and is not printed yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    /// Head coordinates: x from column 0, y from the line's top pin.
    strikes: Vec<Strike>,
    text: Vec<TextMark>,
    /// Characters and graphics: where their strikes and text start, the
    /// head's position before and after, and whether it is a character.
    pieces: Vec<Piece>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    strikes: u32,
    text: u32,
    from: i32,
    to: i32,
    character: bool,
    /// How fast the head prints it, 1/1440" a second.
    speed: i32,
}

/// A user-defined character: its rows in cell columns, and the columns its
/// proportional width spans.
type UserChar = (Draft, u8, u8);

#[derive(Clone, Debug)]
pub struct Fx800 {
    m: Modes,
    /// The escape sequence being received.
    command: Vec<u8>,
    deselected: bool,
    user: Vec<Option<UserChar>>,
    line: Line,
    /// The print position, 1/1440" from column 0.
    x: i32,
    /// The top pin's place on the sheet and the top of form, 1/432" from
    /// the sheet's top edge.
    y: i32,
    tof: i32,
    sheet: Sheet,
    printed: Vec<Sheet>,
    bells: u32,
    /// Sheets loaded since power-on, so that a host sees a new one.
    loaded: u32,
    /// The mechanism's time, in machine cycles: when it is free for the
    /// next byte, and the time it is shown at, which may be behind the
    /// bytes taken (`show`).
    clock: u64,
    now: u64,
    /// When the head has stopped after its last pass and can start the
    /// next: the paper may feed before then.
    head_free: u64,
    /// Where the head is across the sheet once its motions are done.
    head_x: i32,
    /// The motions started by the bytes taken, in order, until `KEEP`
    /// after they end.
    motions: Vec<Motion>,
    /// The sheet going out while the next comes in: shown until it is out.
    outgoing: Option<Sheet>,
    /// What the mechanism is to do, for its sound, until taken.
    sounds: Vec<Event>,
}

impl Default for Fx800 {
    fn default() -> Fx800 {
        Fx800::new()
    }
}

impl Fx800 {
    pub fn new() -> Fx800 {
        Fx800 {
            m: Modes::default(),
            command: Vec::new(),
            deselected: false,
            user: vec![None; 256],
            line: Line::default(),
            x: 0,
            y: top(),
            tof: top(),
            sheet: Sheet::a4(),
            printed: Vec::new(),
            bells: 0,
            loaded: 0,
            clock: 0,
            now: 0,
            head_free: 0,
            head_x: left(),
            motions: Vec::new(),
            outgoing: None,
            sounds: Vec::new(),
        }
    }

    /// What the mechanism has planned to do since the last call, for its
    /// sound, in the order it does it.
    pub fn take_sounds(&mut self) -> std::vec::Drain<'_, Event> {
        self.sounds.drain(..)
    }

    fn sound(&mut self, event: Event) {
        if self.sounds.len() < MAX_SOUNDS {
            self.sounds.push(event);
        }
    }

    /// Whether the sheet going out is still shown.
    fn outgoing_shown(&self) -> bool {
        self.outgoing.is_some() && self.motions.iter().any(|m| matches!(*m, Motion::Load { at } if self.now < at))
    }

    /// The sheet in the printer, as shown: the one going out until it is
    /// out.
    pub fn sheet(&self) -> &Sheet {
        match &self.outgoing {
            Some(sheet) if self.outgoing_shown() => sheet,
            _ => &self.sheet,
        }
    }

    /// How many sheets have been loaded since power-on, as shown: it
    /// changes when a new sheet goes in.
    pub fn sheets_loaded(&self) -> u32 {
        self.loaded.wrapping_sub(self.outgoing_shown() as u32)
    }

    /// How many of the shown sheet's strikes are printed: the others are
    /// on the line the head is printing, or going to print.
    pub fn strikes_printed(&self) -> usize {
        let (loaded, sheet) = (self.sheets_loaded(), self.sheet());
        for m in &self.motions {
            if let Motion::Pass { loaded: l, start, end, print, until, first, last, .. } = *m
                && l == loaded
                && self.now < until
            {
                let (first, last) = (first as usize, (last as usize).min(sheet.strikes.len()));
                let x = between(start, end, print, until, self.now);
                let line = &sheet.strikes[first.min(last)..last];
                let done = if end >= start { line.partition_point(|s| s.x <= x) } else { line.partition_point(|s| s.x >= x) };
                return first + if self.now < print { 0 } else { done };
            }
        }
        sheet.strikes.len()
    }

    /// Where the head is on the shown sheet: across, and the top pin's
    /// place down.
    pub fn head(&self) -> (i32, i32) {
        let now = self.now;
        for m in &self.motions {
            match *m {
                Motion::Pass { y, from, start, end, at, print, until, .. } if now < until => {
                    let x = if now < print { between(from, start, at, print, now) } else { between(start, end, print, until, now) };
                    return (x, y);
                }
                Motion::Feed { x, from, to, at, until } if now < until => return (x, between(from, to, at, until, now)),
                _ => {}
            }
        }
        (self.head_x, self.y)
    }

    /// When the mechanism is free to take the next byte, in machine cycles.
    pub fn free_at(&self) -> u64 {
        self.clock
    }

    /// The mechanism is shown at `now`: a sheet that is out goes to the
    /// stack.
    pub fn advance(&mut self, now: u64) {
        self.now = now;
        if !self.outgoing_shown()
            && let Some(sheet) = self.outgoing.take()
            && !sheet.strikes.is_empty()
        {
            self.printed.push(sheet);
        }
        self.forget(now);
    }

    /// The mechanism is shown at `at` instead, if that is earlier: where
    /// the head was then, and what was printed by then.
    pub fn show(&mut self, at: u64) {
        self.now = self.now.min(at);
    }

    /// Drops the motions that ended `KEEP` before `now`.
    fn forget(&mut self, now: u64) {
        let keep = now.saturating_sub(KEEP);
        self.motions.retain(|m| match *m {
            Motion::Pass { until, .. } | Motion::Feed { until, .. } => until > keep,
            Motion::Load { at } => at > keep,
        });
    }

    /// The sheets printed since the last call, oldest first.
    pub fn take_printed(&mut self) -> Vec<Sheet> {
        std::mem::take(&mut self.printed)
    }

    /// Puts sheets taken back at the front of the printed ones.
    pub fn put_back(&mut self, mut sheets: Vec<Sheet>) {
        sheets.append(&mut self.printed);
        self.printed = sheets;
    }

    /// How many times the beeper sounded since the last call.
    pub fn take_bells(&mut self) -> u32 {
        std::mem::take(&mut self.bells)
    }

    /// The printer is switched off and on at `now`: what it was receiving
    /// and the line it was collecting are lost, and it starts with its
    /// power-on settings, the head at the left. The sheet stays where it
    /// is; a sheet going out is out, and the line being printed is printed
    /// at once.
    pub fn power_cycle(&mut self, now: u64) {
        let fresh = Fx800::new();
        self.m = fresh.m;
        self.command = fresh.command;
        self.deselected = fresh.deselected;
        self.user = fresh.user;
        self.line = fresh.line;
        self.x = 0;
        self.tof = self.y;
        self.head_x = fresh.head_x;
        self.clock = now;
        self.head_free = now;
        self.now = now;
        self.motions.clear();
        self.sounds.clear();
        if let Some(sheet) = self.outgoing.take().filter(|s| !s.strikes.is_empty()) {
            self.printed.push(sheet);
        }
    }

    /// Takes the sheet out at once, as the paper release and a new sheet
    /// do: what is printed on it goes to the stack, with a sheet going out.
    /// The print line stays.
    pub fn eject(&mut self) {
        self.motions.clear();
        let sheets = [self.outgoing.take(), Some(std::mem::replace(&mut self.sheet, Sheet::a4()))];
        self.printed.extend(sheets.into_iter().flatten().filter(|s| !s.strikes.is_empty()));
        self.loaded = self.loaded.wrapping_add(1);
        self.y = top();
        self.tof = top();
    }

    /// The sheet goes out of the printer and the next comes in, in time:
    /// the rest of it feeds out, then the next feeds in to the top of its
    /// printable area.
    fn load_next(&mut self) {
        self.schedule_feed(self.y, self.sheet.height);
        if let Some(sheet) = self.outgoing.take().filter(|s| !s.strikes.is_empty()) {
            self.printed.push(sheet);
        }
        self.outgoing = Some(std::mem::replace(&mut self.sheet, Sheet::a4()));
        self.loaded = self.loaded.wrapping_add(1);
        self.motions.push(Motion::Load { at: self.clock });
        self.schedule_feed(0, top());
        self.y = top();
        self.tof = top();
    }

    /// The paper moves the top pin's place from `from` to `to`.
    fn schedule_feed(&mut self, from: i32, to: i32) {
        if to == from {
            return;
        }
        let at = self.clock;
        self.clock += cycles(to - from, FEED_SPEED);
        self.motions.push(Motion::Feed { x: self.head_x, from, to, at, until: self.clock });
        self.sound(Event::Feed { at, until: self.clock, step: cycles(FEED_STEP, FEED_SPEED) });
    }

    /// The printer takes `b`, received at `at`, when the mechanism is free
    /// (`free_at`).
    pub fn receive(&mut self, b: u8, at: u64) {
        self.clock = self.clock.max(at);
        self.forget(at);
        if let Some(sheet) = self.outgoing.take().filter(|s| !s.strikes.is_empty()) {
            self.printed.push(sheet);
        }
        self.take(b);
    }

    fn take(&mut self, b: u8) {
        if !self.command.is_empty() {
            let data_from = match self.command.get(1) {
                Some(b'K' | b'L' | b'Y' | b'Z') => 4,
                Some(b'*' | b'^' | b'&') => 5,
                _ => usize::MAX,
            };
            let b = if self.command.len() < data_from { self.msb(b) } else { b };
            self.command.push(b);
            if complete(&self.command) {
                let command = std::mem::take(&mut self.command);
                self.escape(&command);
            }
            return;
        }
        let b = self.msb(b);
        if self.deselected {
            self.deselected = b != 0x11;
            return;
        }
        let low = b & 0x7F;
        let control = match b {
            0x00..=0x1F => !(self.m.controls_printable && printable_control(b)),
            0x80..=0x9F => !self.m.upper_printable && !(self.m.controls_printable && printable_control(low)),
            _ => false,
        };
        if !control {
            if b == 0x7F {
                self.delete();
            } else {
                self.character(b);
            }
            return;
        }
        match low {
            0x07 => self.bells += 1,
            0x08 => self.backspace(),
            0x09 => self.tab(),
            0x0A => {
                self.m.double_wide_line = false;
                self.line_feed();
            }
            0x0B => {
                self.m.double_wide_line = false;
                self.vertical_tab();
            }
            0x0C => {
                self.m.double_wide_line = false;
                self.form_feed();
            }
            0x0D => self.carriage_return(),
            0x0E => self.m.double_wide_line = true,
            0x0F => self.m.condensed = true,
            0x11 => {}
            0x12 => self.m.condensed = false,
            0x13 => self.deselected = true,
            0x14 => self.m.double_wide_line = false,
            0x18 => {
                self.line = Line::default();
                self.x = self.m.left;
            }
            ESC => self.command.push(ESC),
            _ => {}
        }
    }

    fn msb(&self, b: u8) -> u8 {
        match self.m.msb {
            Some(true) => b | 0x80,
            Some(false) => b & 0x7F,
            None => b,
        }
    }

    fn escape(&mut self, c: &[u8]) {
        let n = c.get(2).copied().unwrap_or(0);
        let on = n & 1 != 0;
        let word = |i: usize| c[i] as u16 | (c[i + 1] as u16) << 8;
        match c[1] {
            b'@' => {
                self.line = Line::default();
                self.m = Modes::default();
                self.x = 0;
                self.tof = self.y;
            }
            0x19 | b'<' => {}
            b'U' => self.m.unidirectional = on,
            b's' => self.m.half_speed = on,
            b'8' => self.m.sensor = false,
            b'9' => self.m.sensor = true,
            b'=' => self.m.msb = Some(false),
            b'>' => self.m.msb = Some(true),
            b'#' => self.m.msb = None,
            b'C' if n == 0 => {
                self.m.page_length = c[3] as i32 * 432;
                self.m.skip_perforation = 0;
                self.tof = self.y;
            }
            b'C' => {
                self.m.page_length = n as i32 * self.m.spacing;
                self.m.skip_perforation = 0;
                self.tof = self.y;
            }
            b'N' => self.m.skip_perforation = n as i32 * self.m.spacing,
            b'O' => self.m.skip_perforation = 0,
            b'0' => self.m.spacing = 54,
            b'1' => self.m.spacing = 42,
            b'2' => self.m.spacing = 72,
            b'3' => self.m.spacing = 2 * n as i32,
            b'A' => self.m.spacing = 6 * n.min(85) as i32,
            b'J' => {
                self.flush();
                self.feed(2 * n as i32);
            }
            b'B' => self.m.vtabs[0] = self.tabs(&c[2..], self.m.spacing, 16),
            b'b' => self.m.vtabs[n as usize & 7] = self.tabs(&c[3..], self.m.spacing, 16),
            b'/' => self.m.channel = n & 7,
            b'D' => {
                let width = self.cell_width(false);
                self.m.htabs = self.tabs(&c[2..], width, 32);
            }
            b'l' | b'Q' => {
                let width = self.cell_width(false) * n as i32;
                if c[1] == b'l' {
                    if width + 240 <= self.m.right {
                        self.m.left = width;
                    }
                } else if width >= self.m.left + 240 && width <= 80 * 144 {
                    self.m.right = width;
                }
                self.line = Line::default();
                self.m.htabs.clear();
                self.x = self.m.left;
            }
            b'$' => {
                let x = self.m.left + 24 * word(2) as i32;
                if x < self.m.right {
                    self.x = x;
                }
            }
            b'\\' => {
                let x = self.x + 12 * word(2) as i16 as i32;
                if (self.m.left..self.m.right).contains(&x) {
                    self.x = x;
                }
            }
            b'x' => self.m.nlq = on,
            b'k' => self.m.nlq_font = n & 1,
            b'!' => {
                self.m.elite = n & 1 != 0;
                self.m.proportional = n & 2 != 0;
                self.m.condensed = n & 4 != 0;
                self.m.emphasized = n & 8 != 0;
                self.m.double_strike = n & 16 != 0;
                self.m.double_wide = n & 32 != 0;
                self.m.italic = n & 64 != 0;
                self.m.underline = n & 128 != 0;
            }
            b'P' => self.m.elite = false,
            b'M' => self.m.elite = true,
            b'p' => self.m.proportional = on,
            0x0F => self.m.condensed = true,
            0x0E => self.m.double_wide_line = true,
            b'W' => self.m.double_wide = on,
            b'w' => self.m.double_high = on,
            b'E' => self.m.emphasized = true,
            b'F' => self.m.emphasized = false,
            b'G' => self.m.double_strike = true,
            b'H' => self.m.double_strike = false,
            b'S' => self.m.script = 1 + on as u8,
            b'T' => self.m.script = 0,
            b'-' => self.m.underline = on,
            b'a' => self.m.justify = n.min(3),
            b' ' => self.m.extra_space = 12 * n as i32,
            b't' => self.m.table = n & 1,
            b'4' => self.m.italic = true,
            b'5' => self.m.italic = false,
            b'R' if n <= 12 => self.m.national = n,
            b'%' => self.m.user_set = on,
            b'6' => self.m.upper_printable = true,
            b'7' => self.m.upper_printable = false,
            b'I' => self.m.controls_printable = on,
            b':' => {
                for code in 0..=255u8 {
                    let rom = font::character_of(code, self.m.national).and_then(font::draft);
                    self.user[code as usize] = rom.map(|g| {
                        let (first, last) = font::extent(&g).unwrap_or((1, 1));
                        (g, first as u8, last as u8)
                    });
                }
            }
            b'&' => {
                let (first, last) = (c[3], c[4]);
                for (code, data) in (first..=last).zip(c[5..].as_chunks::<12>().0) {
                    self.user[code as usize] = Some(user_char(data));
                }
            }
            b'?' => {
                if let Some(i) = b"KLYZ".iter().position(|&k| k == n) {
                    self.m.graphics[i] = c[3] & 7;
                }
            }
            b'K' | b'L' | b'Y' | b'Z' => {
                let mode = self.m.graphics[b"KLYZ".iter().position(|&k| k == c[1]).unwrap()];
                self.graphics(mode, &c[4..], false);
            }
            b'*' => self.graphics(n & 7, &c[5..], false),
            b'^' => self.graphics(if on { 1 } else { 0 }, &c[5..], true),
            _ => {}
        }
    }

    /// Tab stops from ESC D, B or b: ascending values from 1, ended by 0 or
    /// a smaller one, at most `max`, each `unit` apart.
    fn tabs(&self, values: &[u8], unit: i32, max: usize) -> Vec<i32> {
        let mut out = Vec::new();
        let mut last = 0;
        for &v in values {
            if v <= last || out.len() == max {
                break;
            }
            out.push(v as i32 * unit);
            last = v;
        }
        out
    }

    /// The horizontal unit of a draft column in the current pitch.
    fn column_unit(&self) -> i32 {
        match (self.m.elite, self.m.condensed && !self.m.proportional) {
            (false, false) => PICA,
            (true, false) => ELITE,
            (false, true) => PICA_CONDENSED,
            (true, true) => ELITE_CONDENSED,
        }
    }

    fn double_wide(&self) -> bool {
        self.m.double_wide || self.m.double_wide_line
    }

    /// A character's width in the current size, the one tabs and margins
    /// count in: proportional counts as 10 cpi. With `wide`, double width
    /// counts too.
    fn cell_width(&self, wide: bool) -> i32 {
        let unit = if self.m.proportional { PICA } else { self.column_unit() };
        unit * CELL as i32 * if wide && self.double_wide() { 2 } else { 1 }
    }

    fn carriage_return(&mut self) {
        self.flush();
        self.x = self.m.left;
        self.m.double_wide_line = false;
    }

    /// LF, VT and FF print the line and go to the left margin, as the
    /// buffer starts again (ESC J does not).
    fn line_feed(&mut self) {
        self.flush();
        self.x = self.m.left;
        self.feed(self.m.spacing);
        let skip = self.m.skip_perforation;
        if skip > 0 && self.y - self.tof > self.m.page_length - skip {
            self.next_form();
        }
    }

    fn form_feed(&mut self) {
        self.flush();
        self.x = self.m.left;
        self.next_form();
    }

    fn vertical_tab(&mut self) {
        self.flush();
        self.x = self.m.left;
        let tabs = &self.m.vtabs[self.m.channel as usize];
        if tabs.is_empty() {
            self.feed(self.m.spacing);
            return;
        }
        match tabs.iter().find(|&&t| t > self.y - self.tof) {
            Some(&t) => {
                self.feed(self.tof + t - self.y);
            }
            None => self.next_form(),
        }
    }

    /// Feeds to the next top of form.
    fn next_form(&mut self) {
        let length = self.m.page_length.max(1);
        let mut next = self.tof + length;
        while next <= self.y {
            next += length;
        }
        if !self.feed(next - self.y) {
            self.tof = self.y;
        }
    }

    /// Moves the paper up by `units`. Past the paper-out sensor's place, or
    /// past the sheet's end with the sensor off, the sheet comes out and a
    /// new one goes in: then the result is true.
    fn feed(&mut self, units: i32) -> bool {
        let end = self.sheet.height - if self.m.sensor { bottom() } else { 0 };
        let out = self.y + units > end;
        if out {
            self.load_next();
        } else {
            self.schedule_feed(self.y, self.y + units);
            self.y += units;
        }
        out
    }

    fn backspace(&mut self) {
        if self.m.justify != 0 {
            return;
        }
        self.flush();
        self.x = (self.x - self.cell_width(true)).max(self.m.left);
    }

    fn tab(&mut self) {
        if self.m.justify != 0 {
            return;
        }
        let from = self.x - self.m.left;
        if let Some(&t) = self.m.htabs.iter().find(|&&t| t > from)
            && self.m.left + t < self.m.right
        {
            self.x = self.m.left + t;
        }
    }

    fn delete(&mut self) {
        if let Some(p) = self.line.pieces.last().filter(|p| p.character).copied() {
            self.line.pieces.pop();
            self.line.strikes.truncate(p.strikes as usize);
            self.line.text.truncate(p.text as usize);
            self.x = p.from;
        }
    }

    /// Prints the line: its strikes go on the sheet at the head's place, in
    /// a pass of the head that goes from the end nearer to it, or with
    /// graphics or ESC U 1 from the left, at the speed of its slowest piece.
    fn flush(&mut self) {
        if self.line.pieces.is_empty() {
            return;
        }
        let line = std::mem::take(&mut self.line);
        let first = self.sheet.strikes.len();
        let end = line.pieces.iter().map(|p| p.to).max().unwrap_or(0);
        let shift = match self.m.justify {
            1 => (self.m.right - end) / 2,
            2 => self.m.right - end,
            _ => 0,
        }
        .max(0);
        let (dx, dy) = (left() + shift, self.y);
        let height = self.sheet.height;
        self.sheet.strikes.extend(
            line.strikes
                .iter()
                .map(|s| Strike { x: s.x + dx, y: s.y + dy, pins: s.pins })
                .filter(|s| s.y < height),
        );
        self.sheet.text.extend(
            line.text.iter().map(|t| TextMark { x: t.x + dx, y: t.y + dy, ..*t }).filter(|t| t.y < height),
        );

        let new = &mut self.sheet.strikes[first..];
        let (Some(a), Some(b)) = (new.iter().map(|s| s.x).min(), new.iter().map(|s| s.x).max()) else {
            return;
        };
        // The first pass's strikes, then the second's.
        new.sort_by_key(|s| s.pins & SECOND != 0);
        let second = first + new.partition_point(|s| s.pins & SECOND == 0);
        new.iter_mut().for_each(|s| s.pins &= !SECOND);

        let one_way = self.m.unidirectional || line.pieces.iter().any(|p| !p.character);
        let mut rightward = one_way || (self.head_x - a).abs() <= (self.head_x - b).abs();
        let speed = line.pieces.iter().map(|p| p.speed).min().unwrap_or(DRAFT_SPEED);
        let mut free = self.clock.max(self.head_free);
        for (lo, hi) in [(first, second), (second, self.sheet.strikes.len())] {
            if lo < hi {
                free = self.pass(lo, hi, if rightward { (a, b) } else { (b, a) }, free, speed);
                rightward = one_way || !rightward;
            }
        }
        // The paper may feed while the head stops.
        self.clock = free - TURN;
        self.head_free = free;
    }

    /// The head prints strikes `lo..hi` of the sheet in a pass from `start`
    /// to `end`, from `at` on: it goes to `start` at draft speed, turns and
    /// prints across at `speed`, a step of the carriage motor every 1/120",
    /// and stops. Returns when it has stopped.
    fn pass(&mut self, lo: usize, hi: usize, (start, end): (i32, i32), at: u64, speed: i32) -> u64 {
        let strikes = &mut self.sheet.strikes[lo..hi];
        if start <= end {
            strikes.sort_by_key(|s| s.x);
        } else {
            strikes.sort_by_key(|s| Reverse(s.x));
        }
        let from = self.head_x;
        let travel = at + cycles(start - from, DRAFT_SPEED);
        let print = travel + TURN;
        let until = print + cycles(end - start, speed);

        if travel > at {
            self.sound(Event::Carriage { at, until: travel, step: cycles(CARRIAGE_STEP, DRAFT_SPEED), from, to: start });
            self.sound(Event::Stop { at: travel, x: start });
        }
        self.sound(Event::Carriage { at: print, until, step: cycles(CARRIAGE_STEP, speed), from: start, to: end });
        let mut i = lo;
        while i < hi {
            let x = self.sheet.strikes[i].x;
            let mut pins = 0;
            while i < hi && self.sheet.strikes[i].x == x {
                pins += self.sheet.strikes[i].pins.count_ones();
                i += 1;
            }
            self.sound(Event::Strike { at: print + cycles(x - start, speed), pins: pins.min(255) as u8, x });
        }
        self.sound(Event::Stop { at: until, x: end });

        let (y, loaded, first, last) = (self.y, self.loaded, lo as u32, hi as u32);
        self.motions.push(Motion::Pass { loaded, y, from, start, end, at, print, until, first, last });
        self.head_x = end;
        until + TURN
    }

    /// How fast the head prints characters in the current modes.
    fn speed(&self) -> i32 {
        let slow = !self.m.nlq && self.m.emphasized;
        let speed = if self.m.nlq { NLQ_SPEED } else { DRAFT_SPEED };
        speed / if slow { 2 } else { 1 } / if self.m.half_speed { 2 } else { 1 }
    }

    /// Starts a piece of the line at the print position: if `width` does not
    /// fit before the right margin, the line is printed and the next begun.
    fn begin(&mut self, width: i32) -> Piece {
        if self.x + width > self.m.right && self.x > self.m.left {
            self.carriage_return();
            self.line_feed();
        }
        Piece {
            strikes: self.line.strikes.len() as u32,
            text: self.line.text.len() as u32,
            from: self.x,
            to: self.x + width,
            character: true,
            speed: self.speed(),
        }
    }

    /// Puts dots on the line: `rows`' bit r is a dot `pitch` × r below `dy`.
    /// Rows past the ninth go on further strikes of the head; rows closer
    /// than the pins, on strikes between.
    fn dots(&mut self, x: i32, dy: i32, rows: u32, pitch: i32) {
        if rows == 0 {
            return;
        }
        if pitch == SCRIPT_PITCH {
            for r in 0..32 {
                if rows >> r & 1 != 0 {
                    self.line.strikes.push(Strike { x, y: dy + r * pitch, pins: 1 });
                }
            }
        } else if pitch == PIN_PITCH {
            for k in 0..2 {
                let pins = (rows >> (9 * k) & 0x1FF) as u16;
                if pins != 0 {
                    self.line.strikes.push(Strike { x, y: dy + 9 * PIN_PITCH * k, pins });
                }
            }
        } else {
            // Half the pin pitch: the even rows, then the odd ones a half
            // step lower.
            for odd in 0..2 {
                let mut pins = 0u16;
                for k in 0..9 {
                    pins |= ((rows >> (2 * k + odd) & 1) as u16) << k;
                }
                if pins != 0 {
                    let pass = if odd == 1 { SECOND } else { 0 };
                    self.line.strikes.push(Strike { x, y: dy + odd * pitch, pins: pins | pass });
                }
            }
        }
    }

    fn character(&mut self, code: u8) {
        let user = if self.m.user_set { self.user[code as usize] } else { None };
        let ch = font::character_of(code, self.m.national);
        let rom = ch.and_then(font::draft);
        let glyph = user.map(|u| u.0).or(rom);
        let unit = if self.m.proportional { PICA } else { self.column_unit() };
        let wide = if self.double_wide() { 2 } else { 1 };
        // Proportional characters span their dots and two columns more.
        let (first, columns) = match (self.m.proportional, user, glyph.as_ref().and_then(font::extent)) {
            (false, ..) => (0, CELL as i32),
            (true, Some((_, a, b)), _) if a <= b => (a as i32, (b - a) as i32 + 3),
            (true, _, Some((a, b))) => (a as i32 - 1, (b - a) as i32 + 3),
            (true, ..) => (0, 8),
        };
        let width = columns * unit * wide + self.m.extra_space;
        let mut piece = self.begin(width);
        let x = self.x - first * unit * wide;
        let script = !self.m.double_high && self.m.script != 0;
        let (nlq, dy0) = (self.m.nlq && !script, if self.m.script == 2 && script { 3 * PIN_PITCH } else { 0 });

        if let Some(g) = glyph {
            if nlq {
                let mut g = font::nlq(&g);
                if self.m.italic {
                    g = font::nlq_italic(&g);
                }
                let half = unit / 2;
                for c in 0..32 {
                    let rows = column(&g, c);
                    // Rows 1/144" apart: two passes, or doubled for double height.
                    for w in 0..wide {
                        let cx = x + (c * wide + w) * half;
                        if self.m.double_high {
                            self.dots(cx, 0, rows, PIN_PITCH);
                        } else {
                            self.dots(cx, 0, rows, PIN_PITCH / 2);
                        }
                        if self.m.emphasized {
                            let pitch = if self.m.double_high { PIN_PITCH } else { PIN_PITCH / 2 };
                            self.dots(cx + half, 0, rows, pitch);
                        }
                    }
                }
            } else {
                let mut g = if self.m.italic { font::italic(&g) } else { g };
                if wide == 2 {
                    // Doubled columns half a dot apart: the dots between
                    // the glyph's join its strokes up, as in NLQ.
                    for row in &mut g {
                        *row |= *row << 1 & *row >> 1;
                    }
                }
                let passes: &[i32] = if self.m.double_strike { &[0, 2] } else { &[0] };
                for c in 0..16 {
                    let mut rows = column(&g, c);
                    let mut pitch = PIN_PITCH;
                    if self.m.double_high {
                        rows = double_rows(rows);
                    } else if script {
                        pitch = SCRIPT_PITCH;
                    }
                    for &pass in passes {
                        let n = self.line.strikes.len();
                        for w in 0..wide {
                            let cx = x + (c * wide + w) * unit;
                            self.dots(cx, dy0 + pass, rows, pitch);
                            if self.m.emphasized {
                                self.dots(cx + unit, dy0 + pass, rows, pitch);
                            }
                        }
                        if pass != 0 {
                            self.line.strikes[n..].iter_mut().for_each(|s| s.pins |= SECOND);
                        }
                    }
                }
            }
        }
        if self.m.underline {
            let row = if self.m.double_high { 1 << 17 } else { 1 << 8 };
            let mut ux = self.x;
            while ux < self.x + width {
                self.dots(ux, 0, row, PIN_PITCH);
                ux += unit;
            }
        }
        if let Some(ch) = ch.filter(|&c| c != ' ' && user.is_none()) {
            let h = if self.m.double_high { 16 } else if script { 4 } else { 8 } * PIN_PITCH;
            self.line.text.push(TextMark { x: self.x, y: dy0, w: width, h, ch });
        }
        self.x += width;
        piece.to = self.x;
        self.line.pieces.push(piece);
    }

    /// Bit-image graphics: `data` is a column per byte, its top bit the top
    /// pin, or with `nine`, two bytes, the second's top bit the ninth pin.
    fn graphics(&mut self, mode: u8, data: &[u8], nine: bool) {
        let unit = GRAPHICS_UNIT[mode as usize & 7];
        let lone = matches!(mode, 2 | 3);
        let mut piece = self.begin(0);
        piece.character = false;
        // Densities with dots closer than draft's, 1/120", print at half
        // speed; ESC Y's high speed, with no dot next to another, does not.
        let close = unit < GRAPHICS_UNIT[1] || mode & 7 == 1;
        piece.speed = DRAFT_SPEED / if close { 2 } else { 1 } / if self.m.half_speed { 2 } else { 1 };
        let mut previous = 0;
        let step = if nine { 2 } else { 1 };
        for column in data.chunks_exact(step) {
            if self.x + unit > self.m.right {
                break;
            }
            let mut pins = column[0].reverse_bits() as u32;
            if nine {
                pins |= ((column[1] >> 7) as u32) << 8;
            }
            if lone {
                pins &= !previous;
            }
            previous = pins;
            self.dots(self.x, 0, pins, PIN_PITCH);
            self.x += unit;
        }
        piece.to = self.x;
        self.line.pieces.push(piece);
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        let m = &self.m;
        let flags = [
            m.elite,
            m.condensed,
            m.proportional,
            m.emphasized,
            m.double_strike,
            m.double_wide,
            m.double_wide_line,
            m.double_high,
            m.italic,
            m.underline,
            m.nlq,
            m.user_set,
            m.upper_printable,
            m.controls_printable,
            m.unidirectional,
            m.half_speed,
            m.sensor,
            self.deselected,
        ];
        w.u32(flags.iter().enumerate().fold(0, |a, (i, &f)| a | (f as u32) << i));
        for v in [m.script, m.nlq_font, m.national, m.table, m.msb.map_or(0, |b| 1 + b as u8), m.justify, m.channel] {
            w.u8(v);
        }
        w.bytes(&m.graphics);
        for v in [m.spacing, m.page_length, m.skip_perforation, m.left, m.right, m.extra_space, self.x, self.y, self.tof] {
            w.i32(v);
        }
        w.u32(self.bells);
        put_i32s(w, &m.htabs);
        for t in &m.vtabs {
            put_i32s(w, t);
        }
        w.blob(&self.command);
        let mut user = Vec::new();
        for (code, u) in self.user.iter().enumerate() {
            if let Some((g, a, b)) = u {
                user.push(code as u8);
                user.extend(g.iter().flat_map(|r| r.to_le_bytes()));
                user.extend([*a, *b]);
            }
        }
        w.blob(&user);
        let mut pieces = Vec::new();
        for p in &self.line.pieces {
            for v in [p.strikes as i32, p.text as i32, p.from, p.to, p.character as i32, p.speed] {
                pieces.extend(v.to_le_bytes());
            }
        }
        w.blob(&pieces);
        put_marks(w, &self.line.strikes, &self.line.text);
        w.u32(self.printed.len() as u32 + 2);
        let blank = Sheet::default();
        for sheet in self.printed.iter().chain([self.outgoing.as_ref().unwrap_or(&blank), &self.sheet]) {
            w.i32(sheet.width);
            w.i32(sheet.height);
            put_marks(w, &sheet.strikes, &sheet.text);
        }
        w.u32(self.loaded);
        // Not `now`: it is the host's view, which brings it up to the
        // machine's time before it looks.
        w.u64(self.clock);
        w.u64(self.head_free);
        w.i32(self.head_x);
        w.u32(self.motions.len() as u32);
        for m in &self.motions {
            match *m {
                Motion::Pass { loaded, y, from, start, end, at, print, until, first, last } => {
                    w.u8(0);
                    for v in [y, from, start, end] {
                        w.i32(v);
                    }
                    for v in [at, print, until] {
                        w.u64(v);
                    }
                    for v in [loaded, first, last] {
                        w.u32(v);
                    }
                }
                Motion::Feed { x, from, to, at, until } => {
                    w.u8(1);
                    for v in [x, from, to] {
                        w.i32(v);
                    }
                    w.u64(at);
                    w.u64(until);
                }
                Motion::Load { at } => {
                    w.u8(2);
                    w.u64(at);
                }
            }
        }
    }

    pub(crate) fn load(r: &mut Reader) -> Option<Fx800> {
        let flags = r.u32()?;
        let f = |i: u32| flags >> i & 1 != 0;
        let mut b = [0u8; 7];
        for v in &mut b {
            *v = r.u8()?;
        }
        let graphics: [u8; 4] = r.bytes(4)?.try_into().ok()?;
        let mut n = [0i32; 9];
        for v in &mut n {
            *v = r.i32()?;
        }
        let bells = r.u32()?;
        let htabs = get_i32s(r)?;
        let mut vtabs: [Vec<i32>; 8] = Default::default();
        for t in &mut vtabs {
            *t = get_i32s(r)?;
        }
        let command = r.blob()?.to_vec();
        let mut user = vec![None; 256];
        for u in r.blob()?.chunks(21) {
            let u: &[u8; 21] = u.try_into().ok()?;
            let mut g = [0u16; 9];
            for (i, row) in g.iter_mut().enumerate() {
                *row = u16::from_le_bytes([u[1 + 2 * i], u[2 + 2 * i]]);
            }
            user[u[0] as usize] = Some((g, u[19], u[20]));
        }
        let mut pieces = Vec::new();
        for p in r.blob()?.chunks(24) {
            let v = i32s(p);
            let [s, t, from, to, ch, speed] = v[..] else { return None };
            pieces.push(Piece { strikes: s as u32, text: t as u32, from, to, character: ch != 0, speed });
        }
        let (strikes, text) = get_marks(r)?;
        let count = r.u32()? as usize;
        let mut sheets = Vec::new();
        for _ in 0..count.min(1 << 16) {
            let (width, height) = (r.i32()?, r.i32()?);
            let (strikes, text) = get_marks(r)?;
            sheets.push(Sheet { width, height, strikes, text });
        }
        let sheet = sheets.pop()?;
        let outgoing = sheets.pop().filter(|s| *s != Sheet::default());
        let loaded = r.u32()?;
        let (clock, head_free, head_x) = (r.u64()?, r.u64()?, r.i32()?);
        let mut motions = Vec::new();
        for _ in 0..r.u32()?.min(16) {
            motions.push(match r.u8()? {
                0 => {
                    let (y, from, start, end) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
                    let (at, print, until) = (r.u64()?, r.u64()?, r.u64()?);
                    let (loaded, first, last) = (r.u32()?, r.u32()?, r.u32()?);
                    Motion::Pass { loaded, y, from, start, end, at, print, until, first, last }
                }
                1 => {
                    let (x, from, to) = (r.i32()?, r.i32()?, r.i32()?);
                    Motion::Feed { x, from, to, at: r.u64()?, until: r.u64()? }
                }
                2 => Motion::Load { at: r.u64()? },
                _ => return None,
            });
        }
        let valid = |p: &Piece| p.strikes as usize <= strikes.len() && p.text as usize <= text.len();
        if !pieces.iter().all(valid) || b[0] > 2 || b[2] > 12 || b[6] > 7 || command.len() > 1 << 18 {
            return None;
        }
        Some(Fx800 {
            m: Modes {
                elite: f(0),
                condensed: f(1),
                proportional: f(2),
                emphasized: f(3),
                double_strike: f(4),
                double_wide: f(5),
                double_wide_line: f(6),
                double_high: f(7),
                italic: f(8),
                underline: f(9),
                nlq: f(10),
                user_set: f(11),
                upper_printable: f(12),
                controls_printable: f(13),
                unidirectional: f(14),
                half_speed: f(15),
                sensor: f(16),
                script: b[0],
                nlq_font: b[1],
                national: b[2],
                table: b[3],
                msb: [None, Some(false), Some(true)].get(b[4] as usize).copied()?,
                justify: b[5],
                channel: b[6],
                graphics,
                spacing: n[0],
                page_length: n[1],
                skip_perforation: n[2],
                left: n[3],
                right: n[4],
                extra_space: n[5],
                htabs,
                vtabs,
            },
            command,
            deselected: f(17),
            user,
            line: Line { strikes, text, pieces },
            x: n[6],
            y: n[7],
            tof: n[8],
            sheet,
            printed: sheets,
            bells,
            loaded,
            clock,
            head_free,
            now: 0,
            head_x,
            motions,
            outgoing,
            sounds: Vec::new(),
        })
    }
}

/// Whether ESC I 1 makes control code `b` printable.
fn printable_control(b: u8) -> bool {
    matches!(b, 0..=6 | 16 | 17 | 21..=23 | 25 | 26 | 28..=31)
}

/// Whether escape sequence `c` (ESC and what followed) is whole.
fn complete(c: &[u8]) -> bool {
    let n = c.len();
    let at = |i: usize| c.get(i).copied().unwrap_or(0) as usize;
    let count = |i: usize| at(i) | at(i + 1) << 8;
    // Tab lists end with 0 or a value not above the one before.
    let tabs = |from: usize, max: usize| n > from && (c[n - 1] == 0 || (n > from + 1 && c[n - 1] <= c[n - 2]) || n - from > max);
    if n < 2 {
        return false;
    }
    match c[1] {
        b'W' | b'w' | b'-' | b'x' | b'k' | b'p' | b's' | b'U' | b'R' | b'S' | b'A' | b'3' | b'J' | b'N' | b'Q'
        | b'l' | b'!' | b'a' | b' ' | b't' | b'%' | b'I' | b'/' | 0x19 => n == 3,
        b'C' => n == 3 && c[2] != 0 || n == 4,
        b'$' | b'\\' | b'?' => n == 4,
        b':' => n == 5,
        b'K' | b'L' | b'Y' | b'Z' => n >= 4 && n == 4 + count(2),
        b'*' => n >= 5 && n == 5 + count(3),
        b'^' => n >= 5 && n == 5 + 2 * count(3),
        b'D' => tabs(2, 32),
        b'B' => tabs(2, 16),
        b'b' => tabs(3, 16),
        b'&' => n >= 5 && n == 5 + 12 * (at(4) + 1).saturating_sub(at(3)),
        _ => true,
    }
}

/// A user-defined character from ESC &: an attribute byte, then 11
/// columns, the top bit the top pin, or with the attribute's top bit clear,
/// the second pin. Dots right after another in their row are not printed.
fn user_char(data: &[u8]) -> UserChar {
    let a = data[0];
    let shift = if a & 0x80 != 0 { 0 } else { 1 };
    let mut g = [0u16; 9];
    for (c, &col) in data[1..].iter().enumerate() {
        for bit in 0..8 {
            if col >> (7 - bit) & 1 != 0 {
                g[bit + shift] |= 1 << c;
            }
        }
    }
    for row in &mut g {
        let mut kept = 0;
        for c in 0..16 {
            if *row >> c & 1 != 0 && (kept << 1) >> c & 1 == 0 {
                kept |= 1 << c;
            }
        }
        *row = kept;
    }
    (g, a >> 4 & 7, a & 15)
}

/// Column `c` of a glyph's rows, as a bit per row.
fn column<const N: usize, T: Copy + Into<u32>>(g: &[T; N], c: i32) -> u32 {
    let mut out = 0;
    for (r, &row) in g.iter().enumerate() {
        out |= (row.into() >> c & 1) << r;
    }
    out
}

/// Each row twice: double height.
fn double_rows(rows: u32) -> u32 {
    (0..9).fold(0, |a, r| a | ((rows >> r & 1) * (3 << (2 * r))))
}

/// Little-endian i32s.
fn i32s(b: &[u8]) -> Vec<i32> {
    b.as_chunks::<4>().0.iter().map(|x| i32::from_le_bytes(*x)).collect()
}

fn put_i32s(w: &mut Writer, v: &[i32]) {
    w.blob(&v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>());
}

fn get_i32s(r: &mut Reader) -> Option<Vec<i32>> {
    let b = r.blob()?;
    (b.len() % 4 == 0).then(|| i32s(b))
}

fn put_marks(w: &mut Writer, strikes: &[Strike], text: &[TextMark]) {
    let mut s = Vec::with_capacity(strikes.len() * 10);
    for k in strikes {
        s.extend(k.x.to_le_bytes());
        s.extend(k.y.to_le_bytes());
        s.extend(k.pins.to_le_bytes());
    }
    w.u32(s.len() as u32);
    w.packed(&s);
    let mut t = Vec::with_capacity(text.len() * 20);
    for m in text {
        for v in [m.x, m.y, m.w, m.h, m.ch as i32] {
            t.extend(v.to_le_bytes());
        }
    }
    w.u32(t.len() as u32);
    w.packed(&t);
}

fn get_marks(r: &mut Reader) -> Option<(Vec<Strike>, Vec<TextMark>)> {
    let n = r.u32()? as usize;
    let s = r.packed(n)?;
    let strikes = s
        .as_chunks::<10>()
        .0
        .iter()
        .map(|b| Strike {
            x: i32::from_le_bytes(b[0..4].try_into().unwrap()),
            y: i32::from_le_bytes(b[4..8].try_into().unwrap()),
            pins: u16::from_le_bytes(b[8..10].try_into().unwrap()),
        })
        .collect();
    let n = r.u32()? as usize;
    let t = r.packed(n)?;
    let mut text = Vec::new();
    for b in t.as_chunks::<20>().0 {
        let v = i32s(b);
        text.push(TextMark { x: v[0], y: v[1], w: v[2], h: v[3], ch: char::from_u32(v[4] as u32)? });
    }
    Some((strikes, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints `data` and lets the mechanism finish.
    fn print(p: &mut Fx800, data: &[u8]) {
        for &b in data {
            p.receive(b, p.free_at());
        }
        p.advance(p.free_at());
    }

    /// The characters on the sheet, with their places.
    fn marks(p: &Fx800) -> Vec<(char, i32, i32)> {
        p.sheet().text.iter().map(|t| (t.ch, t.x, t.y)).collect()
    }

    #[test]
    fn a_line_is_printed_by_its_end() {
        let mut p = Fx800::new();
        print(&mut p, b"AB");
        assert!(p.sheet().strikes.is_empty());
        print(&mut p, b"\r\nC\n");
        assert_eq!(marks(&p), [('A', left(), top()), ('B', left() + 144, top()), ('C', left(), top() + 72)]);
        // The A's left stem: the cell's second column, rows 2-6.
        assert_eq!(p.sheet().strikes[0], Strike { x: left() + 12, y: top(), pins: 0x7C });
    }

    #[test]
    fn spacing_and_positions() {
        let mut p = Fx800::new();
        // n/216" spacing, a feed of n/216", 1/60" from the margin, a tab.
        print(&mut p, b"\x1b3\x12A\r\n\x1bJ\x06B\x1b$\x0a\x00C\tD\r");
        let y = top() + 36;
        assert_eq!(marks(&p), [('A', left(), top()), ('B', left(), y + 12), ('C', left() + 240, y + 12), ('D', left() + 8 * 144, y + 12)]);
    }

    #[test]
    fn a_long_line_goes_on_to_the_next() {
        let mut p = Fx800::new();
        print(&mut p, &[b'x'; 81]);
        print(&mut p, b"\r");
        let m = marks(&p);
        assert_eq!(m[79], ('x', left() + 79 * 144, top()));
        assert_eq!(m[80], ('x', left(), top() + 72));
    }

    #[test]
    fn sheets_come_out_full_or_by_form_feed() {
        let mut p = Fx800::new();
        print(&mut p, b"\x0c");
        assert!(p.take_printed().is_empty(), "a blank sheet stays in");
        print(&mut p, b"1\x0c2\r");
        let printed = p.take_printed();
        assert_eq!(printed.len(), 1);
        assert_eq!(printed[0].text[0].ch, '1');
        assert_eq!(marks(&p), [('2', left(), top())]);

        // Lines from 8.5 mm to 22 mm from the bottom: 63 of 1/6".
        let mut p = Fx800::new();
        for _ in 0..64 {
            print(&mut p, b"L\r\n");
        }
        let printed = p.take_printed();
        assert_eq!(printed[0].text.len(), 63);
        assert_eq!(marks(&p), [('L', left(), top())]);
    }

    #[test]
    fn international_sets_and_cyrillic() {
        let mut p = Fx800::new();
        print(&mut p, b"\x1bR\x02[\\]\x1bR\x04\\\x1bR\x0b}\x1bR\x00\\\xc1\xd0\r");
        let text: String = p.sheet().text.iter().map(|t| t.ch).collect();
        assert_eq!(text, "ÄÖÜØó\\Са");
    }

    #[test]
    fn delete_and_cancel() {
        let mut p = Fx800::new();
        print(&mut p, b"AB\x7fC\x18D\r");
        assert_eq!(marks(&p), [('D', left(), top())]);
        let mut p = Fx800::new();
        print(&mut p, b"AB\x7fC\r");
        assert_eq!(marks(&p), [('A', left(), top()), ('C', left() + 144, top())]);
    }

    #[test]
    fn graphics_columns() {
        let mut p = Fx800::new();
        print(&mut p, b"\x1bK\x02\x00\x80\x01\x1bY\x03\x00\x80\x80\x80\r");
        let s = &p.sheet().strikes;
        assert_eq!(s[..2], [Strike { x: left(), y: top(), pins: 1 }, Strike { x: left() + 24, y: top(), pins: 0x80 }]);
        // High-speed double density drops a dot right after another.
        assert_eq!(s[2..].iter().map(|s| s.x - left()).collect::<Vec<_>>(), [48, 72]);
    }

    #[test]
    fn modes_print_more_or_other_dots() {
        let count = |data: &[u8]| {
            let mut p = Fx800::new();
            print(&mut p, data);
            print(&mut p, b"H\r");
            p.sheet().strikes.iter().map(|s| s.pins.count_ones()).sum::<u32>()
        };
        let plain = count(b"");
        assert_eq!(plain, 7 + 7 + 3);
        assert_eq!(count(b"\x1bE"), 2 * plain);
        assert_eq!(count(b"\x1bG"), 2 * plain);
        assert_eq!(count(b"\x1bw\x01"), 2 * plain);
        assert_eq!(count(b"\x1b-\x01"), plain + 12);
        assert!(count(b"\x1bx\x01") > 2 * plain);
        // Double width doubles the columns and joins the bar.
        assert_eq!(count(b"\x0e"), 2 * (7 + 7 + 7));
    }

    #[test]
    fn user_defined_characters() {
        let mut p = Fx800::new();
        // ESC & 0 'A' 'A': a column of the top pin, then one of the eighth.
        let mut d = vec![ESC, b'&', 0, b'A', b'A', 0x80, 0x80, 0x01];
        d.extend([0; 9]);
        d.extend(b"\x1b%\x01A\x1b%\x00\r");
        print(&mut p, &d);
        assert_eq!(p.sheet().strikes[..2], [Strike { x: left(), y: top(), pins: 1 }, Strike { x: left() + 12, y: top(), pins: 0x80 }]);
        assert!(p.sheet().text.is_empty());
    }

    #[test]
    fn control_of_the_top_bit_and_deselection() {
        let mut p = Fx800::new();
        print(&mut p, b"\x1b=\xc1\x1b#\x13B\x11C\r");
        let text: String = p.sheet().text.iter().map(|t| t.ch).collect();
        assert_eq!(text, "AC");
    }

    #[test]
    fn snapshot_round_trip() {
        let mut p = Fx800::new();
        print(&mut p, b"\x1b&\x00\x30\x30\x8b\x80\x00\x80\x00\x80\x00\x80\x00\x80\x00\x80");
        print(&mut p, b"\x1bD\x02\x05\x00\x1bb\x01\x03\x00\x1bA\x09");
        print(&mut p, b"page\x0cline\r\n\x1b4\x1bx\x01pending\x1bK\x05");
        let mut w = Writer::new();
        p.save(&mut w);
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        let q = Fx800::load(&mut r).unwrap();
        assert!(r.end().is_some());
        assert_eq!((q.m.clone(), q.command.clone(), q.line.clone(), q.user.clone()), (p.m.clone(), p.command.clone(), p.line.clone(), p.user.clone()));
        assert_eq!((q.x, q.y, q.tof, &q.sheet, &q.printed), (p.x, p.y, p.tof, &p.sheet, &p.printed));

        // In the middle of a form feed: a sheet going out, the motions.
        let mut p = Fx800::new();
        print(&mut p, b"line\r\n");
        for &b in b"page\x0c" {
            p.receive(b, p.free_at());
        }
        let mut w = Writer::new();
        p.save(&mut w);
        let bytes = w.into_bytes();
        let q = Fx800::load(&mut Reader::new(&bytes)).unwrap();
        assert!(q.outgoing.is_some());
        assert_eq!((&q.outgoing, &q.motions, q.clock, q.loaded), (&p.outgoing, &p.motions, p.clock, p.loaded));
    }

    #[test]
    fn a_line_is_printed_as_the_head_crosses_it() {
        let mut p = Fx800::new();
        print(&mut p, b"\r\n");
        let start = p.free_at();
        for &b in b"ABCDEFGHIJ\r" {
            p.receive(b, p.free_at());
        }
        let end = p.free_at();
        // The head goes to the line's first dot, turns, then goes across
        // its ten characters at 20" a second; the mechanism is free as it
        // stops, the head itself a turn later.
        let xs: Vec<i32> = p.sheet.strikes.iter().map(|s| s.x).collect();
        let (a, b) = (xs[0], xs[xs.len() - 1]);
        assert!(b - a > X_PER_INCH * 9 / 10);
        assert_eq!(end - start, cycles(a - left(), DRAFT_SPEED) + TURN + cycles(b - a, DRAFT_SPEED));
        assert_eq!(p.head_free, end + TURN);
        p.advance(start);
        assert_eq!(p.strikes_printed(), 0);
        p.advance(end - cycles(b - a, DRAFT_SPEED) / 2);
        let half = p.strikes_printed();
        assert!(half > 0 && half < p.sheet().strikes.len());
        assert!(p.head().0 > left() && p.head().0 < left() + X_PER_INCH);
        p.advance(end);
        assert_eq!(p.strikes_printed(), p.sheet().strikes.len());

        // The next line is printed from its end nearer the head: from the right.
        for &b in b"\nKLM\r" {
            p.receive(b, p.free_at());
        }
        let (strikes, printed) = (p.sheet().strikes.len(), p.strikes_printed());
        p.advance(p.free_at() - 1);
        assert!(p.sheet().strikes[printed..strikes].windows(2).all(|w| w[0].x >= w[1].x));
    }

    #[test]
    fn nlq_and_double_strike_print_a_line_in_two_passes() {
        for (mode, speed) in [(&b"\x1bx\x01"[..], NLQ_SPEED), (b"\x1bG", DRAFT_SPEED)] {
            let mut p = Fx800::new();
            print(&mut p, mode);
            for &b in b"ABCDEFGHIJ\r" {
                p.receive(b, p.free_at());
            }
            let passes: Vec<_> = p
                .motions
                .iter()
                .filter_map(|m| match *m {
                    Motion::Pass { start, end, print, until, first, last, .. } => Some((start, end, print, until, first, last)),
                    _ => None,
                })
                .collect();
            let [(s0, e0, p0, u0, f0, l0), (s1, e1, p1, u1, f1, l1)] = passes[..] else { panic!("{passes:?}") };
            assert_eq!((s1, e1), (e0, s0), "back the other way");
            assert_eq!((u0 - p0, u1 - p1), (cycles(e0 - s0, speed), cycles(e0 - s0, speed)));
            assert_eq!(p1 - u0, 2 * TURN, "the head stops and starts again");
            assert_eq!((f0, l0, l1), (0, f1, p.sheet().strikes.len() as u32));
            // The second pass prints between the first's rows, or below them.
            let strikes = &p.sheet().strikes;
            assert!(strikes[..f1 as usize].iter().all(|s| s.y == top()));
            assert!(strikes[f1 as usize..].iter().all(|s| s.y > top() && s.y < top() + PIN_PITCH));
            assert!(strikes.iter().all(|s| s.pins < 1 << 9));
        }
    }

    #[test]
    fn the_paper_feeds_while_the_head_stops() {
        let mut p = Fx800::new();
        for &b in b"ABC\r\nABC\r" {
            p.receive(b, p.free_at());
        }
        let times: Vec<u64> = p.take_sounds().filter_map(|e| if let Event::Strike { at, .. } = e { Some(at) } else { None }).collect();
        let gap = times.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert_eq!(gap, 2 * TURN, "a line's last dot to the next's first");
    }

    #[test]
    fn a_feed_takes_time_and_a_sheet_goes_out_before_the_next_is_shown() {
        let mut p = Fx800::new();
        print(&mut p, b"A\r");
        let at = p.free_at();
        p.receive(b'\n', at);
        // 1/6" at 3.6" a second.
        assert_eq!(p.free_at() - at, 72 * CPU_HZ / FEED_SPEED as u64);
        p.advance(at + (p.free_at() - at) / 2);
        assert_eq!(p.head().1, top() + 36);

        let (loaded, at) = (p.sheets_loaded(), p.free_at());
        p.receive(0x0c, at);
        p.advance(at + 1);
        assert_eq!(p.sheets_loaded(), loaded, "the sheet going out still shown");
        assert_eq!(p.sheet().text[0].ch, 'A');
        assert!(p.take_printed().is_empty());
        p.advance(p.free_at() - 1);
        assert_eq!(p.sheets_loaded(), loaded + 1, "the next coming in");
        assert!(p.sheet().text.is_empty());
        assert_eq!(p.take_printed().len(), 1);
    }
}
