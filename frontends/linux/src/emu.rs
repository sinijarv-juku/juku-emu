//! The machine and its pacing, the picture's drawing and the keys
//! (frontends/macos/src/EmuView.m, spec §6.1, §13). Nothing here calls GTK.

use std::path::PathBuf;
use std::time::Instant;

use juku::crt::CrtSettings;
use juku::keyboard::{KEY_CTRL, KEY_SHIFT};
use juku::machine::CPU_HZ;
use juku::{Frame, Machine};
use juku_dap::{Server, State};
use juku_frontend::drives::{Alert, DRIVES, DiskDrives};
use juku_frontend::roms::{self, InstalledRoms};
use juku_frontend::settings;

use crate::audio::{Audio, PRIME};
use crate::keymap;
use crate::menus::DriveState;
use crate::renderer::Renderer;
use crate::strings::localized;

// Longest stretch of host time emulated in one tick. Longer gaps (the
// machine asleep) are dropped instead of caught up.
const MAX_TICK_SECONDS: f64 = 0.1;

// Emulation speed follows the audio clock: it is trimmed by up to ±0.5% to
// keep the ring at its primed fill (spec §6.1).
const AUDIO_TARGET_FILL: f64 = PRIME as f64;
const MAX_RATE_TRIM: f64 = 0.005;

// Drawing (spec §6.1): only for this long after the Juku picture or the size
// last changed, the time the phosphor afterglow takes to fade out.
const SETTLE_SECONDS: f64 = 0.3;

// While settling, each new Juku frame is drawn, but never two draws closer
// than this.
const MIN_DRAW_INTERVAL: f64 = 0.012;

// With no new Juku frames, the fade is drawn at this interval instead.
const IDLE_DRAW_INTERVAL: f64 = 0.03;

// A drive's light stays lit this long after a disk command, so
// that a short one is seen and a run of them does not flicker.
const DRIVE_LIGHT_HOLD: f64 = 0.3;

// Warp speed: at most this many times real time, using at most this share of
// each tick (and never more than WARP_MAX_BUSY seconds), in slices of
// WARP_SLICE cycles so the time limit is checked often.
const WARP_FACTOR: f64 = 20.0;
const WARP_BUSY_SHARE: f64 = 0.75;
const WARP_MAX_BUSY: f64 = 0.015;
const WARP_SLICE: u64 = 20_000;

// How often the measured warp speed in the title is refreshed.
const WARP_REPORT_INTERVAL: f64 = 0.5;

// How long the title shows a note ("Snapshot Saved").
const NOTE_SECONDS: f64 = 2.0;

/// The mouse while it is captured (spec §6.5).
#[derive(Default)]
struct Mouse {
    captured: bool,
    // Movement not yet sent, in fractions of a Juku count.
    x: f64,
    y: f64,
    buttons: u8,
}

pub struct Emu {
    pub machine: Machine,
    pub disks: DiskDrives,
    pub roms: InstalledRoms,
    audio: Audio,
    drive_lit_until: [f64; DRIVES],
    pub crt: CrtSettings,
    /// The pixels to a millimeter of the screen while View → Real Size is
    /// shown, else 0.
    pub real_size: f32,
    mouse: Mouse,
    /// Juku counts per mouse count (Settings → Mouse Speed).
    mouse_speed: f64,
    /// The machine stops; the picture stays on the screen. While a client is
    /// connected, the debugger has stopped it instead (`paused`).
    paused: bool,
    /// The debug server (spec §12), while it is on, and its port.
    dap: Option<Server>,
    dap_port: u16,
    /// The port of `--debug-server`, which goes before the setting, or 0.
    dap_arg_port: u16,
    /// The port last reported as taken: it is reported once.
    dap_failed_port: u16,
    debug_state: State,
    /// Runs as fast as the host allows, up to WARP_FACTOR×, with the sound
    /// muted.
    warp: bool,
    warp_report_start: f64,
    warp_report_cycles: u64,
    warp_speed: f64,
    note: &'static str, // shown in the title for a moment
    note_until: f64,
    pub renderer: Option<Renderer>,
    start: Instant,
    pub last_tick: f64,
    cycle_remainder: f64,
    seen: Box<Frame>, // the last frame looked at
    test_pattern: Box<Frame>, // drawn in place of the Juku's frames while Show Test Pattern is on
    show_test_pattern: bool,
    drawn_seq: u64,
    settle_until: f64,
    last_draw: f64,
    // Since when the phosphor has decayed.
    phosphor_time: f64,
    held: [bool; 512], // the host keys that are down, by scan code
}

