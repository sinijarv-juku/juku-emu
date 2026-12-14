//! View → Printer (spec §6.10, §11.3), the counterpart of the Mac's
//! PrinterWindow.m: the sheet in the emulated Epson FX-800 coming out of it
//! as it is printed, with the head over the line, and on the right the
//! pages printed, which can be opened, exported as PDF or PNG, and removed.
//! The printing itself, and the pictures and files, are the core's
//! (`juku::printer`).
//!
//! The printer is the core's picture (`juku::printer::drawing`), replayed in
//! two layers with the keyboard's replayer (keyboard_picture.rs); the
//! sheet's picture goes between them, drawn by the core as it is printed.
//! Like the Keyboard window, the window never takes the keyboard
//! (tool_window.rs), so it has no controls: the column of pages and the
//! buttons under it are drawn and hit-tested by the window. A page clicked
//! in the column is shown large in the printer's place, with a bar of its
//! own buttons above it; the printer, at the top of the column, brings the
//! printer back.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use juku::Machine;
use juku::keyboard::drawing::draw_into;
use juku::printer::drawing::{self, BEHIND, FRONT, Scene, WIDTH};
use juku::printer::{Sheet, export, render};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_FILL_MODE_ALTERNATE, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_ROUNDED_RECT, ID2D1Bitmap, ID2D1DeviceContext,
    D2D1_ELLIPSE, ID2D1Geometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, ClientToScreen, EndPaint, GetMonitorInfoW, GetSysColor, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    PAINTSTRUCT, SYS_COLOR_INDEX, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::disks::Alert;
use crate::emu_window;
use crate::file_dialogs::{self, Filter};
use crate::keyboard_picture::{Graphics, Surface, color, rect, replay};
use crate::settings::{self, PRINTER_NEWEST_FIRST, SECTION_PRINTER_WINDOW};
use crate::strings::localized;
use crate::theme;
use crate::tool_window;

const CLASS_NAME: PCWSTR = w!("JukuPrinter");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_NOACTIVATE;

// Sizes in DIPs, as the Mac's in points: the column of pages on the right,
// its pictures and their gaps, its buttons, and the smallest window.
const SIDEBAR: f32 = 210.0;
const THUMB_HEIGHT: f32 = 150.0;
const THUMB_GAP: f32 = 14.0;
const LABEL: f32 = 18.0;
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
const MIN_CLIENT: (f32, f32) = (300.0 + SIDEBAR + 1.0, 400.0);
/// The strip along the column's right edge where its scroll bar takes the
/// mouse, wider than the bar.
const BAR_STRIP: f32 = 14.0;
/// The printer at the top of the column, its picture's height, and the row
/// under it with the pages' order.
const PRINTER_TILE: f32 = 64.0;
const ORDER_ROW: f32 = 22.0;
const ORDER_WIDTH: f32 = 120.0;
/// The bar above a page shown, its buttons, and the grey round the page.
const TOOLBAR: f32 = 44.0;
const TOOL_HEIGHT: f32 = 28.0;
const TOOL_GAP: f32 = 6.0;
const PAGE_MARGIN: f32 = 16.0;
const PAGE_BACKGROUND: u32 = 0x4D4D4DFF;
/// A page shown is zoomed from a quarter of its real size to six times it.
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 6.0;

/// How often the pages printed are taken from the core, whether the window
/// is open or not.
const COLLECT_SECONDS: f64 = 0.25;

/// The most frames a second the window draws, every few of the display's
/// refreshes, evenly. The head crosses the sheet at 20 inches a second, a
/// third of an inch in a 60th of a second, so it moves in jumps at lower
/// rates. The graphics driver may limit the frames a second a program
/// presents, below the display's rate (NVIDIA's Max Frame Rate, for one),
/// and presenting more often then makes each `Present` (or an
/// `ID2D1HwndRenderTarget`'s `EndDraw`) wait for the limit, up to 7 ms,
/// holding up the main loop and the machine with it. So when presenting
/// waits (`WAITED`) three times running, the window draws a refresh less
/// often (`PrinterWindow::slower`): with a limit of 120 on a 240 Hz
/// display, every third refresh, 80 frames a second.
const FRAME_RATE: f64 = 120.0;

/// A present that took longer than this, in seconds, waited for the
/// driver; one that does not wait takes about 0.1 ms.
const WAITED: f64 = 0.001;

/// The pictures' resolutions: the column's, a page shown's (round dots up
/// to about 2× on a 96-DPI screen) and PNG export's.
const THUMBNAIL_DPI: u32 = 72;
const VIEWER_DPI: u32 = 200;
const EXPORT_DPI: u32 = 300;

const PDF: Filter = Filter { name: "PDF", spec: "*.pdf" };
const PNG: Filter = Filter { name: "PNG, 300 dpi", spec: "*.png" };
const CANNOT_EXPORT: &str = "The pages could not be saved as “%@”.";

/// A printed sheet, which the app holds once the core has given it up.
struct Page {
    sheet: Sheet,
    /// Which page it is, for the selection and the thumbnails: given in the
    /// order printed, and kept when pages are removed. The number shown is
    /// its place among the pages (`number`), counted again then.
    id: usize,
    /// The sheet at THUMBNAIL_DPI: width, height and grey pixels.
    thumbnail: OnceCell<(u32, u32, Vec<u8>)>,
}

impl Page {
    fn thumbnail(&self) -> &(u32, u32, Vec<u8>) {
        self.thumbnail.get_or_init(|| render::render(&self.sheet, THUMBNAIL_DPI))
    }
}

fn page_title(number: usize) -> String {
    localized("Page %ld").replace("%ld", &number.to_string())
}

/// A page's number: its place among the pages, from 1.
fn number(page: &Page) -> usize {
    PRINTED.with_borrow(|p| p.pages.iter().position(|q| q.id == page.id)).map_or(0, |i| i + 1)
}

/// The pages taken from the core, in the order printed.
struct Printed {
    pages: Vec<Rc<Page>>,
    /// The last page's id.
    last_id: usize,
    collected_at: f64,
}

/// The sheet in the printer as the window shows it (`juku_printer_state`
/// on the Mac): its size in the sheet's units, 1/1440" across and 1/432"
/// down; the head is `PrinterWindow::shown`.
#[derive(Clone, Copy, Default)]
struct State {
    /// Changes when a new sheet goes in.
    sheet: u32,
    strikes: usize,
    width: i32,
    height: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Button {
    /// The pages' order, over the column.
    Order,
    Eject,
    Remove,
    Export,
    // The bar above a page shown.
    Previous,
    Next,
    ZoomOut,
    ZoomIn,
    FitPage,
    FitWidth,
}

/// What the zoom of a page shown follows as the window is sized.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
    /// Zoomed by hand.
    None,
}

/// A page shown in the printer's place.
struct PageView {
    page: Rc<Page>,
    /// The page at VIEWER_DPI: width, height and grey pixels.
    image: (u32, u32, Vec<u8>),
    bitmap: Option<ID2D1Bitmap>,
    /// Pixels to a pixel of the image, and the image's top left corner in
    /// the client area.
    zoom: f32,
    origin: (f32, f32),
    fit: Fit,
}

/// What a click or the page menu asks for, done once the window's state is
/// let go.
enum Action {
    Order,
    Eject,
    Remove,
    Export,
}

/// Where the window's parts are, in pixels of the client area: the
/// printer, the line beside it, the top of the column, which stays in
/// place (the printer's tile and the pages' order), the pages under it,
/// which scroll, and the buttons under them.
struct Layout {
    printer: D2D_RECT_F,
    separator: D2D_RECT_F,
    header: D2D_RECT_F,
    order: D2D_RECT_F,
    list: D2D_RECT_F,
    buttons: [(Button, D2D_RECT_F); 3],
}

struct PrinterWindow {
    hwnd: HWND,
    graphics: Graphics,
    surface: Option<Surface>,
    /// The draws' pace (FRAME_RATE): the display's refresh period, from the
    /// emulator window's ticks, and when the window was last drawn. A draw
    /// asked for sooner, or when the surface cannot take a frame, waits for
    /// a later tick (`waiting`), except the one after the window is sized
    /// (`sized`), which comes at once. `slower` is the refreshes added
    /// between draws after `Present` waited three times running
    /// (`waited`): the swap chain takes frames still more slowly.
    refresh: f64,
    drawn_at: f64,
    waiting: bool,
    sized: bool,
    slower: u32,
    waited: u32,
    state: State,
    /// The sheet the picture is of, and its strikes drawn into it.
    sheet: Option<u32>,
    drawn: usize,
    /// The sheet's picture at the screen's resolution: grey pixels, 255
    /// the paper, and the rows not yet copied into its bitmap.
    dpi: u32,
    size: (usize, usize),
    pixels: Vec<u8>,
    dirty: Option<(usize, usize)>,
    bitmap: Option<ID2D1Bitmap>,
    /// Where the head is drawn, in the sheet's units.
    shown: (i32, i32),
    /// The printer's picture, drawn into again at each draw.
    picture: Vec<u8>,
    /// The picture's back layer as a bitmap of the target, and the size in
    /// pixels it was drawn for: it changes only with the view's size, and
    /// replaying it, the paper separator's ribs with their gradients, takes
    /// longer than the rest of a draw.
    behind: Option<((u32, u32), ID2D1Bitmap)>,
    /// The pages selected, by their ids, and the one last clicked,
    /// where a Shift-click's range starts.
    selected: Vec<usize>,
    anchor: Option<usize>,
    /// The page shown in the printer's place, or None for the printer, and
    /// a drag that moves it: where it began, and the page's origin then.
    viewing: Option<PageView>,
    pan: Option<(POINT, (f32, f32))>,
    /// The fit and the zoom of the page last shown, which the next one
    /// shown takes, as the Mac's viewer keeps its magnification.
    last_view: (Fit, f32),
    /// How far the column of pages is scrolled, in pixels; whether the
    /// pointer is over its bar, and a drag of the bar: the pointer's y
    /// where it began, and the scroll then.
    scroll: f32,
    bar_hover: bool,
    bar_drag: Option<(f32, f32)>,
    hover: Option<Button>,
    pressed: Option<Button>,
    tracking: bool,
    /// The pages' pictures as bitmaps of the render target, by id.
    thumbnails: Vec<(usize, ID2D1Bitmap)>,
}

