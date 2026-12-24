//! C ABI used by the host application.
//!
//! Keep in sync with the `extern` declarations in `src/Core.m`.
//! All functions must be called from the emulation thread, except
//! `juku_audio_pull` and `juku_audio_fill`, which the audio thread may call.

use core::ffi::{CStr, c_char};
use core::ptr;
use std::sync::Arc;

use crate::audio::AudioRing;
use crate::crt::profile::{self, Values as ProfileValues};
use crate::crt::{self, CrtSettings, CrtUniforms, TubeMargins};
use crate::floppy::Disk;
use crate::machine::Machine;
use crate::printer::{self, Sheet};
use crate::snapshot::meta::{self, Meta};
use crate::snapshot::{self, SnapshotError};
use crate::video::Frame;

/// Creates the audio output ring for `sample_rate` Hz. It is shared between
/// the machine (producer) and the host's audio thread (consumer).
#[unsafe(no_mangle)]
pub extern "C" fn juku_audio_new(sample_rate: u32) -> *const AudioRing {
    // Latency after an underrun: about 43 ms.
    let prime = sample_rate as usize * 2048 / 48_000;
    Arc::into_raw(Arc::new(AudioRing::new(sample_rate, prime)))
}

/// Releases the host's reference to the ring. The machine keeps its own.
///
/// # Safety
/// `a` must come from [`juku_audio_new`] and not be used afterwards (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_audio_free(a: *const AudioRing) {
    if !a.is_null() {
        drop(unsafe { Arc::from_raw(a) });
    }
}

/// Audio thread: fills `left` and `right` with `frames` samples each,
/// padding with silence on underrun. Returns the number of real frames
/// delivered.
///
/// # Safety
/// `a` must be a valid ring pointer, and `left` and `right` must each point
/// to `frames` floats, in buffers that do not overlap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_audio_pull(a: *const AudioRing, left: *mut f32, right: *mut f32, frames: usize) -> usize {
    let left = unsafe { core::slice::from_raw_parts_mut(left, frames) };
    let right = unsafe { core::slice::from_raw_parts_mut(right, frames) };
    unsafe { &*a }.pull(left, right)
}

/// Samples queued in the ring, for rate control.
///
/// # Safety
/// `a` must be a valid ring pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_audio_fill(a: *const AudioRing) -> usize {
    unsafe { &*a }.fill()
}

/// Mutes the machine's audio (for warp speed): samples are no longer queued,
/// so the ring drains and the output is silent until unmuted.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_audio_mute(m: *mut Machine, muted: bool) {
    unsafe { &mut *m }.set_audio_muted(muted);
}

/// Creates a machine from the 16 KB system ROM, with its speaker feeding
/// `audio` (or silent if NULL). Returns NULL if the ROM is missing or has the
/// wrong size.
///
/// # Safety
/// `rom` must point to `rom_len` readable bytes (or be NULL). `audio` must be
/// NULL or a valid ring pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_new(rom: *const u8, rom_len: usize, audio: *const AudioRing) -> *mut Machine {
    if rom.is_null() {
        return ptr::null_mut();
    }
    let rom = unsafe { core::slice::from_raw_parts(rom, rom_len) };
    let audio = (!audio.is_null()).then(|| {
        // Take a reference of our own, leaving the host's intact.
        unsafe { Arc::increment_strong_count(audio) };
        unsafe { Arc::from_raw(audio) }
    });
    match Machine::with_audio(rom, audio) {
        Some(m) => Box::into_raw(Box::new(m)),
        None => ptr::null_mut(),
    }
}

/// # Safety
/// `m` must come from [`juku_new`] and not be used afterwards (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_free(m: *mut Machine) {
    if !m.is_null() {
        drop(unsafe { Box::from_raw(m) });
    }
}

/// Checks that an image is an expansion ROM the monitor can start
/// (`expansion::check`). Returns 0, −1 (empty or over 32 KB) or −2 (no
/// program header).
///
/// # Safety
/// `data` must point to `len` readable bytes (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_check(data: *const u8, len: usize) -> i32 {
    if data.is_null() {
        return -1;
    }
    expansion_result(crate::expansion::check(unsafe { core::slice::from_raw_parts(data, len) }))
}

/// Whether a ROM file is the one in the window that `juku_expansion_rom`
/// gave (`expansion::matches`).
///
/// # Safety
/// `data` and `window` must point to `len` and `window_len` readable bytes
/// (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_matches(data: *const u8, len: usize, window: *const u8, window_len: usize) -> bool {
    unsafe { crate::expansion::matches(bytes(data, len), bytes(window, window_len)) }
}

/// Writes a ROM file for the window that `juku_expansion_rom` gave
/// (`expansion::file`) to `out`. Returns its length; if it is more than
/// `capacity`, nothing is written.
///
/// # Safety
/// `window` must point to `len` readable bytes (or be NULL), and `out` be
/// null or valid for `capacity` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_file(window: *const u8, len: usize, out: *mut u8, capacity: usize) -> usize {
    unsafe { copy_out(&crate::expansion::file(bytes(window, len)), out, capacity) }
}

