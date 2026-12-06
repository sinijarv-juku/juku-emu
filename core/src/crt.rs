//! The CRT display's host side, which every front-end runs (spec §7.3): the
//! uniforms of the CRT passes for a draw, the tube's place in the drawable,
//! the Zoom setting's margins, the window sizes of the View menu, CRT
//! profiles' files ([`profile`]) and the test pattern ([`test_pattern`]).
//! The passes themselves are `frontends/shared/CRTPasses.h`'s, and the
//! constants and the uniforms' struct those of
//! `frontends/shared/CRTShared.h`, which build.rs copies into Rust, as
//! [`CrtUniforms`] and the constants here. The macOS app calls
//! this through the C ABI in [`crate::ffi`]; the Windows app uses it
//! directly.

pub mod profile;
pub mod test_pattern;

#[allow(dead_code)]
mod shared {
    include!(concat!(env!("OUT_DIR"), "/crt_shared.rs"));
}
pub use shared::*;

use crate::video::{RASTER_BYTES, RASTER_LINES};

// The Mac's CRTUniforms is the same struct, of simd types, 176 bytes;
// Core.m checks its fields' offsets.
const _: () = assert!(size_of::<CrtUniforms>() == 176);

/// The picture settings the uniforms come from (spec §7.3a). Those a CRT
/// profile holds take their defaults from the bundled Default profile.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct CrtSettings {
    pub crt_effects: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub scanlines: f32,
    pub glow: f32,
    pub pincushion: f32,
    pub h_position: f32,
    pub v_position: f32,
    pub h_size: f32,
    pub v_size: f32,
    pub h_linearity: f32,
    pub v_linearity: f32,
    pub material: u32,
    pub environment: u32,
    pub room: f32,
    pub glass_reflections: bool,
    pub zoom: u32,
}

/// The room [`tube_rect`] leaves around the tube, in the screen's units, the
/// glass's apparent half-height: at each side, above and below. Negative
/// margins crop the tube. With `glass_only` the glass is drawn alone, on
/// black.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct TubeMargins {
    pub side: f32,
    pub top: f32,
    pub bottom: f32,
    pub glass_only: bool,
}

impl TubeMargins {
    /// The same `margin` above and below, and at the sides as much as the
    /// tube's aspect makes of it, so the drawable keeps the tube's shape.
    pub const fn even(margin: f32) -> TubeMargins {
        TubeMargins { side: margin * TUBE_ASPECT, top: margin, bottom: margin, glass_only: false }
    }
}

/// The Zoom setting's margins, narrowest first (CRTShared.h).
pub const ZOOM_MARGINS: [TubeMargins; ZOOM_LEVELS as usize] = [
    TubeMargins { glass_only: true, ..TubeMargins::even(GLASS_ROOM) },
    TubeMargins::even(SCREEN_MARGIN),
    TubeMargins::even(BEZEL_MARGIN),
    TubeMargins { side: BADGE_SIDE, top: BEZEL_MARGIN, bottom: BADGE_BOTTOM, glass_only: false },
    TubeMargins { side: FRONT_SIDE + FRONT_ROOM, top: FRONT_TOP - FRONT_OVER, bottom: FRONT_BOTTOM - FRONT_OVER, glass_only: false },
];

/// The room [`tube_rect`] leaves around the tube for the Zoom setting `zoom`,
/// or none with CRT Effects off, which draws the picture alone.
pub fn margins(zoom: u32, crt_effects: bool) -> TubeMargins {
    if crt_effects { ZOOM_MARGINS[zoom.min(ZOOM_LEVELS - 1) as usize] } else { TubeMargins::even(0.0) }
}

impl CrtSettings {
    /// The Zoom setting, 0 to ZOOM_LEVELS − 1.
    pub fn zoom_level(&self) -> u32 {
        self.zoom.min(ZOOM_LEVELS - 1)
    }

    /// The room [`tube_rect`] leaves around the tube with these settings.
    pub fn tube_margins(&self) -> TubeMargins {
        margins(self.zoom, self.crt_effects)
    }
}

