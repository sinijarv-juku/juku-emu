//! The monitor's Электроника badge (DD §5.8), as a picture every front-end's
//! CRT pass lays on the monitor's front (spec §7.3a). The core draws its
//! lettering and emblem once into a small grayscale bitmap, [`MASK_WIDTH`] ×
//! [`MASK_HEIGHT`], that says what each point of the plate is: 255 bare
//! metal, [`EMBLEM`] the emblem's light metal, 0 black paint. The front-ends
//! upload it as a texture with mipmaps and do the lighting: the plate's
//! outline and its metal's reflection of the room stay in their shaders, so
//! only the shapes are shared.
//!
//! Sizes are in half-heights of the tube's glass, as the shaders measure the
//! monitor, x from the plate's left edge and y down from its top.

/// The plate's size; the bitmap covers it exactly.
pub const SIZE: [f32; 2] = [0.69, 0.134];
/// The bitmap's size: about 1.35 thousandths of a half-height a pixel, as
/// sharp as the plate shows in a window, a little soft in full screen.
pub const MASK_WIDTH: usize = 512;
pub const MASK_HEIGHT: usize = 100;
/// The emblem's light metal, a little darker than the plate.
pub const EMBLEM: u8 = 230;

// The emblem: a black block at the plate's left end, and in it the Lviv
// television factory's mark, its centre and radius.
const BLOCK_WIDTH: f32 = 0.105;
const EMBLEM_AT: [f32; 2] = [0.051, 0.066];
const EMBLEM_RADIUS: f32 = 0.035;
// The lettering: where it starts, its cap height, and half its stroke in cap
// heights.
const TEXT_AT: f32 = 0.133;
const CAP_HEIGHT: f32 = 0.06;
const STROKE: f32 = 0.085;

/// The badge's bitmap, [`MASK_WIDTH`] × [`MASK_HEIGHT`] bytes, row by row
/// from the top.
pub fn mask() -> Vec<u8> {
    let pixel = SIZE[0] / MASK_WIDTH as f32;
    let mut out = Vec::with_capacity(MASK_WIDTH * MASK_HEIGHT);

    for y in 0..MASK_HEIGHT {
        for x in 0..MASK_WIDTH {
            let b = [(x as f32 + 0.5) * SIZE[0] / MASK_WIDTH as f32, (y as f32 + 0.5) * SIZE[1] / MASK_HEIGHT as f32];
            out.push((tone(b, pixel) * 255.0).round() as u8);
        }
    }

    out
}

/// What the plate is at b: 1 bare metal, [`EMBLEM`] / 255 the emblem, 0 paint,
/// blended over a pixel's width at the edges.
fn tone(b: [f32; 2], pixel: f32) -> f32 {
    let half = [0.5 * SIZE[0], 0.5 * SIZE[1]];
    let inside = |d: f32, soft: f32| 1.0 - smoothstep(-soft, soft, d);
    let mut tone = 1.0;

    // The emblem's black block, and the mark in it.
    let block = rounded_box(
        [b[0] - (0.5 * BLOCK_WIDTH + 0.002), b[1] - half[1]],
        [0.5 * BLOCK_WIDTH, half[1] - 0.003],
        0.002,
    );
    tone = mix(tone, 0.0, inside(block, 0.5 * pixel));
    let m = [(b[0] - EMBLEM_AT[0]) / EMBLEM_RADIUS, (b[1] - EMBLEM_AT[1]) / EMBLEM_RADIUS];
    tone = mix(tone, f32::from(EMBLEM) / 255.0, inside(emblem_mark(m) * EMBLEM_RADIUS, 0.5 * pixel));

    // The lettering, in cap heights, y up.
    let t = [(b[0] - TEXT_AT) / CAP_HEIGHT, (half[1] + 0.5 * CAP_HEIGHT - b[1]) / CAP_HEIGHT];

    if t[0] > -0.2 && t[0] < 7.9 && t[1] > -0.2 && t[1] < 1.2 {
        let d = TEXT.iter().zip(ENDS).map(|(s, ends)| stroke_distance(t, *s, ends)).fold(f32::MAX, f32::min);
        // Cut off at the baseline and the cap height, so diagonals end flat.
        let shape = (d - STROKE).max((-t[1]).max(t[1] - 1.0));
        tone = mix(tone, 0.0, inside(shape, 0.5 * pixel / CAP_HEIGHT));
    }

    tone
}

