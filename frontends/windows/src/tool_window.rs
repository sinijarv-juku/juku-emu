//! What the Keyboard and Printer windows share (spec §11.3): windows beside
//! the emulator window that never take the keyboard from it, so typing goes
//! on while they are open.
//!
//! They have `WS_EX_NOACTIVATE` and answer `WM_MOUSEACTIVATE` with
//! `MA_NOACTIVATE`. Windows' own move and size loop activates a window all
//! the same, so they move and size themselves (`begin_drag`, `drag`), and
//! when something else activates one, the emulator window gets the keyboard
//! back. Their title bars are drawn active while the app is, as the Mac's
//! panels look beside the window they serve. Each keeps its frame in a
//! section of its own in Juku.ini.

use std::cell::Cell;

use juku_frontend::settings;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, ReleaseCapture, SetActiveWindow, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The key of a window's frame in its section of `Juku.ini`: the Mac's
/// "NSWindow Frame Juku", as `left,top,right,bottom` of its normal position.
pub const WINDOW_FRAME: &str = "Frame";

/// A move or size by the mouse, which the window does itself.
#[derive(Clone, Copy)]
struct Drag {
    hwnd: HWND,
    /// What was pressed: the title bar or an edge (`HTCAPTION`, `HTLEFT`…).
    hit: u32,
    cursor: POINT,
    frame: RECT,
}

thread_local! {
    // In Windows' modal loop that moves or sizes a window.
    static SIZING: Cell<bool> = const { Cell::new(false) };
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
    // Whether the app is the active one, which the title bars show.
    static APP_ACTIVE: Cell<bool> = const { Cell::new(true) };
}

/// Shows the window without activating it, its title bar drawn as the app's
/// state says.
pub fn show(hwnd: HWND) {
    APP_ACTIVE.set(app_is_active());

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(APP_ACTIVE.get() as usize)), None);
    }
}

/// Whether the foreground window is one of the app's.
fn app_is_active() -> bool {
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), None) == GetCurrentThreadId() }
}

/// The frame Juku.ini keeps in `section`, if it is still on a monitor.
pub fn saved_frame(section: &str) -> Option<RECT> {
    let text = settings::get(section, WINDOW_FRAME)?;
    let n: Vec<i32> = text.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let rect = match n[..] {
        [left, top, right, bottom] if right > left && bottom > top => RECT { left, top, right, bottom },
        _ => return None,
    };
    (!unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_invalid()).then_some(rect)
}

pub fn save_frame(hwnd: HWND, section: &str) {
    let mut r = RECT::default();

    if unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
        settings::set(section, WINDOW_FRAME, Some(&format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)));
    }
}

/// Starts moving or sizing the window for a press on its title bar or an
/// edge; false for any other part of the frame.
fn begin_drag(hwnd: HWND, hit: u32) -> bool {
    if hit != HTCAPTION && !(HTLEFT..=HTBOTTOMRIGHT).contains(&hit) {
        return false;
    }

    let (mut cursor, mut frame) = (POINT::default(), RECT::default());

    unsafe {
        let _ = GetCursorPos(&mut cursor);
        let _ = GetWindowRect(hwnd, &mut frame);
        SetCapture(hwnd);
    }

    DRAG.set(Some(Drag { hwnd, hit, cursor, frame }));
    true
}

fn dragging(hwnd: HWND) -> bool {
    DRAG.get().is_some_and(|d| d.hwnd == hwnd)
}