/// The largest tube, TUBE_ASPECT wide, that fits in the drawable with `m` around it,
/// centered across and placed between its top and bottom margins: x, y, w, h.
pub fn tube_rect(width: f32, height: f32, m: TubeMargins) -> [f32; 4] {
    let scale = (width / (2.0 * (TUBE_ASPECT + m.side))).min(height / (2.0 + m.top + m.bottom));
    let (w, h) = (2.0 * TUBE_ASPECT * scale, 2.0 * scale);
    let y = (height - scale * (2.0 + m.top + m.bottom)) * 0.5 + scale * m.top;
    [((width - w) * 0.5).floor(), y.floor(), w, h]
}

/// The tube at Real Size in the drawable, `pixels_per_mm` of its pixels to a
/// millimeter. Real Size (the View menu) shows the monitor as large as it
/// is: the screen stands where the faceplate's front does, on the camera's
/// axis, so a unit of the screen, the glass's apparent half-height, is as
/// long there as TAN × CAMERA millimeters. The raster's middle,
/// RASTER_CENTRE_Y units below the glass's, is in the drawable's.
pub fn real_rect(width: f32, height: f32, pixels_per_mm: f32) -> [f32; 4] {
    let scale = TAN * CAMERA * pixels_per_mm;
    let (w, h) = (2.0 * TUBE_ASPECT * scale, 2.0 * scale);
    [((width - w) * 0.5).floor(), ((height - h) * 0.5 - RASTER_CENTRE_Y * scale).floor(), w, h]
}

/// The size of the view, in points (the Mac) or device-independent pixels
/// (Windows), that shows the tube at the View menu's size `halves`, in half
/// steps (2 is 1×), with `margins` around it: at N× the tube is N points per
/// raster line, GLASS_LINES N tall.
pub fn content_size(halves: u32, margins: TubeMargins) -> (f64, f64) {
    let height = (GLASS_LINES as f64 * halves as f64 * 0.5 * (1.0 + 0.5 * (margins.top + margins.bottom) as f64)).round();
    ((height * TUBE_ASPECT as f64).round(), height)
}

/// The View menu's size, in half steps, that a view of `width` × `height`
/// pixels draws the tube at with `margins`, `scale` pixels to a point; 0 if
/// it is more than a point from every half step.
pub fn halves(width: f32, height: f32, margins: TubeMargins, scale: f32) -> u32 {
    let tube = tube_rect(width, height, margins);
    let half = GLASS_LINES as f32 * 0.5 * scale;
    let halves = (tube[3] / half).round();
    if halves >= 1.0 && (tube[3] - halves * half).abs() <= scale { halves as u32 } else { 0 }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The uniforms of the CRT passes for a drawable of `width` × `height`
/// pixels, `elapsed` seconds after the last draw. `real_size`: Real Size's
/// pixels to a millimeter, or 0 for the Zoom setting's view. `thumbnail`:
/// the view of a snapshot's thumbnail (ZOOM_THUMBNAIL), never Real Size.
pub fn uniforms(settings: &CrtSettings, width: f32, height: f32, elapsed: f64, real_size: f32, thumbnail: bool) -> CrtUniforms {
    // Long enough and both decays are zero: nothing is left of the old picture.
    let dt = elapsed.clamp(0.0, 10.0) as f32;
    let unit = |v: f32| v.clamp(0.0, 1.0);
    let environment = settings.environment.min(ROOM_COUNT - 1);
    let material = settings.material.min(MATERIAL_COUNT - 1);
    let room = ROOM_MAX * ROOM_LEVEL[environment as usize] * unit(settings.room);
    let background = room * FACE;
    let (black, white) = beam_levels(settings.brightness, settings.contrast);
    let [r, g, b] = PHOSPHOR_COLOUR.map(srgb_to_linear);
    let mut margins = if thumbnail && settings.crt_effects { ZOOM_MARGINS[ZOOM_THUMBNAIL as usize] } else { settings.tube_margins() };
    let mut view = tube_rect(width, height, margins);

    if real_size > 0.0 && !thumbnail && settings.crt_effects {
        view = real_rect(width, height, real_size);
        margins.glass_only = false;
    }

    let light = ROOM_LIGHT[environment as usize];
    let colour = FRAME_COLOUR[material as usize];
    let luminance = 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];

    CrtUniforms {
        view,
        // The core's raster starts at the start of the sync pulses.
        active: [-VISIBLE_START_US * 8.0, -VISIBLE_START_LINES, RASTER_BYTES as f32 * 8.0, RASTER_LINES as f32],
        phosphor: [r, g, b, white],
        background: [
            BACKGROUND_COLOUR[0] * light[0] * background,
            BACKGROUND_COLOUR[1] * light[1] * background,
            BACKGROUND_COLOUR[2] * light[2] * background,
            0.0,
        ],
        frame: [colour[0] * room, colour[1] * room, colour[2] * room, luminance],
        raster: raster(settings),
        canvas: [CANVAS_WIDTH as f32, CANVAS_HEIGHT as f32],
        output: [width, height],
        decay_fast: (-dt * 1000.0 / PHOSPHOR_FAST_MS).exp(),
        decay_slow: (-dt * 1000.0 / PHOSPHOR_SLOW_MS).exp(),
        afterglow: PHOSPHOR_AFTERGLOW,
        pincushion: PICTURE_BOW * (settings.pincushion.clamp(0.0, 2.0) - 1.0),
        h_linearity: LINEARITY_RANGE * (settings.h_linearity.clamp(0.0, 2.0) - 1.0),
        v_linearity: LINEARITY_RANGE * (settings.v_linearity.clamp(0.0, 2.0) - 1.0),
        scanline: SCANLINE_SOFT + (SCANLINE_SHARP - SCANLINE_SOFT) * unit(settings.scanlines),
        bloom: 0.15,
        glow: settings.glow,
        vignette: 0.25,
        glass_only: margins.glass_only as u32,
        room,
        black,
        environment,
        glass_reflections: settings.glass_reflections as u32,
        material,
    }
}