thread_local! {
    static PRINTED: RefCell<Printed> = const { RefCell::new(Printed { pages: Vec::new(), last_id: 0, collected_at: f64::NEG_INFINITY }) };
    static WINDOW: RefCell<Option<PrinterWindow>> = const { RefCell::new(None) };
}

fn with_window<R>(f: impl FnOnce(&mut PrinterWindow) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f)))
}

fn hwnd() -> Option<HWND> {
    WINDOW.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| w.hwnd)))
}

fn scale(dips: f32, dpi: u32) -> f32 {
    dips * dpi as f32 / 96.0
}

/// Whether the window is shown, for the View menu's tick.
pub fn visible() -> bool {
    hwnd().is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
}

/// Shows the window, creating it the first time, or closes it if it is
/// shown.
pub fn toggle(owner: HWND) {
    let hwnd = match hwnd() {
        Some(hwnd) if unsafe { IsWindowVisible(hwnd) }.as_bool() => {
            close(hwnd);
            return;
        }
        Some(hwnd) => hwnd,
        None => match create(owner) {
            Some(hwnd) => hwnd,
            None => return,
        },
    };

    emu_window::with_emu(|emu| {
        collect(emu.machine());
        with_window(|w| w.poll(emu.machine()));
    });
    tool_window::show(hwnd);
}

/// Takes the pages the core has printed, a few times a second, and follows
/// the printer while the window is shown. Called on each tick of the
/// emulator window, with its machine and the display's refresh period.
pub fn follow(machine: &mut Machine, refresh: f64) {
    let now = emu_window::now();

    if PRINTED.with_borrow(|p| now - p.collected_at >= COLLECT_SECONDS) {
        collect(machine);
    }

    with_window(|w| {
        w.refresh = refresh;

        if unsafe { IsWindowVisible(w.hwnd) }.as_bool() {
            w.poll(machine);
        }
    });
}

/// Takes the pages the core has printed. It must run before a snapshot
/// replaces the printer.
pub fn collect(machine: &mut Machine) {
    let sheets = machine.printer().take_printed();
    let added = !sheets.is_empty();
    PRINTED.with_borrow_mut(|p| {
        p.collected_at = emu_window::now();

        for sheet in sheets {
            p.last_id += 1;
            p.pages.push(Rc::new(Page { sheet, id: p.last_id, thumbnail: OnceCell::new() }));
        }
    });

    // The column scrolls to the newest page, at its end or its top.
    if added {
        with_window(|w| {
            w.scroll = if settings::bool_setting(PRINTER_NEWEST_FIRST, false) { 0.0 } else { w.max_scroll() };
            w.invalidate();
        });
    }
}

/// After a snapshot is opened: the sheet in the printer is another, and is
/// drawn again.
pub fn machine_restored() {
    with_window(|w| w.sheet = None);
}

fn create(owner: HWND) -> Option<HWND> {
    let instance = unsafe { GetModuleHandleW(None) }.ok()?;
    let graphics = Graphics::new().map_err(|e| crate::log!("Direct2D for the Printer window: {e}")).ok()?;

    let hwnd = unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: emu_window::icon(instance.into(), SM_CXICON, SM_CYICON),
            hIconSm: emu_window::icon(instance.into(), SM_CXSMICON, SM_CYSMICON),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&class);

        CreateWindowExW(
            EX_STYLE,
            CLASS_NAME,
            &HSTRING::from(localized("Printer")),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()?;

    theme::apply(hwnd);

    let window = PrinterWindow {
        hwnd,
        graphics,
        surface: None,
        refresh: 0.0,
        drawn_at: f64::NEG_INFINITY,
        waiting: false,
        sized: false,
        slower: 0,
        waited: 0,
        state: State::default(),
        sheet: None,
        drawn: 0,
        dpi: 0,
        size: (0, 0),
        pixels: Vec::new(),
        dirty: None,
        bitmap: None,
        shown: (0, 0),
        picture: Vec::new(),
        behind: None,
        selected: Vec::new(),
        anchor: None,
        viewing: None,
        pan: None,
        last_view: (Fit::Width, 1.0),
        scroll: 0.0,
        bar_hover: false,
        bar_drag: None,
        hover: None,
        pressed: None,
        tracking: false,
        thumbnails: Vec::new(),
    };
    WINDOW.with_borrow_mut(|w| *w = Some(window));
    place(hwnd, owner);
    Some(hwnd)
}

/// What the frame adds to the client area, in pixels.
fn frame_extra(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    let _ = unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, false, EX_STYLE, GetDpiForWindow(hwnd)) };
    (r.right - r.left, r.bottom - r.top)
}

/// The smallest window, frame included.
fn min_size(hwnd: HWND) -> (i32, i32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let (extra_w, extra_h) = frame_extra(hwnd);
    (scale(MIN_CLIENT.0, dpi).round() as i32 + extra_w, scale(MIN_CLIENT.1, dpi).round() as i32 + extra_h)
}

/// Puts the window where it was, or the first time, on the emulator
/// window's monitor as on the Mac: most of the work area's height, with a
/// margin above and below, so that much of the sheet shows, 1.19 times as
/// wide as it is tall, and centered.
fn place(hwnd: HWND, owner: HWND) {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;

    if let Some(frame) = tool_window::saved_frame(SECTION_PRINTER_WINDOW) {
        let _ = unsafe { SetWindowPos(hwnd, None, frame.left, frame.top, frame.right - frame.left, frame.bottom - frame.top, flags) };
        return;
    }

    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut info) };
    let work = info.rcWork;
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    let margin = (work_h as f32 * 0.06).round() as i32;
    let (min_w, min_h) = min_size(hwnd);
    let h = (work_h - 2 * margin).max(min_h);
    let w = ((h as f32 * 1.19).round() as i32).min(work_w).max(min_w);
    let x = work.left + (work_w - w) / 2;
    let _ = unsafe { SetWindowPos(hwnd, None, x, work.top + margin, w, h, flags) };
}

/// Closing hides the window, so it opens again where it was.
fn close(hwnd: HWND) {
    with_window(|w| {
        w.pressed = None;
        w.hover = None;
    });
    tool_window::save_frame(hwnd, SECTION_PRINTER_WINDOW);
    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
}

fn contains(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn inset(r: D2D_RECT_F, d: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left + d, top: r.top + d, right: r.right - d, bottom: r.bottom - d }
}

fn rounded(r: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }
}

/// A theme color as Direct2D takes it, with alpha `a`.
fn ui_color(c: windows::Win32::Foundation::COLORREF, a: f32) -> D2D1_COLOR_F {
    let channel = |shift: u32| ((c.0 >> shift) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: channel(0), g: channel(8), b: channel(16), a }
}

/// A system color (`COLOR_HIGHLIGHT`…) as Direct2D takes it, with alpha `a`.
fn sys_color(index: SYS_COLOR_INDEX, a: f32) -> D2D1_COLOR_F {
    ui_color(windows::Win32::Foundation::COLORREF(unsafe { GetSysColor(index) }), a)
}

/// Grey pixels, 255 the paper, as the bitmap's BGRA.
fn bgra(grey: &[u8]) -> Vec<u32> {
    grey.iter().map(|&g| 0xFF00_0000 | (g as u32) << 16 | (g as u32) << 8 | g as u32).collect()
}

/// A bitmap of the render target from grey pixels.
fn grey_bitmap(target: &ID2D1RenderTarget, width: u32, height: u32, grey: &[u8]) -> windows::core::Result<ID2D1Bitmap> {
    let pixels = bgra(grey);
    let properties = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe { target.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &properties) }
}

/// Draws `bitmap` into `dest`, smoothly when it is made smaller: with
/// Direct2D 1.1's high quality cubic, which filters as it goes down, where
/// there is one.
fn draw_bitmap(target: &ID2D1RenderTarget, bitmap: &ID2D1Bitmap, dest: D2D_RECT_F) {
    unsafe {
        match target.cast::<ID2D1DeviceContext>() {
            Ok(context) => context.DrawBitmap(bitmap, Some(&dest), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None),
            Err(_) => target.DrawBitmap(bitmap, Some(&dest), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None),
        }
    }
}