/// The distance from p to the emblem's light parts, in its radii from its
/// centre, y down: negative inside. The mark is a tick in a basket, in a
/// ring. The basket's handle is a half circle; its body has a flat top, with
/// a round notch where the tick's point dips into it, concave sides that
/// leave its top corners as points, and a foot of two concave arcs that meet
/// in a point, as a bat's wings do. The tick is two strokes with round ends.
fn emblem_mark(m: [f32; 2]) -> f32 {
    let r = length(m);
    let h = [m[0].abs(), m[1]];
    let ring = (r - 1.0).max(0.82 - r);
    let handle = ((r - 0.668).abs() - 0.032).max(m[1]);
    let body = (-0.01 - m[1])
        .max(m[1] - 0.75)
        .max(0.926 - length([h[0] - 1.477, h[1] - 0.558]))
        .max(0.423 - length([h[0] - 0.382, h[1] - 0.897]))
        .max(0.2 - r)
        // The sides and foot are concave arcs, outside circles, which reach
        // on without end beside the emblem: kept within the ring.
        .max(r - 0.82);
    let d = [h[0] - 0.02, h[1] - 0.07];
    let e = [0.335, -0.418];
    let k = ((d[0] * e[0] + d[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
    let tick = length([d[0] - e[0] * k, d[1] - e[1] * k]) - 0.074;
    ring.min(handle).min(body).min(tick)
}

/// The distance from p to the centre line of segment s (x0, y0, x1, y1).
/// `ends` says which of its ends end a path, bit 0 its start and bit 1 its
/// end: those are square, reaching as far past it as the stroke is wide
/// across; the others are round, so curves stay smooth.
fn stroke_distance(p: [f32; 2], s: [f32; 4], ends: u8) -> f32 {
    let a = [p[0] - s[0], p[1] - s[1]];
    let len = length([s[2] - s[0], s[3] - s[1]]);
    let dir = [(s[2] - s[0]) / len, (s[3] - s[1]) / len];
    let along = a[0] * dir[0] + a[1] * dir[1];
    let across = (dir[0] * a[1] - dir[1] * a[0]).abs();
    let beyond = (-along).max(along - len);
    let square = ends & if along < 0.0 { 1 } else { 2 } != 0;

    if beyond <= 0.0 {
        across
    } else if square {
        across.max(beyond)
    } else {
        length([across, beyond])
    }
}

/// The signed distance from p to a rectangle of half-size `size` around the
/// origin, with corners of radius r: negative inside.
fn rounded_box(p: [f32; 2], size: [f32; 2], r: f32) -> f32 {
    let q = [p[0].abs() - (size[0] - r), p[1].abs() - (size[1] - r)];
    length([q[0].max(0.0), q[1].max(0.0)]) + q[0].max(q[1]).min(0.0) - r
}

fn length(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// "ЭЛЕКТРОНИКА" as strokes, x0, y0, x1, y1, in cap heights, x from the
// word's start and y up from the baseline, and for each which of its ends
// end its path (`stroke_distance`).
// badge strokes: made by tools/badge_glyphs.py, not edited by hand
// The word, 7.64 cap heights wide.
const TEXT: [[f32; 4]; 83] = [
    [0.115, 0.771, 0.152, 0.850],
    [0.152, 0.850, 0.206, 0.898],
    [0.206, 0.898, 0.286, 0.915],
    [0.286, 0.915, 0.375, 0.900],
    [0.375, 0.900, 0.429, 0.854],
    [0.429, 0.854, 0.468, 0.777],
    [0.468, 0.777, 0.492, 0.669],
    [0.492, 0.669, 0.500, 0.500],
    [0.500, 0.500, 0.492, 0.331],
    [0.492, 0.331, 0.468, 0.223],
    [0.468, 0.223, 0.429, 0.146],
    [0.429, 0.146, 0.375, 0.100],
    [0.375, 0.100, 0.286, 0.085],
    [0.286, 0.085, 0.206, 0.102],
    [0.206, 0.102, 0.152, 0.150],
    [0.152, 0.150, 0.115, 0.229],
    [0.355, 0.500, 0.500, 0.500],
    [1.130, -0.020, 1.130, 0.915],
    [1.130, 0.915, 0.945, 0.915],
    [0.945, 0.915, 0.890, 0.880],
    [0.890, 0.880, 0.875, 0.700],
    [0.875, 0.700, 0.865, 0.400],
    [0.865, 0.400, 0.845, 0.200],
    [0.845, 0.200, 0.805, 0.080],
    [0.805, 0.080, 0.735, -0.020],
    [1.836, 0.915, 1.516, 0.915],
    [1.516, 0.915, 1.516, 0.085],
    [1.516, 0.085, 1.886, 0.085],
    [1.516, 0.520, 1.746, 0.520],
    [2.169, -0.020, 2.169, 1.020],
    [2.286, 0.524, 2.569, 1.020],
    [2.334, 0.520, 2.574, -0.020],
    [2.795, 0.915, 3.210, 0.915],
    [3.010, 0.915, 3.010, -0.020],
    [3.470, -0.020, 3.470, 0.915],
    [3.470, 0.915, 3.675, 0.915],
    [3.675, 0.915, 3.742, 0.905],
    [3.742, 0.905, 3.785, 0.875],
    [3.785, 0.875, 3.815, 0.825],
    [3.815, 0.825, 3.834, 0.756],
    [3.834, 0.756, 3.840, 0.647],
    [3.840, 0.647, 3.834, 0.539],
    [3.834, 0.539, 3.815, 0.470],
    [3.815, 0.470, 3.785, 0.420],
    [3.785, 0.420, 3.742, 0.390],
    [3.742, 0.390, 3.675, 0.380],
    [3.675, 0.380, 3.470, 0.370],
    [4.583, 0.500, 4.578, 0.647],
    [4.578, 0.647, 4.561, 0.743],
    [4.561, 0.743, 4.534, 0.818],
    [4.534, 0.818, 4.497, 0.872],
    [4.497, 0.872, 4.449, 0.904],
    [4.449, 0.904, 4.376, 0.915],
    [4.376, 0.915, 4.302, 0.904],
    [4.302, 0.904, 4.254, 0.872],
    [4.254, 0.872, 4.217, 0.818],
    [4.217, 0.818, 4.190, 0.743],
    [4.190, 0.743, 4.173, 0.647],
    [4.173, 0.647, 4.168, 0.500],
    [4.168, 0.500, 4.173, 0.353],
    [4.173, 0.353, 4.190, 0.257],
    [4.190, 0.257, 4.217, 0.182],
    [4.217, 0.182, 4.254, 0.128],
    [4.254, 0.128, 4.302, 0.096],
    [4.302, 0.096, 4.375, 0.085],
    [4.375, 0.085, 4.449, 0.096],
    [4.449, 0.096, 4.497, 0.128],
    [4.497, 0.128, 4.534, 0.182],
    [4.534, 0.182, 4.561, 0.257],
    [4.561, 0.257, 4.578, 0.353],
    [4.578, 0.353, 4.583, 0.500],
    [4.943, -0.020, 4.943, 1.020],
    [5.313, -0.020, 5.313, 1.020],
    [4.943, 0.610, 5.313, 0.610],
    [5.701, -0.020, 5.701, 1.020],
    [6.071, -0.020, 6.071, 1.020],
    [5.699, -0.020, 6.073, 1.020],
    [6.459, -0.020, 6.459, 1.020],
    [6.576, 0.524, 6.859, 1.020],
    [6.624, 0.520, 6.864, -0.020],
    [7.108, -0.020, 7.331, 1.020],
    [7.331, 1.020, 7.553, -0.020],
    [7.188, 0.280, 7.473, 0.280],
];
const ENDS: [u8; 83] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 1, 0, 0, 0, 0, 0, 0, 2, 1, 0, 2, 3, 3, 3, 3, 3, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 3, 3, 3, 3, 3, 3, 3, 3, 1, 2, 3];
// end of badge strokes

#[cfg(test)]
mod tests {
    use super::*;

    fn at(mask: &[u8], b: [f32; 2]) -> u8 {
        let x = (b[0] / SIZE[0] * MASK_WIDTH as f32) as usize;
        let y = (b[1] / SIZE[1] * MASK_HEIGHT as f32) as usize;
        mask[y * MASK_WIDTH + x]
    }

    #[test]
    fn mask_has_the_plate_the_emblem_and_the_lettering() {
        let mask = mask();
        assert_eq!(mask.len(), MASK_WIDTH * MASK_HEIGHT);
        // Bare metal above the lettering and past its end.
        assert_eq!(at(&mask, [0.4, 0.01]), 255);
        assert_eq!(at(&mask, [0.66, 0.067]), 255);
        // The emblem's block is painted, its ring metal.
        assert_eq!(at(&mask, [0.01, 0.067]), 0);
        assert_eq!(at(&mask, [EMBLEM_AT[0] + 0.91 * EMBLEM_RADIUS, EMBLEM_AT[1]]), EMBLEM);
        // The Н's left stem, half way up.
        let n = TEXT_AT + 4.858 * CAP_HEIGHT + STROKE * CAP_HEIGHT;
        assert_eq!(at(&mask, [n, 0.067]), 0);
    }

    #[test]
    fn emblem_stays_within_its_ring() {
        // The basket's concave sides once ran along the whole plate.
        let mask = mask();
        let row = (0.08 / SIZE[1] * MASK_HEIGHT as f32) as usize;
        assert!(mask[row * MASK_WIDTH + MASK_WIDTH - 10..(row + 1) * MASK_WIDTH].iter().all(|&v| v == 255));
    }
}
