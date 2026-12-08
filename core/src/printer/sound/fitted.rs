//! The printer sounds' numbers (spec §4.5), fitted with scripts outside the
//! repository to the first 6 s of a video of an FX-800 printing a page of
//! lines of a name, a leader of periods and a value, some 50 characters,
//! in NLQ, each line in two passes at 10" a second, one each way:
//! characters at 100 Hz, a carriage step every 1/1200 s. The example
//! `printer_sound` prints such a page the same way, and its sound was
//! compared with the video's, at half its level.
//!
//! - The carriage motor's levels were adjusted until the sound between the
//!   periods' strikes, 4.5 to 9.5 ms after each, matched the video's in
//!   third-octave bands. With the strikes' levels as they are now, it is
//!   within 1.6 dB from 1 to 12.5 kHz but at 2.5 kHz (4.4 dB) and 12.5
//!   kHz (3.2 dB), and within 12 dB below 1 kHz, where the video's periods
//!   hardly stand out of the rest.
//! - The strikes' levels, one for each resonance, were then adjusted until
//!   the power while printing in each twelfth of an octave around a
//!   resonance matched the video's: within 2.3 dB RMS over all of them,
//!   and mostly within 3 dB; the bands a few hundred hertz wide around the
//!   characters' 100 Hz harmonics below 1 kHz are 6 to 8 dB stronger, as
//!   the strikes cannot change the whine there. In third-octave bands
//!   printing is within 2.6 dB from 160 Hz up but at 200 and 315 Hz (4.6
//!   dB).
//! - The feed's levels were adjusted, before the head's stop was heard and
//!   with the page printed in draft at half speed, until the bursts
//!   between the lines matched the video's, each band against printing,
//!   within 3 dB.
//! - The head's stop was fitted to one from later in the video, 0.15 s of
//!   the head stopping at the end of a move, in three parts, a thump, a
//!   rattle and a click, each a level per band and an envelope. The
//!   envelopes were read from the stop's band powers over 4 ms (10 ms for
//!   the thump, 40 to 100 Hz); then each part's levels were adjusted until
//!   the synthesis's band powers over time matched the stop's, within 3.3
//!   dB RMS and 2.3 dB in each band on average (3.9 dB at 500 Hz, which the
//!   bands beside it fill), and the thump's power from 40 to 110 Hz over
//!   10 ms within 3 dB but in its first 30 ms.

/// The strikes' resonances, at twelfth-octave steps: (Hz, s, dB).
pub const STRIKE: [(f32, f32, f32); 81] = [
    (140.3, 0.004, -50.7),
    (148.6, 0.004, -37.4),
    (157.5, 0.004, -28.1),
    (166.8, 0.004, -18.4),
    (176.8, 0.004, -49.1),
    (187.3, 0.004, -67.5),
    (198.4, 0.004, -80.0),
    (210.2, 0.004, -66.8),
    (222.7, 0.004, -35.3),
    (236.0, 0.004, -52.5),
    (250.0, 0.004, -49.5),
    (264.9, 0.004, -49.7),
    (280.6, 0.004, -44.2),
    (297.3, 0.004, -61.4),
    (315.0, 0.004, -41.1),
    (333.7, 0.004, -18.7),
    (353.5, 0.004, -45.4),
    (374.6, 0.004, -38.8),
    (396.8, 0.004, -38.3),
    (420.4, 0.004, -64.5),
    (445.4, 0.004, -31.6),
    (471.9, 0.004, -42.7),
    (500.0, 0.004, -41.3),
    (529.7, 0.004, -28.6),
    (561.2, 0.004, -34.4),
    (594.6, 0.004, -57.1),
    (629.9, 0.004, -72.8),
    (667.4, 0.004, -49.7),
    (707.1, 0.004, -69.9),
    (749.1, 0.004, -20.8),
    (793.7, 0.004, -22.2),
    (840.8, 0.004, -23.5),
    (890.8, 0.004, -10.6),
    (943.8, 0.004, -50.0),
    (999.9, 0.004, -35.9),
    (1059.4, 0.002, -37.2),
    (1122.4, 0.002, -28.7),
    (1189.1, 0.002, -32.2),
    (1259.9, 0.002, -26.9),
    (1334.8, 0.002, -35.2),
    (1414.1, 0.002, -27.3),
    (1498.2, 0.002, -34.0),
    (1587.3, 0.002, -37.9),
    (1681.7, 0.002, -30.9),
    (1781.7, 0.002, -14.4),
    (1887.6, 0.002, -12.7),
    (1999.9, 0.002, -29.0),
    (2118.8, 0.002, -34.7),
    (2244.8, 0.002, -39.4),
    (2378.3, 0.002, -13.8),
    (2519.7, 0.002, -18.1),
    (2669.5, 0.002, -28.5),
    (2828.3, 0.002, -10.5),
    (2996.4, 0.002, -15.9),
    (3174.6, 0.002, -24.9),
    (3363.4, 0.002, -26.3),
    (3563.4, 0.002, -3.7),
    (3775.3, 0.002, -8.4),
    (3999.8, 0.002, -16.5),
    (4237.6, 0.0012, -2.8),
    (4489.6, 0.0012, -6.9),
    (4756.6, 0.0012, -30.3),
    (5039.4, 0.0012, -26.6),
    (5339.1, 0.0012, -0.4),
    (5656.5, 0.0012, -0.8),
    (5992.9, 0.0012, 3.2),
    (6349.3, 0.0012, -10.2),
    (6726.8, 0.0012, -21.2),
    (7126.8, 0.0012, -34.1),
    (7550.6, 0.0012, -23.0),
    (7999.6, 0.0012, -8.4),
    (8475.2, 0.0012, -3.5),
    (8979.2, 0.0012, -12.5),
    (9513.1, 0.0012, -22.2),
    (10078.8, 0.0012, -20.6),
    (10678.1, 0.0012, -27.8),
    (11313.1, 0.0012, -6.5),
    (11985.8, 0.0012, -1.6),
    (12698.5, 0.0012, -13.9),
    (13453.6, 0.0012, -4.8),
    (14253.6, 0.0012, -6.9),
];

