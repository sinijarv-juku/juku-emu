//! The printer window's picture (spec §6.10): a stylized dot matrix
//! printer seen from the front, with the sheet coming up out of it and the
//! top of the head showing over the front as it moves along the line. The
//! case is little wider than the sheet, so the sheet takes most of the
//! picture. It is made of the keyboard picture's drawing commands
//! (`keyboard::drawing`), in two layers: what is behind the sheet and what
//! is in front of it. The front-end draws the sheet's own picture
//! (`render`) between them, where [`paper`] says.
//!
//! Drawing units are millimetres, y down, in a picture [`WIDTH`] wide and
//! as high as the view: the printer stands at its bottom, and the sheet
//! fills the rest. The front-end scales the picture to its view's width.

use super::{PIN_PITCH, X_PER_INCH, Y_PER_INCH};
use crate::keyboard::drawing::{Picture, Rect};

/// The case, an A4 sheet's width and a margin either side, and the platen
/// knob beside it on the right.
const MARGIN: f32 = 16.0;
const CASE_WIDTH: f32 = 210.0 + 2.0 * MARGIN;
const KNOB_WIDTH: f32 = 11.0;
pub const WIDTH: f32 = CASE_WIDTH + KNOB_WIDTH;

/// The front of the case, below its top edge.
const FRONT_HEIGHT: f32 = 34.0;
/// How much of the head shows over the front.
const HEAD_SHOWN: f32 = 9.0;
const HEAD_WIDTH: f32 = 30.0;
/// The bottom pin's row, this far above the head, so that the line being
/// printed shows.
const LINE_GAP: f32 = 1.2;
/// The middle of the sheet across the case.
const PAPER_CENTER: f32 = CASE_WIDTH / 2.0;
/// The platen, behind the paper, seen above the front in a well of the
/// case, whose walls beside it are SIDE_WALL wide and whose back rises
/// BACK_RISE above it.
const PLATEN_HEIGHT: f32 = 16.0;
const SIDE_WALL: f32 = 11.0;
const BACK_RISE: f32 = 6.0;
/// The paper separator behind the sheet, standing up out of the case's
/// back.
const GUIDE_HEIGHT: f32 = 20.0;
const GUIDE_INSET: f32 = 15.0;

// The colors, after the FX-800's. They are the printer's, so they stay the
// same in light and dark mode.
const WALL: u32 = 0x323337FF;
const CASE_TOP: u32 = 0xF4EFE2FF;
const CASE: u32 = 0xE5DECAFF;
const CASE_LOW: u32 = 0xCFC6ACFF;
const CASE_BACK: u32 = 0xD8D0B8FF;
const CASE_BACK_LOW: u32 = 0xBFB596FF;
const WELL: u32 = 0x1A1A1CFF;
const CASE_SIDE: u32 = 0x0000001C;
const CASE_MIDDLE: u32 = 0xFFFFFF14;
const CASE_LINE: u32 = 0xA99F83FF;
const CASE_LINE_FADE: u32 = 0xA99F8300;
const BEVEL: u32 = 0xFFFFFFA0;
const BEVEL_CLEAR: u32 = 0xFFFFFF00;
const LIP: u32 = 0xFFFFFF70;
const GUIDE_TOP: u32 = 0xF2ECDCFF;
const GUIDE: u32 = 0xE2D9C0FF;
const GUIDE_LOW: u32 = 0xC9BE9FFF;
const GUIDE_RIB: u32 = 0xB5A982C0;
const GUIDE_RIB_EDGE: u32 = 0xFFFFFF60;
const GUIDE_SIDE: u32 = 0x00000030;
const PLATEN_DARK: u32 = 0x0A0A0BFF;
const PLATEN_SHEEN: u32 = 0x45454AFF;
const PLATEN_LIGHT: u32 = 0x252528FF;
const HEAD_LIGHT: u32 = 0xD3D6D9FF;
const HEAD_MID: u32 = 0xA5A9AEFF;
const HEAD_DARK: u32 = 0x6E7278FF;
const HEAD_SIDE: u32 = 0x00000050;
const HEAD_SHADOW: u32 = 0x00000012;
const HIGHLIGHT: u32 = 0xFFFFFFB0;
const FIN_DEEP: u32 = 0x2F3236FF;
const FIN: u32 = 0x5A5E63FF;
const FIN_EDGE: u32 = 0xE6E8EAFF;
// The knob is the case's plastic: its lit top, its face, and its back's
// shaded lower edge for the knob's ends; the ribs are the seam's line.
const KNOB_LIGHT: u32 = CASE_TOP;
const KNOB: u32 = CASE;
const KNOB_DARK: u32 = CASE_BACK_LOW;
const KNOB_RIB: u32 = 0xA99F83B0;
const COLLAR: u32 = 0x2A2522FF;
const SHADOW: u32 = 0x00000048;
const CLEAR: u32 = 0x00000000;

