//! Sheets as pictures: each dot a round ink mark, darker where marks
//! overlap, as a ribbon leaves them.

use core::ops::Range;

use super::{PIN_PITCH, Sheet, Strike, X_PER_INCH, Y_PER_INCH};

/// The dot's diameter, in inches: 0.40 mm, matched by eye to the draft
/// print in a video of an FX-86e. The print wires are thinner (0.29 mm on
/// the FX-850, MD §10.7), but the ribbon's ink leaves a larger mark. The
/// dots of a column, 1/72" (0.35 mm) apart, so run together, and those of
/// a row in a character, at least 1/60" (0.42 mm) apart, stay apart.
pub const DOT: f32 = 0.40 / 25.4;

/// How much light one mark takes away.
pub const INK: f32 = 0.8;

/// The size of `sheet`'s picture at `dpi` dots per inch, in pixels.
pub fn size(sheet: &Sheet, dpi: u32) -> (u32, u32) {
    let w = (sheet.width as i64 * dpi as i64 + X_PER_INCH as i64 / 2) / X_PER_INCH as i64;
    let h = (sheet.height as i64 * dpi as i64 + Y_PER_INCH as i64 / 2) / Y_PER_INCH as i64;
    (w as u32, h as u32)
}

/// `sheet` at `dpi` dots per inch, a byte per pixel, 255 the paper and 0
/// black, with its width and height.
pub fn render(sheet: &Sheet, dpi: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = size(sheet, dpi);
    let mut pixels = vec![255; w as usize * h as usize];
    draw(&sheet.strikes, dpi, &mut pixels, w as usize, h as usize);
    (w, h, pixels)
}

/// Adds `strikes` to a picture at `dpi`, `pixels` with `width` to a row:
/// each mark takes INK of the light left where it covers. A picture can so
/// be drawn as the sheet is printed, a strike at a time. Returns the rows
/// the marks reach, empty when there are none, so that a window copies
/// only those to the screen.
pub fn draw(strikes: &[Strike], dpi: u32, pixels: &mut [u8], width: usize, height: usize) -> Range<usize> {
    let (w, h) = (width as i32, (height.min(pixels.len() / width.max(1))) as i32);
    let scale = dpi as f32;
    let r = DOT * scale / 2.0;
    let reach = r.ceil() as i32 + 1;
    let (mut top, mut bottom) = (h, 0);
    for s in strikes {
        let cx = s.x as f32 / X_PER_INCH as f32 * scale;
        for pin in 0..9 {
            if s.pins >> pin & 1 == 0 {
                continue;
            }
            let cy = (s.y + pin * PIN_PITCH) as f32 / Y_PER_INCH as f32 * scale;
            let (px, py) = (cx.floor() as i32, cy.floor() as i32);
            let rows = (py - reach).max(0)..(py + reach + 1).min(h);
            if !rows.is_empty() {
                (top, bottom) = (top.min(rows.start), bottom.max(rows.end));
            }
            for y in rows {
                for x in (px - reach).max(0)..(px + reach + 1).min(w) {
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let cover = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        let p = &mut pixels[(y * w + x) as usize];
                        *p = (*p as f32 * (1.0 - INK * cover)).round() as u8;
                    }
                }
            }
        }
    }
    if top < bottom { top as usize..bottom as usize } else { 0..0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows `draw` returns hold every pixel it changed, and only a
    /// little more.
    #[test]
    fn draw_returns_the_rows_it_marked() {
        let (w, h, dpi) = (200, 400, 144);
        let mut pixels = vec![255; w * h];
        let strikes = [Strike { x: X_PER_INCH / 2, y: Y_PER_INCH, pins: 0b1_0000_0001 }];
        let rows = draw(&strikes, dpi, &mut pixels, w, h);
        let marked: Vec<usize> = (0..h).filter(|y| pixels[y * w..(y + 1) * w].iter().any(|&p| p < 255)).collect();
        assert!(!marked.is_empty());
        assert!(rows.contains(marked.first().unwrap()) && rows.contains(marked.last().unwrap()), "{rows:?} {marked:?}");
        assert!(rows.len() <= marked.last().unwrap() - marked.first().unwrap() + 1 + 4, "{rows:?} {marked:?}");
        // Off the picture, nothing.
        let off = [Strike { x: 0, y: 10 * Y_PER_INCH, pins: 1 }];
        assert!(draw(&off, dpi, &mut pixels, w, h).is_empty());
        assert!(draw(&[], dpi, &mut pixels, w, h).is_empty());
    }
}
