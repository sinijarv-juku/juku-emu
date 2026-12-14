//! The printer's sounds: the pins striking, the carriage motor stepping the
//! head along, and the paper feed's motor (spec §4.5).
//!
//! The mechanism says what it does and when, in machine cycles ([`Event`],
//! `Fx800::take_sounds`), as it plans its motions, ahead of time; the
//! speaker hands the events here and asks for each sample at its time. The
//! sounds are made from noise, with no recorded samples, after a video of
//! an FX-800 printing. The pins of a strike land together, each a short
//! crackle, the same every time, into a bank of resonances that gives the
//! video's spectrum; a strike's sound through them is worked out once, at
//! the start, and played as hard as its pins land: a strike of many pins
//! is louder than its pins together. The carriage motor steps through
//! resonances of its own, with a hiss, worked out once in the same way:
//! the steps and the strikes, on the steps' grid or between its steps, make
//! the printer's whine, the lines at the steps' harmonics. Where the head
//! stops, at the end of a move, it thumps, rattles and clicks: noise in
//! third-octave bands, each part's level following an envelope of its own.
//! The paper feed is a thump and a rub of noise, and its motor steps,
//! worked out once too.
//!
//! The sounds are in stereo. The strikes, the carriage's steps and hiss and
//! the head's stops are heard where the head is along the line, from the
//! left at column 0 to the right at column 80 at 10 cpi, as wide as the host
//! sets (`set_width`); the paper feed, which turns the platen across the
//! whole width, is heard in the middle.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use super::X_PER_INCH;
use super::escp;
use crate::floppy::sound::{Band, level, pan_gains};

/// What the mechanism does, for its sound, at machine cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The carriage motor moves the head across the sheet from `from` to
    /// `to` (1/1440" from its left edge) between `at` and `until`, a step
    /// every `step` cycles.
    Carriage { at: u64, until: u64, step: u64, from: i32, to: i32 },
    /// `pins` pins strike the paper, the head at `x` across the sheet.
    Strike { at: u64, pins: u8, x: i32 },
    /// The head stops at `x` across the sheet at the end of a move.
    Stop { at: u64, x: i32 },
    /// The paper feed's motor turns from `at` to `until`, a step every
    /// `step` cycles.
    Feed { at: u64, until: u64, step: u64 },
}

impl Event {
    fn at(&self) -> u64 {
        match *self {
            Event::Carriage { at, .. } | Event::Strike { at, .. } | Event::Stop { at, .. } | Event::Feed { at, .. } => at,
        }
    }
}

/// The strikes' resonances: (Hz, s, dB) at twelfth-octave steps, as the
/// video's spectrum has narrow peaks and dips that wider steps put in the
/// wrong places, by up to 15 dB.
const STRIKE: [(f32, f32, f32); 81] = fitted::STRIKE;
/// A pin's impact: noise rising over this time, s, then dying away with
/// this time constant, s, cut off at this length, s, which gives the
/// video's periods' envelope, 3 to 4 ms long. Each strike takes one of
/// these impacts, made of one shared by all, this much of it, and one of
/// its own: strikes sound much alike, and keep most of the whine's lines
/// as strong as the video's (within 2 dB at 1.2, 2.4, 6, 7.2 and 8.4 kHz,
/// but 6 dB weaker at 3.6 kHz and 4 and 7.5 dB stronger at 4.8 and 9.6
/// kHz), while the noise between the lines is almost as smooth as the
/// video's.
const GRAIN_RISE: f32 = 0.0007;
const GRAIN_TAU: f32 = 0.0012;
const GRAIN_SECS: f32 = 0.004;
const GRAINS: usize = 16;
const GRAIN_SHARED: f32 = 0.9;
/// A sound worked out through resonances ends where it has been this much
/// under its loudest, amplitude (-80 dB), for this long, s.
const RING_END: f32 = 1e-4;
const RING_QUIET: f32 = 0.002;
/// Each pin lands as hard as the others give or take this much, and as
/// hard as the strike's pins to this power: a strike's power grows with
/// its pins to the power 2.2, so that the video's periods stand out of its
/// whine about as much as the synthesis's do (10 dB above 2.5 kHz, 14 in
/// the synthesis) while its lines of text are as loud.
const PIN_VAR: f32 = 0.4;
const PIN_POW: f32 = 0.1;