/// Plugs in an expansion ROM and cold-starts the machine. Returns as
/// [`juku_expansion_check`]; on error nothing changes.
///
/// # Safety
/// `m` must be a valid machine pointer; `data` must point to `len` readable
/// bytes (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_insert(m: *mut Machine, data: *const u8, len: usize) -> i32 {
    if data.is_null() {
        return -1;
    }
    let image = unsafe { core::slice::from_raw_parts(data, len) };
    expansion_result(unsafe { &mut *m }.insert_expansion(image))
}

/// Unplugs the expansion ROM and cold-starts the machine.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_eject(m: *mut Machine) {
    unsafe { &mut *m }.eject_expansion();
}

/// Fits the RAM disk to the main board (MD §3.5) or takes it off. A
/// change cold-starts the machine, and the RAM disk starts empty.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_ram_disk(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_ram_disk(on);
}

/// Whether the board has the RAM disk: after a snapshot is restored,
/// whether the snapshot had it.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_ram_disk(m: *const Machine) -> bool {
    unsafe { &*m }.ram_disk().is_some()
}

fn expansion_result(r: Result<(), crate::expansion::ExpansionError>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(crate::expansion::ExpansionError::BadSize) => -1,
        Err(crate::expansion::ExpansionError::NoHeader) => -2,
    }
}

/// Replaces the 16 KB system ROM and cold-starts the machine. Returns false,
/// changing nothing, if the ROM is missing or has the wrong size. A key click
/// patch is lost with the old ROM; apply it again.
///
/// # Safety
/// `m` must be a valid machine pointer; `rom` must point to `rom_len`
/// readable bytes (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_load_rom(m: *mut Machine, rom: *const u8, rom_len: usize) -> bool {
    if rom.is_null() {
        return false;
    }
    let rom = unsafe { core::slice::from_raw_parts(rom, rom_len) };
    unsafe { &mut *m }.load_rom(rom)
}

/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_reset(m: *mut Machine, cold: bool) {
    unsafe { &mut *m }.reset(cold);
}

/// Runs for `cycles` CPU cycles (2 MHz). Returns the cycles executed.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_run_cycles(m: *mut Machine, cycles: u64) -> u64 {
    unsafe { &mut *m }.run_cycles(cycles)
}

/// Emulated time in CPU cycles since power-on.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_cycles(m: *const Machine) -> u64 {
    unsafe { &*m }.cycles()
}

/// The last completed frame. The pointer stays valid until the next call to
/// [`juku_run_cycles`] or [`juku_free`].
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_frame(m: *const Machine) -> *const Frame {
    unsafe { &*m }.frame()
}

/// Presses or releases a Juku key: `column << 3 | row` (MD §6.3), or 0x80 =
/// SHIFT, 0x81 = CTRL. Unknown IDs are ignored.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_key(m: *mut Machine, key: u8, down: bool) {
    unsafe { &mut *m }.set_key(key, down);
}

/// Makes the guest Caps Lock follow `on`, the host's Caps Lock state. The
/// core presses CAPS while the RomBios state differs; calling this often
/// with an unchanged state costs nothing.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_caps_lock(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_caps_lock(on);
}

/// Turns the RomBios key click on or off by patching the ROM. Takes effect
/// at the next key press and survives resets. Returns false if the ROM has
/// no known click code.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_key_click(m: *mut Machine, on: bool) -> bool {
    unsafe { &mut *m }.set_key_click(on)
}

/// Clocks PIT #3 counter 2 (T3.2) at 1.2308 MHz, as on the 1987 schematic,
/// or, by default, once a frame (MD §10.2). Takes effect at once and
/// survives resets and snapshot loads.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_t32_fast_clock(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_t32_fast_clock(on);
}

/// Turns the floppy drives' sounds on or off: the motor, the head stepping
/// and the disks going in and out. Off in a new machine.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_drive_sounds(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_drive_sounds(on);
}

/// Sets the drive sounds' volume, from 0 to 2; 1 by default.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_drive_sounds_volume(m: *mut Machine, volume: f32) {
    unsafe { &mut *m }.set_drive_sounds_volume(volume);
}

/// Sets how far apart the two drives are heard, from 0 (both in the middle)
/// to 1 (A: left, B: right); 0.25 by default.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_drive_sounds_spread(m: *mut Machine, spread: f32) {
    unsafe { &mut *m }.set_drive_sounds_spread(spread);
}

/// With `on`, the drive motors fade out once the controller has had no
/// command for 10 s. Off in a new machine.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_drive_idle_mute(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_drive_idle_mute(on);
}

