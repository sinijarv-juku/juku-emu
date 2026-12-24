//! Plays the core's audio ring (frontends/macos/src/Audio.m, spec §6.6, §13)
//! through PulseAudio's simple interface, which PipeWire serves too, on a
//! thread of its own.
//!
//! The thread does nothing but move samples from the ring to the server: no
//! locks, and the machine is never touched. The server moves the stream to
//! the output the user picks. Without a server, or when it goes away, the
//! thread looks for one again every few seconds.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::null;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use juku::audio::AudioRing;

pub const SAMPLE_RATE: u32 = 48_000;

/// Samples the ring holds after an underrun before playing again: about
/// 43 ms, the latency (as juku_audio_new on the Mac).
pub const PRIME: usize = 2048;

/// The frames handed over at a time, 5 ms, and those the server is asked to
/// hold, 20 ms. The ring's latency comes on top.
const CHUNK: usize = 240;
const BUFFER: usize = 960;

/// Without a server, look for one again this often.
const RETRY: Duration = Duration::from_secs(3);

const PA_STREAM_PLAYBACK: c_int = 1;
const PA_SAMPLE_FLOAT32LE: c_int = 5;
const PA_SAMPLE_FLOAT32BE: c_int = 6;

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

#[link(name = "pulse-simple")]
unsafe extern "C" {
    fn pa_simple_new(
        server: *const c_char,
        name: *const c_char,
        direction: c_int,
        device: *const c_char,
        stream: *const c_char,
        spec: *const SampleSpec,
        map: *const c_void,
        attr: *const BufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;
    fn pa_simple_write(s: *mut c_void, data: *const c_void, bytes: usize, error: *mut c_int) -> c_int;
    fn pa_simple_free(s: *mut c_void);
}

/// An open stream on the default output.
struct Stream(*mut c_void);

impl Stream {
    fn open() -> Option<Stream> {
        const NAME: &CStr = c"Juku";
        const FRAME: usize = 2 * size_of::<f32>();
        let format = if cfg!(target_endian = "big") { PA_SAMPLE_FLOAT32BE } else { PA_SAMPLE_FLOAT32LE };
        let spec = SampleSpec { format, rate: SAMPLE_RATE, channels: 2 };
        // u32::MAX leaves a value to the server.
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: (BUFFER * FRAME) as u32,
            prebuf: u32::MAX,
            minreq: (CHUNK * FRAME) as u32,
            fragsize: u32::MAX,
        };
        let mut error = 0;
        let s = unsafe {
            pa_simple_new(null(), NAME.as_ptr(), PA_STREAM_PLAYBACK, null(), NAME.as_ptr(), &spec, null(), &attr, &mut error)
        };
        (!s.is_null()).then_some(Stream(s))
    }

    /// Hands `samples`, left and right in turn, to the server, waiting until
    /// it has room. False if the server has gone.
    fn write(&self, samples: &[f32]) -> bool {
        let mut error = 0;
        unsafe { pa_simple_write(self.0, samples.as_ptr().cast(), size_of_val(samples), &mut error) >= 0 }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe { pa_simple_free(self.0) };
    }
}

/// The audio thread, for as long as the app runs.
fn run(ring: &AudioRing, playing: &AtomicBool) {
    let (mut left, mut right) = ([0.0; CHUNK], [0.0; CHUNK]);
    let mut stereo = [0.0; 2 * CHUNK];

    loop {
        if let Some(stream) = Stream::open() {
            // What was queued while nothing played is old.
            while ring.pull(&mut left, &mut right) > 0 {}
            playing.store(true, Ordering::Relaxed);

            loop {
                ring.pull(&mut left, &mut right);

                for (frame, (&l, &r)) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(left.iter().zip(&right)) {
                    frame[0] = l;
                    frame[1] = r;
                }

                if !stream.write(&stereo) {
                    break;
                }
            }

            playing.store(false, Ordering::Relaxed);
        }

        std::thread::sleep(RETRY);
    }
}

/// The output and the ring it plays.
pub struct Audio {
    ring: Arc<AudioRing>,
    playing: Arc<AtomicBool>,
}

impl Audio {
    /// Starts the thread, which ends with the app.
    pub fn start() -> Audio {
        let ring = Arc::new(AudioRing::new(SAMPLE_RATE, PRIME));
        let playing = Arc::new(AtomicBool::new(false));
        let audio = Audio { ring: ring.clone(), playing: playing.clone() };

        if let Err(e) = std::thread::Builder::new().name("audio".into()).spawn(move || run(&ring, &playing)) {
            eprintln!("juku: no sound: {e}");
        }

        audio
    }

    pub fn ring(&self) -> Arc<AudioRing> {
        self.ring.clone()
    }

    /// The samples waiting to be played, or None while nothing plays: the
    /// machine then runs on the host clock alone (spec §6.6).
    pub fn fill(&self) -> Option<usize> {
        self.playing.load(Ordering::Relaxed).then(|| self.ring.fill())
    }
}
