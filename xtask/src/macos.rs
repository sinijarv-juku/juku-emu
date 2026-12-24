//! The Mac app, target/Juku.app (spec §3.2): the Rust library, linked by
//! clang into the Objective-C, which is one translation unit; the Quick Look
//! extension; and the bundle's resources.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, slice, thread};

use crate::files::{Tree, link, make, read, read_text, remove, sources, write};
use crate::{Mode, Result, Version, cargo, cargo_output, output, run};

const APP: &str = "target/Juku.app";
const MAC: &str = "frontends/macos";

/// The oldest macOS it runs on (spec §10): CADisplayLink for an NSView, which
/// paces the frames, came in macOS 14. The Info.plists'
/// LSMinimumSystemVersion says the same.
const MACOS: &str = "14.0";

pub fn build(mode: Mode, arch: Option<String>, version: &Version) -> Result<()> {
    keep_out_of_backups()?;

    // clang and Rust name the processors differently.
    let arch = arch.map_or_else(|| output(Command::new("uname").arg("-m")).map(|o| text(&o)), Ok)?;
    let target = match arch.as_str() {
        "arm64" => "aarch64-apple-darwin",
        "x86_64" => "x86_64-apple-darwin",
        _ => return Err(format!("{arch} is not a processor Juku is built for: arm64 or x86_64")),
    };

    // The core and the debug server, whose crate holds the core, in one
    // static library (spec §12.2).
    run(cargo(mode, "juku-dap", target, &[]).args(["--features", "ffi"]).env("MACOSX_DEPLOYMENT_TARGET", MACOS))?;
    let library = cargo_output(mode, target).join("libjuku_dap.a");

    let mut app = Tree::new(format!("{APP}/Contents"));
    let clang = Clang::new(mode, &arch)?;
    build_program(&mut app, &clang, library)?;
    build_thumbnail(&mut app, &clang, version)?;
    link_resources(&mut app)?;
    build_shaders(&mut app)?;
    build_icon(&mut app)?;
    write(app.path("Info.plist"), info_plist("resources/Info.plist", version, true)?)?;
    app.remove_the_rest()?;
    println!("Built {APP}");
    Ok(())
}