/// The carriage motor's resonances, third-octave bands, how hard a step
/// pushes them, and the hiss of noise through them while it turns: the
/// video's whine between strikes stands 5 to 10 dB above its noise at the
/// steps' harmonics, measured over 5 ms.
const CARRIAGE: [(f32, f32, f32); 21] = fitted::CARRIAGE;
const CARRIAGE_STEP: f32 = 1.0;
const CARRIAGE_HISS: f32 = 0.3;
/// The carriage's hiss and the feed's rub are worked out once, this long,
/// s, and played round and round; they fade in and out over this time, s,
/// about as long as the resonances take to ring up and die away.
const LOOP_SECS: f32 = 1.0;
const LOOP_FADE: f32 = 0.003;
/// The head's stop: a thump, a rattle and a click, noise in third-octave
/// bands from 40 Hz to 12.5 kHz, each band's power the sum of the parts',
/// each part following its envelope. The thump, 40 to 100 Hz, is strongest
/// from 34 to 92 ms; the rattle, at 200 and 400 Hz and 1.25 to 2.5 kHz,
/// from the start to 0.1 s; the click, 24 ms in, at 125 and 250 Hz and
/// from 2 to 4 kHz. A stop in the video is 0.15 s long; two may overlap.
/// It plays this much louder than the video's, dB: at the video's level
/// it was hard to hear over the printing and the line feed.
const STOP: [(f32, [f32; 3]); 19] = fitted::STOP;
const STOP_BOOST: f32 = 6.0;
const STOP_PARTS: [&[(f32, f32)]; 3] = [&fitted::STOP_THUMP, &fitted::STOP_RATTLE, &fitted::STOP_CLICK];
const STOPS: usize = 2;
/// The paper feed's resonances, third-octave bands from 125 Hz to 4 kHz,
/// and its motor's steps' push.
const FEED: [(f32, f32, f32); 16] = fitted::FEED;
const FEED_STEP: f32 = 0.4;
/// The feed's rub, noise through its resonances: a thump as the paper
/// starts to move, dying away with this time constant, s, to this much of
/// it while it goes on moving. A line feed in the video is a burst
/// some 20 ms long (to 6 dB down), louder than printing below 1 kHz and
/// 20 dB under it above 5 kHz.
const FEED_TAU: f32 = 0.012;
const FEED_SUSTAIN: f32 = 0.3;
/// Thumps worked out, one taken at random each time the paper starts to
/// move: one alone, through narrow resonances, is a few dB off the
/// average in some bands, at every line.
const THUMPS: usize = 8;
/// The video's level to the output's, where the speaker's square wave
/// is ±0.5, as the drive sounds have it.
const GAIN: f32 = 0.5;
const MAX_VOLUME: f32 = 2.0;
const FADE_SECS: f32 = 0.02;
/// How wide the head is heard by default: the line's ends, column 0 and
/// column 80 at 10 cpi, 8" apart, at −`WIDTH` (left) and `WIDTH` (right), on
/// a scale where ±1 is one speaker alone. For a user 60 cm in front of the
/// printer they are some 10° either side of the middle, a third of the way
/// to stereo speakers at ±30°. The host may set another (`set_width`), for
/// speakers placed otherwise.
pub const WIDTH: f32 = 0.32;
/// Half the line, from its middle to either end, 4", in 1/1440".
const HALF_LINE: f32 = (4 * X_PER_INCH) as f32;
/// The most events waiting: the mechanism plans a line at a time, and a
/// line of the densest graphics has 1920 columns.
const MAX_EVENTS: usize = 1 << 14;

mod fitted;


/// A resonance: a band-pass (RBJ, 0 dB at its peak) whose bandwidth is
/// that of a ring dying away with time constant `tau`.
#[derive(Clone, Copy, Default)]
struct Resonance {
    b0: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Resonance {
    fn new(fs: f32, freq: f32, tau: f32) -> Resonance {
        let w = TAU * freq.min(0.45 * fs) / fs;
        let q = PI * freq * tau;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Resonance { b0: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, ..Default::default() }
    }

    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2;
        (self.x2, self.x1, self.y2, self.y1) = (self.x1, x, self.y1, y);
        y
    }
}