fn client(hwnd: HWND) -> (f32, f32) {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    (r.right as f32, r.bottom as f32)
}

impl PrinterWindow {
    fn invalidate(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn window_dpi(&self) -> u32 {
        unsafe { GetDpiForWindow(self.hwnd) }
    }

    fn layout(&self) -> Layout {
        let dpi = self.window_dpi();
        let s = |dips: f32| scale(dips, dpi).round();
        let (w, h) = client(self.hwnd);
        let line = s(1.0).max(1.0);
        let printer = D2D_RECT_F { left: 0.0, top: 0.0, right: (w - s(SIDEBAR) - line).max(1.0), bottom: h };
        let separator = D2D_RECT_F { left: printer.right, right: printer.right + line, ..printer };
        let (left, right) = (separator.right + s(12.0), w - s(12.0));
        let second = h - s(12.0) - s(BUTTON_HEIGHT);
        let first = second - s(BUTTON_GAP) - s(BUTTON_HEIGHT);
        let half = ((right - left - s(BUTTON_GAP)) / 2.0).round();
        let buttons = [
            (Button::Eject, rect(left, first, right - left, s(BUTTON_HEIGHT))),
            (Button::Remove, rect(left, second, half, s(BUTTON_HEIGHT))),
            (Button::Export, rect(right - half, second, half, s(BUTTON_HEIGHT))),
        ];
        let row = s(THUMB_GAP) + s(PRINTER_TILE) + s(LABEL) + s(8.0);
        let header = D2D_RECT_F { left: separator.right, top: 0.0, right: w, bottom: row + s(ORDER_ROW) + s(4.0) + line };
        let order = rect(w - s(8.0) - s(ORDER_WIDTH), row, s(ORDER_WIDTH), s(ORDER_ROW));
        let list = D2D_RECT_F { top: header.bottom, bottom: (first - s(BUTTON_GAP)).max(header.bottom), ..header };
        Layout { printer, separator, header, order, list, buttons }
    }

    /// Pixels to a drawing unit: the picture is as wide as its part of the
    /// window.
    fn picture_scale(&self) -> f32 {
        let printer = self.layout().printer;
        (printer.right - printer.left) / WIDTH
    }

    // ---- Following the printer ------------------------------------------------

    /// Reads the printer, draws what it has printed since into the sheet's
    /// picture, and where the head and the paper are now.
    fn poll(&mut self, machine: &mut Machine) {
        let printer = machine.printer();
        let (head_x, head_y) = printer.head();
        let loaded = printer.sheets_loaded();
        let sheet = printer.sheet();
        let state = State { sheet: loaded, strikes: printer.strikes_printed(), width: sheet.width, height: sheet.height };
        let mut changed = (state.width, state.height) != (self.state.width, self.state.height);
        self.state = state;

        // The sheet at the screen's resolution: pixels to an inch.
        let dpi = ((25.4 * self.picture_scale()).round() as u32).max(30);

        if self.sheet != Some(state.sheet) || dpi != self.dpi {
            let (w, h) = render::size(sheet, dpi);
            self.sheet = Some(state.sheet);
            self.dpi = dpi;
            self.size = (w as usize, h as usize);
            self.pixels = vec![255; w as usize * h as usize];
            self.drawn = 0;
            self.dirty = Some((0, h as usize));
            changed = true;
        }

        if state.strikes > self.drawn {
            let new = &sheet.strikes[self.drawn..state.strikes];
            let (w, h) = self.size;
            let rows = render::draw(new, dpi, &mut self.pixels, w, h);

            if !rows.is_empty() {
                let (from, to) = (rows.start, rows.end);
                self.dirty = Some(self.dirty.map_or((from, to), |(f, t)| (f.min(from), t.max(to))));
            }

            self.drawn = state.strikes;
            changed = true;
        }

        // The core times the head and the paper as the real printer moves
        // them: they are drawn where it says.
        let moving = (head_x, head_y) != self.shown;
        self.shown = (head_x, head_y);

        if (changed || moving || self.waiting) && self.due() {
            self.invalidate();
        } else if changed || moving {
            self.waiting = true;
        }
    }

    /// Whether the window may draw again: FRAME_RATE's interval, as a
    /// whole number of the display's refreshes, has passed since it last
    /// drew, give or take half a refresh for the ticks' jitter.
    fn due(&self) -> bool {
        if self.refresh <= 0.0 {
            return true;
        }

        let refreshes = (1.0 / (FRAME_RATE * self.refresh)).round().max(1.0) + self.slower as f64;
        emu_window::now() - self.drawn_at >= (refreshes - 0.5) * self.refresh
    }

    // ---- The pages --------------------------------------------------------------

    /// The pages as the column lists them: in the order printed, or the
    /// newest first.
    fn pages(&self) -> Vec<Rc<Page>> {
        let mut pages = PRINTED.with_borrow(|p| p.pages.clone());

        if settings::bool_setting(PRINTER_NEWEST_FIRST, false) {
            pages.reverse();
        }

        pages
    }

    /// The pages selected, in the order printed.
    fn selected_pages(&self) -> Vec<Rc<Page>> {
        PRINTED.with_borrow(|p| p.pages.iter().filter(|page| self.selected.contains(&page.id)).cloned().collect())
    }

    /// The printer's picture at the top of the column, in pixels.
    fn printer_rect(&self) -> D2D_RECT_F {
        let s = |dips: f32| self.s(dips);
        let header = self.layout().header;
        let width = (s(THUMB_HEIGHT) * 210.0 / 297.0).round();
        let left = (header.left + (header.right - header.left - width) / 2.0).round();
        rect(left, header.top + s(THUMB_GAP), width, s(PRINTER_TILE))
    }

    /// Where the pages start, from the top of their part of the column:
    /// room for the first one's selection.
    fn pages_top(&self) -> f32 {
        self.s(8.0)
    }

    /// The picture of the `i`th page from the top, in pixels.
    fn page_rect(&self, i: usize) -> D2D_RECT_F {
        let s = |dips: f32| self.s(dips);
        let list = self.layout().list;
        let width = (s(THUMB_HEIGHT) * 210.0 / 297.0).round();
        let step = s(THUMB_HEIGHT) + s(LABEL) + s(THUMB_GAP);
        let left = (list.left + (list.right - list.left - width) / 2.0).round();
        rect(left, list.top + self.pages_top() + i as f32 * step - self.scroll, width, s(THUMB_HEIGHT))
    }

    /// DIPs to whole pixels.
    fn s(&self, dips: f32) -> f32 {
        scale(dips, self.window_dpi()).round()
    }

    /// How far the column can scroll.
    fn max_scroll(&self) -> f32 {
        let dpi = self.window_dpi();
        let s = |dips: f32| scale(dips, dpi).round();
        let count = PRINTED.with_borrow(|p| p.pages.len()) as f32;
        let height = self.pages_top() + count * (s(THUMB_HEIGHT) + s(LABEL) + s(THUMB_GAP));
        let list = self.layout().list;
        (height - (list.bottom - list.top)).max(0.0)
    }

    /// The column's scroll bar while the column is longer than its place:
    /// the strip along its right edge that takes the mouse, and the bar in
    /// it, as long as the part shown is of all of it.
    fn scroll_bar(&self) -> Option<(D2D_RECT_F, D2D_RECT_F)> {
        let max = self.max_scroll();

        if max <= 0.0 {
            return None;
        }

        let s = |dips: f32| self.s(dips);
        let list = self.layout().list;
        let height = list.bottom - list.top;
        let length = (height * height / (height + max)).max(s(24.0));
        let top = list.top + (height - length) * self.scroll / max;
        let strip = D2D_RECT_F { left: list.right - s(BAR_STRIP), ..list };
        Some((strip, D2D_RECT_F { top, bottom: top + length, ..strip }))
    }

    /// A press on the scroll bar's strip: on the bar, a drag moves it; above
    /// or below it, the column scrolls by its height that way.
    fn press_bar(&mut self, x: f32, y: f32) -> bool {
        let Some((strip, bar)) = self.scroll_bar() else {
            return false;
        };

        if !contains(&strip, x, y) {
            return false;
        }

        if y < bar.top || y > bar.bottom {
            let page = strip.bottom - strip.top;
            self.scroll_by(if y < bar.top { -page } else { page });
        }

        self.bar_drag = Some((y, self.scroll));
        let _ = unsafe { SetCapture(self.hwnd) };
        self.invalidate();
        true
    }

    /// Moves the scroll bar with the mouse; false if no drag goes on.
    fn drag_bar(&mut self, y: f32) -> bool {
        let Some((start, scroll)) = self.bar_drag else {
            return false;
        };

        if let Some((strip, bar)) = self.scroll_bar() {
            let travel = (strip.bottom - strip.top) - (bar.bottom - bar.top);

            if travel > 0.0 {
                let to = scroll + (y - start) * self.max_scroll() / travel;
                self.scroll_by(to - self.scroll);
            }
        }

        true
    }

    fn scroll_by(&mut self, delta: f32) {
        let scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());

        if scroll != self.scroll {
            self.scroll = scroll;
            self.invalidate();
        }
    }

