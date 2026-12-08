//! Debug information (spec §12.6): the `.dbg` files `juku-asm -g` writes,
//! loaded and indexed by address and by source line.
//!
//! A segment of a program that runs at an address of its own (`at` in the
//! file, an overlay here) counts only while it is in memory: while the
//! first byte of each of its instructions is there, as [`Info::look`]
//! finds. There its lines, data and labels hide the program's own. Where
//! two such are in memory at an address by that, the one with more of its
//! code's bytes there is.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use crate::json::Value;

/// Bytes made by one source line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub addr: u16,
    pub len: u16,
    /// Index into [`Info::files`].
    pub file: usize,
    pub line: u32,
    /// 0, or 1 + the index of the overlay it is in.
    seg: usize,
}

impl Span {
    fn range(&self) -> Range<u16> {
        self.addr..self.addr.saturating_add(self.len)
    }
}

/// A segment that runs at an address of its own.
struct Overlay {
    /// Where its code, constants and data run.
    range: Range<u32>,
    /// Its instructions, as indexes into [`Info::code`], by address.
    code: Vec<usize>,
    data: Vec<Range<u32>>,
    /// The address and byte of each byte of its code, and whether it is
    /// an instruction's first, by which it is in memory.
    bytes: Vec<(u16, u8, bool)>,
    /// In memory, as [`Info::look`] last found, and how many of its code's
    /// bytes were there.
    present: bool,
    score: usize,
}

/// The debug information of the programs loaded, together.
#[derive(Default)]
pub(crate) struct Info {
    /// Source files, absolute.
    pub files: Vec<PathBuf>,
    /// Instructions: the spans of each line that makes code.
    code: Vec<Span>,
    /// For each address, 1 + the index of the code span holding it, or 0:
    /// of the spans in no overlay.
    code_at: Vec<u32>,
    /// For each address, whether a line of data (DB, DW, DS) in no overlay
    /// made it.
    data_at: Vec<bool>,
    overlays: Vec<Overlay>,
    /// The sizes of labelled data: name and bytes.
    sizes: Vec<(String, u16)>,
    /// Labels, by address, each with its overlay as a span has it.
    labels: Vec<(u16, String, usize)>,
    /// The first file's load address and entry.
    load: Option<u16>,
    entry: Option<u16>,
    /// Labels and EQUs, by value, labels first where both have it, each
    /// with its overlay.
    names: Vec<(u16, bool, String, usize)>,
}

/// A path with its `.` and `..` worked out, so that the client's spelling
/// of a file and the debug information's compare equal. Done by hand:
/// `fs::canonicalize` would also follow links, but brought 10 KB of the
/// standard library's formatting and file system code into the app.
pub(crate) fn normal_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            // Above the root is the root.
            Component::ParentDir if out.has_root() => {}
            c => out.push(c),
        }
    }
    out
}

/// Inserts `item` into `list`, kept in the order `key` gives. A sort would
/// bring a generic sorting routine into the app for each kind of list.
fn insert_by<T, K: Ord>(list: &mut Vec<T>, item: T, key: impl Fn(&T) -> K) {
    let k = key(&item);
    let i = list.partition_point(|x| key(x) <= k);
    list.insert(i, item);
}

/// A whole number that fits in 32 bits, not negative.
fn number(v: &Value) -> Option<u32> {
    v.as_i64().and_then(|n| u32::try_from(n).ok())
}

/// A segment's `lines`, `data` and `labels`, as read.
struct Tables {
    /// 0, or 1 + the index its overlay will have.
    seg: usize,
    code: Vec<Span>,
    data: Vec<Range<u32>>,
    /// Value, whether a label, name.
    names: Vec<(u16, bool, String)>,
    sizes: Vec<(String, u16)>,
}

