//! The printer's character generator: the draft font of `draft.txt`, the
//! NLQ and italic faces made from it, and the mapping of codes to
//! characters by international set and the Cyrillic upper half (MD §10.7).
//!
//! A draft glyph is 9 rows, top first, of 12 cell columns, 1/120" apart at
//! 10 cpi: bit c of a row is column c. An NLQ glyph doubles both: 18 rows
//! 1/144" apart, 24 columns 1/240" apart.

use std::sync::OnceLock;

/// The rows of a draft glyph.
pub type Draft = [u16; 9];
/// The rows of an NLQ glyph.
pub type Nlq = [u32; 18];

/// Columns of a character cell, in draft and in NLQ.
pub const CELL: usize = 12;
pub const NLQ_CELL: usize = 24;

const SOURCE: &str = include_str!("draft.txt");

/// The glyphs of `draft.txt`, sorted by character.
fn glyphs() -> &'static [(char, Draft)] {
    static GLYPHS: OnceLock<Vec<(char, Draft)>> = OnceLock::new();
    GLYPHS.get_or_init(|| parse(SOURCE).unwrap_or_else(|e| panic!("draft.txt: {e}")))
}

/// The draft glyph of `ch`, if the font has one.
pub fn draft(ch: char) -> Option<Draft> {
    let g = glyphs();
    g.binary_search_by_key(&ch, |&(c, _)| c).ok().map(|i| g[i].1)
}

/// Reads the font source: see `draft.txt` for its form.
fn parse(text: &str) -> Result<Vec<(char, Draft)>, String> {
    let mut out: Vec<(char, Draft)> = Vec::new();
    let mut current: Option<(char, Draft, usize)> = None;
    let finish = |out: &mut Vec<(char, Draft)>, g: Option<(char, Draft, usize)>| {
        if let Some((ch, rows, _)) = g {
            out.push((ch, rows));
        }
    };
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        let line = line.trim_end();
        if line.starts_with("//") {
            continue;
        }
        if let Some(head) = line.strip_prefix(": ") {
            finish(&mut out, current.take());
            let (name, alias) = match head.split_once(" = ") {
                Some((a, b)) => (a, Some(b)),
                None => (head, None),
            };
            let ch = character(name).ok_or(format!("line {n}: bad character {name:?}"))?;
            match alias {
                Some(alias) => {
                    let of = character(alias).ok_or(format!("line {n}: bad character {alias:?}"))?;
                    let rows = out.iter().find(|g| g.0 == of).ok_or(format!("line {n}: {alias} is not defined above"))?.1;
                    out.push((ch, rows));
                }
                None => current = Some((ch, [0; 9], 0)),
            }
            continue;
        }
        if line.is_empty() {
            finish(&mut out, current.take());
            continue;
        }
        let Some((_, rows, count)) = current.as_mut() else {
            return Err(format!("line {n}: a row outside a glyph"));
        };
        if *count == 9 || line.len() > CELL - 1 {
            return Err(format!("line {n}: a glyph is at most 9 rows of 11 columns"));
        }
        let mut bits = 0u16;
        for (c, b) in line.bytes().enumerate() {
            match b {
                b'#' => bits |= 1 << (c + 1),
                b'.' => {}
                _ => return Err(format!("line {n}: rows are made of # and .")),
            }
        }
        if bits & bits << 1 != 0 {
            return Err(format!("line {n}: two dots side by side"));
        }
        rows[*count] = bits;
        *count += 1;
    }
    finish(&mut out, current.take());
    out.sort_by_key(|g| g.0);
    if let Some(w) = out.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(format!("{} is defined twice", w[0].0));
    }
    Ok(out)
}

