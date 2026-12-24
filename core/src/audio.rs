//! Speaker → PCM.
//!
//! The speaker level is a step function of emulated time. [`Speaker`] box-
//! filters it into samples at the host rate, which wait until the machine
//! lets them out: the level can be known ahead of the time heard, while the
//! CPU is held for the floppy disk controller. It then shapes them like a
//! small speaker (DC block, gentle low-pass) and pushes them into an
//! [`AudioRing`], which the
//! host's audio thread drains. The ring is a separate, shared heap object, so
//! the audio thread never touches the machine. The ring holds stereo frames:
//! the speaker is in the middle, and the floppy drives' sounds
//! ([`DriveSounds`]), mixed in after the speaker's filters, are panned to
//! where each drive was, and the printer's ([`PrinterSounds`]) to where its
//! head is along the line.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::floppy::sound::{DriveEvent, DriveSounds};
use crate::machine::{CPU_HZ, MAX_FDC_STALL};
use crate::printer::sound::{Event as PrinterEvent, PrinterSounds};

const RING_SIZE: usize = 8192;

/// Single-producer single-consumer ring of stereo frames, each a left and a
/// right f32 in one atomic word.
pub struct AudioRing {
    buf: Box<[AtomicU64]>,
    /// Total frames written (producer) and read (consumer).
    head: AtomicUsize,
    tail: AtomicUsize,
    /// Consumer side: false after an underrun, until `prime` frames are queued.
    primed: AtomicBool,
    prime: usize,
    sample_rate: u32,
}