/// The carriage motor's resonances, third-octave bands: (Hz, s, dB).
pub const CARRIAGE: [(f32, f32, f32); 21] = [
    (125.0, 0.004, -99.0),
    (157.5, 0.004, -15.8),
    (198.4, 0.004, -47.9),
    (250.0, 0.004, -70.0),
    (315.0, 0.004, -69.0),
    (396.9, 0.004, -70.0),
    (500.0, 0.004, -59.3),
    (630.0, 0.004, -70.0),
    (793.7, 0.004, -70.0),
    (1000.0, 0.002, -18.7),
    (1259.9, 0.002, -15.8),
    (1587.4, 0.002, -36.4),
    (2000.0, 0.002, -27.7),
    (2519.8, 0.002, -70.0),
    (3174.8, 0.002, -13.7),
    (4000.0, 0.0012, -14.0),
    (5039.7, 0.0012, -28.3),
    (6349.6, 0.0012, -9.8),
    (8000.0, 0.0012, -33.7),
    (10079.4, 0.0012, -22.0),
    (12699.2, 0.0012, -70.0),
];

/// The paper feed's resonances, third-octave bands: (Hz, s, dB).
pub const FEED: [(f32, f32, f32); 16] = [
    (125.0, 0.01107, -11.1),
    (157.5, 0.00879, -11.7),
    (198.4, 0.00697, -15.8),
    (250.0, 0.00554, -58.6),
    (315.0, 0.00439, -17.6),
    (396.9, 0.00349, -27.2),
    (500.0, 0.00277, -29.9),
    (630.0, 0.00220, -20.7),
    (793.7, 0.00174, -56.2),
    (1000.0, 0.00138, -23.8),
    (1259.9, 0.00110, -39.1),
    (1587.4, 0.00087, -35.6),
    (2000.0, 0.00069, -22.5),
    (2519.8, 0.00055, -42.9),
    (3174.8, 0.00044, -37.5),
    (4000.0, 0.00035, -45.8),
];

/// The head's stop, noise in third-octave bands, those that it has: (Hz,
/// [the thump's level, the rattle's, the click's]), dB.
pub const STOP: [(f32, [f32; 3]); 19] = [
    (40.0, [-50.8, -99.0, -99.0]),
    (50.0, [-51.1, -99.0, -99.0]),
    (63.0, [-40.5, -99.0, -99.0]),
    (80.0, [-40.8, -99.0, -99.0]),
    (100.0, [-49.2, -99.0, -99.0]),
    (125.0, [-99.0, -81.4, -33.2]),
    (160.0, [-99.0, -99.0, -88.1]),
    (200.0, [-99.0, -54.4, -42.3]),
    (250.0, [-99.0, -99.0, -38.0]),
    (400.0, [-99.0, -54.6, -99.0]),
    (1250.0, [-99.0, -61.1, -60.8]),
    (1600.0, [-99.0, -59.1, -56.4]),
    (2000.0, [-99.0, -61.8, -47.3]),
    (2500.0, [-99.0, -69.4, -44.4]),
    (3150.0, [-99.0, -86.0, -44.1]),
    (4000.0, [-99.0, -87.4, -44.9]),
    (5000.0, [-99.0, -90.4, -47.9]),
    (6300.0, [-99.0, -72.7, -56.2]),
    (12500.0, [-99.0, -78.7, -62.3]),
];

/// The parts' envelopes, in the same order: (s, dB) points, the level in
/// dB going in a straight line from one to the next, silent after the
/// last. The thump comes some 30 ms in and stops at 0.1 s; the rattle goes
/// on from the start; the click comes 24 ms in, after some noise.
pub const STOP_THUMP: [(f32, f32); 7] = [(0.0, -16.0), (0.022, -14.0), (0.034, 0.0), (0.092, 0.0), (0.104, -10.0), (0.150, -13.0), (0.170, -40.0)];
pub const STOP_RATTLE: [(f32, f32); 7] = [(0.0, -3.0), (0.028, 0.0), (0.060, -1.0), (0.100, -4.0), (0.124, -11.0), (0.148, -12.0), (0.170, -40.0)];
pub const STOP_CLICK: [(f32, f32); 11] = [
    (0.0, -5.0),
    (0.018, -10.0),
    (0.0235, -10.0),
    (0.0245, 3.0),
    (0.028, -3.0),
    (0.032, -10.0),
    (0.056, -15.0),
    (0.080, -21.0),
    (0.110, -27.0),
    (0.148, -30.0),
    (0.170, -55.0),
];
