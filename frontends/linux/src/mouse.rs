//! Holding the mouse for the Juku (spec §6.5, §13): while it is captured, the
//! cursor stays where it is, hidden, and its movement comes from here. GTK
//! has no such thing, so this asks the display server: Wayland through the
//! pointer constraints and relative pointer protocols, X11 by putting the
//! cursor back in the middle of the picture whenever it has gone far from it.

use std::ffi::{CStr, c_int, c_uint, c_ulong, c_void};

use gdk_wayland::prelude::*;
use gdk_wayland::wayland_client::globals::{GlobalListContents, registry_queue_init};
use gdk_wayland::wayland_client::protocol::wl_registry::{self, WlRegistry};
use gdk_wayland::wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use gdk_wayland::{WaylandDevice, WaylandDisplay, WaylandSurface};
use gtk::prelude::*;
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_locked_pointer_v1::{self, ZwpLockedPointerV1};
use wayland_protocols::wp::pointer_constraints::zv1::client::zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{self, ZwpRelativePointerV1};

/// Movement the display server has told of, in counts of the mouse, not yet
/// taken.
#[derive(Default)]
struct Moved {
    x: f64,
    y: f64,
}

// ---- Wayland ----------------------------------------------------------------------

struct Wayland {
    queue: EventQueue<Moved>,
    moved: Moved,
    constraints: ZwpPointerConstraintsV1,
    lock: ZwpLockedPointerV1,
    relative_manager: ZwpRelativePointerManagerV1,
    relative: ZwpRelativePointerV1,
}

impl Dispatch<ZwpRelativePointerV1, ()> for Moved {
    fn event(moved: &mut Moved, _: &ZwpRelativePointerV1, event: zwp_relative_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Moved>) {
        // Without the desktop's acceleration, as raw input is on Windows.
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx_unaccel, dy_unaccel, .. } = event {
            moved.x += dx_unaccel;
            moved.y += dy_unaccel;
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for Moved {
    fn event(_: &mut Moved, _: &ZwpLockedPointerV1, _: zwp_locked_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Moved>) {}
}

impl Dispatch<WlRegistry, GlobalListContents> for Moved {
    fn event(_: &mut Moved, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Moved>) {}
}

delegate_noop!(Moved: ZwpPointerConstraintsV1);
delegate_noop!(Moved: ZwpRelativePointerManagerV1);

impl Wayland {
    /// Locks the pointer to the window's surface. It takes hold once the
    /// pointer is in the window.
    fn new(display: &WaylandDisplay, window: &gtk::ApplicationWindow) -> Option<Wayland> {
        let surface = window.surface()?.downcast::<WaylandSurface>().ok()?.wl_surface()?;
        let pointer = display.default_seat()?.pointer()?.downcast::<WaylandDevice>().ok()?.wl_pointer()?;
        let connection = Connection::from_backend(display.wl_display()?.backend().upgrade()?);
        let (globals, queue) = registry_queue_init::<Moved>(&connection).ok()?;
        let handle = queue.handle();
        let constraints: ZwpPointerConstraintsV1 = globals.bind(&handle, 1..=1, ()).ok()?;
        let relative_manager: ZwpRelativePointerManagerV1 = globals.bind(&handle, 1..=1, ()).ok()?;
        let lock = constraints.lock_pointer(&surface, &pointer, None, Lifetime::Persistent, &handle, ());
        let relative = relative_manager.get_relative_pointer(&pointer, &handle, ());
        Some(Wayland { queue, moved: Moved::default(), constraints, lock, relative_manager, relative })
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        self.relative.destroy();
        self.relative_manager.destroy();
        self.lock.destroy();
        self.constraints.destroy();
        let _ = self.queue.flush();
    }
}

// ---- X11 ---------------------------------------------------------------------------

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
}

type GetDisplay = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type GetWindow = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type WarpPointer = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_int, c_int, c_uint, c_uint, c_int, c_int) -> c_int;

/// The function `name` of a library that GTK has loaded, if it has: a GTK
/// built without X11 loads none of those used here.
fn loaded(name: &CStr) -> Option<*mut c_void> {
    let function = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
    (!function.is_null()).then_some(function)
}