/// Keeps target/ out of Time Machine's backups. cargo does that for its own
/// folder in it only. `make`'s records are not there before the first build.
fn keep_out_of_backups() -> Result<()> {
    if Path::new(crate::files::RECORDS).exists() {
        return Ok(());
    }
    run(Command::new("tmutil").args(["addexclusion", "target"]))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

/// Apple's compiler, with the build's flags.
struct Clang {
    mode: Mode,
    arch: String,
    flags: Vec<String>,
    version: String,
}

impl Clang {
    fn new(mode: Mode, arch: &str) -> Result<Clang> {
        let optimized: &[&str] = match mode {
            Mode::Debug => &["-O0", "-g"],
            Mode::Dist => &["-O2", "-fno-stack-protector"],
            Mode::Tuned => &["-O2", "-march=native", "-fno-stack-protector"],
        };
        let mut flags: Vec<String> = optimized.iter().map(|f| f.to_string()).collect();
        flags.extend(["-arch", arch, "-fobjc-arc", "-fmodules"].map(String::from));
        flags.push(format!("-mmacosx-version-min={MACOS}"));
        let version = text(&output(Command::new("clang").arg("--version"))?);
        Ok(Clang { mode, arch: arch.to_string(), flags, version })
    }

    /// What a program it makes depends on, but for the files: another Xcode
    /// makes it anew.
    fn how(&self) -> String {
        format!("{:?} {} {}", self.mode, self.flags.join(" "), self.version)
    }

    fn compile(&self, source: &str, args: &[&str], frameworks: &[&str], program: &Path) -> Result<()> {
        let mut clang = Command::new("clang");
        clang.args(&self.flags).arg(source).args(args);
        for framework in frameworks {
            clang.args(["-framework", framework]);
        }
        run(clang.arg("-o").arg(program))
    }
}

/// The app's program. All the Objective-C is a single translation unit rooted
/// at Main.m.
///
/// Release builds leave out the symbol table, a sixth of the program. A copy
/// with it, and the same UUID, stays in target/ for symbolicating crash
/// reports: atos -o target/Juku.symbols -l <load address> <addresses>. A dist
/// build's is named after its processor, Juku-x86_64.symbols, so that
/// the two disk images' copies are both kept.
fn build_program(app: &mut Tree, clang: &Clang, library: PathBuf) -> Result<()> {
    let program = app.path("MacOS/Juku");
    let symbols = match clang.mode {
        Mode::Tuned => Some(PathBuf::from("target/Juku.symbols")),
        Mode::Dist => Some(PathBuf::from(format!("target/Juku-{}.symbols", clang.arch))),
        // The debug info goes beside the program.
        Mode::Debug => {
            app.path("MacOS/Juku.dSYM");
            None
        }
    };

    let mut inputs = sources(format!("{MAC}/src"))?;
    inputs.retain(|path| path.extension().is_some_and(|e| e == "m"));
    inputs.extend(["frontends/shared/CRTShared.h".into(), library.clone()]);
    let mut outputs = vec![program.clone()];
    outputs.extend(symbols.clone());
    make("app", &clang.how(), &inputs, &outputs, || {
        let whole = symbols.as_ref().unwrap_or(&program);
        let library = library.to_string_lossy();
        clang.compile(
            &format!("{MAC}/src/Main.m"),
            &["-Wl,-dead_strip", &library],
            &["AppKit", "AudioToolbox", "Metal", "QuartzCore"],
            whole,
        )?;
        if let Some(symbols) = &symbols {
            // Not written over: the app may be running.
            remove(&program)?;
            run(Command::new("strip").arg(symbols).arg("-o").arg(&program))?;
        }
        Ok(())
    })
}

/// The Quick Look thumbnail extension for snapshots: a program of its own,
/// outside the single translation unit. macOS loads only a signed, sandboxed
/// extension, so it is signed here (ad hoc); package.sh signs it again with
/// the real identity. It takes the app's version.
fn build_thumbnail(app: &mut Tree, clang: &Clang, version: &Version) -> Result<()> {
    const EXTENSION: &str = "PlugIns/JukuThumbnail.appex";
    let program = app.path(format!("{EXTENSION}/Contents/MacOS/JukuThumbnail"));
    let plist = app.path(format!("{EXTENSION}/Contents/Info.plist"));
    let signature = app.path(format!("{EXTENSION}/Contents/_CodeSignature/CodeResources"));
    if clang.mode == Mode::Debug {
        app.path(format!("{EXTENSION}/Contents/MacOS/JukuThumbnail.dSYM"));
    }

    let source = format!("{MAC}/src/thumbnail/Thumbnail.m");
    let info = "src/thumbnail/Info.plist";
    let entitlements = format!("{MAC}/src/thumbnail/Thumbnail.entitlements");
    let inputs = [source.clone().into(), format!("{MAC}/{info}").into(), entitlements.clone().into()];
    let how = format!("{} {}", clang.how(), version.with("-"));
    make("thumbnail", &how, &inputs, &[program.clone(), plist.clone(), signature], || {
        // A debug build's would be signed as part of the bundle.
        remove(&program.with_extension("dSYM"))?;
        clang.compile(
            &source,
            &["-fapplication-extension", "-e", "_NSExtensionMain"],
            &["Foundation", "ImageIO", "QuickLookThumbnailing"],
            &program,
        )?;
        if clang.mode != Mode::Debug {
            run(Command::new("strip").arg(&program))?;
        }
        write(&plist, info_plist(info, version, false)?)?;
        let bundle = format!("{APP}/Contents/{EXTENSION}");
        run(Command::new("codesign").args(["--force", "--sign", "-", "--entitlements", &entitlements, &bundle]))
    })
}

/// The resources that go into the bundle as they are, as hard links.
fn link_resources(app: &mut Tree) -> Result<()> {
    let mut put = |from: &Path, folder: &str| {
        let to = app.path(Path::new(folder).join(from.file_name().unwrap_or_default()));
        link(from, &to)
    };
    put(Path::new(&format!("{MAC}/resources/PkgInfo")), "")?;
    for rom in with_extension("resources/roms", "bin")? {
        put(&rom, "Resources/roms")?;
    }
    // The bundled CRT profiles, shared with the other front-ends (spec §6.9).
    for profile in with_extension("resources/crt-profiles", "jukucrt")? {
        put(&profile, "Resources/CRT Profiles")?;
    }
    // The Mac's own strings, in a folder for each language.
    for strings in with_extension(&format!("{MAC}/resources"), "strings")? {
        let language = strings.parent().and_then(Path::file_name).unwrap_or_default();
        put(&strings, &format!("Resources/{}", language.to_string_lossy()))?;
    }
    // The strings shared with the other front-ends become each language's
    // Localizable.strings, beside them.
    for strings in with_extension("resources/strings", "strings")? {
        let language = strings.file_stem().unwrap_or_default().to_string_lossy();
        link(&strings, &app.path(format!("Resources/{language}.lproj/Localizable.strings")))?;
    }
    Ok(())
}

fn with_extension(folder: &str, extension: &str) -> Result<Vec<PathBuf>> {
    let mut files = sources(folder)?;
    files.retain(|path| path.extension().is_some_and(|e| e == extension));
    Ok(files)
}

fn build_shaders(app: &mut Tree) -> Result<()> {
    let source = format!("{MAC}/src/Shaders.metal");
    let inputs = [&source, "frontends/shared/CRTShared.h", "frontends/shared/CRTPasses.h"].map(PathBuf::from);
    let library = app.path("Resources/default.metallib");
    let version = format!("-mmacosx-version-min={MACOS}");
    make("shaders", "", &inputs, slice::from_ref(&library), || {
        run(Command::new("xcrun").args(["metal", &version, "-o"]).arg(&library).arg(&source))
    })
}

/// The app's icon: actool compiles the Icon Composer bundle into Assets.car
/// and a fallback Juku.icns. The paths are absolute because actool hands
/// them to a long-lived service with a folder of its own.
fn build_icon(app: &mut Tree) -> Result<()> {
    let icon = format!("{MAC}/resources/Juku.icon");
    let outputs = [app.path("Resources/Assets.car"), app.path("Resources/Juku.icns")];
    make("icon", "", &sources(&icon)?, &outputs, || {
        let root = env::current_dir().map_err(|e| e.to_string())?;
        let mut actool = Command::new("xcrun");
        actool.arg("actool").arg(root.join(&icon));
        actool.arg("--compile").arg(root.join(APP).join("Contents/Resources"));
        actool.args(["--app-icon", "Juku", "--platform", "macosx", "--minimum-deployment-target", MACOS]);
        actool.arg("--output-partial-info-plist").arg(root.join("target/icon-info.plist"));
        run(actool.args(["--output-format", "human-readable-text", "--errors", "--warnings"]))
    })
}

/// An Info.plist of the Mac front-end's in binary form, with the version
/// (spec §3.3). macOS takes numbers only, so the bundle gets
/// MAJOR.MINOR.PATCH and the build number: 0 for a -dev version, 1 for a
/// release. The app shows JukuVersion: the version, and a -dev build's commit
/// (0.5.0-dev+g046bcd2).
fn info_plist(source: &str, version: &Version, shown: bool) -> Result<Vec<u8>> {
    let source = format!("{MAC}/{source}");
    let mut entries = vec![
        ("CFBundleShortVersionString", version.number.clone()),
        ("CFBundleVersion", if version.dev { "0" } else { "1" }.to_string()),
    ];
    if shown {
        let commit = output(Command::new("git").args(["rev-parse", "--short", "HEAD"])).ok().filter(|_| version.dev);
        let commit = commit.map_or(String::new(), |c| format!("+g{}", text(&c)));
        entries.push(("JukuVersion", version.with("-") + &commit));
    }
    let plist = add_entries(&read_text(&source)?, &entries).ok_or_else(|| format!("{source}: it has no </dict>"))?;

    let mut plutil = Command::new("plutil");
    plutil.args(["-convert", "binary1", "-o", "-", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = plutil.spawn().map_err(|e| format!("cannot run plutil: {e}"))?;
    let sent = child.stdin.take().map(|mut stdin| stdin.write_all(plist.as_bytes()));
    let done = child.wait_with_output().map_err(|e| format!("plutil: {e}"))?;
    if !done.status.success() || !matches!(sent, Some(Ok(()))) {
        return Err(format!("{source}: plutil failed: {}", text(&done.stdout)));
    }
    Ok(done.stdout)
}

/// The property list with more entries at its end. The values are plain text.
fn add_entries(plist: &str, entries: &[(&str, String)]) -> Option<String> {
    let (head, tail) = plist.split_at(plist.rfind("</dict>")?);
    let entries: String = entries.iter().map(|(key, value)| format!("<key>{key}</key><string>{value}</string>\n")).collect();
    Some(format!("{head}{entries}{tail}"))
}

/// Runs the app with its log.
pub fn start(root: &Path, args: &[String]) -> Result<()> {
    let program = root.join(APP).join("Contents/MacOS/Juku");
    read(&program)?;
    let mut log = Command::new("/usr/bin/log");
    log.args(["stream", "--process", "Juku", "--level", "debug", "--predicate", "senderImagePath ENDSWITH \"Juku\""]);
    let mut log = log.spawn().map_err(|e| format!("cannot run log: {e}"))?;
    // It takes a moment to start listening.
    thread::sleep(Duration::from_millis(300));
    let done = run(Command::new(program).args(args));
    _ = log.kill();
    _ = log.wait();
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_to_the_outer_dictionary() {
        let plist = "<plist><dict><key>a</key><dict><key>b</key></dict>\n</dict></plist>";
        let entries = [("c", "1".to_string()), ("d", "2".to_string())];
        let want = "<plist><dict><key>a</key><dict><key>b</key></dict>\n<key>c</key><string>1</string>\n<key>d</key><string>2</string>\n</dict></plist>";
        assert_eq!(add_entries(plist, &entries).unwrap(), want);
        assert_eq!(add_entries("", &entries), None);
    }
}