/// A header's character: itself, or U+XXXX.
fn character(s: &str) -> Option<char> {
    if let Some(hex) = s.strip_prefix("U+") {
        return char::from_u32(u32::from_str_radix(hex, 16).ok()?);
    }
    let mut chars = s.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

/// Codes 23h, 24h, 40h, 5Bh-5Eh, 60h and 7Bh-7Eh differ by international set.
const NATIONAL_CODES: [u8; 12] = [0x23, 0x24, 0x40, 0x5B, 0x5C, 0x5D, 0x5E, 0x60, 0x7B, 0x7C, 0x7D, 0x7E];

/// Their characters in sets 0-12 (ESC R n), as the FX-850's manual has them.
const NATIONAL: [&str; 13] = [
    "#$@[\\]^`{|}~", // USA
    "#$à°ç§^`éùè¨",  // France
    "#$§ÄÖÜ^`äöüß",  // Germany
    "£$@[\\]^`{|}~", // UK
    "#$@ÆØÅ^`æøå~",  // Denmark I
    "#¤ÉÄÖÅÜéäöåü",  // Sweden
    "#$@°\\é^ùàòèì", // Italy
    "₧$@¡Ñ¿^`¨ñ}~",  // Spain I
    "#$@[¥]^`{|}~",  // Japan
    "#¤ÉÆØÅÜéæøåü",  // Norway
    "#$ÉÆØÅÜéæøåü",  // Denmark II
    "#$á¡Ñ¿é`íñóú",  // Spain II
    "#$á¡Ñ¿éüíñóú",  // Latin America
];

/// The character printed for `code`, 20h-7Eh or A0h-FFh, in international
/// set `set`. The upper half is Cyrillic in ISO 8859-5's places, as the
/// Juku drivers send it (MD §10.7).
pub fn character_of(code: u8, set: u8) -> Option<char> {
    match code {
        0x20..=0x7E => Some(match NATIONAL_CODES.iter().position(|&c| c == code) {
            Some(i) => NATIONAL[set as usize % NATIONAL.len()].chars().nth(i).unwrap(),
            None => code as char,
        }),
        0xA1 => Some('Ё'),
        0xB0..=0xEF => char::from_u32(0x410 + (code - 0xB0) as u32),
        0xF1 => Some('ё'),
        _ => None,
    }
}

/// A draft glyph sheared for italics: the top rows go right, by up to
/// three columns, the descenders one left.
pub fn italic(g: &Draft) -> Draft {
    let mut out = [0; 9];
    for (r, (o, &row)) in out.iter_mut().zip(g).enumerate() {
        let shift = (8 - r as i32) / 2 - 1;
        *o = if shift >= 0 { row << shift } else { row >> -shift };
    }
    out
}

/// The NLQ glyph made from a draft one: each dot goes to the doubled grid,
/// and dots between them join what the draft glyph's strokes join, so the
/// strokes are solid.
pub fn nlq(g: &Draft) -> Nlq {
    // The draft glyph with its one-column gaps filled: the strokes it means.
    let mut s = [0u32; 9];
    for (o, &row) in s.iter_mut().zip(g) {
        let row = row as u32;
        *o = row | (row << 1 & row >> 1);
    }
    let at = |r: usize, c: i32| r < 9 && (0..16).contains(&c) && s[r] >> c & 1 != 0;
    let mut out = [0u32; 18];
    for r in 0..9 {
        for c in 0..16 {
            if !at(r, c) {
                continue;
            }
            let x = 2 * c as u32;
            out[2 * r] |= 1 << x;
            if at(r, c + 1) {
                out[2 * r] |= 1 << (x + 1);
            }
            if at(r + 1, c) {
                out[2 * r + 1] |= 1 << x;
                continue;
            }
            for side in [-1, 1] {
                let near = at(r, c + side) || at(r + 1, c);
                if !near && at(r + 1, c + side) {
                    out[2 * r + 1] |= 1 << (x as i32 + side);
                } else if !near && !at(r + 1, c + side) && !at(r, c + 2 * side) && at(r + 1, c + 2 * side) {
                    out[2 * r + 1] |= 1 << (x as i32 + 2 * side);
                }
            }
        }
    }
    out
}

/// An NLQ glyph sheared for italics, as [`italic`] does a draft one.
pub fn nlq_italic(g: &Nlq) -> Nlq {
    let mut out = [0; 18];
    for (r, (o, &row)) in out.iter_mut().zip(g).enumerate() {
        let shift = (16 - r as i32) / 2 - 2;
        *o = if shift >= 0 { row << shift } else { row >> -shift };
    }
    out
}

/// The first and last columns with dots, or `None` for a blank glyph.
pub fn extent(g: &Draft) -> Option<(u32, u32)> {
    let all = g.iter().fold(0, |a, &r| a | r);
    (all != 0).then(|| (all.trailing_zeros(), 15 - all.leading_zeros()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_is_whole() {
        // Every character the sets and the upper half can print.
        for set in 0..13 {
            for code in (0x20..=0x7E).chain(0xA0..=0xFF) {
                if let Some(ch) = character_of(code, set) {
                    assert!(draft(ch).is_some(), "no glyph for {ch:?}");
                }
            }
        }
        assert_eq!(character_of(0x5C, 2), Some('Ö'));
        assert_eq!(character_of(0x7D, 11), Some('ó'));
        assert_eq!(character_of(0xC1, 0), Some('С'));
        assert_eq!(character_of(0xD0, 0), Some('а'));
        assert_eq!(draft('С'), draft('C'));
    }

    #[test]
    fn the_parser_finds_mistakes() {
        assert!(parse(": A\n##\n").unwrap_err().contains("side by side"));
        assert!(parse(": A\n#x\n").is_err());
        assert!(parse(": A = B\n").is_err());
        assert!(parse(": A\n#\n\n: A\n.#\n").unwrap_err().contains("twice"));
        assert!(parse("#\n").is_err());
        assert_eq!(parse(": B\n#\n.#\n: C = B\n").unwrap(), [('B', [2, 4, 0, 0, 0, 0, 0, 0, 0]), ('C', [2, 4, 0, 0, 0, 0, 0, 0, 0])]);
    }

    #[test]
    fn nlq_joins_strokes() {
        // A bar of three dots becomes five; a stem two dots high, three.
        let mut g = [0; 9];
        g[0] = 0b10101;
        let n = nlq(&g);
        assert_eq!(n[0], 0b1_1111_1111);
        g[0] = 1;
        g[1] = 1;
        assert_eq!(nlq(&g)[..4], [1, 1, 1, 0]);
        // A half-dot diagonal step gets a dot between.
        g[1] = 2;
        assert_eq!(nlq(&g)[..3], [1, 2, 4]);
    }
}