impl Emu {
    /// The machine as the settings have it, with the disks of the last run
    /// in its drives, and what to tell the user.
    pub fn new() -> (Emu, Vec<Alert>) {
        let audio = Audio::start();
        let (rom_name, rom, alert) = roms::startup_rom();
        let mut machine = Machine::with_audio(&rom, Some(audio.ring())).expect("the ROM is 16 KB");
        let mut alerts: Vec<Alert> = alert.into_iter().collect();

        // Before the machine runs, so that it boots from A: as before.
        let mut disks = DiskDrives::new();
        alerts.extend(disks.restore_drives(&mut machine));
        let mut test_pattern = Frame::new_boxed();
        juku::crt::test_pattern::draw(&mut test_pattern);

        let mut emu = Emu {
            machine,
            audio,
            disks,
            roms: InstalledRoms::new(rom_name),
            drive_lit_until: [0.0; DRIVES],
            crt: settings::crt_settings(),
            real_size: 0.0,
            mouse: Mouse::default(),
            mouse_speed: settings::DEFAULT_MOUSE_SENSITIVITY,
            paused: false,
            dap: None,
            dap_port: 0,
            dap_arg_port: 0,
            dap_failed_port: 0,
            debug_state: State { connected: false, stopped: false },
            warp: false,
            warp_report_start: 0.0,
            warp_report_cycles: 0,
            warp_speed: 0.0,
            note: "",
            note_until: 0.0,
            renderer: None,
            start: Instant::now(),
            last_tick: 0.0,
            cycle_remainder: 0.0,
            seen: Frame::new_boxed(),
            test_pattern,
            show_test_pattern: false,
            drawn_seq: 0,
            settle_until: 0.0,
            last_draw: 0.0,
            phosphor_time: 0.0,
            held: [false; 512],
        };
        alerts.extend(emu.apply_settings());
        (emu, alerts)
    }

    /// The settings changed: the ROMs, the RAM disk, the key click, the
    /// sounds, the T3.2 clock and the picture follow them. Returns what could
    /// not be applied.
    pub fn apply_settings(&mut self) -> Vec<Alert> {
        let alerts = self.roms.apply(&mut self.machine);
        settings::apply_ram_disk(&mut self.machine);
        settings::apply_sounds(&mut self.machine);
        settings::apply_t32_clock(&mut self.machine);
        self.crt = settings::crt_settings();
        self.show_test_pattern = settings::bool_setting(settings::CRT_TEST_PATTERN, false);
        self.mouse_speed = settings::f64_setting(settings::MOUSE_SENSITIVITY, settings::DEFAULT_MOUSE_SENSITIVITY);
        self.set_needs_redraw();
        alerts
    }

    /// Host time in seconds.
    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// The picture has to be drawn again: the size or a setting changed.
    pub fn set_needs_redraw(&mut self) {
        self.settle_until = self.now() + SETTLE_SECONDS;
    }

    /// Runs the machine up to `now`.
    pub fn run_until(&mut self, now: f64) {
        let elapsed = (now - self.last_tick).clamp(0.0, MAX_TICK_SECONDS);
        self.last_tick = now;

        if let Some(dap) = &mut self.dap {
            let state = dap.poll(&mut self.machine);
            self.debug_state_changed(state);
        }

        if self.paused() {
            self.cycle_remainder = 0.0;
            return;
        }

        if self.warp {
            self.run_warp(elapsed);
            return;
        }

        let trim = self.audio.fill().map_or(0.0, |fill| {
            let error = (AUDIO_TARGET_FILL - fill as f64) / AUDIO_TARGET_FILL;
            MAX_RATE_TRIM * error.clamp(-1.0, 1.0)
        });
        let cycles = elapsed * CPU_HZ as f64 * (1.0 + trim) + self.cycle_remainder;
        self.cycle_remainder = cycles.fract();
        self.run(cycles as u64);
    }