    /// The page whose picture is at a point, by its id.
    fn page_at(&self, x: f32, y: f32) -> Option<usize> {
        if !contains(&self.layout().list, x, y) {
            return None;
        }

        let grow = scale(4.0, self.window_dpi());
        let pages = self.pages();
        (0..pages.len()).find(|&i| contains(&inset(self.page_rect(i), -grow), x, y)).map(|i| pages[i].id)
    }

    fn printer_at(&self, x: f32, y: f32) -> bool {
        contains(&self.layout().header, x, y) && contains(&inset(self.printer_rect(), -scale(4.0, self.window_dpi())), x, y)
    }

    fn enabled(&self, button: Button) -> bool {
        let (count, at) = self.place();
        match button {
            Button::Order | Button::Eject => true,
            Button::Remove => !self.selected_pages().is_empty(),
            Button::Export => PRINTED.with_borrow(|p| !p.pages.is_empty()),
            Button::Previous => at.is_some_and(|i| i > 0),
            Button::Next => at.is_some_and(|i| i + 1 < count),
            _ => self.viewing.is_some(),
        }
    }

    /// The buttons under the column, and over a page shown, the bar's.
    fn buttons(&self) -> Vec<(Button, D2D_RECT_F)> {
        let layout = self.layout();
        let mut buttons = layout.buttons.to_vec();
        buttons.push((Button::Order, layout.order));

        if self.viewing.is_some() {
            buttons.extend(self.tools());
        }

        buttons
    }

    fn button_at(&self, x: f32, y: f32) -> Option<Button> {
        self.buttons().iter().find(|(b, r)| contains(r, x, y) && self.enabled(*b)).map(|&(b, _)| b)
    }

    fn select(&mut self, ids: Vec<usize>) {
        if ids != self.selected {
            self.selected = ids;
            self.invalidate();
        }
    }

    /// A click in the column. On the printer it shows the printer, with no
    /// page selected. On a page, as in Explorer: a click selects that page
    /// alone, Ctrl-click adds a page or takes it away, and Shift-click
    /// selects the pages from the one last clicked to this one; the page
    /// clicked is shown.
    fn click_page(&mut self, x: f32, y: f32, keys: u32) {
        if self.printer_at(x, y) {
            self.select_and_show(None);
            return;
        }

        let Some(id) = self.page_at(x, y) else {
            return;
        };

        if keys & MK_CONTROL != 0 {
            let mut selected = self.selected.clone();
            self.anchor = Some(id);

            if let Some(at) = selected.iter().position(|&n| n == id) {
                selected.remove(at);
                self.select(selected);

                // The page shown taken away: another selected one, or the printer.
                if self.viewing.as_ref().is_some_and(|v| v.page.id == id) {
                    let other = self.pages().iter().map(|p| p.id).find(|n| self.selected.contains(n));
                    self.show(other);
                }
            } else {
                selected.push(id);
                self.select(selected);
                self.show(Some(id));
            }
        } else if let (true, Some(anchor)) = (keys & MK_SHIFT != 0, self.anchor)
            && let Some(from) = self.pages().iter().position(|p| p.id == anchor)
        {
            let pages = self.pages();
            let to = pages.iter().position(|p| p.id == id).unwrap_or(from);
            self.select(pages[from.min(to)..=from.max(to)].iter().map(|p| p.id).collect());
            self.show(Some(id));
        } else {
            self.select_and_show(Some(id));
        }
    }

    /// Selects a page alone and shows it, or with None the printer.
    fn select_and_show(&mut self, id: Option<usize>) {
        self.anchor = id;
        self.select(id.into_iter().collect());
        self.show(id);
    }

    // ---- A page shown -----------------------------------------------------------

    /// Shows a page in the printer's place, or with None the printer. A
    /// page shown again stays as it is; another takes the fit and the zoom
    /// of the last one shown, with the printer shown between them or not,
    /// and is shown from its top left corner.
    fn show(&mut self, id: Option<usize>) {
        self.pan = None;
        self.invalidate();
        let page = id.and_then(|n| PRINTED.with_borrow(|p| p.pages.iter().find(|page| page.id == n).cloned()));

        if let Some(v) = &self.viewing {
            self.last_view = (v.fit, v.zoom);
        }

        let Some(page) = page else {
            self.viewing = None;
            return;
        };

        if self.viewing.as_ref().is_some_and(|v| v.page.id == page.id) {
            return;
        }

        let (fit, zoom) = self.last_view;
        let image = render::render(&page.sheet, VIEWER_DPI);
        self.viewing = Some(PageView { page, image, bitmap: None, zoom, origin: (0.0, 0.0), fit });
        self.refit();
        let area = self.page_area();
        let m = self.s(PAGE_MARGIN);

        if let Some(v) = &mut self.viewing {
            v.origin = (area.left + m, area.top + m);
        }

        self.clamp();
    }

    /// The pages in all, and where the one shown is among them in the
    /// order printed.
    fn place(&self) -> (usize, Option<usize>) {
        let id = self.viewing.as_ref().map(|v| v.page.id);
        PRINTED.with_borrow(|p| (p.pages.len(), id.and_then(|n| p.pages.iter().position(|page| page.id == n))))
    }

    /// Previous and Next: the page printed before or after the one shown,
    /// selected alone.
    fn turn(&mut self, by: isize) {
        let (_, Some(at)) = self.place() else {
            return;
        };

        if let Some(id) = PRINTED.with_borrow(|p| p.pages.get(at.checked_add_signed(by)?).map(|page| page.id)) {
            self.select_and_show(Some(id));
        }
    }

    /// Where a page is shown: the printer's place, under the bar.
    fn page_area(&self) -> D2D_RECT_F {
        let printer = self.layout().printer;
        D2D_RECT_F { top: (printer.top + self.s(TOOLBAR)).min(printer.bottom), ..printer }
    }

    /// The zoom at the page's real size.
    fn real_size(&self) -> f32 {
        self.window_dpi() as f32 / VIEWER_DPI as f32
    }

    /// The zoom that fits the page, or its width, to its place, with a
    /// margin round it.
    fn fit_zoom(&self, fit: Fit) -> Option<f32> {
        let v = self.viewing.as_ref()?;
        let area = self.page_area();
        let m = 2.0 * self.s(PAGE_MARGIN);
        let across = (area.right - area.left - m) / v.image.0 as f32;
        let down = (area.bottom - area.top - m) / v.image.1 as f32;
        let zoom = if fit == Fit::Page { across.min(down) } else { across };
        Some(zoom.clamp(MIN_ZOOM * self.real_size(), MAX_ZOOM * self.real_size()))
    }

    /// Zooms to the fit chosen, keeping the line at the top in view.
    fn refit(&mut self) {
        let Some(fit) = self.viewing.as_ref().map(|v| v.fit).filter(|&f| f != Fit::None) else {
            return;
        };

        if let Some(zoom) = self.fit_zoom(fit) {
            let area = self.page_area();
            self.zoom_to(zoom, area.left, area.top);
        }
    }

    /// Keeps the page in its place: centered across or down while it is
    /// smaller than the place, otherwise with no more than the margin at
    /// its edges.
    fn clamp(&mut self) {
        let area = self.page_area();
        let m = self.s(PAGE_MARGIN);
        let Some(v) = &mut self.viewing else {
            return;
        };
        let place = |origin: f32, size: f32, start: f32, end: f32| {
            if size + 2.0 * m <= end - start { (start + (end - start - size) / 2.0).round() } else { origin.clamp(end - m - size, start + m) }
        };
        v.origin = (
            place(v.origin.0, v.image.0 as f32 * v.zoom, area.left, area.right),
            place(v.origin.1, v.image.1 as f32 * v.zoom, area.top, area.bottom),
        );
    }

    /// Zooms to `zoom`, within the limits, keeping the point `(x, y)` of
    /// the window over the same place of the page.
    fn zoom_to(&mut self, zoom: f32, x: f32, y: f32) {
        let zoom = zoom.clamp(MIN_ZOOM * self.real_size(), MAX_ZOOM * self.real_size());

        if let Some(v) = &mut self.viewing {
            let k = zoom / v.zoom;
            v.origin = (x - (x - v.origin.0) * k, y - (y - v.origin.1) * k);
            v.zoom = zoom;
        }

        self.clamp();
        self.invalidate();
    }

    /// A zoom by hand, about the middle of the page's place.
    fn zoom_by(&mut self, factor: f32) {
        let area = self.page_area();

        if let Some(v) = &mut self.viewing {
            v.fit = Fit::None;
            let zoom = v.zoom * factor;
            self.zoom_to(zoom, (area.left + area.right) / 2.0, (area.top + area.bottom) / 2.0);
        }
    }

    fn fit_to(&mut self, fit: Fit) {
        if let Some(v) = &mut self.viewing {
            v.fit = fit;
        }

        self.refit();
        self.invalidate();
    }