/// A bank of resonances, each with its gain: the sounds are worked out
/// through it once, when they are made.
struct Bank<const N: usize> {
    modes: [Resonance; N],
    gains: [f32; N],
}

impl<const N: usize> Bank<N> {
    fn new(fs: f32, table: &[(f32, f32, f32); N]) -> Bank<N> {
        Bank {
            modes: table.map(|(f, tau, _)| Resonance::new(fs, f, tau)),
            gains: table.map(|(_, _, db)| level(db)),
        }
    }

    fn tick(&mut self, x: f32) -> f32 {
        self.modes.iter_mut().zip(&self.gains).map(|(m, g)| g * m.tick(x)).sum()
    }
}

/// Where the head at `x` across the sheet is along the line, from −1 at
/// column 0 to 1 at column 80 at 10 cpi, and no further.
fn place(x: i32) -> f32 {
    ((x - escp::left()) as f32 / HALF_LINE - 1.0).clamp(-1.0, 1.0)
}

/// A motor stepping from `at` until `until`, the next step at `next`, the
/// head moving from place `from` to `to` (`place`).
#[derive(Clone, Copy)]
struct Run {
    at: u64,
    next: u64,
    until: u64,
    step: u64,
    from: f32,
    to: f32,
}

impl Run {
    fn new(at: u64, until: u64, step: u64, from: f32, to: f32) -> Run {
        Run { at, next: at, until, step, from, to }
    }

    /// Where the head is at `now`.
    fn place(&self, now: u64) -> f32 {
        if self.until <= self.at {
            return self.to;
        }
        let done = (now.clamp(self.at, self.until) - self.at) as f32 / (self.until - self.at) as f32;
        self.from + (self.to - self.from) * done
    }

    /// Steps due by `now`.
    fn steps(run: &mut Option<Run>, now: u64) -> u32 {
        let Some(r) = run else { return 0 };
        let mut n = 0;
        while r.next <= now.min(r.until) {
            r.next += r.step.max(1);
            n += 1;
        }
        if r.next > r.until {
            *run = None;
        }
        n
    }
}

pub struct PrinterSounds {
    fs: f32,
    on: bool,
    /// 0 to 1, fading towards `on`.
    level: f32,
    volume: f32,
    gain: f32,
    /// How wide the head is heard: as set, and as heard, following it as
    /// the gain follows the volume.
    width: f32,
    spread: f32,
    /// Where the head is heard (`place`), and the stops.
    head: f32,
    stop_place: f32,
    events: VecDeque<Event>,
    noise: u32,
    /// The strikes' sounds: pins' impacts, each made of one shared by all
    /// and one of its own, through the strikes' resonances.
    strikes: Vec<Vec<f32>>,
    /// A carriage step's sound, and the carriage's hiss.
    step: Vec<f32>,
    hiss: Loop,
    /// A feed step's sound, its thump as the paper starts to move, and its
    /// rub while it moves.
    feed_step: Vec<f32>,
    thumps: Vec<Vec<f32>>,
    rub: Loop,
    /// The strikes' and steps' sound to come, left and right, a sample
    /// apart, from `ahead_at` on: as long as the longest, and how many
    /// samples of it are left.
    ahead: Vec<[f32; 2]>,
    ahead_at: usize,
    ahead_left: usize,
    carriage_run: Option<Run>,
    feed_run: Option<Run>,
    /// The stop's bands, each band's power in each part, and each part's
    /// power at each sample of a stop.
    stop_bands: [Band; 19],
    stop_power: [[f32; 3]; 19],
    stop_envelope: Vec<[f32; 3]>,
    /// The stops playing: the sample each is at.
    stops: [Option<usize>; STOPS],
}

/// Noise through resonances, worked out once and played round and round
/// while it is on: where it is, and how loud, fading towards on or off.
/// It joins up without a seam: it is the resonances' output once they have
/// rung through it once already.
#[derive(Default)]
struct Loop {
    sound: Vec<f32>,
    at: usize,
    level: f32,
}

impl Loop {
    fn new<const N: usize>(mut bank: Bank<N>, noise: &[f32]) -> Loop {
        noise.iter().for_each(|&x| _ = bank.tick(x));
        Loop { sound: noise.iter().map(|&x| bank.tick(x)).collect(), at: 0, level: 0.0 }
    }