/// The `lines`, `data` and `labels` of `table`, and with `equs` its
/// `equs`, for overlay `seg`: the file's files are `files` of them,
/// counted from `first_file`. None if they are not as the format has them.
fn tables(table: &Value, files: usize, first_file: usize, seg: usize, equs: bool) -> Option<Tables> {
    let mut t = Tables { seg, code: Vec::new(), data: Vec::new(), names: Vec::new(), sizes: Vec::new() };
    // Each row of `lines` is a run of code: address, file, first line,
    // its length, then for each line after it the step in lines and the
    // length.
    for row in table["lines"].as_array() {
        let row: Vec<u32> = row.as_array().iter().map(number).collect::<Option<_>>()?;
        let [addr, f, line, len, rest @ ..] = &row[..] else { return None };
        if *f as usize >= files || rest.len() % 2 != 0 {
            return None;
        }
        let (mut addr, mut line) = (*addr, *line);
        let mut len = *len;
        let mut steps = rest.chunks(2);
        loop {
            if addr + len > 0x10000 {
                return None;
            }
            t.code.push(Span { addr: addr as u16, len: len as u16, file: first_file + *f as usize, line, seg });
            let Some(&[step, next]) = steps.next() else { break };
            addr += len;
            line += step;
            len = next;
        }
    }
    for row in table["data"].as_array() {
        let row: Vec<u32> = row.as_array().iter().map(number).collect::<Option<_>>()?;
        let [addr, len] = row[..] else { return None };
        t.data.push(addr..(addr + len).min(0x10000));
    }
    let keys: &[(&str, bool)] = if equs { &[("labels", true), ("equs", false)] } else { &[("labels", true)] };
    for &(key, label) in keys {
        for row in table[key].as_array() {
            let (name, rest) = match row.as_array() {
                [name, rest @ ..] if !rest.is_empty() && rest.len() <= 2 => (name.as_str()?, rest),
                _ => return None,
            };
            let value = number(&rest[0])?;
            t.names.push((value as u16, label, name.to_string()));
            if let Some(size) = rest.get(1).and_then(number) {
                t.sizes.push((name.to_string(), size as u16));
            }
        }
    }
    Some(t)
}

impl Info {
    /// Adds the `.dbg` file at `path`.
    pub(crate) fn load(&mut self, path: &Path) -> Result<(), String> {
        let shown = path.to_string_lossy().into_owned();
        let text = std::fs::read_to_string(path).map_err(|_| shown.clone() + " could not be read")?;
        self.load_text(&text, path.parent().unwrap_or(Path::new(".")), &shown)
    }

    /// Adds debug information given as its text: `folder` is where its
    /// paths start from, `shown` names it in errors. With an overlay, the
    /// image the file names is read for its instructions' first bytes.
    pub(crate) fn load_text(&mut self, text: &str, folder: &Path, shown: &str) -> Result<(), String> {
        let shown = shown.to_string();
        let file = Value::parse(text).map_err(|e| shown.clone() + ": " + &e)?;
        let bad = || shown.clone() + " is not debug information of this version";
        if file["version"].as_i64() != Some(3) {
            return Err(bad());
        }
        // Everything is read before anything is added, so a bad file adds
        // nothing.
        let mut files = Vec::new();
        for f in file["files"].as_array() {
            files.push(normal_path(&folder.join(f.as_str().ok_or_else(bad)?)));
        }
        let first_file = self.files.len();
        let mut all = vec![tables(&file, files.len(), first_file, 0, true).ok_or_else(bad)?];
        let mut overlays = Vec::new();
        let mut image: Option<Vec<u8>> = None;
        for s in file["segments"].as_array() {
            let field = |key: &str| number(&s[key]).filter(|&v| v <= 0x10000).ok_or_else(bad);
            let (start, load, size) = (field("start")?, field("load")?, field("size")?);
            if start + size > 0x10000 || load + size > 0x10000 {
                return Err(bad());
            }
            // A moved segment is where it was assembled, as the program's
            // own is.
            let at = match s["kind"].as_str() {
                Some("at") => true,
                Some("reloc" | "reloc page") => false,
                _ => return Err(bad()),
            };
            let seg = if at { self.overlays.len() + overlays.len() + 1 } else { 0 };
            let t = tables(s, files.len(), first_file, seg, false).ok_or_else(bad)?;
            if at {
                if image.is_none() {
                    let path = folder.join(file["image"].as_str().ok_or_else(bad)?);
                    let named = path.to_string_lossy().into_owned();
                    image = Some(std::fs::read(&path).map_err(|_| named + " could not be read")?);
                }
                let bytes = image.as_deref().unwrap_or_default();
                let image_load = number(&file["load"]).ok_or_else(bad)?;
                // Its code's bytes, from where they are in the image.
                let mut code = Vec::new();
                for span in &t.code {
                    let at = (span.addr as u32 + load).checked_sub(start + image_load).ok_or_else(bad)? as usize;
                    let found = bytes.get(at..at + span.len as usize).ok_or_else(bad)?;
                    for (i, &b) in found.iter().enumerate() {
                        code.push((span.addr + i as u16, b, i == 0));
                    }
                }
                let range = start..start + size;
                overlays.push(Overlay { range, code: Vec::new(), data: Vec::new(), bytes: code, present: false, score: 0 });
            }
            all.push(t);
        }

        self.files.extend(files);
        let address = |key: &str| file[key].as_i64().and_then(|v| u16::try_from(v).ok());
        self.load = self.load.or(address("load"));
        self.entry = self.entry.or(address("entry"));
        if self.code_at.is_empty() {
            self.code_at = vec![0; 0x10000];
            self.data_at = vec![false; 0x10000];
        }
        self.overlays.extend(overlays);
        for t in all {
            for range in t.data {
                match t.seg {
                    0 => self.data_at[range.start as usize..range.end as usize].fill(true),
                    seg => self.overlays[seg - 1].data.push(range),
                }
            }
            self.sizes.extend(t.sizes);
            for s in t.code {
                self.code.push(s);
                let i = self.code.len() - 1;
                match t.seg {
                    0 => {
                        for a in s.range() {
                            self.code_at[a as usize] = self.code.len() as u32;
                        }
                    }
                    seg => insert_by(&mut self.overlays[seg - 1].code, i, |&i| self.code[i].addr),
                }
            }
            for n in t.names {
                if n.1 {
                    insert_by(&mut self.labels, (n.0, n.2.clone(), t.seg), |l| l.0);
                }
                // Labels before EQUs of the same value.
                insert_by(&mut self.names, (n.0, n.1, n.2, t.seg), |n| (n.0, !n.1));
            }
        }
        Ok(())
    }