    fn scroll_page_by(&mut self, dx: f32, dy: f32) {
        if let Some(v) = &mut self.viewing {
            v.origin = (v.origin.0 + dx, v.origin.1 + dy);
        }

        self.clamp();
        self.invalidate();
    }

    /// The bar's buttons: Previous and Next on the left, the zoom on the
    /// right.
    fn tools(&self) -> [(Button, D2D_RECT_F); 6] {
        let printer = self.layout().printer;
        let s = |dips: f32| self.s(dips);
        let (top, h, gap) = (printer.top + s((TOOLBAR - TOOL_HEIGHT) / 2.0), s(TOOL_HEIGHT), s(TOOL_GAP));
        let (small, wide) = (s(34.0), s(84.0));
        let fit_width = printer.right - s(10.0) - wide;
        let fit_page = fit_width - wide;
        let zoom_in = fit_page - gap * 2.0 - small;
        let zoom_out = zoom_in - small;
        [
            (Button::Previous, rect(printer.left + s(10.0), top, small, h)),
            (Button::Next, rect(printer.left + s(10.0) + small, top, small, h)),
            (Button::ZoomOut, rect(zoom_out, top, small, h)),
            (Button::ZoomIn, rect(zoom_in, top, small, h)),
            (Button::FitPage, rect(fit_page, top, wide, h)),
            (Button::FitWidth, rect(fit_width, top, wide, h)),
        ]
    }

    /// A bar button clicked; None for the others, which are done once the
    /// window's state is let go.
    fn use_button(&mut self, button: Button) -> Option<Action> {
        match button {
            Button::Order => return Some(Action::Order),
            Button::Eject => return Some(Action::Eject),
            Button::Remove => return Some(Action::Remove),
            Button::Export => return Some(Action::Export),
            Button::Previous => self.turn(-1),
            Button::Next => self.turn(1),
            Button::ZoomOut => self.zoom_by(0.8),
            Button::ZoomIn => self.zoom_by(1.25),
            Button::FitPage => self.fit_to(Fit::Page),
            Button::FitWidth => self.fit_to(Fit::Width),
        }

        None
    }

    // ---- Drawing --------------------------------------------------------------------

    /// The sheet's bitmap, up to date with its picture.
    fn update_bitmap(&mut self, target: &ID2D1RenderTarget) -> windows::core::Result<()> {
        let (w, h) = self.size;

        if w == 0 || h == 0 {
            self.bitmap = None;
            return Ok(());
        }

        let fits = self.bitmap.as_ref().is_some_and(|b| {
            let size = unsafe { b.GetPixelSize() };
            (size.width as usize, size.height as usize) == (w, h)
        });

        if !fits {
            self.bitmap = Some(grey_bitmap(target, w as u32, h as u32, &self.pixels)?);
            self.dirty = None;
        } else if let (Some((from, to)), Some(bitmap)) = (self.dirty.take(), &self.bitmap)
            && to > from
        {
            let pixels = bgra(&self.pixels[from * w..to * w]);
            let rows = D2D_RECT_U { left: 0, top: from as u32, right: w as u32, bottom: to as u32 };
            unsafe { bitmap.CopyFromMemory(Some(&rows), pixels.as_ptr().cast(), w as u32 * 4)? };
        }

        Ok(())
    }

