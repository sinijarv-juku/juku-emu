//! Input → Keyboard (spec §6.4, §13), the counterpart of the Mac's
//! KeyboardWindow.m and KeyboardView.m: the Juku keyboard, drawn by the core
//! and replayed with Cairo (keyboard_picture.rs), above an info strip that
//! describes the key under the pointer or the one last typed and shows
//! RomBios's LAT/RUS and CAPS state.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{cairo, glib, pango};
use juku::Machine;
use juku::keyboard::drawing::{self, HEIGHT, KeyboardState, WIDTH};
use juku::keyboard::layout::KEYCAPS;
use juku::keyboard::{KEY_CAPS, KEY_CTRL, KEY_SHIFT};
use juku_frontend::keyboard_info::{PcKeys, TAG_MODES, TagMode, tag_mode_setting};
use juku_frontend::settings::{self, KEYBOARD_TAGS, SECTION_KEYBOARD_WINDOW};

use crate::keyboard_picture::{fit, replay};
use crate::strings::localized;
use crate::{App, keymap, tool_window};

const KEYS: usize = KEYCAPS.len();

// Sizes in GTK's logical pixels, as the Mac's in points: the window opens half
// as wide as the screen, at most 1240, and the keyboard is at least 600 wide.
const MAX_DEFAULT_WIDTH: i32 = 1240;
const MIN_WIDTH: i32 = 600;
const STRIP: i32 = 80;
const PREVIEW: (i32, i32) = (110, 54);
const PAD: i32 = 16;

/// How long the info strip keeps a key after the pointer leaves it.
const LINGER: Duration = Duration::from_millis(150);

struct State {
    down: [bool; KEYS],
    consw: Option<u8>,
    hover: Option<usize>,
    /// The key the strip describes: the one under the pointer or last typed.
    shown: Option<usize>,
    /// Pressed by the mouse, until it is let go.
    held: Option<usize>,
    /// SHIFT and CTRL, held by a click until the next key.
    latched: Vec<u8>,
    keys: PcKeys,
    /// The keyboard layout `keys` are of.
    layout: u32,
    tag_mode: TagMode,
    /// The keyboard's picture, drawn into again at each draw.
    picture: Vec<u8>,
}

pub struct KeyboardWindow {
    this: Weak<KeyboardWindow>,
    window: gtk::Window,
    app: Weak<App>,
    keyboard: gtk::DrawingArea,
    preview: gtk::DrawingArea,
    lines: [gtk::Label; 3],
    pills: [gtk::Label; 3],
    state: RefCell<State>,
}

fn height_for(width: i32) -> i32 {
    (width as f32 * HEIGHT / WIDTH).round() as i32
}

fn text_line(class: &str) -> gtk::Label {
    gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).css_classes([class]).build()
}

impl KeyboardWindow {
    pub fn new(app: &Rc<App>) -> Rc<KeyboardWindow> {
        let screen = app.monitor().map_or(MAX_DEFAULT_WIDTH, |m| m.geometry().width());
        let width = (screen / 2).clamp(MIN_WIDTH, MAX_DEFAULT_WIDTH);
        let window = tool_window::new(app, "Keyboard", SECTION_KEYBOARD_WINDOW, (width, height_for(width) + STRIP), &gtk::HeaderBar::new());
        let keyboard = gtk::DrawingArea::builder().hexpand(true).vexpand(true).build();
        keyboard.set_size_request(MIN_WIDTH, height_for(MIN_WIDTH));

        // The strip: the key, larger; what it is; the PC Keys choice above
        // RomBios's modes.
        let preview = gtk::DrawingArea::builder().valign(gtk::Align::Center).overflow(gtk::Overflow::Hidden).css_classes(["key-preview"]).build();
        preview.set_size_request(PREVIEW.0, PREVIEW.1);
        let lines = [text_line("key-name"), text_line("key-line"), text_line("key-meta")];
        lines[2].add_css_class("dim-label");
        let info = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).valign(gtk::Align::Center).build();

        for line in &lines {
            info.append(line);
        }

        let choice = gtk::Box::builder().css_classes(["linked"]).build();
        let tags = gtk::Box::builder().spacing(8).build();
        tags.append(&gtk::Label::builder().label(localized("PC Keys:")).css_classes(["dim-label"]).build());
        tags.append(&choice);
        let pills = ["LAT", "RUS", "CAPS"].map(|title| gtk::Label::builder().label(title).css_classes(["pill"]).build());
        let modes = gtk::Box::builder().spacing(6).halign(gtk::Align::End).build();

        for pill in &pills {
            modes.append(pill);
        }