/// Turns the printer's sounds on or off (spec §4.5).
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_printer_sounds(m: *mut Machine, on: bool) {
    unsafe { &mut *m }.set_printer_sounds(on);
}

/// The printer sounds' volume, from 0 to 2, 1 by default (spec §4.5).
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_printer_sounds_volume(m: *mut Machine, volume: f32) {
    unsafe { &mut *m }.set_printer_sounds_volume(volume);
}

/// How wide the printer's head is heard along the line, from 0 (in the
/// middle) to 1 (the line's ends in one speaker alone); 0.32 by default
/// (spec §4.5).
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_printer_sounds_width(m: *mut Machine, width: f32) {
    unsafe { &mut *m }.set_printer_sounds_width(width);
}

/// Releases every key, e.g. when the window loses focus.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keys_release_all(m: *mut Machine) {
    unsafe { &mut *m }.release_all_keys();
}

/// Whether a key is down: `column << 3 | row`, 0x80 SHIFT or 0x81 CTRL.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_key_down(m: *const Machine, key: u8) -> bool {
    unsafe { &*m }.key_down(key)
}

/// RomBios's keyboard state CONSW (MD §14.3): bit 0 CAPS LOCK, bit 1 RUS.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_consw(m: *const Machine) -> u8 {
    unsafe { &*m }.consw()
}

/// A keycap of `keyboard::layout::KEYCAPS`, with its legends as
/// NUL-terminated UTF-8.
#[repr(C)]
pub struct JukuKeycap {
    pub id: u8,
    pub x: i8,
    pub row: u8,
    pub width: u8,
    pub legend: u8,
    pub top: [u8; 8],
    pub bottom: [u8; 8],
}

/// The number of keycaps.
#[unsafe(no_mangle)]
pub extern "C" fn juku_keycap_count() -> usize {
    crate::keyboard::layout::KEYCAPS.len()
}

/// The size of the monitor badge's bitmap (`badge`), in pixels.
///
/// # Safety
/// `width` and `height` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_badge_size(width: *mut usize, height: *mut usize) {
    unsafe {
        width.write(crate::badge::MASK_WIDTH);
        height.write(crate::badge::MASK_HEIGHT);
    }
}

/// Draws the monitor badge's bitmap (`badge::mask`) into `out`, one byte a
/// pixel, row by row from the top. Returns its length; if it is more than
/// `capacity`, nothing is written.
///
/// # Safety
/// `out` must be valid for `capacity` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_badge_mask(out: *mut u8, capacity: usize) -> usize {
    unsafe { copy_out(&crate::badge::mask(), out, capacity) }
}

/// The room around the tube for the Zoom setting `zoom` (`crt::margins`).
#[unsafe(no_mangle)]
pub extern "C" fn juku_crt_margins(zoom: u32, crt_effects: bool) -> TubeMargins {
    crt::margins(zoom, crt_effects)
}

/// The size of a view that shows the tube at the View menu's size `halves`
/// (`crt::content_size`), in points.
///
/// # Safety
/// `width` and `height` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_content_size(halves: u32, margins: TubeMargins, width: *mut f64, height: *mut f64) {
    let (w, h) = crt::content_size(halves, margins);
    unsafe {
        width.write(w);
        height.write(h);
    }
}

/// The View menu's size a view of `width` × `height` pixels draws the tube
/// at, or 0 (`crt::halves`).
#[unsafe(no_mangle)]
pub extern "C" fn juku_crt_halves(width: f32, height: f32, margins: TubeMargins, scale: f32) -> u32 {
    crt::halves(width, height, margins, scale)
}

/// Writes the uniforms of the CRT passes for a draw (`crt::uniforms`) to `out`.
///
/// # Safety
/// `settings` must be valid for reads and `out` for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_uniforms(
    settings: *const CrtSettings,
    width: f32,
    height: f32,
    elapsed: f64,
    real_size: f32,
    thumbnail: bool,
    out: *mut CrtUniforms,
) {
    unsafe { out.write(crt::uniforms(&*settings, width, height, elapsed, real_size, thumbnail)) };
}

/// Whether the scene drawn with `a` differs from the one drawn with `b`
/// (`crt::scene_changed`).
///
/// # Safety
/// `a` and `b` must be valid for reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_scene_changed(a: *const CrtUniforms, b: *const CrtUniforms) -> bool {
    crt::scene_changed(unsafe { &*a }, unsafe { &*b })
}

/// Draws the test pattern into `frame` (`crt::test_pattern::draw`), in place
/// of its picture; its sequence number and active area stay as they are.
///
/// # Safety
/// `frame` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_test_pattern(frame: *mut Frame) {
    crt::test_pattern::draw(unsafe { &mut *frame });
}