/// Follows the mouse while the window is moved or sized; false if it is
/// not. The window is at least `min` (frame included), and `keep` may
/// change the frame further for the edge dragged (`WMSZ_LEFT`…), as a
/// window does for `WM_SIZING`.
pub fn drag(hwnd: HWND, min: (i32, i32), keep: impl Fn(u32, &mut RECT)) -> bool {
    let Some(d) = DRAG.get().filter(|d| d.hwnd == hwnd) else {
        return false;
    };
    let mut cursor = POINT::default();
    let _ = unsafe { GetCursorPos(&mut cursor) };
    let (dx, dy) = (cursor.x - d.cursor.x, cursor.y - d.cursor.y);
    let mut r = d.frame;
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;

    if d.hit == HTCAPTION {
        let _ = unsafe { SetWindowPos(hwnd, None, r.left + dx, r.top + dy, 0, 0, flags | SWP_NOSIZE) };
        return true;
    }

    // HTLEFT … HTBOTTOMRIGHT are in the order of WMSZ_LEFT … WMSZ_BOTTOMRIGHT.
    let edge = d.hit - HTLEFT + WMSZ_LEFT;
    let left = matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT);
    let top = matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT);

    match edge {
        WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT => r.left += dx,
        WMSZ_RIGHT | WMSZ_TOPRIGHT | WMSZ_BOTTOMRIGHT => r.right += dx,
        _ => {}
    }

    match edge {
        WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT => r.top += dy,
        WMSZ_BOTTOM | WMSZ_BOTTOMLEFT | WMSZ_BOTTOMRIGHT => r.bottom += dy,
        _ => {}
    }

    // At least the smallest size, the edges not dragged staying where they are.
    let (min_w, min_h) = min;

    if r.right - r.left < min_w {
        if left { r.left = r.right - min_w } else { r.right = r.left + min_w }
    }

    if r.bottom - r.top < min_h {
        if top { r.top = r.bottom - min_h } else { r.bottom = r.top + min_h }
    }

    keep(edge, &mut r);
    let _ = unsafe { SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags) };
    true
}

/// Ends a move or size of the window, if one goes on; true if one did.
pub fn end_drag(hwnd: HWND) -> bool {
    if !dragging(hwnd) {
        return false;
    }

    DRAG.set(None);
    true
}

/// The window's frame changed under a move or size, for a monitor's DPI:
/// it goes on from the new frame.
pub fn frame_changed(hwnd: HWND) {
    if let Some(d) = DRAG.get().filter(|d| d.hwnd == hwnd) {
        let (mut cursor, mut frame) = (POINT::default(), RECT::default());

        unsafe {
            let _ = GetCursorPos(&mut cursor);
            let _ = GetWindowRect(hwnd, &mut frame);
        }

        DRAG.set(Some(Drag { cursor, frame, ..d }));
    }
}

/// Activates the emulator window if this one is active.
pub fn give_back_keyboard(hwnd: HWND) {
    unsafe {
        if GetActiveWindow() == hwnd
            && let Ok(owner) = GetWindow(hwnd, GW_OWNER)
        {
            let _ = SetActiveWindow(owner);
        }
    }
}

/// The messages such a window answers as the others do. `section` is where
/// it keeps its frame. Returns the result of a message answered here, or
/// None for one that goes on to the window's own handling and then to
/// `DefWindowProcW`. The window itself follows the mouse with `drag` on
/// `WM_MOUSEMOVE`, ends a drag on `WM_CAPTURECHANGED` and calls
/// `frame_changed` after `WM_DPICHANGED`.
pub fn message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, section: &str) -> Option<LRESULT> {
    match msg {
        // A click never takes the keyboard from the emulator window.
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        // The window is never active, but its title bar is drawn active
        // while the app is, as a tool window's is beside the window it serves.
        WM_ACTIVATEAPP => {
            APP_ACTIVE.set(wparam.0 != 0);
            unsafe { SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(wparam.0)), None) };
            None
        }
        WM_NCACTIVATE => Some(unsafe { DefWindowProcW(hwnd, msg, WPARAM(APP_ACTIVE.get() as usize), lparam) }),
        // A press on the title bar or an edge moves or sizes the window.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if begin_drag(hwnd, wparam.0 as u32) => Some(LRESULT(0)),
        WM_LBUTTONUP if end_drag(hwnd) => {
            save_frame(hwnd, section);
            let _ = unsafe { ReleaseCapture() };
            Some(LRESULT(0))
        }
        // Windows' move or size loop (the window menu's Move or Size)
        // activates the window, WS_EX_NOACTIVATE or not: the emulator window
        // gets the keyboard back once it is done, or at once for any other
        // activation.
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE => {
            if !SIZING.get() {
                give_back_keyboard(hwnd);
            }

            None
        }
        WM_ENTERSIZEMOVE => {
            SIZING.set(true);
            None
        }
        WM_EXITSIZEMOVE => {
            SIZING.set(false);
            save_frame(hwnd, section);
            give_back_keyboard(hwnd);
            None
        }
        _ => None,
    }
}
