//! The test pattern (spec §7.3a): a monitor's crosshatch, which the
//! front-ends show in place of the Juku's picture while Show Test Pattern is
//! on, for setting the monitor's controls. It is drawn into a frame, as the
//! beam would draw it, so the CRT passes show it as they show the Juku's.
//!
//! White lines on black over the visible window (VISIBLE_START_US and
//! VISIBLE_START_LINES on, 52 µs × 287 lines): a grid of squares centered on
//! its middle, 16 across, from edge to edge, and 10 down, lines along its
//! top and bottom edges, and a circle touching the grid's top and bottom
//! lines. The Juku's pixels are about 0.96 times as wide as its lines are
//! tall (kRasterAspect × 287 / 416 in CRTShared.h), so a square is 26
//! pixels wide and 25 lines tall, and the circle 130 pixels across for 125
//! lines down from its middle. Lines down the screen are 2 pixels wide, so
//! they are as heavy as those across, a line tall, and the middle line falls
//! on the window's middle; the outer ones, on the window's edges, show
//! their inner pixel.

use super::{VISIBLE_START_LINES, VISIBLE_START_US};
use crate::video::{Frame, RASTER_BYTES};

/// The visible window, in pixels and lines.
const WIDTH: i32 = 416;
const HEIGHT: i32 = 287;
/// A grid square, and how many there are each way from the middle.
const SQUARE_WIDTH: i32 = 26;
const SQUARE_HEIGHT: i32 = 25;
const SQUARES_ACROSS: i32 = 8;
const SQUARES_DOWN: i32 = 5;
/// The circle's half-widths: as tall as the grid.
const CIRCLE_ACROSS: f64 = 130.0;
const CIRCLE_DOWN: f64 = 125.0;

/// Lights the pixel at `x`, `y` of the visible window.
fn light(frame: &mut Frame, x: i32, y: i32) {
    if !(0..WIDTH).contains(&x) || !(0..HEIGHT).contains(&y) {
        return;
    }

    let x = x as usize + (VISIBLE_START_US * 8.0) as usize;
    let y = y as usize + VISIBLE_START_LINES as usize;
    frame.data[y * RASTER_BYTES + x / 8] |= 0x80 >> (x % 8);
}

/// A line down the window, 2 pixels wide, left of `x` and right of it.
fn line_down(frame: &mut Frame, x: i32) {
    for y in 0..HEIGHT {
        light(frame, x - 1, y);
        light(frame, x, y);
    }
}

fn line_across(frame: &mut Frame, y: i32) {
    for x in 0..WIDTH {
        light(frame, x, y);
    }
}

/// Draws the test pattern into `frame`, in place of what it held; its
/// sequence number and the active area stay as they are.
pub fn draw(frame: &mut Frame) {
    frame.data.fill(0);
    let (middle_x, middle_y) = (WIDTH / 2, HEIGHT / 2);

    // The top and bottom edges, then the grid, whose outer lines down are
    // the left and right edges.
    line_across(frame, 0);
    line_across(frame, HEIGHT - 1);

    for i in -SQUARES_ACROSS..=SQUARES_ACROSS {
        line_down(frame, middle_x + i * SQUARE_WIDTH);
    }

    for i in -SQUARES_DOWN..=SQUARES_DOWN {
        line_across(frame, middle_y + i * SQUARE_HEIGHT);
    }

    // The circle, 2 pixels wide as the lines down are, a point at a time,
    // close enough together to leave no gaps.
    let steps = 4096;

    for step in 0..steps {
        let angle = step as f64 * std::f64::consts::TAU / steps as f64;
        let x = (middle_x as f64 + CIRCLE_ACROSS * angle.cos()).round() as i32;
        let y = (middle_y as f64 + CIRCLE_DOWN * angle.sin()).round() as i32;
        light(frame, x - 1, y);
        light(frame, x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(frame: &Frame, x: i32, y: i32) -> bool {
        let x = x as usize + (VISIBLE_START_US * 8.0) as usize;
        let y = y as usize + VISIBLE_START_LINES as usize;
        frame.data[y * RASTER_BYTES + x / 8] & (0x80 >> (x % 8)) != 0
    }

    #[test]
    fn the_pattern_is_symmetric_about_the_window_s_middle() {
        let mut frame = Frame::new_boxed();
        frame.seq = 7;
        draw(&mut frame);
        assert_eq!(frame.seq, 7);

        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                assert_eq!(lit(&frame, x, y), lit(&frame, WIDTH - 1 - x, y), "across at {x}, {y}");
                assert_eq!(lit(&frame, x, y), lit(&frame, x, HEIGHT - 1 - y), "down at {x}, {y}");
            }
        }

        // The middle lines, the edges, and nothing in a square's middle.
        assert!(lit(&frame, 207, 10) && lit(&frame, 208, 10) && !lit(&frame, 206, 10));
        assert!(lit(&frame, 100, 143) && !lit(&frame, 100, 142));
        assert!(lit(&frame, 0, 50) && lit(&frame, 415, 50) && lit(&frame, 50, 0) && lit(&frame, 50, 286));
        assert!(!lit(&frame, 220, 155));
    }

    #[test]
    fn nothing_is_drawn_outside_the_visible_window() {
        let mut frame = Frame::new_boxed();
        draw(&mut frame);
        let x0 = (VISIBLE_START_US * 8.0) as usize;
        let y0 = VISIBLE_START_LINES as usize;

        for (i, &byte) in frame.data.iter().enumerate() {
            let (y, x) = (i / RASTER_BYTES, i % RASTER_BYTES * 8);
            let inside = (y0..y0 + HEIGHT as usize).contains(&y) && x + 8 > x0 && x < x0 + WIDTH as usize;
            assert!(inside || byte == 0, "byte {i}");
        }
    }
}