    /// The printer, with the sheet between the picture's two layers.
    fn draw_printer(&mut self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, view: D2D_RECT_F) -> windows::core::Result<()> {
        let scale = self.picture_scale();
        let scene = Scene {
            height: (view.bottom - view.top) / scale,
            sheet_width: self.state.width as f32,
            sheet_height: self.state.height as f32,
            head_x: self.shown.0 as f32,
            head_y: self.shown.1 as f32,
        };
        let transform = Matrix3x2::scale(scale, scale);

        let size = ((view.right - view.left).ceil() as u32, (view.bottom - view.top).ceil() as u32);
        let behind = self.behind_layer(target, &scene, &transform, size)?;
        let paper = drawing::paper(&scene);
        let paper = rect(paper.x, paper.y, paper.w, paper.h);

        unsafe {
            target.PushAxisAlignedClip(&view, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let at = rect(view.left, view.top, size.0 as f32, size.1 as f32);
            target.DrawBitmap(&behind, Some(&at), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);

            // The sheet, white where nothing is printed yet.
            target.SetTransform(&transform);
            brush.SetColor(&color(0xFFFFFFFF));
            target.FillRectangle(&paper, brush);

            if let Some(bitmap) = &self.bitmap {
                draw_bitmap(target, bitmap, paper);
            }

            target.SetTransform(&Matrix3x2::identity());
        }

        let length = draw_into(&mut self.picture, |out| drawing::picture(&scene, FRONT, out));
        let drawn = replay(&self.graphics, target, &self.picture[..length], view, &transform, &|_| None);
        unsafe { target.PopAxisAlignedClip() };
        drawn
    }

    /// The picture's back layer for a view `size` pixels large, drawn into
    /// a bitmap of the target the first time, and again only when the size
    /// changes.
    fn behind_layer(&mut self, target: &ID2D1RenderTarget, scene: &Scene, transform: &Matrix3x2, size: (u32, u32)) -> windows::core::Result<ID2D1Bitmap> {
        if let Some((drawn_for, bitmap)) = &self.behind
            && *drawn_for == size
        {
            return Ok(bitmap.clone());
        }

        self.behind = None;
        let length = draw_into(&mut self.picture, |out| drawing::picture(scene, BEHIND, out));
        let (w, h) = (size.0.max(1), size.1.max(1));

        unsafe {
            let layer = target.CreateCompatibleRenderTarget(None, Some(&D2D_SIZE_U { width: w, height: h }), None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE)?;
            layer.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            layer.BeginDraw();
            let drawn = replay(&self.graphics, &layer, &self.picture[..length], rect(0.0, 0.0, w as f32, h as f32), transform, &|_| None);
            layer.EndDraw(None, None)?;
            drawn?;
            let bitmap = layer.GetBitmap()?;
            self.behind = Some((size, bitmap.clone()));
            Ok(bitmap)
        }
    }

    /// The pages' pictures as bitmaps of the target, made as they are
    /// first drawn, and let go with their pages.
    fn thumbnail(&mut self, target: &ID2D1RenderTarget, page: &Page) -> Option<ID2D1Bitmap> {
        if let Some((_, bitmap)) = self.thumbnails.iter().find(|(n, _)| *n == page.id) {
            return Some(bitmap.clone());
        }

        let (w, h, pixels) = page.thumbnail();
        let bitmap = grey_bitmap(target, *w, *h, pixels).ok()?;
        self.thumbnails.push((page.id, bitmap.clone()));
        Some(bitmap)
    }

    /// The column of pages: each a picture with a shadow and its number
    /// under it, the ones selected on the accent color.
    fn draw_pages(&mut self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, list: D2D_RECT_F) -> windows::core::Result<()> {
        let dpi = self.window_dpi();
        let s = |dips: f32| scale(dips, dpi);
        let text = theme::text_color();
        let gray = theme::gray_text_color();
        let pages = self.pages();
        let accent = sys_color(COLOR_HIGHLIGHT, 1.0);
        self.draw_printer_tile(target, brush, accent)?;
        self.draw_order(target, brush)?;
        unsafe { target.PushAxisAlignedClip(&list, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };

        if pages.is_empty() {
            let width = list.right - list.left - s(32.0);
            let set = self.graphics.paragraph(localized("Printed pages come here."), s(12.0), DWRITE_FONT_WEIGHT_NORMAL, width)?;
            let top = list.top + self.pages_top() - self.scroll;
            unsafe { brush.SetColor(&ui_color(gray, 1.0)) };
            set.draw(target, brush, list.left + s(16.0), ((top + list.bottom - set.height) / 2.0).round());
        }

        self.thumbnails.retain(|(n, _)| pages.iter().any(|p| p.id == *n));

        for (i, page) in pages.iter().enumerate() {
            let r = self.page_rect(i);

            if r.bottom + s(LABEL) < list.top || r.top - s(4.0) > list.bottom {
                continue;
            }

            unsafe {
                if self.selected.contains(&page.id) {
                    brush.SetColor(&accent);
                    target.FillRoundedRectangle(&rounded(inset(r, -s(4.0)), s(4.0)), brush);
                }

                // A soft shadow, a little below the sheet.
                for k in 1..=3 {
                    let d = s(k as f32);
                    brush.SetColor(&color(0x00000014));
                    let shadow = D2D_RECT_F { left: r.left - d, top: r.top - d + s(1.0), right: r.right + d, bottom: r.bottom + d + s(1.0) };
                    target.FillRoundedRectangle(&rounded(shadow, d), brush);
                }

                brush.SetColor(&color(0xFFFFFFFF));
                target.FillRectangle(&r, brush);
            }

            if let Some(bitmap) = self.thumbnail(target, page) {
                draw_bitmap(target, &bitmap, r);
            }

            let label = self.graphics.text(&page_title(number(page)), s(11.0), DWRITE_FONT_WEIGHT_NORMAL, list.right - list.left)?;
            unsafe { brush.SetColor(&ui_color(gray, 1.0)) };
            label.draw(target, brush, ((r.left + r.right - label.width) / 2.0).round(), r.bottom + s(4.0));
        }

        // Where the column is scrolled to, while it is longer than its place:
        // wider and darker under the pointer and while dragged.
        if let Some((_, bar)) = self.scroll_bar() {
            let active = self.bar_hover || self.bar_drag.is_some();
            let width = if active { s(8.0) } else { s(4.0) };
            unsafe {
                brush.SetColor(&ui_color(text, if active { 0.5 } else { 0.3 }));
                let r = rect(list.right - s(3.0) - width, bar.top + s(2.0), width, bar.bottom - bar.top - s(4.0));
                target.FillRoundedRectangle(&rounded(r, width / 2.0), brush);
            }
        }

        unsafe { target.PopAxisAlignedClip() };
        Ok(())
    }

    /// The printer at the top of the column: the printer's symbol on a
    /// tile, on the accent color while it is shown.
    fn draw_printer_tile(&self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, accent: D2D1_COLOR_F) -> windows::core::Result<()> {
        let s = |dips: f32| self.s(dips);
        let text = theme::text_color();
        let r = self.printer_rect();
        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        // A rectangle in DIPs from the tile's middle.
        let at = |x: f32, y: f32, w: f32, h: f32| rect(cx + s(x), cy + s(y), s(w), s(h));
        let line = s(2.0);

        unsafe {
            if self.viewing.is_none() {
                brush.SetColor(&accent);
                target.FillRoundedRectangle(&rounded(inset(r, -s(4.0)), s(4.0)), brush);
            }

            brush.SetColor(&ui_color(text, 0.12));
            target.FillRoundedRectangle(&rounded(r, s(4.0)), brush);
            // The Mac's symbol, SF Symbols' printer at 28 points, measured
            // off the Mac's tile: the paper going in, the body with its
            // light, and the paper coming out, solid, with two lines cut
            // out of it.
            brush.SetColor(&ui_color(text, 0.85));
            target.DrawRoundedRectangle(&rounded(at(-8.6, -12.1, 17.2, 4.2), s(1.5)), brush, line, None);
            target.DrawRoundedRectangle(&rounded(at(-14.8, -7.9, 29.6, 19.5), s(3.5)), brush, line, None);
            let light = D2D1_ELLIPSE { point: Vector2 { X: cx + s(7.7), Y: cy - s(4.0) }, radiusX: s(1.4), radiusY: s(1.4) };
            target.FillEllipse(&light, brush);
            let d2d = &self.graphics.d2d;
            let shape = |r: D2D_RECT_F, radius: f32| -> windows::core::Result<Option<ID2D1Geometry>> {
                Ok(Some(d2d.CreateRoundedRectangleGeometry(&rounded(r, radius))?.cast()?))
            };
            let paper = [shape(at(-9.85, -0.2, 19.7, 15.2), s(1.5))?, shape(at(-5.3, 3.55, 10.6, 1.7), s(0.85))?, shape(at(-5.3, 9.15, 10.6, 1.7), s(0.85))?];
            target.FillGeometry(&d2d.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &paper)?, brush, None);
        }

        let label = self.graphics.text(localized("Printer"), s(11.0), DWRITE_FONT_WEIGHT_NORMAL, r.right - r.left + s(40.0))?;
        unsafe { brush.SetColor(&ui_color(theme::gray_text_color(), 1.0)) };
        label.draw(target, brush, ((r.left + r.right - label.width) / 2.0).round(), r.bottom + s(4.0));
        Ok(())
    }

    /// Over the pages, "Pages" and the button that chooses their order,
    /// with a line under them.
    fn draw_order(&self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush) -> windows::core::Result<()> {
        let s = |dips: f32| self.s(dips);
        let layout = self.layout();
        let r = layout.order;
        let label = self.graphics.text(localized("Pages"), s(11.0), DWRITE_FONT_WEIGHT_SEMI_BOLD, r.left - layout.header.left)?;
        unsafe { brush.SetColor(&ui_color(theme::gray_text_color(), 1.0)) };
        label.draw(target, brush, layout.header.left + s(14.0), ((r.top + r.bottom) / 2.0 + label.cap / 2.0 - label.baseline).round());
        // A line under them, over the pages as they scroll.
        let line = s(1.0).max(1.0);
        let header = layout.header;
        unsafe {
            brush.SetColor(&ui_color(theme::separator_color(), 1.0));
            target.FillRectangle(&D2D_RECT_F { left: header.left + s(12.0), top: header.bottom - line, right: header.right - s(12.0), bottom: header.bottom }, brush);
        }
        let order = if settings::bool_setting(PRINTER_NEWEST_FIRST, false) { "Newest First" } else { "Oldest First" };
        self.draw_button(target, brush, Button::Order, r, &format!("{} ▾", localized(order)), 11.0, false)
    }

    /// A push button, drawn pressed while held, or with `on` in the
    /// selection's colors, as a segmented control's chosen segment.
    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        button: Button,
        r: D2D_RECT_F,
        title: &str,
        size: f32,
        on: bool,
    ) -> windows::core::Result<()> {
        let s = |dips: f32| scale(dips, self.window_dpi());
        let text = theme::text_color();
        let gray = theme::gray_text_color();
        let dark = theme::dark();
        let enabled = self.enabled(button);
        let pressed = enabled && self.pressed == Some(button) && self.hover == Some(button);
        let hover = enabled && self.hover == Some(button);
        let fill = match (on, dark, pressed, hover) {
            (true, _, true, _) => sys_color(COLOR_HIGHLIGHT, 0.85),
            (true, _, false, _) => sys_color(COLOR_HIGHLIGHT, 1.0),
            (false, true, true, _) => ui_color(text, 0.05),
            (false, true, false, true) => ui_color(text, 0.11),
            (false, true, false, false) => ui_color(text, 0.08),
            (false, false, true, _) => color(0xE8E8E8FF),
            (false, false, false, true) => color(0xF9F9F9FF),
            (false, false, false, false) => color(0xFFFFFFFF),
        };

        unsafe {
            brush.SetColor(&fill);
            target.FillRoundedRectangle(&rounded(r, s(4.0)), brush);

            if !on {
                brush.SetColor(&ui_color(text, if dark { 0.09 } else { 0.15 }));
                target.DrawRoundedRectangle(&rounded(inset(r, 0.5), s(4.0)), brush, 1.0, None);
            }
        }

        let set = self.graphics.text(title, s(size), DWRITE_FONT_WEIGHT_NORMAL, r.right - r.left - s(6.0))?;
        let ink = match (on, enabled) {
            (true, _) => sys_color(COLOR_HIGHLIGHTTEXT, 1.0),
            (false, true) => ui_color(text, 1.0),
            (false, false) => ui_color(gray, 0.6),
        };
        unsafe { brush.SetColor(&ink) };
        set.draw_centered(target, brush, (r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        Ok(())
    }

    /// Eject Sheet, and under it Remove and Export….
    fn draw_buttons(&self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, layout: &Layout) -> windows::core::Result<()> {
        let selected = !self.selected_pages().is_empty();

        for &(button, r) in &layout.buttons {
            let title = match button {
                Button::Eject => "Eject Sheet",
                Button::Remove => "Remove",
                Button::Export if selected => "Export…",
                _ => "Export All…",
            };
            self.draw_button(target, brush, button, r, localized(title), 12.0, false)?;
        }

        Ok(())
    }

    /// A page shown, under its bar: Previous and Next, the page's place
    /// among the pages, − and +, Fit Page and Fit Width.
    fn draw_page(&mut self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush) -> windows::core::Result<()> {
        let printer = self.layout().printer;
        let area = self.page_area();
        let dpi = self.window_dpi();
        let s = |dips: f32| scale(dips, dpi).round();
        self.clamp();

        let Some(v) = &mut self.viewing else {
            return Ok(());
        };

        if v.bitmap.is_none() {
            let (w, h, pixels) = &v.image;
            v.bitmap = Some(grey_bitmap(target, *w, *h, pixels)?);
        }

        let page = rect(v.origin.0, v.origin.1, v.image.0 as f32 * v.zoom, v.image.1 as f32 * v.zoom);
        let fit = v.fit;

        unsafe {
            brush.SetColor(&color(PAGE_BACKGROUND));
            target.FillRectangle(&area, brush);
            target.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            // A soft shadow, a little below the sheet.
            for k in 1..=4 {
                let d = s(k as f32);
                brush.SetColor(&color(0x00000020));
                let shadow = D2D_RECT_F { left: page.left - d, top: page.top - d + s(2.0), right: page.right + d, bottom: page.bottom + d + s(2.0) };
                target.FillRoundedRectangle(&rounded(shadow, d), brush);
            }

            brush.SetColor(&color(0xFFFFFFFF));
            target.FillRectangle(&page, brush);

            if let Some(bitmap) = &v.bitmap {
                draw_bitmap(target, bitmap, page);
            }

            target.PopAxisAlignedClip();

            // The bar.
            let bar = D2D_RECT_F { bottom: area.top, ..printer };
            brush.SetColor(&ui_color(theme::window_color(), 1.0));
            target.FillRectangle(&bar, brush);
            brush.SetColor(&ui_color(theme::separator_color(), 1.0));
            target.FillRectangle(&D2D_RECT_F { top: bar.bottom - s(1.0).max(1.0), ..bar }, brush);
        }

        let tools = self.tools();

        for &(button, r) in &tools {
            let (title, size) = match button {
                Button::Previous => ("‹", 18.0),
                Button::Next => ("›", 18.0),
                Button::ZoomOut => ("−", 15.0),
                Button::ZoomIn => ("+", 15.0),
                Button::FitPage => (localized("Fit Page"), 12.0),
                _ => (localized("Fit Width"), 12.0),
            };
            let on = matches!((button, fit), (Button::FitPage, Fit::Page) | (Button::FitWidth, Fit::Width));
            self.draw_button(target, brush, button, r, title, size, on)?;
        }

        // Which page it is, after Next.
        if let (count, Some(i)) = self.place() {
            let label = localized("Page %ld of %ld").replacen("%ld", &(i + 1).to_string(), 1).replacen("%ld", &count.to_string(), 1);
            let next = tools[1].1;
            let room = tools[2].1.left - next.right - s(20.0);

            if room > 0.0 {
                let set = self.graphics.text(&label, s(12.0), DWRITE_FONT_WEIGHT_NORMAL, room)?;
                unsafe { brush.SetColor(&ui_color(theme::gray_text_color(), 1.0)) };
                set.draw(target, brush, next.right + s(10.0), ((next.top + next.bottom - set.height) / 2.0).round());
            }
        }

        Ok(())
    }

    fn draw(&mut self) -> windows::core::Result<()> {
        if self.surface.is_none() {
            let (w, h) = client(self.hwnd);
            self.surface = Some(Surface::new(&self.graphics, self.hwnd, w as u32, h as u32)?);
            // The bitmaps were the last device's.
            self.bitmap = None;
            self.behind = None;
            self.thumbnails.clear();

            if let Some(v) = &mut self.viewing {
                v.bitmap = None;
            }
        }

        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let sized = std::mem::take(&mut self.sized);
        self.waiting = !(sized || self.due()) || !surface.ready();

        if self.waiting {
            return Ok(());
        }

        self.drawn_at = emu_window::now();

        let context = surface.context.clone();
        let target: &ID2D1RenderTarget = &context;
        self.update_bitmap(target)?;
        let layout = self.layout();

        unsafe {
            target.BeginDraw();
            let brush = target.CreateSolidColorBrush(&color(0), None)?;
            // The printer, or a page shown in its place.
            let mut drawn = if self.viewing.is_some() { self.draw_page(target, &brush) } else { self.draw_printer(target, &brush, layout.printer) };
            // The column, and the line between it and the printer.
            brush.SetColor(&ui_color(theme::window_color(), 1.0));
            target.FillRectangle(&D2D_RECT_F { left: layout.separator.left, top: 0.0, bottom: layout.printer.bottom, ..layout.list }, &brush);
            brush.SetColor(&ui_color(theme::separator_color(), 1.0));
            target.FillRectangle(&layout.separator, &brush);
            drawn = drawn.and_then(|()| self.draw_pages(target, &brush, layout.list));
            drawn = drawn.and_then(|()| self.draw_buttons(target, &brush, &layout));
            let mut ended = target.EndDraw(None, None);

            if let Some(surface) = &self.surface {
                let start = emu_window::now();
                ended = ended.and(surface.present());
                // The draws after a size change come as fast as they are
                // asked for, and may wait.
                let waited = emu_window::now() - start > WAITED && !sized;
                self.waited = if waited { self.waited + 1 } else { 0 };

                if self.waited == 3 && self.slower < 8 {
                    self.slower += 1;
                    self.waited = 0;
                    crate::log!("the Printer window draws every {} refreshes more", self.slower);
                }
            }

            if ended.as_ref().is_err_and(Surface::lost) {
                self.surface = None;
                self.invalidate();
                return Ok(());
            }

            drawn.and(ended)
        }
    }

    fn resized(&mut self) {
        let (w, h) = client(self.hwnd);
        self.sized = true;

        if self.surface.as_ref().is_some_and(|s| s.resize(w as u32, h as u32).is_err()) {
            self.surface = None;
        }

        self.scroll = self.scroll.min(self.max_scroll());
        self.refit();
        self.clamp();
        self.invalidate();
    }

    // ---- Clicks -----------------------------------------------------------------

    fn mouse_move(&mut self, x: f32, y: f32) {
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
            self.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }

        let hover = self.button_at(x, y);
        let bar_hover = self.scroll_bar().is_some_and(|(strip, _)| contains(&strip, x, y));

        if hover != self.hover || bar_hover != self.bar_hover {
            self.hover = hover;
            self.bar_hover = bar_hover;
            self.invalidate();
        }
    }

    /// A press: a button is held until the mouse is let go; on the column's
    /// scroll bar, it scrolls (`press_bar`); elsewhere in the column, it
    /// selects pages (`click_page`); on a page shown, a drag moves it.
    fn mouse_down(&mut self, x: f32, y: f32, keys: u32) {
        if self.press_bar(x, y) {
            return;
        }

        if let Some(button) = self.button_at(x, y) {
            self.pressed = Some(button);
            self.hover = Some(button);
            let _ = unsafe { SetCapture(self.hwnd) };
            self.invalidate();
        } else if contains(&self.layout().list, x, y) || contains(&self.layout().header, x, y) {
            self.click_page(x, y, keys);
        } else if let Some(v) = &self.viewing
            && contains(&self.page_area(), x, y)
        {
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            self.pan = Some((cursor, v.origin));
            let _ = unsafe { SetCapture(self.hwnd) };
        }
    }

    /// Moves a page shown with the mouse; false if no drag goes on.
    fn drag_page(&mut self) -> bool {
        let Some((start, origin)) = self.pan else {
            return false;
        };
        let mut cursor = POINT::default();
        let _ = unsafe { GetCursorPos(&mut cursor) };

        if let Some(v) = &mut self.viewing {
            v.origin = (origin.0 + (cursor.x - start.x) as f32, origin.1 + (cursor.y - start.y) as f32);
        }

        self.clamp();
        self.invalidate();
        true
    }

    /// A button is clicked when the mouse is let go over it.
    fn mouse_up(&mut self, x: f32, y: f32) -> Option<Action> {
        if self.pan.take().is_some() || self.bar_drag.take().is_some() {
            self.invalidate();
            let _ = unsafe { ReleaseCapture() };
            return None;
        }

        let pressed = self.pressed.take()?;
        self.invalidate();
        let _ = unsafe { ReleaseCapture() };

        if self.button_at(x, y) == Some(pressed) { self.use_button(pressed) } else { None }
    }

    /// Takes the selected pages out, the others numbered again in order.
    /// When the page shown goes, the one printed after it, or the last,
    /// takes its place, or with none left the printer.
    fn remove_selected(&mut self) {
        let selected = std::mem::take(&mut self.selected);

        if selected.is_empty() {
            return;
        }

        let shown = self.viewing.as_ref().map(|v| v.page.id);
        let next = match shown {
            Some(n) if selected.contains(&n) => PRINTED.with_borrow(|p| {
                let left: Vec<usize> = p.pages.iter().map(|page| page.id).filter(|m| !selected.contains(m)).collect();
                left.iter().copied().find(|&m| m > n).or(left.last().copied())
            }),
            other => other,
        };

        PRINTED.with_borrow_mut(|p| p.pages.retain(|page| !selected.contains(&page.id)));
        self.scroll = self.scroll.min(self.max_scroll());
        self.select_and_show(next);
    }

    /// After the other order is chosen: the column keeps the page shown in
    /// view, or goes back to its top.
    fn order_changed(&mut self) {
        let shown = self.viewing.as_ref().map(|v| v.page.id);
        let at = shown.and_then(|id| self.pages().iter().position(|p| p.id == id));
        self.scroll = match at {
            Some(i) => {
                let list = self.layout().list;
                let r = self.page_rect(i);
                let s = |dips: f32| self.s(dips);
                let (top, bottom) = (r.top - s(4.0), r.bottom + s(LABEL));

                if top < list.top {
                    self.scroll - (list.top - top)
                } else if bottom > list.bottom {
                    self.scroll + (bottom - list.bottom)
                } else {
                    self.scroll
                }
            }
            None => 0.0,
        }
        .clamp(0.0, self.max_scroll());
        self.invalidate();
    }
}

/// Carries out what a click or the page menu asked for.
fn act(hwnd: HWND, action: Action) {
    match action {
        // The printer is shown, the sheet going out and a new one in.
        Action::Eject => {
            emu_window::with_emu(|emu| {
                emu.machine().printer().eject();
                collect(emu.machine());
            });
            with_window(|w| w.select_and_show(None));
        }
        Action::Remove => {
            with_window(PrinterWindow::remove_selected);
        }
        Action::Order => {
            if let Some(newest_first) = order_menu(hwnd) {
                settings::set_bool_setting(PRINTER_NEWEST_FIRST, newest_first);
                with_window(PrinterWindow::order_changed);
            }
        }
        Action::Export => export(hwnd),
    }
}

/// The pages' order, under its button: Oldest First or Newest First, the
/// one chosen checked; Some(true) for the newest first.
fn order_menu(hwnd: HWND) -> Option<bool> {
    const OLDEST: usize = 1;
    const NEWEST: usize = 2;
    let (order, dpi) = with_window(|w| (w.layout().order, w.window_dpi()))?;
    let newest_first = settings::bool_setting(PRINTER_NEWEST_FIRST, false);
    let mut at = POINT { x: order.left as i32, y: (order.bottom + scale(2.0, dpi)) as i32 };

    unsafe {
        let _ = ClientToScreen(hwnd, &mut at);
        let menu = CreatePopupMenu().ok()?;
        let flags = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, flags(!newest_first), OLDEST, &HSTRING::from(localized("Oldest First")));
        let _ = AppendMenuW(menu, flags(newest_first), NEWEST, &HSTRING::from(localized("Newest First")));
        let chosen = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_LEFTBUTTON).0, at.x, at.y, hwnd, None).0 as usize;
        let _ = DestroyMenu(menu);

        match chosen {
            OLDEST => Some(false),
            NEWEST => Some(true),
            _ => None,
        }
    }
}