struct X11 {
    display: *mut c_void,
    window: c_ulong,
    warp_pointer: WarpPointer,
    /// The middle of the picture, in the picture's coordinates and in the
    /// window's pixels.
    middle: (f64, f64),
    middle_pixels: (c_int, c_int),
    /// How far from the middle the cursor may go.
    reach: f64,
    /// Where the cursor was last seen, and whether it is being put back.
    last: (f64, f64),
    returning: bool,
    moved: Moved,
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl X11 {
    fn new(window: &gtk::ApplicationWindow, area: &gtk::GLArea) -> Option<X11> {
        let surface = window.surface()?;
        let display = surface.display();

        if surface.type_().name() != "GdkX11Toplevel" {
            return None;
        }

        // The types are those of GTK's and Xlib's headers.
        let (get_display, get_window, warp_pointer) = unsafe {
            (
                std::mem::transmute::<*mut c_void, GetDisplay>(loaded(c"gdk_x11_display_get_xdisplay")?),
                std::mem::transmute::<*mut c_void, GetWindow>(loaded(c"gdk_x11_surface_get_xid")?),
                std::mem::transmute::<*mut c_void, WarpPointer>(loaded(c"XWarpPointer")?),
            )
        };
        let middle = (area.width() as f64 / 2.0, area.height() as f64 / 2.0);
        let at = area.compute_point(window, &gtk::graphene::Point::new(middle.0 as f32, middle.1 as f32))?;
        let (dx, dy) = window.surface_transform();
        let scale = surface.scale_factor() as f64;
        let pixels = |at: f32, d: f64| ((at as f64 + d) * scale) as c_int;

        let mut x11 = X11 {
            display: unsafe { get_display(display.as_ptr().cast()) },
            window: unsafe { get_window(surface.as_ptr().cast()) },
            warp_pointer,
            middle,
            middle_pixels: (pixels(at.x(), dx), pixels(at.y(), dy)),
            reach: middle.0.min(middle.1) / 2.0,
            last: middle,
            returning: false,
            moved: Moved::default(),
        };
        x11.put_back();
        Some(x11)
    }

    /// Asks the server to put the cursor in the middle. Movement that was on
    /// its way comes first.
    fn put_back(&mut self) {
        let (x, y) = self.middle_pixels;
        unsafe { (self.warp_pointer)(self.display, 0, self.window, 0, 0, 0, 0, x, y) };
        self.returning = true;
    }

    /// The cursor is at `at` of the picture.
    fn cursor_at(&mut self, at: (f64, f64)) {
        if self.returning && distance(at, self.middle) < self.reach / 2.0 {
            self.returning = false;
            self.last = self.middle;
        }

        self.moved.x += at.0 - self.last.0;
        self.moved.y += at.1 - self.last.1;
        self.last = at;

        if !self.returning && distance(at, self.middle) > self.reach {
            self.put_back();
        }
    }
}

// ---- Either --------------------------------------------------------------------------

enum Server {
    Wayland(Box<Wayland>),
    X11(X11),
}

/// The mouse, held until this is dropped.
pub struct Capture(Server);

impl Capture {
    /// Holds the mouse over `area` in `window`, or None if the display server
    /// cannot.
    pub fn new(window: &gtk::ApplicationWindow, area: &gtk::GLArea) -> Option<Capture> {
        let server = match RootExt::display(window).downcast_ref::<WaylandDisplay>() {
            Some(display) => Server::Wayland(Box::new(Wayland::new(display, window)?)),
            None => Server::X11(X11::new(window, area)?),
        };
        Some(Capture(server))
    }

    /// GTK has seen the cursor at `x`, `y` of the picture.
    pub fn cursor_at(&mut self, x: f64, y: f64) {
        if let Server::X11(x11) = &mut self.0 {
            x11.cursor_at((x, y));
        }
    }

    /// How far the mouse has moved since the last call.
    pub fn take_movement(&mut self) -> (f64, f64) {
        let moved = match &mut self.0 {
            Server::Wayland(wayland) => {
                // GDK reads the connection, which sorts what is for this queue.
                let _ = wayland.queue.dispatch_pending(&mut wayland.moved);
                &mut wayland.moved
            }
            Server::X11(x11) => &mut x11.moved,
        };
        let Moved { x, y } = std::mem::take(moved);
        (x, y)
    }
}