/// Reads a CRT profile file's `len` bytes (`crt::profile::parse`) over
/// `fallback`, or over the bundled Default profile's own values if it is
/// NULL, into `out`. False, and nothing written, if the file is not UTF-8 or
/// has no known key.
///
/// # Safety
/// `text` must point to `len` readable bytes, `fallback` be NULL or valid
/// for reads, and `out` be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_profile_read(
    text: *const u8,
    len: usize,
    fallback: *const ProfileValues,
    out: *mut ProfileValues,
) -> bool {
    let fallback = if fallback.is_null() { &profile::BASE } else { unsafe { &*fallback } };
    let values = str::from_utf8(unsafe { bytes(text, len) }).ok().and_then(|text| profile::parse(text, fallback));

    if let Some(values) = values {
        unsafe { out.write(values) };
    }

    values.is_some()
}

/// Writes the CRT profile file for `values` (`crt::profile::file_text`), in
/// UTF-8, to `out`. Returns its length; if it is more than `capacity`,
/// nothing is written.
///
/// # Safety
/// `values` must be valid for reads, and `out` for `capacity` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_profile_write(values: *const ProfileValues, out: *mut u8, capacity: usize) -> usize {
    unsafe { copy_out(profile::file_text(&*values).as_bytes(), out, capacity) }
}

/// Whether the settings `a` differ from the profile values `b`
/// (`crt::profile::Values::differs`).
///
/// # Safety
/// `a` and `b` must be valid for reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_crt_profile_differs(a: *const ProfileValues, b: *const ProfileValues) -> bool {
    unsafe { &*a }.differs(unsafe { &*b })
}

/// The keyboard picture's size in drawing units (`keyboard::drawing`).
///
/// # Safety
/// `width` and `height` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keyboard_size(width: *mut f32, height: *mut f32) {
    use crate::keyboard::drawing::{HEIGHT, WIDTH};
    unsafe {
        width.write(WIDTH);
        height.write(HEIGHT);
    }
}

/// `out`'s `capacity` bytes as a slice; none if `out` is null.
///
/// # Safety
/// `out` must be null or valid for `capacity` bytes of writes, for `'a`.
unsafe fn out_bytes<'a>(out: *mut u8, capacity: usize) -> &'a mut [u8] {
    if out.is_null() { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(out, capacity) } }
}

/// Copies `bytes` to `out` if they fit in `capacity`; returns their length.
///
/// # Safety
/// `out` must be null or valid for `capacity` bytes of writes.
unsafe fn copy_out(bytes: &[u8], out: *mut u8, capacity: usize) -> usize {
    if let Some(out) = unsafe { out_bytes(out, capacity) }.get_mut(..bytes.len()) {
        out.copy_from_slice(bytes);
    }

    bytes.len()
}

/// Draws the keyboard (`keyboard::drawing`) into `out`: `down` and
/// `labeled` hold a flag per keycap, `hover` is a keycap index or −1.
/// Returns the picture's length; if it is more than `capacity`, only the
/// start of it is written, and the caller draws again into a buffer that
/// long.
///
/// # Safety
/// `down` and `labeled` must hold `juku_keycap_count()` flags; `out` must be
/// null or valid for `capacity` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keyboard_picture(down: *const bool, labeled: *const bool, hover: i32, out: *mut u8, capacity: usize) -> usize {
    use crate::keyboard::drawing::{KeyboardState, keyboard};
    let n = crate::keyboard::layout::KEYCAPS.len();
    let (down, labeled) = unsafe { (core::slice::from_raw_parts(down, n), core::slice::from_raw_parts(labeled, n)) };
    keyboard(&KeyboardState { down, labeled, hover: usize::try_from(hover).ok() }, unsafe { out_bytes(out, capacity) })
}

/// Draws keycap `index` alone into `out`, as `juku_keyboard_picture` does,
/// and gives the picture's size. Returns 0 if there is no such keycap.
///
/// # Safety
/// `out` must be null or valid for `capacity` bytes of writes, `width` and
/// `height` valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keycap_picture(index: usize, out: *mut u8, capacity: usize, width: *mut f32, height: *mut f32) -> usize {
    use crate::keyboard::drawing::{keycap_alone, keycap_alone_size};
    let Some((w, h)) = keycap_alone_size(index) else { return 0 };
    unsafe {
        width.write(w);
        height.write(h);
        keycap_alone(index, out_bytes(out, capacity))
    }
}

/// The keycap at a point of the keyboard picture, or −1.
#[unsafe(no_mangle)]
pub extern "C" fn juku_keycap_at(x: f32, y: f32) -> i32 {
    crate::keyboard::drawing::keycap_at(x, y).map_or(-1, |i| i as i32)
}

/// Fills `out` with keycap `index`; false if there is no such keycap.
///
/// # Safety
/// `out` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keycap(index: usize, out: *mut JukuKeycap) -> bool {
    let Some(k) = crate::keyboard::layout::KEYCAPS.get(index) else { return false };
    let c_string = |s: &str| {
        let mut buf = [0u8; 8];
        buf[..s.len()].copy_from_slice(s.as_bytes());
        buf
    };
    let keycap =
        JukuKeycap { id: k.id, x: k.x, row: k.row, width: k.width, legend: k.legend as u8, top: c_string(k.top), bottom: c_string(k.bottom) };
    unsafe { out.write(keycap) };
    true
}