    /// Runs the machine. With the debug server on, the server runs it, so
    /// that a breakpoint it goes on from (a log point, a condition that does
    /// not hold) costs no time, and a stop is reported at once.
    fn run(&mut self, cycles: u64) -> u64 {
        let Some(dap) = &mut self.dap else {
            return self.machine.run_cycles(cycles);
        };

        let ran = dap.run(&mut self.machine, cycles);
        let state = dap.poll(&mut self.machine);
        self.debug_state_changed(state);
        ran
    }

    /// Warp: runs slices until WARP_FACTOR × the elapsed time is emulated or
    /// the tick's share of host time is used up.
    fn run_warp(&mut self, elapsed: f64) {
        let start = self.now();
        let deadline = start + (elapsed * WARP_BUSY_SHARE).min(WARP_MAX_BUSY);
        let target = (elapsed * CPU_HZ as f64 * WARP_FACTOR) as u64;
        let mut done = 0;

        while done < target {
            done += self.run(WARP_SLICE.min(target - done));

            if self.paused() || self.now() >= deadline {
                break;
            }
        }

        let span = start - self.warp_report_start;

        if span >= WARP_REPORT_INTERVAL {
            let cycles = self.machine.cycles();
            self.warp_speed = (cycles - self.warp_report_cycles) as f64 / (span * CPU_HZ as f64);
            self.warp_report_start = start;
            self.warp_report_cycles = cycles;
        }
    }

    /// Paused, or stopped in the debugger: a stop by the debugger is the
    /// app's Pause (spec §12.3).
    pub fn paused(&self) -> bool {
        self.paused || self.debug_state.stopped
    }

    /// With a client connected, Pause stops the machine in the debugger, and
    /// the client is told.
    pub fn set_paused(&mut self, paused: bool) {
        match &mut self.dap {
            Some(dap) if self.debug_state.connected => self.debug_state = dap.set_paused(&mut self.machine, paused),
            _ => self.paused = paused,
        }

        self.set_needs_redraw();
    }

    // ---- The debugger ----------------------------------------------------------------

    /// Starts, moves or stops the debug server as the setting and the
    /// command line say (spec §12.3). Returns a port that could not be had,
    /// the first time it fails, to be reported.
    pub fn apply_debugger(&mut self) -> Option<u16> {
        let setting = settings::bool_setting(settings::ACCEPT_DEBUGGER, false).then(settings::debugger_port).flatten();
        let port = if self.dap_arg_port != 0 { self.dap_arg_port } else { setting.unwrap_or(0) };

        if self.dap.is_some() && port == self.dap_port {
            return None;
        }

        // The session ends, and the machine runs on without the debugger.
        if let Some(mut dap) = self.dap.take() {
            dap.end(&mut self.machine);
        }

        self.debug_state = State { connected: false, stopped: false };
        self.set_needs_redraw();
        let failed_before = std::mem::take(&mut self.dap_failed_port);

        if port == 0 {
            return None;
        }

        match Server::start(port) {
            Ok(dap) => {
                self.dap = Some(dap);
                self.dap_port = port;
                None
            }
            Err(e) => {
                log!("debug server on port {port}: {e}");
                self.dap_failed_port = port;
                (port != failed_before).then_some(port)
            }
        }
    }

    /// `--debug-server` on the command line: the server listens on `port`
    /// from now on, whatever the setting says. Returns a port that could not
    /// be had, as `apply_debugger` does.
    pub fn set_debug_server_argument(&mut self, port: u16) -> Option<u16> {
        self.dap_arg_port = port;
        self.apply_debugger()
    }

    /// Takes in what the server said after it ran. A client that connects to
    /// a paused machine finds it stopped in the debugger.
    fn debug_state_changed(&mut self, mut state: State) {
        if state.connected
            && !self.debug_state.connected
            && self.paused
            && let Some(dap) = &mut self.dap
        {
            self.paused = false;
            state = dap.set_paused(&mut self.machine, true);
        }

        if state != self.debug_state {
            self.debug_state = state;
            self.set_needs_redraw();
        }
    }

    /// The snapshot that a debugger's launch asks for (spec §12.7), to be
    /// opened as the user would open it.
    pub fn take_debug_snapshot(&mut self) -> Option<PathBuf> {
        self.dap.as_mut()?.take_request()
    }