/// What the picture shows: the view's height in drawing units, the sheet's
/// size, and where the head is on it (`Fx800::head`), in the sheet's
/// units, 1/1440" across and 1/432" down. The front-end may ease the head
/// towards where the printer has it, so these are fractional.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Scene {
    pub height: f32,
    pub sheet_width: f32,
    pub sheet_height: f32,
    pub head_x: f32,
    pub head_y: f32,
}

/// The picture's layers.
pub const BEHIND: u32 = 0;
pub const FRONT: u32 = 1;

fn mm_across(units: f32) -> f32 {
    units * 25.4 / X_PER_INCH as f32
}

fn mm_down(units: f32) -> f32 {
    units * 25.4 / Y_PER_INCH as f32
}

/// The top of the case's front.
fn front_top(s: &Scene) -> f32 {
    s.height - FRONT_HEIGHT
}

/// Where the sheet is drawn, in drawing units.
pub fn paper(s: &Scene) -> Rect {
    let (w, h) = (mm_across(s.sheet_width), mm_down(s.sheet_height));
    let bottom_pin = front_top(s) - HEAD_SHOWN - LINE_GAP;
    let y = bottom_pin - mm_down(s.head_y + 8.0 * PIN_PITCH as f32);
    Rect { x: PAPER_CENTER - w / 2.0, y, w, h }
}

/// Draws `layer` of the picture into `out`; returns its length, as
/// `keyboard::drawing` does: if that is more than `out` holds, only the
/// start is written.
pub fn picture(s: &Scene, layer: u32, out: &mut [u8]) -> usize {
    let mut p = Picture::new(out);
    if layer == BEHIND {
        behind(&mut p, s);
    } else {
        front(&mut p, s);
    }
    p.len
}

fn rect(p: &mut Picture, x: f32, y: f32, w: f32, h: f32) {
    p.move_to(x, y);
    p.line_to(x + w, y);
    p.line_to(x + w, y + h);
    p.line_to(x, y + h);
    p.close();
}

/// The top of the case's back, behind the platen.
fn back_top(s: &Scene) -> f32 {
    front_top(s) - PLATEN_HEIGHT - BACK_RISE
}