/// The page menu, for a right click on the pages selected: Export… and
/// Remove.
fn page_menu(hwnd: HWND) -> Option<Action> {
    const EXPORT: usize = 1;
    const REMOVE: usize = 2;
    let mut cursor = POINT::default();

    unsafe {
        let _ = GetCursorPos(&mut cursor);
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, EXPORT, &HSTRING::from(localized("Export…")));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, REMOVE, &HSTRING::from(localized("Remove")));
        let chosen = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, cursor.x, cursor.y, hwnd, None).0 as usize;
        let _ = DestroyMenu(menu);

        match chosen {
            EXPORT => Some(Action::Export),
            REMOVE => Some(Action::Remove),
            _ => None,
        }
    }
}

// ---- Export -------------------------------------------------------------------

/// The selected pages, or with none selected all of them, in the order
/// printed, as one PDF, or as PNG pictures: one for a page, numbered files
/// for more. The save dialog's file types are the choice of format.
fn export(hwnd: HWND) {
    let Some(selected) = with_window(|w| w.selected_pages()) else {
        return;
    };
    let pages: Vec<Rc<Page>> = if selected.is_empty() { PRINTED.with_borrow(|p| p.pages.clone()) } else { selected };

    if pages.is_empty() {
        return;
    }

    let name = if pages.len() == 1 { page_title(number(&pages[0])) } else { localized("Printout").to_string() };
    let Some((path, format)) = file_dialogs::save_file_as(hwnd, "Export…", &[PDF, PNG], &["pdf", "png"], &name) else {
        return;
    };
    let written = if format == 0 { write_pdf(&pages, &path) } else { write_png(&pages, &path) };

    if !written {
        crate::show_alerts(hwnd, vec![Alert::new(CANNOT_EXPORT, &path)]);
    }
}

