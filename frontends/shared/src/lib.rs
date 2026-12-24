//! What the front-ends in Rust do alike and the core does not need (spec §2,
//! "Shared Rust code"). The modules show no window: what goes wrong comes
//! back as a `drives::Alert`, which the front-end shows. What they need of
//! the system is `platform::Platform`, which the front-end implements and
//! installs before it uses anything else here.

/// Writes a line to the front-end's log.
macro_rules! log {
    ($($arg:tt)*) => {
        $crate::platform::current().log(&format!($($arg)*))
    };
}

pub mod drives;
pub mod keyboard_info;
pub mod keymap;
pub mod platform;
pub mod printed_pages;
pub mod profiles;
pub mod recent_disks;
pub mod roms;
pub mod settings;
pub mod settings_form;
pub mod snapshot_files;
pub mod strings;
#[cfg(test)]
mod testing;