    /// The next sample, the level moving by `fade` towards `on`.
    fn tick(&mut self, on: bool, fade: f32) -> f32 {
        self.level = if on { (self.level + fade).min(1.0) } else { (self.level - fade).max(0.0) };
        if self.level == 0.0 {
            return 0.0;
        }
        let y = self.sound[self.at] * self.level;
        self.at = (self.at + 1) % self.sound.len();
        y
    }
}

/// `input` through `bank`, and on as the bank rings, until it is `RING_END`
/// under its loudest.
fn ring_out<const N: usize>(mut bank: Bank<N>, input: impl Iterator<Item = f32>, fs: f32) -> Vec<f32> {
    let mut out: Vec<f32> = input.map(|x| bank.tick(x)).collect();
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let mut quiet = 0;
    while quiet < (RING_QUIET * fs) as usize {
        let y = bank.tick(0.0);
        quiet = if y.abs() < peak * RING_END { quiet + 1 } else { 0 };
        out.push(y);
    }
    out.truncate(out.len() - quiet);
    out
}

/// The power at `t` s of an envelope of (s, dB) points: 0 after the last.
fn envelope(points: &[(f32, f32)], t: f32) -> f32 {
    let i = points.partition_point(|p| p.0 <= t);
    if i == 0 || i == points.len() {
        return 0.0;
    }
    let ((t0, d0), (t1, d1)) = (points[i - 1], points[i]);
    let db = d0 + (d1 - d0) * (t - t0) / (t1 - t0);
    10f32.powf(db / 10.0)
}

impl PrinterSounds {
    pub fn new(fs: f32) -> PrinterSounds {
        let mut sounds = PrinterSounds {
            fs,
            on: false,
            level: 0.0,
            volume: 1.0,
            gain: 1.0,
            width: WIDTH,
            spread: WIDTH,
            head: -1.0,
            stop_place: -1.0,
            events: VecDeque::new(),
            noise: 0x2545_F491,
            strikes: Vec::new(),
            ahead: Vec::new(),
            ahead_at: 0,
            ahead_left: 0,
            step: Vec::new(),
            hiss: Loop::default(),
            feed_step: Vec::new(),
            thumps: Vec::new(),
            rub: Loop::default(),
            carriage_run: None,
            feed_run: None,
            stop_bands: STOP.map(|b| Band::new(fs, b.0)),
            stop_power: STOP.map(|b| b.1.map(|db| level(db + STOP_BOOST).powi(2))),
            stop_envelope: (0..(STOP_PARTS.map(|p| p[p.len() - 1].0).into_iter().fold(0.0, f32::max) * fs) as usize)
                .map(|i| STOP_PARTS.map(|p| envelope(p, i as f32 / fs)))
                .collect(),
            stops: [None; STOPS],
        };
        sounds.make_strikes();
        sounds.make_carriage();
        sounds.make_feed();
        let longest = sounds.strikes.iter().chain(&sounds.thumps).chain([&sounds.step, &sounds.feed_step]).map(Vec::len).max();
        sounds.ahead = vec![[0.0; 2]; longest.unwrap_or(1)];
        sounds
    }