/// The wall, a plain dark gray, the paper separator, and
/// the case behind the front: its back, with the platen in a well.
fn behind(p: &mut Picture, s: &Scene) {
    let top = front_top(s);
    rect(p, -1.0, -1.0, WIDTH + 2.0, s.height + 2.0);
    p.fill(WALL);

    // The paper separator, a short ribbed panel standing up out of the
    // case's back, behind the sheet, lit from above and in shadow at its
    // foot.
    let platen_top = top - PLATEN_HEIGHT;
    let back = back_top(s);
    let guide = Rect { x: GUIDE_INSET, y: back - GUIDE_HEIGHT, w: CASE_WIDTH - 2.0 * GUIDE_INSET, h: GUIDE_HEIGHT + 2.0 };
    p.rounded_rect(guide, 3.0);
    p.linear((0.0, guide.y), (0.0, back), &[(0.0, GUIDE_TOP), (0.1, GUIDE), (1.0, GUIDE_LOW)]);
    let mut x = guide.x + 5.0;
    while x < guide.x + guide.w - 4.0 {
        rect(p, x, guide.y + 4.0, 0.9, guide.h - 4.0);
        p.linear((0.0, guide.y + 4.0), (0.0, back), &[(0.0, CLEAR), (0.15, GUIDE_RIB), (1.0, GUIDE_RIB)]);
        rect(p, x + 0.9, guide.y + 4.0, 0.4, guide.h - 4.0);
        p.linear((0.0, guide.y + 4.0), (0.0, back), &[(0.0, CLEAR), (0.15, GUIDE_RIB_EDGE), (1.0, GUIDE_RIB_EDGE)]);
        x += 5.0;
    }
    p.rounded_rect(guide, 3.0);
    across(p, guide, GUIDE_SIDE, CLEAR, 0.12);
    rect(p, guide.x, back - 4.0, guide.w, 4.0);
    p.linear((0.0, back - 4.0), (0.0, back), &[(0.0, CLEAR), (1.0, SHADOW)]);

    // The case's back, the full width of the case, farther from the light
    // than the front, with a lit edge along its top; the separator stands
    // in it. It is one piece with the front: its rounded lower corners are
    // under the front, below the front's rounded top corners, so that the
    // case's sides run straight down past the front's top edge.
    let case = Rect { x: 0.0, y: back, w: CASE_WIDTH, h: top - back + 8.0 };
    p.rounded_rect(case, 4.0);
    p.linear((0.0, back), (0.0, top), &[(0.0, CASE_TOP), (0.12, CASE_BACK), (1.0, CASE_BACK_LOW)]);
    p.rounded_rect(case, 4.0);
    across(p, case, CASE_SIDE, CASE_MIDDLE, 0.5);

    // The well the platen turns in, between the case's walls, and the
    // platen, a black roller: a sheen where the light falls on it, and the
    // shadow of the case's back across its top.
    let well = Rect { x: SIDE_WALL, y: platen_top - 1.0, w: CASE_WIDTH - 2.0 * SIDE_WALL, h: PLATEN_HEIGHT + 2.0 };
    p.rounded_rect(well, 1.5);
    p.fill(WELL);
    rect(p, well.x + 1.0, platen_top, well.w - 2.0, PLATEN_HEIGHT + 1.0);
    p.linear(
        (0.0, platen_top),
        (0.0, top),
        &[(0.0, PLATEN_DARK), (0.22, PLATEN_SHEEN), (0.4, PLATEN_LIGHT), (1.0, PLATEN_DARK)],
    );
    rect(p, well.x, platen_top - 1.0, well.w, 4.0);
    p.linear((0.0, platen_top - 1.0), (0.0, platen_top + 3.0), &[(0.0, SHADOW), (1.0, CLEAR)]);
}

/// A gradient across `r`, from `edge` at both sides to `middle` between,
/// `ramp` of the width at each side.
fn across(p: &mut Picture, r: Rect, edge: u32, middle: u32, ramp: f32) {
    p.linear((r.x, 0.0), (r.x + r.w, 0.0), &[(0.0, edge), (ramp, middle), (1.0 - ramp, middle), (1.0, edge)]);
}

