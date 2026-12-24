//! The Windows app, in target\windows (spec §11.1): Juku.exe and
//! JukuThumbnail.dll, Explorer's thumbnail handler for snapshots. It needs
//! the Visual Studio Build Tools, for their linker, and the Windows SDK.

use std::{env, slice};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::files::{Tree, copy, make, remove, sources};
use crate::{Mode, Result, Version, cargo, cargo_output, on_path, run};

const OUT: &str = "target/windows";
pub const PROGRAM: &str = "target/windows/Juku.exe";
const INSTALLER: &str = "frontends/windows/installer";

const TARGET: &str = "x86_64-pc-windows-msvc";

/// The C runtime is linked in, except the Universal CRT, which is part of
/// Windows 10 and later: it is taken from ucrtbase.dll (spec §11.1).
const FLAGS: &[&str] = &["-Ctarget-feature=+crt-static", "-Clink-arg=/NODEFAULTLIB:libucrt.lib", "-Clink-arg=ucrt.lib"];

pub fn build(mode: Mode, version: &Version) -> Result<()> {
    // Two runs, so that the DLL is built with its own features of the
    // windows crate only. The line tables go to Juku.pdb and
    // JukuThumbnail.pdb, for reading crash dumps; the exe and the DLL are the
    // same without them. The Mac's library has none.
    for package in ["juku-windows", "juku-thumbnail"] {
        run(cargo(mode, package, TARGET, FLAGS).env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only"))?;
    }

    let built = cargo_output(mode, TARGET);
    let mut out = Tree::new(OUT);
    let mut put = |name: &str| {
        let (from, to) = (built.join(name), out.path(name));
        make(name, "", slice::from_ref(&from), slice::from_ref(&to), || copy(&from, &to)).map(|()| to)
    };
    let exe = put("Juku.exe")?;
    // Explorer keeps the DLL loaded for a while after it has drawn thumbnails.
    let dll = put("JukuThumbnail.dll")
        .map_err(|e| format!("{e}\nIf Explorer's thumbnail process is using JukuThumbnail.dll, try again in a minute."))?;
    for symbols in ["Juku.pdb", "JukuThumbnail.pdb"] {
        if built.join(symbols).exists() {
            put(symbols)?;
        }
    }
    out.remove_the_rest()?;
    println!("Built {} and {}", exe.display(), dll.display());

    if mode == Mode::Dist {
        pack(&[exe, dll], &version.with("-"))?;
    }
    Ok(())
}

fn pack(programs: &[PathBuf], version: &str) -> Result<()> {
    // tar.exe is part of Windows and makes zip files.
    let zip = PathBuf::from(format!("target/Juku-{version}-windows-x64.zip"));
    make("zip", "", programs, slice::from_ref(&zip), || {
        remove(&zip)?;
        let tar = env::var_os("SystemRoot").map_or("tar.exe".into(), |windows| Path::new(&windows).join("System32/tar.exe"));
        run(Command::new(tar).args(["-a", "-c", "-f"]).arg(&zip).args(["-C", OUT, "Juku.exe", "JukuThumbnail.dll"]))
    })?;
    println!("Packed {}", zip.display());

    let Some(compiler) = inno_setup() else {
        eprintln!("Inno Setup 6 is not installed: no installer.");
        return Ok(());
    };
    // The script takes the version from Juku.exe.
    let setup = PathBuf::from(format!("target/Juku-{version}-windows-x64-setup.exe"));
    let mut inputs = sources(INSTALLER)?;
    inputs.extend(programs.iter().cloned());
    inputs.extend(["frontends/windows/resources/Juku.ico".into(), compiler.clone()]);
    make("installer", "", &inputs, slice::from_ref(&setup), || {
        let root = env::current_dir().map_err(|e| e.to_string())?;
        let mut iscc = Command::new(&compiler);
        iscc.arg("/Q");
        iscc.arg(format!("/DSource={}", root.join("target").join("windows").display()));
        iscc.arg(format!("/O{}", root.join("target").display()));
        run(iscc.arg(Path::new("frontends").join("windows").join("installer").join("Juku.iss")))
    })?;
    println!("Made {}", setup.display());
    Ok(())
}

/// Inno Setup's compiler: the one ISCC names, on the PATH, or where its
/// installer puts it, for the user or for all users.
fn inno_setup() -> Option<PathBuf> {
    let installed = |variable: &str, folder: &str| {
        let path = Path::new(&env::var_os(variable)?).join(folder).join("ISCC.exe");
        path.is_file().then_some(path)
    };
    env::var_os("ISCC")
        .map(PathBuf::from)
        .or_else(|| on_path("ISCC.exe"))
        .or_else(|| installed("LOCALAPPDATA", "Programs/Inno Setup 6"))
        .or_else(|| installed("ProgramFiles(x86)", "Inno Setup 6"))
}