        let controls = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).valign(gtk::Align::Center).build();
        controls.append(&tags);
        controls.append(&modes);
        let strip = gtk::Box::builder().spacing(PAD).margin_start(PAD).margin_end(PAD).height_request(STRIP).build();
        strip.append(&preview);
        strip.append(&info);
        strip.append(&controls);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&keyboard);
        content.append(&strip);
        window.set_child(Some(&content));

        let keyboard_window = Rc::new_cyclic(|this| KeyboardWindow {
            this: this.clone(),
            window,
            app: Rc::downgrade(app),
            keyboard,
            preview,
            lines,
            pills,
            state: RefCell::new(State {
                down: [false; KEYS],
                consw: None,
                hover: None,
                shown: None,
                held: None,
                latched: Vec::new(),
                keys: PcKeys::default(),
                layout: 0,
                tag_mode: tag_mode_setting(),
                picture: Vec::new(),
            }),
        });
        keyboard_window.connect(&choice);
        keyboard_window
    }

    fn connect(&self, choice: &gtk::Box) {
        let mut group: Option<gtk::ToggleButton> = None;

        for (mode, title) in TAG_MODES {
            let button = gtk::ToggleButton::builder().label(localized(title)).focusable(false).active(mode == tag_mode_setting()).build();
            button.set_group(group.as_ref());
            group.get_or_insert(button.clone());
            let this = self.this.clone();
            button.connect_toggled(move |button| {
                if let Some(this) = this.upgrade().filter(|_| button.is_active()) {
                    settings::set_u32_setting(KEYBOARD_TAGS, mode as u32);
                    this.state.borrow_mut().tag_mode = mode;
                    this.keyboard.queue_draw();
                }
            });
            choice.append(&button);
        }

        self.keyboard.set_draw_func({
            let this = self.this.clone();
            move |area, ctx, width, height| {
                if let Some(this) = this.upgrade() {
                    this.draw(area, ctx, (width as f64, height as f64));
                }
            }
        });
        self.preview.set_draw_func({
            let this = self.this.clone();
            move |area, ctx, width, height| {
                if let Some(this) = this.upgrade() {
                    this.draw_preview(area, ctx, (width as f64, height as f64));
                }
            }
        });

        // A drag ends however the button goes up, wherever the pointer is.
        let press = gtk::GestureDrag::new();
        press.connect_drag_begin({
            let this = self.this.clone();
            move |_, x, y| {
                if let Some(this) = this.upgrade() {
                    this.mouse_down(x, y);
                }
            }
        });
        press.connect_drag_end({
            let this = self.this.clone();
            move |_, _, _| {
                if let Some(this) = this.upgrade() {
                    this.mouse_up();
                }
            }
        });
        self.keyboard.add_controller(press);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion({
            let this = self.this.clone();
            move |_, x, y| {
                if let Some(this) = this.upgrade() {
                    this.set_hover(this.keycap_at(x, y));
                }
            }
        });
        motion.connect_leave({
            let this = self.this.clone();
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.set_hover(None);
                }
            }
        });
        self.keyboard.add_controller(motion);

        self.window.connect_hide({
            let this = self.this.clone();
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.release_clicks();
                }
            }
        });
        tool_window::on_tick(&self.keyboard, &self.this, |this| this.follow());
    }

    /// Shows the window, or closes it if it is shown.
    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.window.close();
        } else {
            self.update_tags();
            self.describe();
            self.window.present();
        }
    }

    /// Whether the window is shown, for the Input menu's tick.
    pub fn visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Each keycap's PC keys in the current layout.
    fn update_tags(&self) {
        let display = RootExt::display(&self.window);
        let layout = keymap::layout(&display);
        let mut state = self.state.borrow_mut();
        state.layout = layout;
        state.keys = PcKeys::new(|keycap| keymap::host_keys(&display, layout, keycap));
    }

    // ---- Following the machine -------------------------------------------------

    /// Calls `f` with the machine.
    fn with_machine(&self, f: impl FnOnce(&mut Machine)) {
        if let Some(app) = self.app.upgrade() {
            f(&mut app.emu.borrow_mut().machine);
        }
    }

    /// On each frame: the keys that are down, RomBios's mode and the keyboard
    /// layout.
    fn follow(&self) {
        if keymap::layout(&RootExt::display(&self.window)) != self.state.borrow().layout {
            self.update_tags();
            self.describe();
            self.keyboard.queue_draw();
        }

        self.with_machine(|m| self.poll(m));
    }

    /// Redraws the keys if the state of one has changed. A key typed shows in
    /// the info strip, unless the pointer is over another one.
    fn poll(&self, machine: &Machine) {
        let state = &mut *self.state.borrow_mut();
        let mut typed = None;
        let mut changed = false;

        for (i, k) in KEYCAPS.iter().enumerate() {
            let down = machine.key_down(k.id);

            if down == state.down[i] {
                continue;
            }

            state.down[i] = down;
            changed = true;

            // The Caps Lock follower presses CAPS by itself.
            if down && typed.is_none() && state.held != Some(i) && k.id != KEY_CAPS {
                typed = Some(i);
            }
        }

        if changed {
            self.keyboard.queue_draw();
        }

        // A latch let go of elsewhere: the PC's Shift released, or every key
        // when another window took the keyboard.
        state.latched.retain(|&key| machine.key_down(key));

        if let Some(typed) = typed
            && state.hover.is_none()
            && !state.latched.contains(&KEYCAPS[typed].id)
        {
            self.show_key(state, Some(typed));
        }

        // LAT, RUS and CAPS, lit while that mode is on.
        let consw = machine.consw() & 3;

        if state.consw.replace(consw) != Some(consw) {
            for (pill, on) in self.pills.iter().zip([consw & 2 == 0, consw & 2 != 0, consw & 1 != 0]) {
                if on {
                    pill.add_css_class("on");
                } else {
                    pill.remove_css_class("on");
                }
            }
        }
    }

    /// Has the strip describe a keycap, or none.
    fn show_key(&self, state: &mut State, key: Option<usize>) {
        if state.shown != key {
            state.shown = key;
            self.show_lines(state);
        }
    }

    fn describe(&self) {
        self.show_lines(&self.state.borrow());
    }

    fn show_lines(&self, state: &State) {
        for (label, text) in self.lines.iter().zip(state.keys.describe(state.shown)) {
            label.set_text(&text);
        }

        self.preview.queue_draw();
    }

    // ---- Clicks -----------------------------------------------------------------

    fn keycap_at(&self, x: f64, y: f64) -> Option<usize> {
        let (left, top, scale) = fit((self.keyboard.width() as f64, self.keyboard.height() as f64), (WIDTH, HEIGHT));
        drawing::keycap_at(((x - left) / scale) as f32, ((y - top) / scale) as f32)
    }

    /// Sets the Juku's keys and shows it.
    fn set_keys(&self, keys: &[u8], down: bool) {
        self.with_machine(|m| {
            for &key in keys {
                m.set_key(key, down);
            }

            self.poll(m);
        });
    }

    fn mouse_down(&self, x: f64, y: f64) {
        let Some(index) = self.keycap_at(x, y) else {
            return;
        };
        let key = KEYCAPS[index].id;
        let down = {
            let state = &mut *self.state.borrow_mut();
            self.show_key(state, Some(index));

            match key {
                KEY_CAPS => return, // the guest Caps Lock follows the PC's
                KEY_SHIFT | KEY_CTRL => {
                    let latch = !state.latched.contains(&key);

                    if latch {
                        state.latched.push(key);
                    } else {
                        state.latched.retain(|&k| k != key);
                    }

                    latch
                }
                _ => {
                    state.held = Some(index);
                    true
                }
            }
        };
        self.set_keys(&[key], down);
    }

    fn mouse_up(&self) {
        if self.state.borrow().held.is_some() {
            self.release_clicks();
        }
    }

    /// Lets go of what clicks hold.
    fn release_clicks(&self) {
        let keys = {
            let mut state = self.state.borrow_mut();
            let held = state.held.take().map(|index| KEYCAPS[index].id);
            held.into_iter().chain(std::mem::take(&mut state.latched)).collect::<Vec<u8>>()
        };
        self.set_keys(&keys, false);
    }

    fn set_hover(&self, index: Option<usize>) {
        let state = &mut *self.state.borrow_mut();

        if index == state.hover {
            return;
        }

        state.hover = index;
        self.keyboard.queue_draw();

        // Off a key, the strip keeps it a moment, so that crossing the gap
        // between two keys does not flash its idle text.
        if index.is_none() && state.shown.is_some() {
            let (this, lingering) = (self.this.clone(), state.shown);
            glib::timeout_add_local_once(LINGER, move || {
                if let Some(this) = this.upgrade() {
                    let state = &mut *this.state.borrow_mut();

                    // Unless the pointer is on a key again or one was typed.
                    if state.hover.is_none() && state.shown == lingering {
                        this.show_key(state, None);
                    }
                }
            });
            return;
        }

        self.show_key(state, index);
    }

    // ---- Drawing --------------------------------------------------------------------

    fn draw(&self, area: &gtk::DrawingArea, ctx: &cairo::Context, view: (f64, f64)) {
        let state = &mut *self.state.borrow_mut();
        let labeled: Vec<bool> = (0..KEYS).map(|i| state.keys.tag_shown(i, state.tag_mode)).collect();
        let shown = KeyboardState { down: &state.down, labeled: &labeled, hover: state.hover };
        let length = drawing::draw_into(&mut state.picture, |out| drawing::keyboard(&shown, out));
        let (left, top, scale) = fit(view, (WIDTH, HEIGHT));
        ctx.translate(left, top);
        ctx.scale(scale, scale);

        if let Err(e) = replay(ctx, area.upcast_ref(), &state.picture[..length], &|i| state.keys.tag(i as usize)) {
            log!("drawing the keyboard: {e}");
        }
    }

    /// The key the strip describes, on a piece of the opening.
    fn draw_preview(&self, area: &gtk::DrawingArea, ctx: &cairo::Context, view: (f64, f64)) {
        let Some(index) = self.state.borrow().shown else {
            return;
        };

        if let Some(size) = drawing::keycap_alone_size(index) {
            let mut picture = Vec::new();
            let length = drawing::draw_into(&mut picture, |out| drawing::keycap_alone(index, out));
            let (left, top, scale) = fit(view, size);
            ctx.translate(left, top);
            ctx.scale(scale, scale);

            if let Err(e) = replay(ctx, area.upcast_ref(), &picture[..length], &|_| None) {
                log!("drawing a key: {e}");
            }
        }
    }
}
