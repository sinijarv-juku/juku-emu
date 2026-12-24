//! The Linux app, in target/linux (spec §13), a tree to be laid over /usr or
//! ~/.local: bin/juku, and in share/ its desktop entry, icon, file types and
//! thumbnailer. docs/Development.md names the packages it needs. A dist build
//! runs on systems whose libraries are as new as this one's, so releases are
//! built on the oldest one supported.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, slice};

use crate::files::{Tree, copy, make, read, read_text, remove, write};
use crate::{Mode, Result, Version, cargo, cargo_output, on_path, output, run};

const OUT: &str = "target/linux";
pub const PROGRAM: &str = "target/linux/bin/juku";
const APP_ID: &str = "io.github.sinijarv-juku.juku-emu";

pub fn build(mode: Mode, version: &Version) -> Result<()> {
    // The processor, in the names of Rust, the downloads and Debian.
    let machine = env::consts::ARCH;
    let (arch, debian) = match machine {
        "x86_64" => ("x64", "amd64"),
        "aarch64" => ("arm64", "arm64"),
        _ => return Err(format!("{machine} is not a processor Juku is built for: x86_64 or aarch64")),
    };

    let target = format!("{machine}-unknown-linux-gnu");
    // Line tables for reading crash dumps go into a file of their own.
    run(cargo(mode, "juku-linux", &target, &[]).env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only"))?;
    let built = cargo_output(mode, &target).join("juku");

    let mut out = Tree::new(OUT);
    build_program(mode, &built, &out.path("bin/juku"), format!("target/juku-linux-{arch}.debug").into())?;
    for (extension, folder) in [("desktop", "applications"), ("xml", "mime/packages"), ("thumbnailer", "thumbnailers")] {
        let name = format!("{APP_ID}.{extension}");
        write(out.path(format!("share/{folder}/{name}")), read(format!("frontends/linux/resources/{name}"))?)?;
    }
    write(out.path(format!("share/icons/hicolor/scalable/apps/{APP_ID}.svg")), icon()?)?;
    if mode == Mode::Dist {
        // What the packages hold besides: the licenses and where the ROMs
        // are from.
        for (name, source) in [
            ("copyright", "LICENSE"),
            ("ROMs.md", "resources/roms/README.md"),
            ("Sofia-Sans-OFL.txt", "core/src/keyboard/Sofia-Sans-OFL.txt"),
        ] {
            write(out.path(format!("share/doc/juku-emu/{name}")), read(source)?)?;
        }
    }
    out.remove_the_rest()?;
    println!("Built {PROGRAM}");

    if mode == Mode::Dist {
        pack(&out.files(), version, arch, debian)?;
    }
    Ok(())
}

/// The program without its symbols, which go to `symbols`.
fn build_program(mode: Mode, built: &Path, program: &Path, symbols: PathBuf) -> Result<()> {
    let mut outputs = vec![program.to_path_buf()];
    if mode != Mode::Debug {
        outputs.push(symbols.clone());
    }
    make("program", &format!("{mode:?}"), &[built.to_path_buf()], &outputs, || {
        // Not written over: the app may be running.
        remove(program)?;
        if mode == Mode::Debug {
            return copy(built, program);
        }
        run(Command::new("objcopy").arg("--only-keep-debug").arg(built).arg(&symbols))?;
        run(Command::new("strip").arg("-o").arg(program).arg(built))
    })
}

/// The icon is the Mac's (Juku.icon): its gradient and two layers, in a
/// rounded square a little inside the edges, as on Windows.
fn icon() -> Result<String> {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
<defs><linearGradient id="case" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1f1f1f"/><stop offset="1" stop-color="#0f0f0f"/></linearGradient></defs>
<g transform="translate(32 32) scale(0.9375)"><rect width="1024" height="1024" rx="205" fill="url(#case)"/>
"##,
    );
    for layer in ["led", "label"] {
        let text = read_text(format!("frontends/macos/resources/Juku.icon/Assets/{layer}.svg"))?;
        for line in text.lines().filter(|line| !line.starts_with("<svg") && !line.starts_with("</svg")) {
            svg += line;
            svg += "\n";
        }
    }
    Ok(svg + "</g></svg>\n")
}

