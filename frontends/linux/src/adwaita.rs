//! The look of GNOME's own apps, on GNOME (spec §13): libadwaita's styles for
//! GTK's widgets. The library is loaded when the app starts, if it is
//! installed, and only its styles are used, none of its widgets, so the app
//! runs without it too, in the look of the desktop's theme.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use juku_frontend::settings_form::Appearance;

unsafe extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;

// AdwColorScheme.
const DEFAULT: c_int = 0;
const FORCE_LIGHT: c_int = 1;
const FORCE_DARK: c_int = 4;

type Init = unsafe extern "C" fn();
type GetDefault = unsafe extern "C" fn() -> *mut c_void;
type SetColorScheme = unsafe extern "C" fn(*mut c_void, c_int);

struct Library {
    style_manager: GetDefault,
    set_color_scheme: SetColorScheme,
}

static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();

/// Whether the desktop is GNOME, or one made from it, as Ubuntu's is.
fn on_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| names.split(':').any(|name| name.eq_ignore_ascii_case("GNOME")))
}

/// Loads the library and gives GTK's widgets its styles, on GNOME. Called
/// once GTK is initialized.
pub fn init() {
    LIBRARY.get_or_init(|| if on_gnome() { load() } else { None });
}

fn load() -> Option<Library> {
    // SAFETY: the functions are libadwaita's, with the types its headers
    // give them; the library stays loaded.
    unsafe {
        let library = dlopen(c"libadwaita-1.so.0".as_ptr(), RTLD_NOW);

        if library.is_null() {
            return None;
        }

        let function = |name: &CStr| Some(dlsym(library, name.as_ptr())).filter(|f| !f.is_null());
        let init = std::mem::transmute::<*mut c_void, Init>(function(c"adw_init")?);
        let loaded = Library {
            style_manager: std::mem::transmute::<*mut c_void, GetDefault>(function(c"adw_style_manager_get_default")?),
            set_color_scheme: std::mem::transmute::<*mut c_void, SetColorScheme>(function(c"adw_style_manager_set_color_scheme")?),
        };
        init();
        Some(loaded)
    }
}

/// Shows Light or Dark, or the desktop's choice, if the library is in use;
/// whether it is.
pub fn apply_appearance(appearance: Appearance) -> bool {
    let Some(Some(library)) = LIBRARY.get() else {
        return false;
    };
    let scheme = match appearance {
        Appearance::Light => FORCE_LIGHT,
        Appearance::Dark => FORCE_DARK,
        Appearance::System => DEFAULT,
    };
    // SAFETY: as in `load`; the style manager lives as long as the app.
    unsafe { (library.set_color_scheme)((library.style_manager)(), scheme) };
    true
}
