//! The pages the Juku has printed (spec §6.10), for the front-ends in Rust: they
//! are taken from the core, kept until the app quits, and written to files.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use juku::Machine;
use juku::printer::{Sheet, export, render};

use crate::strings::localized;

/// How often the pages printed are taken from the core, whether the Printer
/// window is open or not.
const COLLECT_SECONDS: f64 = 0.25;

/// The resolutions of the column's pictures and of PNG export.
const THUMBNAIL_DPI: u32 = 72;
const EXPORT_DPI: u32 = 300;

pub const CANNOT_EXPORT: &str = "The pages could not be saved as “%@”.";

/// A printed sheet, which the app holds once the core has given it up.
pub struct Page {
    pub sheet: Sheet,
    /// Which page it is, for the selection: given in the order printed, and
    /// kept when pages are removed. The number shown is its place among the
    /// pages (`number`), counted again then.
    pub id: usize,
    /// The sheet at THUMBNAIL_DPI: width, height and grey pixels.
    thumbnail: OnceCell<(u32, u32, Vec<u8>)>,
}

impl Page {
    pub fn thumbnail(&self) -> &(u32, u32, Vec<u8>) {
        self.thumbnail.get_or_init(|| render::render(&self.sheet, THUMBNAIL_DPI))
    }

    /// A page's number: its place among the pages, from 1.
    fn number(&self) -> usize {
        PRINTED.with_borrow(|p| p.pages.iter().position(|q| q.id == self.id)).map_or(0, |i| i + 1)
    }

    pub fn title(&self) -> String {
        localized("Page %ld").replace("%ld", &self.number().to_string())
    }
}

/// The pages taken from the core, in the order printed.
struct Printed {
    pages: Vec<Rc<Page>>,
    /// The last page's id.
    last_id: usize,
    collected_at: f64,
}

thread_local! {
    static PRINTED: RefCell<Printed> = const { RefCell::new(Printed { pages: Vec::new(), last_id: 0, collected_at: f64::NEG_INFINITY }) };
}

/// Whether it is time to take the pages printed (`collect`) again, at `now`,
/// host time in seconds.
pub fn due(now: f64) -> bool {
    PRINTED.with_borrow(|p| now - p.collected_at >= COLLECT_SECONDS)
}

/// Takes the pages the core has printed; true if there were any. It must run
/// before a snapshot replaces the printer.
pub fn collect(machine: &mut Machine, now: f64) -> bool {
    let sheets = machine.printer().take_printed();
    let added = !sheets.is_empty();
    PRINTED.with_borrow_mut(|p| {
        p.collected_at = now;

        for sheet in sheets {
            p.last_id += 1;
            p.pages.push(Rc::new(Page { sheet, id: p.last_id, thumbnail: OnceCell::new() }));
        }
    });
    added
}

/// The pages, in the order printed.
pub fn all() -> Vec<Rc<Page>> {
    PRINTED.with_borrow(|p| p.pages.clone())
}

/// Takes the pages with these ids out, the others numbered again in order.
/// Returns the page to show in place of `shown`: when that page goes, the one
/// printed after it, or the last, or None with none left.
pub fn remove(ids: &[usize], shown: Option<usize>) -> Option<usize> {
    PRINTED.with_borrow_mut(|p| {
        p.pages.retain(|page| !ids.contains(&page.id));
        let shown = shown?;
        p.pages.iter().find(|page| page.id >= shown).or(p.pages.last()).map(|page| page.id)
    })
}

/// The file name to offer for `pages`, without an extension.
pub fn export_name(pages: &[Rc<Page>]) -> String {
    if let [page] = pages { page.title() } else { localized("Printout").to_string() }
}

/// Writes `pages` as one PDF; false if it cannot be written.
pub fn write_pdf(pages: &[Rc<Page>], path: &Path) -> bool {
    let sheets: Vec<Sheet> = pages.iter().map(|p| p.sheet.clone()).collect();
    std::fs::write(path, export::pdf(&sheets)).is_ok()
}

/// Writes `pages` as PNG pictures: `path` for one, numbered files for more.
pub fn write_png(pages: &[Rc<Page>], path: &Path) -> bool {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();

    pages.iter().all(|page| {
        let file: PathBuf = if pages.len() > 1 { path.with_file_name(format!("{stem}-{}.png", page.number())) } else { path.to_path_buf() };
        std::fs::write(&file, export::png(&page.sheet, EXPORT_DPI)).is_ok()
    })
}