/// Whether keycap `index` has `tag`, NUL-terminated UTF-8, as a legend
/// (`Keycap::says`).
///
/// # Safety
/// `tag` must be a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_keycap_says(index: usize, tag: *const c_char) -> bool {
    let tag = unsafe { CStr::from_ptr(tag) }.to_str();
    crate::keyboard::layout::KEYCAPS.get(index).zip(tag.ok()).is_some_and(|(k, tag)| k.says(tag))
}

/// Sets a keyboard DIP switch bank: `bank` 4 or 5 (the port B bit it is read
/// on); bit n = switch on column 8 + n is ON.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_set_dip(m: *mut Machine, bank: u8, value: u8) {
    unsafe { &mut *m }.set_dip(bank, value);
}

/// Checks that an image `len` bytes long is one the drives take: 0, or −1
/// if its size is not supported.
#[unsafe(no_mangle)]
pub extern "C" fn juku_disk_check(len: usize) -> i32 {
    if Disk::size_ok(len) { 0 } else { -1 }
}

/// Inserts a disk image (copied) into drive 0 (A:) or 1 (B:). Returns 0 on
/// success, −1 if the image size is not supported, −2 for a bad drive.
///
/// # Safety
/// `m` must be a valid machine pointer and `data` must point to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_insert(m: *mut Machine, drive: u8, data: *const u8, len: usize, write_protect: bool) -> i32 {
    if drive > 1 {
        return -2;
    }
    let image = unsafe { core::slice::from_raw_parts(data, len) }.to_vec();
    match unsafe { &mut *m }.insert_disk(drive as usize, image, write_protect) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

/// Inserts a new disk, formatted and empty, into drive 0 (A:) or 1 (B:).
/// Returns 0, or −2 for a bad drive.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_insert_blank(m: *mut Machine, drive: u8) -> i32 {
    if drive > 1 {
        return -2;
    }
    unsafe { &mut *m }.insert_blank_disk(drive as usize);
    0
}

/// Removes the disk from a drive. Unsaved changes are lost: write them back
/// first.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_eject(m: *mut Machine, drive: u8) {
    unsafe { &mut *m }.eject_disk(drive as usize);
}

/// Swaps the disks in A: and B: (`Machine::swap_disks`), each with its
/// changed flag and Write Protect; a lone disk moves to the other drive.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_swap(m: *mut Machine) {
    unsafe { &mut *m }.swap_disks();
}

/// True if the disk in `drive` was written since it was inserted, restored
/// from a snapshot or marked clean after a save.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_dirty(m: *const Machine, drive: u8) -> bool {
    unsafe { &*m }.disk(drive as usize).is_some_and(|d| d.dirty())
}

/// The current image data of the disk in `drive`, or NULL if the drive is
/// empty. Valid until the next call that runs or changes the machine.
///
/// # Safety
/// `m` must be a valid machine pointer and `len` a valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_data(m: *const Machine, drive: u8, len: *mut usize) -> *const u8 {
    match unsafe { &*m }.disk(drive as usize) {
        Some(d) => {
            unsafe { *len = d.data().len() };
            d.data().as_ptr()
        }
        None => {
            unsafe { *len = 0 };
            ptr::null()
        }
    }
}

/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_clear_dirty(m: *mut Machine, drive: u8) {
    if let Some(d) = unsafe { &mut *m }.disk_mut(drive as usize) {
        d.clear_dirty();
    }
}

/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_set_write_protect(m: *mut Machine, drive: u8, on: bool) {
    if let Some(d) = unsafe { &mut *m }.disk_mut(drive as usize) {
        d.set_write_protect(on);
    }
}

/// True if the disk in `drive` is write-protected (false if the drive is
/// empty). A restored snapshot brings its own setting.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_disk_write_protected(m: *const Machine, drive: u8) -> bool {
    unsafe { &*m }.disk(drive as usize).is_some_and(|d| d.write_protect())
}

/// Copies the system ROM, as its file has it (the key click patch undone),
/// into `out`: 16 384 bytes. After a snapshot is restored, the host matches
/// it to its ROM files.
///
/// # Safety
/// `m` must be a valid machine pointer and `out` must point to 16 384
/// writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_system_rom(m: *const Machine, out: *mut u8) {
    let rom = unsafe { &*m }.system_rom();
    unsafe { core::slice::from_raw_parts_mut(out, rom.len()) }.copy_from_slice(&rom);
}