    /// A pin's impact, noise in its envelope, its power 1.
    fn grain(&mut self) -> Vec<f32> {
        let (rise, tau) = (GRAIN_RISE * self.fs, GRAIN_TAU * self.fs);
        let n = (GRAIN_SECS * self.fs) as usize;
        let mut g: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32;
                let env = if t < rise { (t + 1.0) / (rise + 1.0) } else { (-(t - rise) / tau).exp() };
                env * self.white()
            })
            .collect();
        let e = g.iter().map(|x| x * x).sum::<f32>().sqrt();
        g.iter_mut().for_each(|x| *x /= e);
        g
    }

    /// Makes the strikes' sounds. The resonances are linear and the same
    /// at every strike, so a strike's sound is its impact's through them,
    /// worked out once here, times how hard the pins land: played over
    /// each other, they sound as the impacts through the resonances would.
    fn make_strikes(&mut self) {
        let shared = self.grain();
        let (a, b) = (GRAIN_SHARED, (1.0 - GRAIN_SHARED * GRAIN_SHARED).sqrt());
        let fs = self.fs;
        self.strikes = (0..GRAINS)
            .map(|_| {
                let own = self.grain();
                ring_out(Bank::new(fs, &STRIKE), shared.iter().zip(own).map(|(s, o)| a * s + b * o), fs)
            })
            .collect();
    }

    /// Makes the carriage's sounds, as the strikes' are made: a step's, and
    /// the hiss, a loop of noise through the resonances.
    fn make_carriage(&mut self) {
        let fs = self.fs;
        self.step = ring_out(Bank::new(fs, &CARRIAGE), [CARRIAGE_STEP].into_iter(), fs);
        let noise = self.noise_loop(CARRIAGE_HISS);
        self.hiss = Loop::new(Bank::new(fs, &CARRIAGE), &noise);
    }

    /// Makes the feed's sounds: a step's, and its rub, noise through the
    /// resonances, split in two: a loop at the rub's sustained level, which
    /// goes on while the paper moves, and thumps as it starts to move,
    /// noise of their own whose power and the loop's make the rub's.
    fn make_feed(&mut self) {
        let fs = self.fs;
        self.feed_step = ring_out(Bank::new(fs, &FEED), [FEED_STEP].into_iter(), fs);
        let decay = (-1.0 / (FEED_TAU * fs)).exp();
        self.thumps = (0..THUMPS)
            .map(|_| {
                let thump: Vec<f32> = (0..(10.0 * FEED_TAU * fs) as usize)
                    .map(|i| {
                        let rub = FEED_SUSTAIN + (1.0 - FEED_SUSTAIN) * decay.powi(i as i32 + 1);
                        self.white() * (rub * rub - FEED_SUSTAIN * FEED_SUSTAIN).sqrt()
                    })
                    .collect();
                ring_out(Bank::new(fs, &FEED), thump.into_iter(), fs)
            })
            .collect();
        let noise = self.noise_loop(FEED_SUSTAIN);
        self.rub = Loop::new(Bank::new(fs, &FEED), &noise);
    }

    /// `LOOP_SECS` of noise at this level.
    fn noise_loop(&mut self, level: f32) -> Vec<f32> {
        (0..(LOOP_SECS * self.fs) as usize).map(|_| self.white() * level).collect()
    }

    /// Adds `sound` times `scale` to the sound to come, from now on, heard
    /// at `place` along the line.
    fn mix(&mut self, sound: &[f32], scale: f32, place: f32) {
        let (left, right) = pan_gains(place * self.spread);
        let (end, start) = self.ahead.split_at_mut(self.ahead_at);
        let wrap = sound.len().saturating_sub(start.len());
        for (y, x) in start.iter_mut().chain(&mut end[..wrap]).zip(sound) {
            y[0] += scale * left * x;
            y[1] += scale * right * x;
        }
        self.ahead_left = self.ahead_left.max(sound.len());
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Turns the sounds on or off; they fade in or out.
    pub fn set_on(&mut self, on: bool) {
        if on && !self.on {
            self.gain = self.volume;
            self.spread = self.width;
        }
        self.on = on;
    }

    /// From 0 to `MAX_VOLUME`; 1 is the video's level halved.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, MAX_VOLUME);
    }

    /// Sets how wide the head is heard along the line, from 0 (in the
    /// middle wherever it is) to 1 (at the line's ends in one speaker
    /// alone); `WIDTH` by default. A change is reached in about
    /// `FADE_SECS`, as a new volume is.
    pub fn set_width(&mut self, width: f32) {
        self.width = width.clamp(0.0, 1.0);
    }

    /// Whether anything is playing or waiting to.
    fn busy(&self) -> bool {
        !self.events.is_empty()
            || self.carriage_run.is_some()
            || self.hiss.level > 0.0
            || self.rub.level > 0.0
            || self.feed_run.is_some()
            || self.ahead_left > 0
            || self.stops.iter().any(Option::is_some)
    }

    /// What the mechanism will do, to be heard at its times.
    pub fn add(&mut self, events: impl IntoIterator<Item = Event>) {
        for e in events {
            if self.events.len() < MAX_EVENTS {
                self.events.push_back(e);
            }
        }
    }

    /// Nothing plays, nor will: the audio was muted or the machine restored.
    pub fn settle(&mut self) {
        self.events.clear();
        self.carriage_run = None;
        self.feed_run = None;
        self.stops = [None; STOPS];
        self.ahead.fill([0.0; 2]);
        self.ahead_left = 0;
        self.hiss.level = 0.0;
        self.rub.level = 0.0;
    }

    fn white(&mut self) -> f32 {
        let mut x = self.noise;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise = x;
        x as i32 as f32 * (1.0 / 2_147_483_648.0)
    }

    /// A stop starts at `place` along the line, in place of the older of
    /// two playing. Both are heard there: they overlap only when a move is
    /// short, so not far apart.
    fn start_stop(&mut self, place: f32) {
        self.stop_place = place;
        if self.stops.iter().all(Option::is_none) {
            // The bands start from silence.
            self.stop_bands = STOP.map(|b| Band::new(self.fs, b.0));
        }
        let slot = self.stops.iter().position(Option::is_none).unwrap_or_else(|| (0..STOPS).max_by_key(|&i| self.stops[i]).unwrap_or(0));
        self.stops[slot] = Some(0);
    }

    /// The stops' sound for one sample.
    fn stop_sample(&mut self) -> f32 {
        let mut parts = [0.0f32; 3];
        let len = self.stop_envelope.len();
        for slot in &mut self.stops {
            let Some(i) = slot else { continue };
            for (p, e) in parts.iter_mut().zip(self.stop_envelope[*i]) {
                *p += e;
            }
            *i += 1;
            if *i >= len {
                *slot = None;
            }
        }
        if parts == [0.0; 3] {
            return 0.0;
        }
        let n = self.white();
        let mut out = 0.0;
        for (band, gains) in self.stop_bands.iter_mut().zip(self.stop_power) {
            let power: f32 = gains.iter().zip(parts).map(|(g, p)| g * p).sum();
            let x = band.tick(n);
            if power > 0.0 {
                out += x * power.sqrt();
            }
        }
        out
    }

    /// The sample ending at machine cycle `now`, left and right.
    pub fn sample(&mut self, now: u64) -> (f32, f32) {
        let target = if self.on { 1.0 } else { 0.0 };
        if self.level == 0.0 && !self.on {
            // Faded out: what was to come is dropped.
            if self.busy() {
                self.settle();
            }
            return (0.0, 0.0);
        }
        let k = 1.0 / (FADE_SECS * self.fs);
        self.level = if target > self.level { (self.level + k).min(1.0) } else { (self.level - k).max(0.0) };
        self.gain += (self.volume - self.gain) * k * 2.0;
        self.spread += (self.width - self.spread) * k * 2.0;

        while let Some(e) = self.events.front().copied().filter(|e| e.at() <= now) {
            self.events.pop_front();
            match e {
                Event::Strike { pins, x, .. } => {
                    // The pins land together, each not quite as hard as
                    // the others.
                    let each = (pins as f32).powf(PIN_POW);
                    let mut hard = 0.0;
                    for _ in 0..pins {
                        hard += each * (1.0 + self.white() * PIN_VAR);
                    }
                    let pick = (self.noise as usize >> 8) % GRAINS;
                    let sound = std::mem::take(&mut self.strikes[pick]);
                    self.mix(&sound, hard, place(x));
                    self.strikes[pick] = sound;
                }
                Event::Carriage { at, until, step, from, to } => {
                    self.carriage_run = Some(Run::new(at, until, step, place(from), place(to)));
                }
                Event::Stop { x, .. } => self.start_stop(place(x)),
                Event::Feed { at, until, step } => {
                    if self.feed_run.is_none() {
                        let pick = (self.noise as usize >> 8) % THUMPS;
                        let thump = std::mem::take(&mut self.thumps[pick]);
                        self.mix(&thump, 1.0, 0.0);
                        self.thumps[pick] = thump;
                    }
                    self.feed_run = Some(Run::new(at, until, step, 0.0, 0.0));
                }
            }
        }
        if let Some(run) = &self.carriage_run {
            self.head = run.place(now);
        }
        let steps = Run::steps(&mut self.carriage_run, now);
        if steps > 0 {
            let step = std::mem::take(&mut self.step);
            self.mix(&step, steps as f32, self.head);
            self.step = step;
        }
        let steps = Run::steps(&mut self.feed_run, now);
        if steps > 0 {
            let step = std::mem::take(&mut self.feed_step);
            self.mix(&step, steps as f32, 0.0);
            self.feed_step = step;
        }
        let fade = 1.0 / (LOOP_FADE * self.fs);
        let hiss = self.hiss.tick(self.carriage_run.is_some(), fade);
        let rub = self.rub.tick(self.feed_run.is_some(), fade);
        let [left, right] = std::mem::take(&mut self.ahead[self.ahead_at]);
        self.ahead_at = (self.ahead_at + 1) % self.ahead.len();
        self.ahead_left = self.ahead_left.saturating_sub(1);

        let stop = self.stop_sample();
        let (hiss_left, hiss_right) = if hiss == 0.0 { (0.0, 0.0) } else { pan_gains(self.head * self.spread) };
        let (stop_left, stop_right) = if stop == 0.0 { (0.0, 0.0) } else { pan_gains(self.stop_place * self.spread) };
        let gain = GAIN * self.gain * self.level;
        let left = left + hiss * hiss_left + rub + stop * stop_left;
        let right = right + hiss * hiss_right + rub + stop * stop_right;
        (left * gain, right * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::CPU_HZ;
    use crate::printer::escp::Fx800;

    const FS: u64 = 48_000;

    /// The sounds of printing `data`, from the start until `secs`, left
    /// and right, as wide as `width`.
    fn play_stereo(data: &[u8], volume: f32, width: f32, secs: f64) -> (Vec<(f32, f32)>, Fx800) {
        let mut p = Fx800::new();
        let mut s = PrinterSounds::new(FS as f32);
        s.set_volume(volume);
        s.set_width(width);
        s.set_on(true);
        for &b in data {
            p.receive(b, p.free_at());
            s.add(p.take_sounds());
        }
        let n = (secs * FS as f64) as u64;
        ((1..=n).map(|i| s.sample(i * CPU_HZ / FS)).collect(), p)
    }

    /// The sounds of printing `data`, heard in the middle: one channel.
    fn play(data: &[u8], volume: f32, secs: f64) -> (Vec<f32>, Fx800) {
        let (out, p) = play_stereo(data, volume, 0.0, secs);
        assert!(out.iter().all(|(l, r)| l == r), "both channels the same");
        (out.into_iter().map(|(l, _)| l).collect(), p)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_line_is_heard_while_it_prints_and_stops_after() {
        let (out, p) = play(b"\x1bs\x01Juku prints\r\n", 1.0, 1.0);
        let end = (p.free_at() * FS / CPU_HZ) as usize;
        assert!(end < out.len() - 4800, "printed within the second");
        let printing = rms(&out[..end]);
        assert!(printing > 0.005 && printing < 0.2, "{printing}");
        assert!(out.iter().all(|v| v.abs() < 1.0));
        // The head stops as the line feed starts, 48 ms before the end, and
        // its stop lasts 0.17 s.
        assert!(rms(&out[end + 6400..]) < 1e-4, "quiet 0.13 s after");
    }

    #[test]
    fn the_head_stops_at_the_end_of_each_move() {
        let mut p = Fx800::new();
        for &b in b"two\r\nlines\r\n" {
            p.receive(b, p.free_at());
        }
        let events: Vec<Event> = p.take_sounds().collect();
        let moves: Vec<(u64, i32)> =
            events.iter().filter_map(|e| if let Event::Carriage { until, to, .. } = *e { Some((until, to)) } else { None }).collect();
        let stops: Vec<(u64, i32)> = events.iter().filter_map(|e| if let Event::Stop { at, x } = *e { Some((at, x)) } else { None }).collect();
        assert!(moves.len() >= 2);
        assert_eq!(stops, moves, "a stop where each move ends");

        let mut s = PrinterSounds::new(FS as f32);
        s.set_width(0.0);
        s.set_on(true);
        let at = FS / 10;
        s.add([Event::Stop { at: at * CPU_HZ / FS, x: escp::left() }]);
        let out: Vec<f32> = (1..=FS / 2).map(|i| s.sample(i * CPU_HZ / FS).0).collect();
        let at = at as usize;
        assert!(out[..at - 1].iter().all(|&v| v == 0.0), "nothing before its time");
        // The video's stop, at half its level, is 0.004 RMS over 0.15 s,
        // and it plays 6 dB louder.
        let stop = rms(&out[at..at + FS as usize * 15 / 100]);
        assert!(stop > 0.004 && stop < 0.015, "{stop}");
        assert!(out[at + FS as usize * 17 / 100 + 1..].iter().all(|&v| v == 0.0), "over in 0.17 s");
        assert!(!s.busy());
    }

    #[test]
    fn more_pins_are_louder_than_their_number() {
        // A line of 240 graphics columns of one pin, and of seven.
        let line = |byte: u8| {
            let mut d = b"\x1bK\xf0\x00".to_vec();
            d.extend([byte; 240]);
            d.extend(b"\r");
            let (out, _) = play(&d, 1.0, 1.0);
            rms(&out)
        };
        let ratio = line(0x7f) / line(0x08);
        assert!(ratio > 5.0, "{ratio}");
    }

    #[test]
    fn nothing_is_heard_before_its_time() {
        let mut p = Fx800::new();
        let mut s = PrinterSounds::new(FS as f32);
        s.set_on(true);
        let late = CPU_HZ;
        for &b in b"x\r" {
            p.receive(b, late);
        }
        s.add(p.take_sounds());
        for i in 1..FS * 9 / 10 {
            assert_eq!(s.sample(i * CPU_HZ / FS), (0.0, 0.0));
        }
        assert!((FS..FS * 3 / 2).any(|i| s.sample(i * CPU_HZ / FS) != (0.0, 0.0)));
    }

    #[test]
    fn volume_scales_and_off_fades_out() {
        let data = b"\x1bs\x01Juku\r\n";
        let (full, _) = play(data, 1.0, 0.5);
        let (half, _) = play(data, 0.5, 0.5);
        let ratio = rms(&half) / rms(&full);
        assert!((ratio - 0.5).abs() < 0.02, "{ratio}");

        let mut p = Fx800::new();
        let mut s = PrinterSounds::new(FS as f32);
        s.set_on(true);
        for &b in b"a line that takes a while to print\r\n" {
            p.receive(b, p.free_at());
        }
        s.add(p.take_sounds());
        let mut i = 1;
        let mut next = || {
            i += 1;
            i * CPU_HZ / FS
        };
        for _ in 0..FS / 10 {
            s.sample(next());
        }
        s.set_on(false);
        let fade = (FADE_SECS * FS as f32) as u64 + 2;
        for _ in 0..fade {
            s.sample(next());
        }
        assert!((0..FS).all(|_| s.sample(next()) == (0.0, 0.0)));
        assert!(!s.busy(), "what was to come is dropped");
    }

    #[test]
    fn the_head_is_heard_along_the_line() {
        // A line of 64 graphics columns of seven pins at the left of the
        // line, then at the right, printed left to right (ESC U 1).
        let line = |at_column: usize| {
            let mut d = b"\x1bU\x01".to_vec();
            d.extend(std::iter::repeat_n(b' ', at_column));
            d.extend(b"\x1bK\x40\x00");
            d.extend([0x7f; 64]);
            d.extend(b"\r");
            d
        };
        let level = |out: &[(f32, f32)]| {
            let (l, r): (Vec<f32>, Vec<f32>) = out.iter().copied().unzip();
            (rms(&l), rms(&r))
        };
        let (out, _) = play_stereo(&line(0), 1.0, 1.0, 1.0);
        let (l, r) = level(&out);
        assert!(l > 3.0 * r, "on the left: {l} {r}");
        let (out, _) = play_stereo(&line(70), 1.0, 1.0, 1.0);
        let (l, r) = level(&out);
        assert!(r > 3.0 * l, "on the right: {l} {r}");
        // At the default width, still on the right, but less so.
        let (out, _) = play_stereo(&line(70), 1.0, WIDTH, 1.0);
        let (l2, r2) = level(&out);
        assert!(r2 > 1.2 * l2 && r2 / l2 < r / l, "{l2} {r2}");
        // At width 0, in the middle.
        play(&line(70), 1.0, 1.0);
    }
}