    /// Finds which overlays are in memory, `peek` reading it: those whose
    /// instructions' first bytes are all there, which the program does not
    /// change as it may an operand. One with no instructions never is.
    pub(crate) fn look(&mut self, peek: impl Fn(u16) -> u8) {
        for o in &mut self.overlays {
            o.present = !o.bytes.is_empty() && o.bytes.iter().all(|&(a, b, first)| !first || peek(a) == b);
            o.score = o.bytes.iter().filter(|&&(a, b, _)| peek(a) == b).count();
        }
    }

    /// The overlay in memory that `addr` is in, as 1 + its index: of two,
    /// the one with more of its code there, or the first.
    fn owner(&self, addr: u16) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for (i, o) in self.overlays.iter().enumerate() {
            if o.present && o.range.contains(&(addr as u32)) && best.is_none_or(|b| o.score > b.1) {
                best = Some((i + 1, o.score));
            }
        }
        best.map(|b| b.0)
    }

    /// What is in overlay `seg` (0 for none) counts at `addr`: the overlay
    /// is in memory and the one there, or with none, no overlay in memory
    /// is there. An overlay's BSS is not in its range: there it is in
    /// memory.
    fn counts(&self, seg: usize, addr: u16) -> bool {
        match seg {
            0 => self.owner(addr).is_none(),
            seg => {
                let o = &self.overlays[seg - 1];
                o.present && (!o.range.contains(&(addr as u32)) || self.owner(addr) == Some(seg))
            }
        }
    }

    fn span_at(&self, addr: u16) -> Option<&Span> {
        if let Some(seg) = self.owner(addr) {
            let code = &self.overlays[seg - 1].code;
            let i = code.partition_point(|&i| self.code[i].addr <= addr).checked_sub(1)?;
            return Some(&self.code[code[i]]).filter(|s| s.range().contains(&addr));
        }
        let i = *self.code_at.get(addr as usize)?;
        (i > 0).then(|| &self.code[i as usize - 1])
    }

    /// The source file and line whose code holds `addr`.
    pub(crate) fn source_line(&self, addr: u16) -> Option<(&Path, u32)> {
        self.span_at(addr).map(|s| (self.files[s.file].as_path(), s.line))
    }

    /// A line's instruction starts at `addr`.
    pub(crate) fn line_start(&self, addr: u16) -> bool {
        self.span_at(addr).is_some_and(|s| s.addr == addr)
    }

    /// The code at `addr` is line `line` of `file`'s: a breakpoint on that
    /// line is there, and not another overlay's at the same address.
    pub(crate) fn on_line(&self, addr: u16, file: &Path, line: u32) -> bool {
        self.source_line(addr) == Some((file, line))
    }

    /// A line of data made `addr`.
    pub(crate) fn data(&self, addr: u16) -> bool {
        match self.owner(addr) {
            Some(seg) => self.overlays[seg - 1].data.iter().any(|r| r.contains(&(addr as u32))),
            None => self.data_at.get(addr as usize).copied().unwrap_or(false),
        }
    }

    /// The code of the line holding `addr`, all of it: a line in a `REPT`
    /// block has a span for each time round.
    pub(crate) fn line_ranges(&self, addr: u16) -> Vec<Range<u16>> {
        let Some(&at) = self.span_at(addr) else {
            return Vec::new();
        };
        self.code.iter().filter(|s| s.file == at.file && s.line == at.line && s.seg == at.seg).map(Span::range).collect()
    }

    /// Where a breakpoint on `line` of `file` goes: the line itself if it
    /// makes code, else the next one in the file that does. The line found
    /// and the address of each of its spans, in memory or not.
    pub(crate) fn breakpoint(&self, file: &Path, line: u32) -> Option<(u32, Vec<u16>)> {
        let found = self
            .code
            .iter()
            .filter(|s| self.files[s.file] == file && s.line >= line)
            .map(|s| s.line)
            .min()?;
        let addrs = self.code.iter().filter(|s| self.files[s.file] == file && s.line == found).map(|s| s.addr).collect();
        Some((found, addrs))
    }

    /// The label at `addr`.
    pub(crate) fn label(&self, addr: u16) -> Option<&str> {
        let i = self.labels.partition_point(|l| l.0 < addr);
        self.labels[i..].iter().take_while(|l| l.0 == addr).find(|l| self.counts(l.2, addr)).map(|l| l.1.as_str())
    }

    /// `addr` as a label and an offset (`DRAW.LOOP+3`), for an address in a
    /// program's code or data.
    pub(crate) fn place_name(&self, addr: u16) -> Option<String> {
        if self.span_at(addr).is_none() && !self.data(addr) {
            return None;
        }
        let seg = self.owner(addr).unwrap_or(0);
        let i = self.labels.partition_point(|l| l.0 <= addr);
        let (at, name, _) = self.labels[..i].iter().rev().find(|l| l.2 == seg)?;
        Some(match addr - at {
            0 => name.clone(),
            n => name.clone() + "+" + &crate::text::dec(n as i64),
        })
    }

    /// A name for the value `v`: a label, or with `any`, an EQU too.
    pub(crate) fn name(&self, v: u16, any: bool) -> Option<&str> {
        let i = self.names.partition_point(|n| n.0 < v);
        self.names[i..]
            .iter()
            .take_while(|n| n.0 == v)
            .find(|n| (n.1 || any) && (!n.1 || self.counts(n.3, v)))
            .map(|n| n.2.as_str())
    }

    /// The value of the symbol `name`, in memory or not. Names are
    /// case-sensitive, but one typed in another case is found too, when it
    /// matches one name only: `PRINT` for `print`, `CONCH` for `conch`. Two
    /// or more are an error.
    pub(crate) fn value(&self, name: &str) -> Result<Option<u16>, String> {
        if let Some(n) = self.names.iter().find(|n| n.2 == name) {
            return Ok(Some(n.0));
        }
        let mut like: Vec<&(u16, bool, String, usize)> = Vec::new();
        for n in self.names.iter().filter(|n| n.2.eq_ignore_ascii_case(name)) {
            if !like.iter().any(|l| l.2 == n.2) {
                like.push(n);
            }
        }
        match like[..] {
            [] => Ok(None),
            [n] => Ok(Some(n.0)),
            _ => {
                let names: Vec<&str> = like.iter().map(|n| n.2.as_str()).collect();
                Err("“".to_string() + name + "” could be " + &names.join(" or "))
            }
        }
    }

    /// Whether any program loaded has labels.
    pub(crate) fn has_labels(&self) -> bool {
        !self.labels.is_empty()
    }

    /// The labels that count where they are, by address.
    pub(crate) fn labels(&self) -> impl Iterator<Item = (u16, &str)> {
        self.labels.iter().filter(|l| self.counts(l.2, l.0)).map(|l| (l.0, l.1.as_str()))
    }

    /// The bytes the line of data at the label `name` makes: a variable's
    /// size.
    pub(crate) fn size(&self, name: &str) -> Option<u16> {
        self.sizes.iter().find(|s| s.0 == name).map(|s| s.1)
    }

    /// The load address of the first program loaded.
    pub(crate) fn load_address(&self) -> Option<u16> {
        self.load
    }

    /// The entry of the first program loaded.
    pub(crate) fn entry(&self) -> Option<u16> {
        self.entry
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.names.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("juku-dap-info-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    const DBG: &str = r#"{
      "version": 3, "image": "p.bin", "load": 256, "size": 9, "entry": 256,
      "files": ["p.asm"],
      "lines": [[256, 0, 4, 3, 2, 1, 3, 1, 0, 1]],
      "data": [[262, 3]],
      "labels": [["MAIN", 256], ["MAIN.LOOP", 259], ["MSG", 262, 3]],
      "equs": [["TTO", 65497], ["FIVE", 259]]
    }"#;

    #[test]
    fn lookups() {
        write("p.asm", "");
        let path = write("p.dbg", DBG);
        let mut info = Info::default();
        info.load(&path).unwrap();
        let asm = normal_path(&path.with_file_name("p.asm"));
        assert_eq!(info.source_line(0x0101), Some((asm.as_path(), 4)));
        assert!(info.line_start(0x0100) && !info.line_start(0x0101));
        assert!(info.data(0x0107) && !info.data(0x0103));
        // A REPT line: two spans.
        assert_eq!(info.line_ranges(0x0104), vec![0x0104..0x0105, 0x0105..0x0106]);
        // Line 5 makes no code: the breakpoint moves to line 6.
        assert_eq!(info.breakpoint(&asm, 5), Some((6, vec![0x0103])));
        assert_eq!(info.breakpoint(&asm, 9), Some((9, vec![0x0104, 0x0105])));
        assert_eq!(info.breakpoint(&asm, 13), None);
        assert_eq!(info.place_name(0x0105), Some("MAIN.LOOP+2".to_string()));
        assert_eq!(info.place_name(0x0108), Some("MSG+2".to_string()));
        assert_eq!(info.place_name(0x0200), None);
        assert_eq!(info.label(0x0103), Some("MAIN.LOOP"));
        assert_eq!((info.size("MSG"), info.size("MAIN")), (Some(3), None));
        assert_eq!(info.name(0x0103, true), Some("MAIN.LOOP"), "a label before an EQU");
        assert_eq!(info.name(0xFFD9, false), None);
        assert_eq!(info.name(0xFFD9, true), Some("TTO"));
    }

    /// Names are case-sensitive; one in another case is found if it is the
    /// only one that matches.
    #[test]
    fn names_in_any_case() {
        let path = write(
            "case.dbg",
            r#"{"version": 3, "labels": [["count", 256], ["main.loop", 259]], "equs": [["COUNT", 3], ["TTO", 65497]]}"#,
        );
        let mut info = Info::default();
        info.load(&path).unwrap();
        assert_eq!(info.value("count"), Ok(Some(256)));
        assert_eq!(info.value("COUNT"), Ok(Some(3)));
        assert!(info.value("Count").is_err(), "count or COUNT");
        assert_eq!(info.value("MAIN.LOOP"), Ok(Some(259)));
        assert_eq!(info.value("tto"), Ok(Some(65497)));
        assert_eq!(info.value("nosuch"), Ok(None));
    }

    /// Two overlays at 8000h, after the program's own code at 0100h: each
    /// counts while its instructions are in memory.
    const OVERLAYS: &str = r#"{
      "version": 3, "image": "ov.bin", "load": 256, "size": 7, "entry": 256,
      "files": ["ov.asm"],
      "lines": [[256, 0, 2, 3]],
      "data": [],
      "labels": [["main", 256]],
      "equs": [["TOP", 32768]],
      "segments": [
        {"name": "a", "kind": "at", "start": 32768, "load": 259, "size": 2,
         "lines": [[32768, 0, 5, 1, 1, 1]], "data": [], "labels": [["a.go", 32768]]},
        {"name": "b", "kind": "at", "start": 32768, "load": 261, "size": 2,
         "lines": [[32768, 0, 9, 1, 1, 1]], "data": [], "labels": [["b.go", 32768], ["b.end", 32769]]}
      ]
    }"#;

    #[test]
    fn overlays() {
        // jmp 8000h; a: xra a, ret; b: inr a, ret.
        std::fs::write(write("ov.bin", ""), [0xC3, 0x00, 0x80, 0xAF, 0xC9, 0x3C, 0xC9]).unwrap();
        let mut info = Info::default();
        info.load(&write("ov.dbg", OVERLAYS)).unwrap();
        let asm = normal_path(&write("ov.asm", ""));
        let mut memory = [0u8; 0x10000];
        memory[0x100..0x103].copy_from_slice(&[0xC3, 0x00, 0x80]);

        // Neither copied yet: the address is the bytes there.
        info.look(|a| memory[a as usize]);
        assert_eq!(info.source_line(0x8000), None);
        assert_eq!((info.label(0x8000), info.place_name(0x8001)), (None, None));
        assert_eq!(info.name(0x8000, true), Some("TOP"));
        assert_eq!(info.labels().map(|l| l.1).collect::<Vec<_>>(), ["main"]);
        assert_eq!(info.value("b.go"), Ok(Some(0x8000)), "a name is known in memory or not");
        assert_eq!(info.breakpoint(&asm, 9), Some((9, vec![0x8000])));
        assert!(!info.on_line(0x8000, &asm, 9));

        memory[0x8000..0x8002].copy_from_slice(&[0xAF, 0xC9]);
        info.look(|a| memory[a as usize]);
        assert_eq!(info.source_line(0x8001), Some((asm.as_path(), 6)));
        assert_eq!(info.label(0x8000), Some("a.go"));
        assert_eq!(info.name(0x8001, false), None, "b.end is b's");
        assert_eq!(info.line_ranges(0x8000), vec![0x8000..0x8001]);
        assert!(info.on_line(0x8000, &asm, 5) && !info.on_line(0x8000, &asm, 9));
        assert_eq!(info.labels().map(|l| l.1).collect::<Vec<_>>(), ["main", "a.go"]);

        memory[0x8000..0x8002].copy_from_slice(&[0x3C, 0xC9]);
        info.look(|a| memory[a as usize]);
        assert_eq!(info.source_line(0x8000), Some((asm.as_path(), 9)));
        assert_eq!(info.place_name(0x8001), Some("b.end".to_string()));
        assert!(info.on_line(0x8000, &asm, 9) && info.line_start(0x8001));
        assert_eq!(info.source_line(0x0100), Some((asm.as_path(), 2)), "the program's own");
    }

    #[test]
    fn paths() {
        assert_eq!(normal_path(Path::new("/a/b/./../c/d.asm")), Path::new("/a/c/d.asm"));
        assert_eq!(normal_path(Path::new("/a/../../b")), Path::new("/b"));
        assert_eq!(normal_path(Path::new("a/../../b")), Path::new("../b"));
    }

    #[test]
    fn refused() {
        let mut info = Info::default();
        assert!(info.load(&write("v2.dbg", r#"{"version": 2}"#)).is_err());
        assert!(info.load(&write("bad.dbg", r#"{"version": 3, "files": ["a"], "lines": [[1, 5, 3, 2]]}"#)).is_err());
        assert!(info.load(&write("odd.dbg", r#"{"version": 3, "files": ["a"], "lines": [[1, 0, 3, 2, 1]]}"#)).is_err());
        assert!(info.load(&write("big.dbg", r#"{"version": 3, "files": ["a"], "lines": [[65535, 0, 3, 2]]}"#)).is_err());
        assert!(info.load(&write("sym.dbg", r#"{"version": 3, "labels": [["A"]]}"#)).is_err());
        let segment = |kind: &str, image: &str| {
            r#"{"version": 3, "image": ""#.to_string()
                + image
                + r#"", "load": 256, "files": ["a"], "segments": [{"name": "s", "kind": ""#
                + kind
                + r#"", "start": 32768, "load": 256, "size": 1, "lines": [[32768, 0, 1, 1]]}]}"#
        };
        write("one.bin", "\u{c9}");
        assert!(info.load(&write("kind.dbg", &segment("over", "one.bin"))).is_err());
        assert!(info.load(&write("noimage.dbg", &segment("at", "none.bin"))).is_err());
        assert!(info.load(&write("seg.dbg", &segment("reloc", "none.bin"))).is_ok(), "a moved segment needs no image");
        info = Info::default();
        assert!(info.load(Path::new("/nonexistent/x.dbg")).is_err());
        assert!(info.is_empty());
    }
}