    /// Whether that snapshot was opened.
    pub fn debug_snapshot_opened(&mut self, opened: bool) {
        if let Some(dap) = &mut self.dap {
            let state = dap.snapshot_opened(&mut self.machine, opened);
            self.debug_state_changed(state);
        }
    }

    // ---- The mouse -------------------------------------------------------------------

    pub fn warp(&self) -> bool {
        self.warp
    }

    pub fn set_warp(&mut self, warp: bool) {
        self.warp = warp;
        // Muted, the audio ring drains; afterwards it re-primes at the normal
        // latency instead of playing a backlog.
        self.machine.set_audio_muted(warp);
        self.warp_report_start = self.now();
        self.warp_report_cycles = self.machine.cycles();
        self.warp_speed = 0.0;
    }

    pub fn mouse_captured(&self) -> bool {
        self.mouse.captured
    }

    pub fn set_mouse_captured(&mut self, captured: bool) {
        self.mouse = Mouse { captured, ..Mouse::default() };
        self.machine.mouse_input(0, 0, 0);
    }

    /// The captured mouse moved: by Mouse Speed, the remainder kept as a
    /// fraction. The host's y grows downwards, as the Juku's does.
    pub fn mouse_moved(&mut self, (dx, dy): (f64, f64)) {
        self.mouse.x += dx * self.mouse_speed;
        self.mouse.y += dy * self.mouse_speed;
        let (x, y) = (self.mouse.x as i32, self.mouse.y as i32);
        self.mouse.x -= x as f64;
        self.mouse.y -= y as f64;

        if x != 0 || y != 0 {
            self.machine.mouse_input(x, y, self.mouse.buttons);
        }
    }

    /// A button of the captured mouse, `BUTTON_LEFT` or `BUTTON_RIGHT`.
    pub fn mouse_button(&mut self, button: u8, down: bool) {
        if self.mouse.captured {
            self.mouse.buttons = if down { self.mouse.buttons | button } else { self.mouse.buttons & !button };
            self.machine.mouse_input(0, 0, self.mouse.buttons);
        }
    }

    /// Runs the machine; true if there is anything new to draw (spec §6.1).
    pub fn tick(&mut self) -> bool {
        let now = self.now();
        self.run_until(now);
        let frame = shown_frame(&self.machine, &mut self.test_pattern, self.show_test_pattern);

        if frame.seq != self.seen.seq {
            let active = |f: &Frame| (f.active_x, f.active_y, f.active_w, f.active_h);

            if active(&self.seen) != active(frame) || self.seen.data != frame.data {
                (self.seen.active_x, self.seen.active_y, self.seen.active_w, self.seen.active_h) = active(frame);
                self.seen.data = frame.data;
                self.settle_until = now + SETTLE_SECONDS;
            }

            self.seen.seq = frame.seq;
        }

        if now >= self.settle_until {
            // Settled: the textures hold the picture as the tube shows it now.
            self.phosphor_time = now;
            return false;
        }

        let fresh = frame.seq != self.drawn_seq;
        now - self.last_draw >= if fresh { MIN_DRAW_INTERVAL } else { IDLE_DRAW_INTERVAL }
    }

    /// Draws the picture into GtkGLArea's framebuffer.
    pub fn draw(&mut self, width: i32, height: i32) -> Result<(), String> {
        let now = self.now();
        let frame = shown_frame(&self.machine, &mut self.test_pattern, self.show_test_pattern);

        if let Some(renderer) = &mut self.renderer {
            renderer.draw(frame, now - self.phosphor_time, &self.crt, self.real_size, width, height)?;
            self.drawn_seq = frame.seq;
            self.last_draw = now;
            self.phosphor_time = now;
        }

        Ok(())
    }

    /// The drives at work, for their lights.
    pub fn busy_drives(&mut self) -> [bool; DRIVES] {
        let now = self.now();
        std::array::from_fn(|drive| {
            if self.machine.drive_active(drive) {
                self.drive_lit_until[drive] = now + DRIVE_LIGHT_HOLD;
            }

            now < self.drive_lit_until[drive]
        })
    }