/// The raster's move and size for the geometry controls (CRTUniforms'
/// `raster`), each straight at 1: H-Position moves it right and V-Position
/// up, as a monitor's controls do, and H-Size and V-Size make it larger.
/// The light of the beam for black and for white, as shares of white's at
/// the knobs' defaults (CRTShared.h, kBrightnessDown and the rest). Brightness sets the
/// control grid's voltage against cutoff, the beam's drive for black, and
/// Contrast the video amplifier's gain, which white's drive adds to it.
/// The tube gives out light as the drive above cutoff to the power
/// kTubeGamma, and none below it.
fn beam_levels(brightness: f32, contrast: f32) -> (f32, f32) {
    let light = |drive: f32| drive.max(0.0).powf(TUBE_GAMMA);
    let knob = (brightness.clamp(0.0, 1.0) - 0.5) * 2.0;
    let bias = knob * if knob < 0.0 { BRIGHTNESS_DOWN } else { BRIGHTNESS_UP };
    (light(bias), light(bias + contrast.clamp(CONTRAST_MIN, CONTRAST_MAX)))
}

fn raster(settings: &CrtSettings) -> [f32; 4] {
    let knob = |v: f32| v.clamp(0.0, 2.0) - 1.0;
    [
        POSITION_RANGE * knob(settings.h_position),
        -POSITION_RANGE * knob(settings.v_position),
        1.0 + SIZE_RANGE * knob(settings.h_size),
        1.0 + SIZE_RANGE * knob(settings.v_size),
    ]
}