/// The expansion window up to its last byte that is not FFh, and its length
/// in `len`: 0 with no expansion ROM plugged in. Valid until the next call
/// that changes the machine.
///
/// # Safety
/// `m` must be a valid machine pointer and `len` a valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_expansion_rom(m: *const Machine, len: *mut usize) -> *const u8 {
    let window = unsafe { &*m }.expansion_rom();
    unsafe { *len = window.len() };
    window.as_ptr()
}

/// Bit n set: a disk command is running on drive n.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_drive_activity(m: *const Machine) -> u8 {
    let m = unsafe { &*m };
    (0..2).fold(0, |bits, n| bits | (m.drive_active(n) as u8) << n)
}

/// Host mouse input: movement in Juku counts (+x right, +y down; 1 count =
/// 1 pixel in gtr.com) and the buttons (bit 1 left, bit 0 right, 1 = pressed).
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_mouse(m: *mut Machine, dx: i32, dy: i32, buttons: u8) {
    unsafe { &mut *m }.mouse_input(dx, dy, buttons);
}

/// True while the running software has the mouse interrupt unmasked, i.e. it
/// uses the mouse (for click-to-capture).
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_mouse_enabled(m: *const Machine) -> bool {
    unsafe { &*m }.mouse_enabled()
}

/// A host section of a snapshot file (spec §4.6): a 4-byte tag that starts
/// with a lowercase letter, and the bytes to store.
#[repr(C)]
pub struct JukuSection {
    pub tag: [u8; 4],
    pub data: *const u8,
    pub len: usize,
}

/// A slice from a C pointer and length; NULL gives an empty slice.
///
/// # Safety
/// `data` must be NULL or point to `len` readable bytes.
unsafe fn bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if data.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(data, len) } }
}

fn snapshot_error(e: SnapshotError) -> i32 {
    match e {
        SnapshotError::NotSnapshot => -1,
        SnapshotError::Damaged => -2,
        SnapshotError::Version => -3,
        SnapshotError::Old => -4,
    }
}

/// Saves the machine as a snapshot file: the machine state, `thumbnail` (a
/// whole PNG file) as its picture, or the screen as the core sees it if
/// `thumbnail` is NULL, and the `count` host sections. Returns the file, to
/// be released with [`juku_snapshot_free`], and its length in `len`; or NULL
/// if the thumbnail is not a valid PNG or a tag is not a host tag.
///
/// # Safety
/// `m` must be a valid machine pointer and `len` a valid pointer.
/// `thumbnail` must be NULL or point to `thumbnail_len` bytes, `sections`
/// NULL or point to `count` sections, each with `len` readable bytes at
/// `data` (or NULL data).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_save(
    m: *const Machine,
    thumbnail: *const u8,
    thumbnail_len: usize,
    sections: *const JukuSection,
    count: usize,
    len: *mut usize,
) -> *mut u8 {
    unsafe { *len = 0 };
    let thumbnail = (!thumbnail.is_null()).then(|| unsafe { bytes(thumbnail, thumbnail_len) });
    let sections: &[JukuSection] = if sections.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(sections, count) } };
    let host: Vec<([u8; 4], &[u8])> = sections.iter().map(|s| (s.tag, unsafe { bytes(s.data, s.len) })).collect();
    match unsafe { &*m }.save_snapshot(thumbnail, &host) {
        Some(file) => {
            let file = file.into_boxed_slice();
            unsafe { *len = file.len() };
            Box::into_raw(file) as *mut u8
        }
        None => ptr::null_mut(),
    }
}

/// Releases a file from [`juku_snapshot_save`].
///
/// # Safety
/// `data` and `len` must be as [`juku_snapshot_save`] returned them, and
/// `data` not used afterwards (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_free(data: *mut u8, len: usize) {
    if !data.is_null() {
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(data, len)) });
    }
}

/// Restores a snapshot file. Returns 0, −1 (not a snapshot), −2 (damaged),
/// −3 (made by a newer version) or −4 (an older one); on error nothing
/// changes. The disks
/// come back from the file, clean; their image files are the host's
/// business.
///
/// # Safety
/// `m` must be a valid machine pointer; `data` must be NULL or point to
/// `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_load(m: *mut Machine, data: *const u8, len: usize) -> i32 {
    match unsafe { &mut *m }.load_snapshot(unsafe { bytes(data, len) }) {
        Ok(()) => 0,
        Err(e) => snapshot_error(e),
    }
}

/// Finds section `tag` (4 bytes) in a snapshot file, typically a host
/// section, without loading it. Returns 0 with the section in `out` and
/// `out_len`, which point into `data`, or with NULL and 0 if the file has no
/// such section. Returns as [`juku_snapshot_load`] if the file is bad.
///
/// # Safety
/// `data` must be NULL or point to `len` readable bytes, `tag` to 4 bytes,
/// and `out` and `out_len` must be valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_section(
    data: *const u8,
    len: usize,
    tag: *const u8,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    unsafe {
        *out = ptr::null();
        *out_len = 0;
    }
    let tag: [u8; 4] = unsafe { bytes(tag, 4) }.try_into().unwrap_or([0; 4]);
    match snapshot::section(unsafe { bytes(data, len) }, &tag) {
        Ok(found) => {
            if let Some(section) = found {
                unsafe {
                    *out = section.as_ptr();
                    *out_len = section.len();
                }
            }
            0
        }
        Err(e) => snapshot_error(e),
    }
}