impl AudioRing {
    /// A ring for `sample_rate` Hz. After an underrun, output resumes once
    /// `prime` frames are buffered, which sets the steady-state latency. With
    /// 0 there is no wait, and no frame is ever skipped.
    pub fn new(sample_rate: u32, prime: usize) -> AudioRing {
        AudioRing {
            buf: (0..RING_SIZE).map(|_| AtomicU64::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            primed: AtomicBool::new(false),
            prime: prime.min(RING_SIZE / 2),
            sample_rate,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Producer: appends a frame; drops it if the ring is full.
    pub fn push(&self, left: f32, right: f32) {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        if h - t < RING_SIZE {
            let frame = left.to_bits() as u64 | (right.to_bits() as u64) << 32;
            self.buf[h % RING_SIZE].store(frame, Ordering::Relaxed);
            self.head.store(h + 1, Ordering::Release);
        }
    }

    /// Consumer: fills `left` and `right`, as many frames as the shorter
    /// holds, padding with silence on underrun. Returns the number of real
    /// frames delivered. When output resumes, what is queued beyond `prime` is
    /// skipped: a producer that was late catches up at once, and its frames
    /// would otherwise stay queued as latency.
    pub fn pull(&self, left: &mut [f32], right: &mut [f32]) -> usize {
        let len = left.len().min(right.len());
        let (left, right) = (&mut left[..len], &mut right[..len]);
        let mut t = self.tail.load(Ordering::Relaxed);
        let mut avail = self.head.load(Ordering::Acquire) - t;
        if !self.primed.load(Ordering::Relaxed) {
            if avail < self.prime {
                left.fill(0.0);
                right.fill(0.0);
                return 0;
            }
            if self.prime > 0 {
                let kept = avail.min(self.prime.max(len));
                t += avail - kept;
                avail = kept;
            }
            self.primed.store(true, Ordering::Relaxed);
        }
        let n = avail.min(len);
        for i in 0..n {
            let frame = self.buf[(t + i) % RING_SIZE].load(Ordering::Relaxed);
            left[i] = f32::from_bits(frame as u32);
            right[i] = f32::from_bits((frame >> 32) as u32);
        }
        self.tail.store(t + n, Ordering::Release);
        if n < len {
            left[n..].fill(0.0);
            right[n..].fill(0.0);
            self.primed.store(false, Ordering::Relaxed);
        }
        n
    }

    /// Frames queued.
    pub fn fill(&self) -> usize {
        self.head.load(Ordering::Acquire) - self.tail.load(Ordering::Acquire)
    }
}

/// Output gain applied after filtering.
const GAIN: f32 = 0.5;

pub struct Speaker {
    ring: Option<Arc<AudioRing>>,
    /// Samples are computed but not queued (warp speed).
    muted: bool,
    rate: u64,
    level: f32,
    /// Times in units of 1/(CPU_HZ·rate) s: one CPU cycle = `rate` units,
    /// one sample = CPU_HZ units.
    last: u64,
    sample_end: u64,
    acc: f64,
    /// The samples box-filtered but not yet let out, oldest first: the last
    /// one ends at `sample_end` less one sample. As many as a wait for the
    /// FDC are kept without allocating.
    ahead: VecDeque<f32>,
    // Filters: DC-blocking high-pass, then a 1-pole low-pass.
    hp_x: f32,
    hp_y: f32,
    hp_r: f32,
    lp_y: f32,
    lp_a: f32,
    drives: DriveSounds,
    printer: PrinterSounds,
}

impl Speaker {
    pub fn new(ring: Option<Arc<AudioRing>>) -> Speaker {
        let rate = ring.as_ref().map_or(48_000, |r| r.sample_rate().max(1)) as u64;
        let fs = rate as f32;
        Speaker {
            muted: false,
            rate,
            level: 0.0,
            last: 0,
            sample_end: CPU_HZ,
            acc: 0.0,
            ahead: VecDeque::with_capacity(match ring {
                Some(_) => ((MAX_FDC_STALL + CPU_HZ / 10) * rate / CPU_HZ) as usize,
                None => 0,
            }),
            hp_x: 0.0,
            hp_y: 0.0,
            hp_r: 1.0 - 2.0 * std::f32::consts::PI * 20.0 / fs,
            lp_y: 0.0,
            lp_a: 1.0 - (-2.0 * std::f32::consts::PI * 8000.0 / fs).exp(),
            drives: DriveSounds::new(fs),
            printer: PrinterSounds::new(fs),
            ring,
        }
    }

    /// While muted the filters keep running, so unmuting does not click,
    /// but nothing is queued: the ring drains and re-primes afterwards.
    /// The drive sounds stop where they are, so as not to play on after.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.drives.settle();
            self.printer.settle();
        }
    }

    pub fn printer_sounds(&self) -> bool {
        self.printer.on()
    }

    pub fn set_printer_sounds(&mut self, on: bool) {
        self.printer.set_on(on);
    }

    pub fn set_printer_volume(&mut self, volume: f32) {
        self.printer.set_volume(volume);
    }

    pub fn set_printer_width(&mut self, width: f32) {
        self.printer.set_width(width);
    }

    /// What the printer's mechanism will do, heard at its times; dropped
    /// with the sounds off or muted.
    pub fn printer_events(&mut self, events: impl IntoIterator<Item = PrinterEvent>) {
        if self.ring.is_some() && self.printer.on() && !self.muted {
            self.printer.add(events);
        }
    }

    /// The printer's sounds stop, with nothing to come (a snapshot was
    /// restored).
    pub fn settle_printer(&mut self) {
        self.printer.settle();
    }

    pub fn drive_sounds(&self) -> bool {
        self.drives.on()
    }

    pub fn set_drive_sounds(&mut self, on: bool) {
        self.drives.set_on(on);
    }

    pub fn set_drive_volume(&mut self, volume: f32) {
        self.drives.set_volume(volume);
    }

    pub fn set_drive_spread(&mut self, spread: f32) {
        self.drives.set_spread(spread);
    }

    pub fn set_drive_idle_mute(&mut self, on: bool) {
        self.drives.set_idle_mute(on);
    }

    /// A drive did something at CPU cycle `t`. It is heard from then, or
    /// from now if the speaker is past it; with `play` false, or with the
    /// sounds off or muted, it only changes the drives' state.
    pub fn drive_event(&mut self, t: u64, event: DriveEvent, play: bool) {
        self.advance(t);
        let play = play && self.drives.on() && !self.muted;
        self.drives.event(event, play);
    }

    /// The drives are as given, with nothing playing (a snapshot was restored).
    pub fn sync_drives(&mut self, motor: bool, disks: [bool; 2]) {
        self.drives.sync(motor, disks);
    }

    /// Moves the speaker's clock to CPU cycle `t`, which may be earlier than
    /// its own (a snapshot was restored), as if the level had been the same
    /// since the start of the current sample. The samples not yet let out
    /// are dropped. The filters carry on, so the output does not click.
    pub fn restart(&mut self, t: u64) {
        self.ahead.clear();
        self.last = t * self.rate;
        self.sample_end = (self.last / CPU_HZ + 1) * CPU_HZ;
        self.acc = self.level as f64 * (self.last + CPU_HZ - self.sample_end) as f64;
    }

    /// Changes the level at CPU cycle `t`, which may be ahead of the
    /// samples let out.
    pub fn set_level(&mut self, t: u64, level: f32) {
        if level != self.level {
            self.filter_to(t);
            self.level = level;
        }
    }

    /// Lets out all samples that end at or before CPU cycle `t`, with the
    /// drives' and the printer's sounds.
    pub fn advance(&mut self, t: u64) {
        if self.ring.is_none() {
            return;
        }
        self.filter_to(t);
        let now = t * self.rate;
        let mut end = self.sample_end - self.ahead.len() as u64 * CPU_HZ;
        while end <= now
            && let Some(x) = self.ahead.pop_front()
        {
            self.emit(x, end / self.rate);
            end += CPU_HZ;
        }
    }

    /// Box-filters the level into the samples that end at or before CPU
    /// cycle `t`, to be let out by `advance`.
    fn filter_to(&mut self, t: u64) {
        if self.ring.is_none() {
            return;
        }
        let now = t * self.rate;
        if now <= self.last {
            return;
        }
        let level = self.level as f64;
        while self.sample_end <= now {
            self.acc += level * (self.sample_end - self.last) as f64;
            self.ahead.push_back((self.acc / CPU_HZ as f64) as f32);
            self.acc = 0.0;
            self.last = self.sample_end;
            self.sample_end += CPU_HZ;
        }
        self.acc += level * (now - self.last) as f64;
        self.last = now;
    }

    /// Queues the speaker's sample `x`, which ends at CPU cycle `t`, with
    /// the drives' and the printer's.
    fn emit(&mut self, x: f32, t: u64) {
        let y = x - self.hp_x + self.hp_r * self.hp_y;
        self.hp_x = x;
        self.hp_y = y;
        self.lp_y += self.lp_a * (y - self.lp_y);
        if let Some(ring) = &self.ring
            && !self.muted
        {
            let speaker = self.lp_y * GAIN;
            let (left, right) = self.drives.sample();
            let (printer_left, printer_right) = self.printer.sample(t);
            ring.push(speaker + left + printer_left, speaker + right + printer_right);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_primes_and_pads_underrun() {
        let r = AudioRing::new(48_000, 4);
        let (mut left, mut right) = ([9.0f32; 3], [9.0f32; 3]);
        r.push(1.0, -1.0);
        assert_eq!(r.pull(&mut left, &mut right), 0, "not primed yet");
        assert_eq!((left, right), ([0.0; 3], [0.0; 3]));
        for _ in 0..3 {
            r.push(2.0, -2.0);
        }
        assert_eq!(r.pull(&mut left, &mut right), 3);
        assert_eq!((left, right), ([1.0, 2.0, 2.0], [-1.0, -2.0, -2.0]));
        assert_eq!(r.pull(&mut left, &mut right), 1);
        assert_eq!((left, right), ([2.0, 0.0, 0.0], [-2.0, 0.0, 0.0]));
        r.push(3.0, -3.0);
        assert_eq!(r.pull(&mut left, &mut right), 0, "re-primes after underrun");
    }

    #[test]
    fn ring_resumes_with_no_more_than_its_prime() {
        let r = AudioRing::new(48_000, 4);
        let (mut left, mut right) = ([0.0f32; 2], [0.0f32; 2]);
        for i in 1..=10 {
            r.push(i as f32, 0.0);
        }
        assert_eq!(r.pull(&mut left, &mut right), 2);
        assert_eq!(left, [7.0, 8.0], "the last four frames are kept");
        for i in 11..=20 {
            r.push(i as f32, 0.0);
        }
        assert_eq!(r.pull(&mut left, &mut right), 2);
        assert_eq!(left, [9.0, 10.0], "nothing is skipped while it plays");
    }

    #[test]
    fn box_filter_averages_within_a_sample() {
        let ring = Arc::new(AudioRing::new(48_000, 0));
        let mut s = Speaker::new(Some(ring.clone()));
        s.hp_r = 1.0; // pass DC for this test
        s.lp_a = 1.0;
        // One sample is 41⅔ cycles: high for exactly the first 3 samples.
        s.set_level(0, 1.0);
        s.set_level(125, 0.0);
        s.advance(250);
        let (mut left, mut right) = ([0.0f32; 6], [0.0f32; 6]);
        assert_eq!(ring.pull(&mut left, &mut right), 6);
        assert_eq!(left, right, "the speaker is in the middle");
        assert_eq!(left[0], GAIN);
        assert_eq!(left[2], GAIN);
        assert_eq!(left[3], 0.0);
    }

    #[test]
    fn samples_match_elapsed_time() {
        let ring = Arc::new(AudioRing::new(48_000, 0));
        let mut s = Speaker::new(Some(ring.clone()));
        s.advance(CPU_HZ / 10);
        assert_eq!(ring.fill(), 4800);
    }

    #[test]
    fn level_ahead_waits_to_be_let_out() {
        let ring = Arc::new(AudioRing::new(48_000, 0));
        let mut s = Speaker::new(Some(ring.clone()));
        s.hp_r = 1.0;
        s.lp_a = 1.0;
        // Known up to 250 cycles, let out up to 125: 3 samples, then 3 more.
        s.set_level(0, 1.0);
        s.set_level(125, 0.0);
        s.set_level(250, 1.0);
        s.advance(125);
        assert_eq!(ring.fill(), 3);
        s.advance(250);
        let (mut left, mut right) = ([0.0f32; 6], [0.0f32; 6]);
        assert_eq!(ring.pull(&mut left, &mut right), 6);
        assert_eq!(left, [GAIN, GAIN, GAIN, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn muted_speaker_queues_nothing() {
        let ring = Arc::new(AudioRing::new(48_000, 0));
        let mut s = Speaker::new(Some(ring.clone()));
        s.set_muted(true);
        s.advance(CPU_HZ / 10);
        assert_eq!(ring.fill(), 0);
        s.set_muted(false);
        s.advance(CPU_HZ / 5);
        assert_eq!(ring.fill(), 4800, "time muted is skipped, not queued later");
    }
}