/// Whether the scene (CRTPasses.h, scenePass) drawn with `a` differs from
/// the one drawn with `b`: it depends on the drawable's size and the view in
/// it (the window's size and Zoom), the room and its light (Room, Room
/// Light), the plastic (Material) and whether the glass mirrors the room
/// (Glass Reflections). The picture's settings leave it as it is.
pub fn scene_changed(a: &CrtUniforms, b: &CrtUniforms) -> bool {
    a.output != b.output
        || a.view != b.view
        || a.background != b.background
        || a.frame != b.frame
        || a.room != b.room
        || a.environment != b.environment
        || a.material != b.material
        || a.glass_only != b.glass_only
        || a.glass_reflections != b.glass_reflections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_a_view_size_draws_the_tube_at_it() {
        for zoom in 0..ZOOM_LEVELS {
            let m = margins(zoom, true);
            for half_steps in 2..=8 {
                let (w, h) = content_size(half_steps, m);
                assert_eq!(halves(w as f32, h as f32, m, 1.0), half_steps);
                assert_eq!(halves(2.0 * w as f32, 2.0 * h as f32, m, 2.0), half_steps);
            }
        }
    }

    #[test]
    fn a_thumbnail_shows_screen_and_bezel_whatever_the_zoom() {
        let settings = CrtSettings {
            crt_effects: true,
            brightness: 0.5,
            contrast: 1.0,
            scanlines: 0.5,
            glow: 0.1,
            pincushion: 1.0,
            h_position: 1.0,
            v_position: 1.0,
            h_size: 1.0,
            v_size: 1.0,
            h_linearity: 1.0,
            v_linearity: 1.0,
            material: 0,
            environment: 0,
            room: 0.5,
            glass_reflections: true,
            zoom: 0,
        };
        let thumbnail = uniforms(&settings, 400.0, 300.0, 10.0, 3.0, true);
        assert_eq!(thumbnail.view, tube_rect(400.0, 300.0, ZOOM_MARGINS[ZOOM_THUMBNAIL as usize]));
        assert_eq!(thumbnail.glass_only, 0);
        assert!(scene_changed(&thumbnail, &uniforms(&settings, 400.0, 300.0, 10.0, 0.0, false)));
        assert!(!scene_changed(&thumbnail, &uniforms(&CrtSettings { contrast: 1.2, ..settings }, 400.0, 300.0, 0.0, 0.0, true)));
    }

    #[test]
    fn the_knobs_go_from_a_dark_tube_to_a_lit_raster() {
        assert_eq!(beam_levels(0.5, 1.0), (0.0, 1.0));
        // Brightness down: next to nothing is left of the picture.
        let (black, white) = beam_levels(0.0, 1.0);
        assert!(black == 0.0 && white < 0.005);
        assert!(beam_levels(0.25, 1.0).1 < 0.3);
        // Up: the raster is lit for black, white brighter than at the defaults.
        let (black, white) = beam_levels(1.0, 1.0);
        assert!(black > 0.3 && black < 0.5 && white > 3.0);
        // Contrast down: a faint picture over the black level.
        let (black, white) = beam_levels(0.75, 0.0);
        assert!(white > black && white < black + 0.25);
        assert_eq!(beam_levels(0.5, 0.0), beam_levels(0.5, CONTRAST_MIN));
        assert_eq!(beam_levels(0.5, 2.0), beam_levels(0.5, CONTRAST_MAX));
    }

    #[test]
    fn the_geometry_controls_change_the_raster_alone() {
        let settings = CrtSettings {
            crt_effects: true,
            brightness: 0.5,
            contrast: 1.0,
            scanlines: 0.5,
            glow: 0.1,
            pincushion: 1.0,
            h_position: 1.0,
            v_position: 1.0,
            h_size: 1.0,
            v_size: 1.0,
            h_linearity: 1.0,
            v_linearity: 1.0,
            material: 0,
            environment: 0,
            room: 0.5,
            glass_reflections: true,
            zoom: 2,
        };
        let straight = uniforms(&settings, 400.0, 300.0, 0.0, 0.0, false);
        assert_eq!(straight.raster, [0.0, 0.0, 1.0, 1.0]);
        let turned = CrtSettings { h_position: 2.0, v_position: 2.0, h_size: 0.0, v_size: 3.0, ..settings };
        let moved = uniforms(&turned, 400.0, 300.0, 0.0, 0.0, false);
        assert_eq!(moved.raster, [POSITION_RANGE, -POSITION_RANGE, 1.0 - SIZE_RANGE, 1.0 + SIZE_RANGE]);
        assert!(!scene_changed(&straight, &moved));
        assert_eq!((straight.h_linearity, straight.v_linearity), (0.0, 0.0));
        let stretched = uniforms(&CrtSettings { h_linearity: 2.0, v_linearity: 0.0, ..settings }, 400.0, 300.0, 0.0, 0.0, false);
        assert_eq!((stretched.h_linearity, stretched.v_linearity), (LINEARITY_RANGE, -LINEARITY_RANGE));
        assert!(!scene_changed(&straight, &stretched));
    }
}