/// UTF-8 text that something else holds; NULL for none.
#[repr(C)]
pub struct JukuText {
    pub text: *const u8,
    pub len: usize,
}

impl JukuText {
    fn new(text: Option<&str>) -> JukuText {
        JukuText { text: text.map_or(ptr::null(), str::as_ptr), len: text.map_or(0, str::len) }
    }

    /// The text; None for NULL, or if it is not UTF-8.
    ///
    /// # Safety
    /// `text` must be NULL or point to `len` readable bytes, for `'a`.
    unsafe fn get<'a>(&self) -> Option<&'a str> {
        (!self.text.is_null()).then(|| unsafe { bytes(self.text, self.len) }).and_then(|text| str::from_utf8(text).ok())
    }
}

/// `snapshot::meta::Meta`.
#[repr(C)]
pub struct JukuSnapshotMeta {
    pub app: JukuText,
    pub saved: JukuText,
    pub rom: JukuText,
    pub expansion: JukuText,
    pub disks: [JukuText; meta::DRIVES],
}

/// Writes a snapshot's `meta` section (`Meta::section`) to `out`. Returns its
/// length; if it is more than `capacity`, nothing is written.
///
/// # Safety
/// `meta` must be valid for reads, its texts NULL or valid for their
/// lengths, and `out` null or valid for `capacity` bytes of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_meta_write(meta: *const JukuSnapshotMeta, out: *mut u8, capacity: usize) -> usize {
    let m = unsafe { &*meta };
    let meta = unsafe {
        Meta { app: m.app.get(), saved: m.saved.get(), rom: m.rom.get(), expansion: m.expansion.get(), disks: m.disks.each_ref().map(|d| d.get()) }
    };
    unsafe { copy_out(&meta.section(), out, capacity) }
}

/// Reads a snapshot's `meta` section (`Meta::parse`) into `out`, whose texts
/// point into `data`.
///
/// # Safety
/// `data` must be NULL or point to `len` readable bytes, and `out` be valid
/// for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_snapshot_meta_read(data: *const u8, len: usize, out: *mut JukuSnapshotMeta) {
    let meta = Meta::parse(unsafe { bytes(data, len) });
    unsafe {
        out.write(JukuSnapshotMeta {
            app: JukuText::new(meta.app),
            saved: JukuText::new(meta.saved),
            rom: JukuText::new(meta.rom),
            expansion: JukuText::new(meta.expansion),
            disks: meta.disks.map(JukuText::new),
        });
    }
}

// The printer (MD §10.7, spec §6.10): the sheet in it, the sheets it has
// printed, and their pictures and files.

/// The printer as a window shows it: positions in the sheet's units,
/// 1/1440" across and 1/432" down.
#[repr(C)]
pub struct JukuPrinterState {
    /// Changes when a new sheet goes in.
    pub sheet: u32,
    /// Strikes the head has printed on the sheet in the printer.
    pub strikes: usize,
    pub width: i32,
    pub height: i32,
    /// The head: its place across the sheet, and the top pin's place on it.
    pub head_x: i32,
    pub head_y: i32,
}

/// The printer's state, as it is at the machine's time (spec §4.5).
///
/// # Safety
/// `m` must be a valid machine pointer and `out` a valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_state(m: *mut Machine, out: *mut JukuPrinterState) {
    let p = unsafe { &mut *m }.printer();
    let (head_x, head_y) = p.head();
    let sheet = p.sheet();
    let state = JukuPrinterState {
        sheet: p.sheets_loaded(),
        strikes: p.strikes_printed(),
        width: sheet.width,
        height: sheet.height,
        head_x,
        head_y,
    };
    unsafe { *out = state };
}

/// Draws the strikes printed on the sheet in the printer from the `from`th on into
/// a picture at `dpi`: `pixels`, `width` × `height` bytes, 255 the paper
/// (spec §4.5, `printer::render`). `rows` gets the first row drawn into and
/// the one after the last, the same row when nothing was drawn.
///
/// # Safety
/// `m` must be a valid machine pointer, `pixels` point to `width` × `height`
/// writable bytes, and `rows` be null or valid for 2 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_draw(m: *mut Machine, from: usize, dpi: u32, pixels: *mut u8, width: usize, height: usize, rows: *mut usize) {
    let p = unsafe { &mut *m }.printer();
    let (strikes, printed) = (&p.sheet().strikes, p.strikes_printed());
    let pixels = unsafe { core::slice::from_raw_parts_mut(pixels, width * height) };
    let drawn = printer::render::draw(&strikes[from.min(printed)..printed], dpi, pixels, width, height);
    if !rows.is_null() {
        unsafe { core::slice::from_raw_parts_mut(rows, 2) }.copy_from_slice(&[drawn.start, drawn.end]);
    }
}

