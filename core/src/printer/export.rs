//! Printed sheets as files: PNG pictures, and PDF documents whose pages
//! draw every dot as a round mark and carry the characters as invisible
//! text, so that they can be searched and copied.

use std::fmt::Write;

use super::render::{DOT, INK, render};
use super::{Sheet, X_PER_INCH, Y_PER_INCH};
use crate::deflate::zlib;
use crate::snapshot::grey_png;

/// A sheet as an 8-bit greyscale PNG at `dpi`.
pub fn png(sheet: &Sheet, dpi: u32) -> Vec<u8> {
    let (w, h, pixels) = render(sheet, dpi);
    grey_png(w, h, &pixels)
}

/// The PDF's drawing unit, 1/4320": a multiple of both of the sheet's.
const UNIT: i32 = 4320;
const SX: i32 = UNIT / X_PER_INCH;
const SY: i32 = UNIT / Y_PER_INCH;

/// A length in the drawing unit as points, with two decimals.
fn points(units: i64) -> String {
    let hundredths = (units * 7200 + UNIT as i64 / 2) / UNIT as i64;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// A PDF document of `sheets`, a page each.
pub fn pdf(sheets: &[Sheet]) -> Vec<u8> {
    // The text layer's font: Courier, one of the standard fonts every
    // reader has, never drawn, with a code for each character the sheets
    // hold, in order of first use, and a ToUnicode map back to the
    // characters. Preview and Quick Look (PDFKit) find no text in a Type 3
    // font, and the codes' glyph names do not matter, as the map gives
    // the characters.
    let mut chars: Vec<char> = Vec::new();
    for t in sheets.iter().flat_map(|s| &s.text) {
        if !chars.contains(&t.ch) && chars.len() < 255 {
            chars.push(t.ch);
        }
    }

    let mut objects: Vec<Vec<u8>> = Vec::new();
    // 1 catalog, 2 page tree, 3 graphics state, 4 font, 5 its ToUnicode,
    // then a page and its contents for each sheet.
    let first_page = 6;
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids: String = (0..sheets.len()).map(|i| format!("{} 0 R ", first_page + 2 * i)).collect();
    objects.push(format!("<< /Type /Pages /Kids [ {kids}] /Count {} >>", sheets.len()).into_bytes());
    // Each mark takes INK of the light, as the pictures' do.
    objects.push(format!("<< /Type /ExtGState /CA {} >>", ink_text()).into_bytes());
    let names: String = std::iter::repeat_n("/a", chars.len().max(1)).collect::<Vec<_>>().join(" ");
    let widths: String = std::iter::repeat_n("1000", chars.len().max(1)).collect::<Vec<_>>().join(" ");
    objects.push(
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier \
             /Encoding << /Type /Encoding /Differences [1 {names}] >> \
             /FirstChar 1 /LastChar {} /Widths [{widths}] /ToUnicode 5 0 R >>",
            chars.len().max(1)
        )
        .into_bytes(),
    );
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    for block in chars.chunks(100).enumerate() {
        let (i, block) = block;
        let _ = writeln!(cmap, "{} beginbfchar", block.len());
        for (j, &ch) in block.iter().enumerate() {
            let mut utf16 = [0u16; 2];
            let units: String = ch.encode_utf16(&mut utf16).iter().map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(cmap, "<{:02X}> <{units}>", 1 + i * 100 + j);
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    objects.push(stream("", cmap.as_bytes()));

    for sheet in sheets {
        let (w, h) = (sheet.width as i64 * SX as i64, sheet.height as i64 * SY as i64);
        let page = objects.len() + 1;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {} 0 R \
                 /Resources << /ExtGState << /G 3 0 R >> /Font << /F 4 0 R >> >> >>",
                points(w),
                points(h),
                page + 1
            )
            .into_bytes(),
        );
        objects.push(stream("/Filter /FlateDecode ", &zlib(&contents(sheet, &chars))));
    }

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in offsets {
        let _ = writeln!(table, "{o:010} 00000 n ");
    }
    let _ = write!(table, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend_from_slice(table.as_bytes());
    out
}

/// INK with three decimals.
fn ink_text() -> String {
    let milli = (INK * 1000.0).round() as u32;
    format!("{}.{:03}", milli / 1000, milli % 1000)
}

fn stream(dictionary: &str, data: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {dictionary}/Length {} >>\nstream\n", data.len()).into_bytes();
    o.extend_from_slice(data);
    o.extend_from_slice(b"\nendstream");
    o
}

/// A page's content stream: the drawing unit set with y down from the
/// top, a zero-length line with round caps for each dot, then the text.
fn contents(sheet: &Sheet, chars: &[char]) -> Vec<u8> {
    let height = sheet.height as i64 * SY as i64;
    let mut s = String::with_capacity(sheet.strikes.len() * 40);
    let scale = format!("0.{:07}", 10_000_000 * 72 / UNIT);
    let width = (DOT * UNIT as f32).round() as i32;
    let _ = writeln!(s, "q {scale} 0 0 -{scale} 0 {} cm /G gs 1 J 0 G {width} w", points(height));
    for k in &sheet.strikes {
        let x = k.x * SX;
        for pin in 0..9 {
            if k.pins >> pin & 1 != 0 {
                let y = (k.y + pin * super::PIN_PITCH) * SY;
                let _ = writeln!(s, "{x} {y} m {x} {y} l S");
            }
        }
    }
    // The characters, invisible (mode 3), each over its cell, the glyph's
    // width the cell's and its height the cell's, baseline at the bottom.
    s.push_str("BT 3 Tr /F 1 Tf\n");
    for t in &sheet.text {
        if let Some(code) = chars.iter().position(|&c| c == t.ch) {
            let (x, y) = (t.x * SX, (t.y + t.h) * SY);
            let _ = writeln!(s, "{} 0 0 -{} {x} {y} Tm <{:02X}> Tj", t.w * SX, t.h * SY, code + 1);
        }
    }
    s.push_str("ET Q\n");
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::printer::escp::Fx800;

    #[test]
    fn a_pdf_holds_the_dots_and_the_text() {
        let mut p = Fx800::new();
        for &b in b"Juku\r\n\xc1\x0cE5104\x0c" {
            p.receive(b, p.free_at());
        }
        p.advance(p.free_at());
        let sheets = p.take_printed();
        assert_eq!(sheets.len(), 2);
        let file = pdf(&sheets);
        assert!(file.starts_with(b"%PDF-1.4\n"));
        assert!(file.ends_with(b"%%EOF\n"));
        let has = |s: &str| file.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(has("/Count 2"));
        assert!(has("/MediaBox [0 0 595.30 841.83]"));
        // The text's font is a standard one, which every reader can find
        // text in. The ToUnicode map: J first, Cyrillic С (C1h) after J, u
        // and k.
        assert!(has("/Subtype /Type1 /BaseFont /Courier"));
        assert!(has("<01> <004A>"));
        assert!(has("<04> <0421>"));
        // The cross-reference table points at each object.
        let start = file.windows(10).rposition(|w| w == b"startxref\n").unwrap() + 10;
        let line = |at: usize| String::from_utf8(file[at..].split(|&b| b == b'\n').next().unwrap().to_vec()).unwrap();
        let xref: usize = line(start).parse().unwrap();
        assert!(file[xref..].starts_with(b"xref\n0 10\n"));
        for i in 1..=9 {
            let at: usize = line(xref + 10 + 20 * i)[..10].parse().unwrap();
            assert!(file[at..].starts_with(format!("{i} 0 obj").as_bytes()), "object {i}");
        }
    }

    #[test]
    fn units() {
        assert_eq!(points(4320), "72.00");
        assert_eq!(points(1), "0.02");
        assert_eq!(ink_text(), "0.800");
    }
}