    /// The window's title and subtitle (spec §6.2). The title is "Juku", plus
    /// a lit letter for each of the drives in `lights`, "Juku — A●".
    pub fn title(&self, lights: [bool; DRIVES]) -> (String, String) {
        let mut title = localized("Window").to_string();
        let mut separator = " — ";

        for (light, lit) in ["A●", "B●"].into_iter().zip(lights) {
            if lit {
                title += separator;
                title += light;
                separator = " ";
            }
        }

        let subtitle = if self.mouse.captured {
            localized("Press Alt+M to release the mouse").to_string()
        } else if self.now() < self.note_until {
            self.note.to_string()
        } else {
            // "Debugging · Paused", as the Mac's subtitle.
            let debugging = self.debug_state.connected.then(|| localized("Debugging").to_string());
            let running = if self.paused() {
                Some(localized("Paused").to_string())
            } else if self.warp && self.warp_speed > 0.0 {
                Some(localized("Warp Speed (%.0f×)").replace("%.0f", &format!("{:.0}", self.warp_speed)))
            } else {
                self.warp.then(|| localized("Warp Speed").to_string())
            };
            debugging.into_iter().chain(running).collect::<Vec<_>>().join(" · ")
        };

        (title, subtitle)
    }

    /// Shows `note` in the subtitle for a moment.
    pub fn show_note(&mut self, note: &'static str) {
        self.note = note;
        self.note_until = self.now() + NOTE_SECONDS;
    }

    /// After a snapshot replaces the machine's state.
    pub fn machine_restored(&mut self) {
        self.release_keys();
        self.cycle_remainder = 0.0;
        self.warp_report_start = self.now();
        self.warp_report_cycles = self.machine.cycles();
        self.set_needs_redraw();
    }

    /// The Juku's picture for a snapshot's thumbnail: RGBA pixels. The
    /// widget's OpenGL context must be current.
    pub fn thumbnail(&mut self) -> Option<Vec<u8>> {
        let drawn = self.renderer.as_mut()?.thumbnail(self.machine.frame(), &self.crt);
        self.set_needs_redraw();
        drawn.inspect_err(|e| log!("drawing the thumbnail: {e}")).ok()
    }

    pub fn drive_state(&self, drive: usize) -> DriveState {
        DriveState {
            label: self.disks.label(&self.machine, drive),
            status: self.disks.status(&self.machine, drive),
            write_protected: DiskDrives::is_write_protected(&self.machine, drive),
        }
    }

    /// The key at the scan code `code` went down or up. Left Alt is left
    /// for the menus, and the host's auto-repeat is ignored because the BIOS
    /// repeats keys itself. False if the Juku has no such key.
    pub fn key(&mut self, code: u16, down: bool) -> bool {
        let Some(held) = self.held.get_mut(code as usize) else {
            return false;
        };
        let repeat = down && *held;
        *held = down;
        let either = |a: u16, b: u16| self.held[a as usize] || self.held[b as usize];

        let (key, down) = match code {
            keymap::LEFT_SHIFT | keymap::RIGHT_SHIFT => (KEY_SHIFT, either(keymap::LEFT_SHIFT, keymap::RIGHT_SHIFT)),
            keymap::LEFT_CTRL | keymap::RIGHT_CTRL => (KEY_CTRL, either(keymap::LEFT_CTRL, keymap::RIGHT_CTRL)),
            keymap::RIGHT_ALT => (keymap::SEMICOLON_PLUS, down),
            _ => match keymap::juku_key(code) {
                Some(key) if !down || !self.held[keymap::LEFT_ALT as usize] => (key, down),
                _ => return false,
            },
        };

        if !repeat {
            self.machine.set_key(key, down);
        }

        true
    }

    pub fn is_held(&self, code: u16) -> bool {
        self.held.get(code as usize).is_some_and(|&held| held)
    }

    pub fn release_keys(&mut self) {
        self.held = [false; 512];
        self.machine.release_all_keys();
    }
}

/// The frame to draw: the Juku's, or the test pattern in its place, at the
/// Juku's frame rate, while Show Test Pattern is on.
fn shown_frame<'a>(machine: &'a Machine, test_pattern: &'a mut Frame, show_test_pattern: bool) -> &'a Frame {
    let frame = machine.frame();

    if show_test_pattern {
        test_pattern.seq = frame.seq;
        test_pattern
    } else {
        frame
    }
}