/// The printer picture's width in drawing units (`printer::drawing`).
#[unsafe(no_mangle)]
pub extern "C" fn juku_printer_picture_width() -> f32 {
    printer::drawing::WIDTH
}

/// Where the sheet goes in the printer picture of `scene`, in drawing
/// units: the front-end draws it there, between the picture's layers.
///
/// # Safety
/// `scene` must be valid, and `out` valid for 4 floats: x, y, width, height.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_paper(scene: *const printer::drawing::Scene, out: *mut f32) {
    let r = printer::drawing::paper(unsafe { &*scene });
    unsafe { core::slice::from_raw_parts_mut(out, 4) }.copy_from_slice(&[r.x, r.y, r.w, r.h]);
}

/// Draws layer `layer` of the printer picture (0 behind the sheet, 1 in
/// front of it) into `out`, as [`juku_keyboard_picture`] draws: returns the
/// picture's length, and if that is more than `capacity`, only its start is
/// written.
///
/// # Safety
/// `scene` must be valid; `out` must be null or valid for `capacity` bytes
/// of writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_picture(scene: *const printer::drawing::Scene, layer: u32, out: *mut u8, capacity: usize) -> usize {
    printer::drawing::picture(unsafe { &*scene }, layer, unsafe { out_bytes(out, capacity) })
}

/// Takes the sheet out of the printer, as its paper release does; a new one
/// goes in.
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_eject(m: *mut Machine) {
    unsafe { &mut *m }.printer().eject();
}

/// The oldest printed sheet the host has not taken, or NULL. The host owns
/// it: release it with [`juku_sheet_free`].
///
/// # Safety
/// `m` must be a valid machine pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_printer_take(m: *mut Machine) -> *mut Sheet {
    let p = unsafe { &mut *m }.printer();
    let mut printed = p.take_printed();
    if printed.is_empty() {
        return ptr::null_mut();
    }
    let first = printed.remove(0);
    // The rest go back, to be taken one by one.
    p.put_back(printed);
    Box::into_raw(Box::new(first))
}

/// # Safety
/// `s` must come from [`juku_printer_take`] and not be used afterwards (or
/// be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_sheet_free(s: *mut Sheet) {
    if !s.is_null() {
        drop(unsafe { Box::from_raw(s) });
    }
}

/// The size in pixels of a sheet's picture at `dpi`.
///
/// # Safety
/// `s` must be a valid sheet, `width` and `height` valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_sheet_size(s: *const Sheet, dpi: u32, width: *mut usize, height: *mut usize) {
    let (w, h) = printer::render::size(unsafe { &*s }, dpi);
    unsafe {
        *width = w as usize;
        *height = h as usize;
    }
}

/// Draws a sheet into `pixels`, a picture of the size [`juku_sheet_size`]
/// gives, which should hold the paper's 255.
///
/// # Safety
/// `s` must be a valid sheet, `pixels` point to `width` × `height` writable
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_sheet_draw(s: *const Sheet, dpi: u32, pixels: *mut u8, width: usize, height: usize) {
    let pixels = unsafe { core::slice::from_raw_parts_mut(pixels, width * height) };
    printer::render::draw(&unsafe { &*s }.strikes, dpi, pixels, width, height);
}

/// A sheet as a PNG file at `dpi`, to release with [`juku_bytes_free`].
///
/// # Safety
/// `s` must be a valid sheet and `len` a valid pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_sheet_png(s: *const Sheet, dpi: u32, len: *mut usize) -> *mut u8 {
    give(printer::export::png(unsafe { &*s }, dpi), len)
}

/// `count` sheets as a PDF file, a page each, to release with
/// [`juku_bytes_free`].
///
/// # Safety
/// `sheets` must point to `count` valid sheet pointers and `len` be a valid
/// pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_sheets_pdf(sheets: *const *const Sheet, count: usize, len: *mut usize) -> *mut u8 {
    let list: Vec<Sheet> = unsafe { core::slice::from_raw_parts(sheets, count) }.iter().map(|&s| unsafe { &*s }.clone()).collect();
    give(printer::export::pdf(&list), len)
}

/// Releases bytes the core gave the host.
///
/// # Safety
/// `data` and `len` must be as the core returned them, and `data` not used
/// afterwards (or be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn juku_bytes_free(data: *mut u8, len: usize) {
    unsafe { juku_snapshot_free(data, len) }
}

/// Hands `data` to the host, its length in `len`.
fn give(data: Vec<u8>, len: *mut usize) -> *mut u8 {
    let data = data.into_boxed_slice();
    unsafe { *len = data.len() };
    Box::into_raw(data) as *mut u8
}