/// The shadows on the sheet, the head, the knob and the case's front.
fn front(p: &mut Picture, s: &Scene) {
    let top = front_top(s);
    let sheet = paper(s);

    // Where the sheet and the platen go into the printer, in its shadow.
    let shade = Rect { x: SIDE_WALL, y: top - 6.0, w: CASE_WIDTH - 2.0 * SIDE_WALL, h: 6.0 };
    rect(p, shade.x, shade.y, shade.w, shade.h);
    p.linear((0.0, shade.y), (0.0, top), &[(0.0, CLEAR), (1.0, SHADOW)]);

    // The head's top, over the pins; the rest of it is behind the front.
    // Its soft shadow on the sheet, then its body, rounded at the sides
    // and catching the light along its top.
    let cx = sheet.x + mm_across(s.head_x);
    let head = Rect { x: cx - HEAD_WIDTH / 2.0, y: top - HEAD_SHOWN, w: HEAD_WIDTH, h: HEAD_SHOWN + 4.0 };
    // The shadow is blurred by layering a few growing, faint copies.
    for i in 1..=4 {
        let d = i as f32 * 0.7;
        let cast = Rect { x: head.x - d, y: head.y + 0.8 - d, w: head.w + 2.0 * d, h: head.h + 2.0 * d };
        p.rounded_rect(cast, 2.5 + d);
        p.fill(HEAD_SHADOW);
    }
    p.rounded_rect(head, 2.5);
    p.linear((0.0, head.y), (0.0, top), &[(0.0, HEAD_LIGHT), (0.5, HEAD_MID), (1.0, HEAD_DARK)]);
    p.rounded_rect(head, 2.5);
    across(p, head, HEAD_SIDE, CLEAR, 0.18);
    rect(p, head.x + 2.0, head.y + 0.4, head.w - 4.0, 0.5);
    across(p, Rect { x: head.x + 2.0, w: head.w - 4.0, ..head }, CLEAR, HIGHLIGHT, 0.3);
    // Its cooling fins, each a groove with a lit lower edge.
    for i in 0..3 {
        let y = head.y + 2.2 + i as f32 * 2.4;
        let fin = Rect { x: head.x + 1.2, y, w: HEAD_WIDTH - 2.4, h: 0.9 };
        rect(p, fin.x, fin.y, fin.w, fin.h);
        p.linear((0.0, y), (0.0, y + 0.9), &[(0.0, FIN_DEEP), (1.0, FIN)]);
        rect(p, fin.x, y + 0.9, fin.w, 0.35);
        across(p, fin, FIN, FIN_EDGE, 0.2);
    }

    // The knob on the platen's axle, which comes out of the case's right
    // wall through a dark collar: a ribbed roller seen from the side, its
    // axis across, so lit along the top and dark at the far end.
    let axle = top - PLATEN_HEIGHT / 2.0;
    p.rounded_rect(Rect { x: CASE_WIDTH - 1.0, y: axle - 7.0, w: 3.0, h: 14.0 }, 1.0);
    p.fill(COLLAR);
    let knob = Rect { x: CASE_WIDTH + 1.5, y: axle - 13.0, w: KNOB_WIDTH - 1.5, h: 26.0 };
    p.rounded_rect(knob, 2.0);
    p.linear(
        (0.0, knob.y),
        (0.0, knob.y + knob.h),
        &[(0.0, KNOB_DARK), (0.25, KNOB_LIGHT), (0.55, KNOB), (1.0, KNOB_DARK)],
    );
    let mut y = knob.y + 2.0;
    while y < knob.y + knob.h - 1.5 {
        rect(p, knob.x + 1.0, y, knob.w - 2.0, 0.5);
        y += 1.6;
    }
    p.fill(KNOB_RIB);
    p.rounded_rect(knob, 2.0);
    p.linear((knob.x, 0.0), (knob.x + knob.w, 0.0), &[(0.0, CLEAR), (0.5, CLEAR), (1.0, SHADOW)]);

    // The front: lit from above and in front, lighter in the middle, a
    // rounded top edge catching the light, and the seam above the base
    // with its lower lip lit.
    let case = Rect { x: 0.0, y: top, w: CASE_WIDTH, h: FRONT_HEIGHT + 4.0 };
    p.rounded_rect(case, 4.0);
    p.linear((0.0, top), (0.0, s.height), &[(0.0, CASE_TOP), (0.08, CASE), (1.0, CASE_LOW)]);
    p.rounded_rect(case, 4.0);
    across(p, case, CASE_SIDE, CASE_MIDDLE, 0.5);
    rect(p, 3.0, top + 0.3, CASE_WIDTH - 6.0, 3.0);
    p.linear((0.0, top + 0.3), (0.0, top + 3.3), &[(0.0, BEVEL), (1.0, BEVEL_CLEAR)]);
    let seam = s.height - 8.0;
    rect(p, 2.0, seam, CASE_WIDTH - 4.0, 0.6);
    across(p, Rect { x: 2.0, y: seam, w: CASE_WIDTH - 4.0, h: 0.6 }, CASE_LINE_FADE, CASE_LINE, 0.1);
    rect(p, 2.0, seam + 0.6, CASE_WIDTH - 4.0, 0.4);
    across(p, Rect { x: 2.0, y: seam, w: CASE_WIDTH - 4.0, h: 0.4 }, CLEAR, LIP, 0.1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::drawing::{Op, ops};

    fn scene() -> Scene {
        Scene { height: 200.0, sheet_width: 11906.0, sheet_height: 5051.0, head_x: 1000.0, head_y: 145.0 }
    }

    #[test]
    fn the_line_being_printed_is_over_the_head() {
        let s = scene();
        let sheet = paper(&s);
        assert!((sheet.w - 210.0).abs() < 0.1);
        let line = sheet.y + mm_down(s.head_y + 8.0 * PIN_PITCH as f32);
        assert!((line - (s.height - FRONT_HEIGHT - HEAD_SHOWN - LINE_GAP)).abs() < 1e-3);
    }

    #[test]
    fn both_layers_read_back() {
        for layer in [BEHIND, FRONT] {
            let n = picture(&scene(), layer, &mut []);
            let mut out = vec![0; n];
            assert_eq!(picture(&scene(), layer, &mut out), n);
            let read: Vec<Op> = ops(&out).collect();
            assert!(read.len() > 5);
            assert!(read.iter().any(|o| matches!(o, Op::Fill(_) | Op::Linear { .. })));
        }
    }
}