/// Packs the tree, as a .tar.gz and, where dpkg is, a .deb.
fn pack(files: &[PathBuf], version: &Version, arch: &str, debian: &str) -> Result<()> {
    let name = format!("target/Juku-{}-linux-{arch}", version.with("-"));
    let archive = PathBuf::from(format!("{name}.tar.gz"));
    make("archive", "", files, slice::from_ref(&archive), || {
        let mut tar = Command::new("tar");
        tar.args(["-C", OUT, "--owner=0", "--group=0", "--numeric-owner", "--mode=u=rwX,go=rX", "-czf"]);
        run(tar.arg(&archive).args(["bin", "share"]))
    })?;
    println!("Packed {}", archive.display());

    if on_path("dpkg-deb").is_none() || on_path("dpkg-shlibdeps").is_none() {
        eprintln!("dpkg-deb or dpkg-shlibdeps is not installed: no .deb");
        return Ok(());
    }
    let package = PathBuf::from(format!("{name}.deb"));
    make("package", "", slice::from_ref(&archive), slice::from_ref(&package), || {
        // Made in a folder of its own, since a shared folder may not keep the
        // permissions that dpkg-deb asks for.
        let stage = env::temp_dir().join(format!("juku-deb-{}", std::process::id()));
        let made = build_deb(&stage, &archive, &package, version, debian);
        made.and(remove(&stage))
    })?;
    println!("Packed {}", package.display());
    Ok(())
}

fn build_deb(stage: &Path, archive: &Path, package: &Path, version: &Version, debian: &str) -> Result<()> {
    let deb = stage.join("deb");
    let usr = deb.join("usr");
    fs::create_dir_all(&usr).map_err(|e| format!("{}: {e}", usr.display()))?;
    run(Command::new("tar").arg("-C").arg(&usr).arg("-xzf").arg(archive))?;

    // The libraries it needs, by what the program links.
    write(stage.join("debian/control"), "")?;
    let mut shlibdeps = Command::new("dpkg-shlibdeps");
    let needs = output(shlibdeps.current_dir(stage).args(["-O", "deb/usr/bin/juku"]))?;
    let needs = String::from_utf8_lossy(&needs);
    let needs = needs.lines().find_map(|line| line.strip_prefix("shlibs:Depends=")).filter(|needs| !needs.is_empty());
    let needs = needs.ok_or("dpkg-shlibdeps found no libraries")?;

    let size = output(Command::new("du").arg("-sk").arg(&usr))?;
    let size = String::from_utf8_lossy(&size);
    let size = size.split_whitespace().next().unwrap_or("0");
    // -dev sorts before the release as ~dev.
    let version = version.with("~");
    let control = format!(
        "\
Package: juku-emu
Version: {version}
Architecture: {debian}
Maintainer: sinijarv-juku <https://github.com/sinijarv-juku/juku-emu>
Installed-Size: {size}
Depends: {needs}
Section: otherosfs
Priority: optional
Homepage: https://github.com/sinijarv-juku/juku-emu
Description: emulator of the Juku E5101/E5104 school computer
 The Juku is an Estonian school computer of the late 1980s, with an Intel
 8080 class CPU, RomBios in ROM and EKDOS, a CP/M compatible system, on
 floppies. The emulator has its monitor, floppy drives, mouse and printer,
 snapshots, and a debug server for VS Code.
"
    );
    write(deb.join("DEBIAN/control"), control)?;
    run(Command::new("chmod").args(["-R", "u=rwX,go=rX"]).arg(&deb))?;
    output(Command::new("dpkg-deb").args(["--root-owner-group", "--build"]).arg(&deb).arg(package)).map(|_| ())
}