fn write_pdf(pages: &[Rc<Page>], path: &Path) -> bool {
    let sheets: Vec<Sheet> = pages.iter().map(|p| p.sheet.clone()).collect();
    std::fs::write(path, export::pdf(&sheets)).is_ok()
}

fn write_png(pages: &[Rc<Page>], path: &Path) -> bool {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();

    pages.iter().all(|page| {
        let file: PathBuf = if pages.len() > 1 { path.with_file_name(format!("{stem}-{}.png", number(page))) } else { path.to_path_buf() };
        std::fs::write(&file, export::png(&page.sheet, EXPORT_DPI)).is_ok()
    })
}

fn mouse_position(lparam: LPARAM) -> (f32, f32) {
    ((lparam.0 & 0xFFFF) as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as i16 as f32)
}

/// A wheel message's point, which is on the screen, in the client area.
fn wheel_position(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let mut point = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
    let _ = unsafe { ScreenToClient(hwnd, &mut point) };
    (point.x as f32, point.y as f32)
}

fn wheel_delta(wparam: WPARAM) -> f32 {
    ((wparam.0 >> 16) & 0xFFFF) as i16 as f32
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if theme::changed(msg, lparam) {
        theme::apply(hwnd);
        theme::redraw(hwnd);
    }

    if let Some(result) = tool_window::message(hwnd, msg, wparam, lparam, SECTION_PRINTER_WINDOW) {
        return result;
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps) };

            if let Some(Err(e)) = with_window(PrinterWindow::draw) {
                crate::log!("drawing the Printer window: {e}");
            }

            let _ = unsafe { EndPaint(hwnd, &ps) };
            return LRESULT(0);
        }
        WM_SIZE => {
            with_window(PrinterWindow::resized);
        }
        WM_MOUSEMOVE if tool_window::drag(hwnd, min_size(hwnd), |_, _| {}) => return LRESULT(0),
        WM_MOUSEMOVE => {
            let (x, y) = mouse_position(lparam);
            with_window(|w| {
                if !w.drag_page() && !w.drag_bar(y) {
                    w.mouse_move(x, y);
                }
            });
        }
        WM_MOUSELEAVE => {
            with_window(|w| {
                w.tracking = false;

                if w.hover.take().is_some() | std::mem::take(&mut w.bar_hover) {
                    w.invalidate();
                }
            });
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_position(lparam);
            with_window(|w| w.mouse_down(x, y, wparam.0 as u32));
            return LRESULT(0);
        }
        // A double click is a second press.
        WM_LBUTTONDBLCLK => {
            let (x, y) = mouse_position(lparam);
            with_window(|w| w.mouse_down(x, y, wparam.0 as u32));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_position(lparam);

            if let Some(Some(action)) = with_window(|w| w.mouse_up(x, y)) {
                act(hwnd, action);
            }

            return LRESULT(0);
        }
        // A right click on a page not selected selects and shows it alone;
        // on one selected, the menu is for all of them.
        WM_RBUTTONUP => {
            let (x, y) = mouse_position(lparam);
            let on_page = with_window(|w| {
                let id = w.page_at(x, y)?;

                if !w.selected.contains(&id) {
                    w.select_and_show(Some(id));
                }

                Some(())
            });

            if let Some(Some(())) = on_page
                && let Some(action) = page_menu(hwnd)
            {
                act(hwnd, action);
            }

            return LRESULT(0);
        }
        // The mouse taken away while a button is held: it is let go.
        WM_CAPTURECHANGED => {
            if tool_window::end_drag(hwnd) {
                tool_window::save_frame(hwnd, SECTION_PRINTER_WINDOW);
            }

            with_window(|w| {
                w.pan = None;

                if w.pressed.take().is_some() | w.bar_drag.take().is_some() {
                    w.invalidate();
                }
            });
        }
        // The column scrolls, 120 DIPs a notch. A page shown scrolls too
        // (with Shift across), and Ctrl with the wheel, or a touchpad's
        // pinch, zooms it around the pointer, 10% a notch.
        WM_MOUSEWHEEL => {
            let (x, y) = wheel_position(hwnd, lparam);
            let delta = wheel_delta(wparam);
            let keys = (wparam.0 & 0xFFFF) as u32;
            with_window(|w| {
                let dpi = w.window_dpi();

                if contains(&w.layout().list, x, y) {
                    w.scroll_by(-scale(delta, dpi));
                } else if w.viewing.is_some() && contains(&w.page_area(), x, y) {
                    if keys & MK_CONTROL != 0
                        && let Some(v) = &mut w.viewing
                    {
                        v.fit = Fit::None;
                        let zoom = v.zoom * 1.1f32.powf(delta / 120.0);
                        w.zoom_to(zoom, x, y);
                    } else if keys & MK_SHIFT != 0 {
                        w.scroll_page_by(scale(delta, dpi), 0.0);
                    } else {
                        w.scroll_page_by(0.0, scale(delta, dpi));
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEHWHEEL => {
            let (x, y) = wheel_position(hwnd, lparam);
            let delta = wheel_delta(wparam);
            with_window(|w| {
                if w.viewing.is_some() && contains(&w.page_area(), x, y) {
                    let dpi = w.window_dpi();
                    w.scroll_page_by(-scale(delta, dpi), 0.0);
                }
            });
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let (x, y) = min_size(hwnd);
            info.ptMinTrackSize = POINT { x, y };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };

            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }

            // A move or size goes on from the new frame.
            tool_window::frame_changed(hwnd);
            return LRESULT(0);
        }
        WM_CLOSE => {
            close(hwnd);
            return LRESULT(0);
        }
        // The window goes with the emulator window as the app quits: its
        // Direct2D objects are released now, as the Keyboard window's are.
        WM_NCDESTROY => {
            let state = WINDOW.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.take()));
            drop(state);
        }
        _ => {}
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// The keys held with a mouse message (`MK_CONTROL`, `MK_SHIFT`).
const MK_CONTROL: u32 = 0x0008;
const MK_SHIFT: u32 = 0x0004;
