//! What the host says of a snapshot in its `meta` section (spec §6.8): the
//! app that saved it, and the names of the files it came from. The section
//! is UTF-8 lines of `key=value`, readable on any platform. It holds no
//! paths: they are of no use on another computer, and tell more about the
//! user than a shared file should.

/// The disk drives a snapshot names the disks of.
pub const DRIVES: usize = 2;

/// The section's values; None for what it does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meta<'a> {
    /// The app's name and version.
    pub app: Option<&'a str>,
    /// When it was saved: UTC, ISO 8601.
    pub saved: Option<&'a str>,
    /// A bundled system ROM's name, or the ROM file's name.
    pub rom: Option<&'a str>,
    /// The expansion ROM file's name.
    pub expansion: Option<&'a str>,
    /// The disks' names, by drive.
    pub disks: [Option<&'a str>; DRIVES],
}

/// The characters that end a line in a text; in a value they become spaces.
fn is_newline(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

impl<'a> Meta<'a> {
    /// The section's bytes, its lines in the keys' order.
    pub fn section(&self) -> Vec<u8> {
        let [disk0, disk1] = self.disks;
        let lines =
            [("app", self.app), ("disk0", disk0), ("disk1", disk1), ("expansion", self.expansion), ("rom", self.rom), ("saved", self.saved)];
        let mut text = String::new();

        for (key, value) in lines {
            if let Some(value) = value {
                text.push_str(key);
                text.push('=');
                text.extend(value.chars().map(|c| if is_newline(c) { ' ' } else { c }));
                text.push('\n');
            }
        }

        text.into_bytes()
    }

    /// Reads a section. Lines with another key, no `=` or a value that is
    /// not UTF-8 are skipped.
    pub fn parse(section: &'a [u8]) -> Meta<'a> {
        let mut meta = Meta::default();

        for line in section.split(|&b| b == b'\n') {
            let Some(at) = line.iter().position(|&b| b == b'=') else { continue };
            let Ok(value) = str::from_utf8(&line[at + 1..]) else { continue };
            let field = match &line[..at] {
                b"app" => &mut meta.app,
                b"saved" => &mut meta.saved,
                b"rom" => &mut meta.rom,
                b"expansion" => &mut meta.expansion,
                b"disk0" => &mut meta.disks[0],
                b"disk1" => &mut meta.disks[1],
                _ => continue,
            };
            *field = Some(value);
        }

        meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_reads_back() {
        let meta = Meta {
            app: Some("Juku 1.2.3"),
            saved: Some("2026-01-31T12:00:00Z"),
            rom: Some("ekta37"),
            expansion: None,
            disks: [None, Some("mäng=1.juk")],
        };
        let section = meta.section();
        assert_eq!(str::from_utf8(&section).unwrap(), "app=Juku 1.2.3\ndisk1=mäng=1.juk\nrom=ekta37\nsaved=2026-01-31T12:00:00Z\n");
        assert_eq!(Meta::parse(&section), meta);
        assert_eq!(Meta::parse(b""), Meta::default());
    }

    #[test]
    fn a_value_stays_on_its_line() {
        let section = Meta { rom: Some("a\nsaved=b\r\u{2028}c"), ..Meta::default() }.section();
        assert_eq!(Meta::parse(&section), Meta { rom: Some("a saved=b  c"), ..Meta::default() });
    }

    #[test]
    fn unknown_lines_are_skipped() {
        let meta = Meta::parse(b"disk2=x\nno value\nrom=\xFF\napp=\ndisk0=a");
        assert_eq!(meta, Meta { app: Some(""), disks: [Some("a"), None], ..Meta::default() });
    }
}
