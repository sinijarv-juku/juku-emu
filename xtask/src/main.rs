//! Builds Juku for the system it runs on (spec §3.2): the Mac app
//! (`macos.rs`), the Windows app (`windows.rs`) or the Linux one
//! (`linux.rs`). What they share is here: the command line, the version and
//! the call of cargo with the build's flags. `files.rs` writes the files, and
//! only those that change.
//!
//! Each system's module is compiled on all of them, so what differs by
//! system is asked with `cfg!`, not `#[cfg]`.

mod files;
mod linux;
mod macos;
mod windows;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const USAGE: &str = "\
usage: cargo xtask build [debug]
       cargo xtask dist [arm64|x86_64]
       cargo xtask run [ARGUMENT]...

build  builds Juku for this computer, tuned for its CPU, or with debug
       unoptimized and with debug info: target/Juku.app on a Mac,
       target\\windows\\Juku.exe on Windows, target/linux/bin/juku on Linux.
dist   builds it for other computers, and packs it on Windows (a .zip, and
       an installer if Inno Setup 6 is installed) and on Linux (a .tar.gz,
       and a .deb where dpkg is). On a Mac, arm64 (Apple silicon) or x86_64
       (Intel) names the processor, by default this Mac's; package.sh signs
       and packs the app.
run    runs what was built last, on a Mac with its log.";

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Optimized, tuned for this computer's CPU.
    Tuned,
    /// Unoptimized, with debug info.
    Debug,
    /// Optimized, for other computers.
    Dist,
}

#[derive(Debug, PartialEq)]
enum Task {
    /// The processor is a Mac's, by clang's name.
    Build(Mode, Option<String>),
    Run(Vec<String>),
    Help,
}

impl Task {
    /// The task the arguments name, or none if they are not as `USAGE` says.
    fn parse(args: &[String]) -> Option<Task> {
        let (task, rest) = args.split_first()?;
        let options: Vec<&str> = rest.iter().map(String::as_str).collect();
        match (task.as_str(), options.as_slice()) {
            ("build", []) => Some(Task::Build(Mode::Tuned, None)),
            ("build", ["debug"]) => Some(Task::Build(Mode::Debug, None)),
            ("dist", []) => Some(Task::Build(Mode::Dist, None)),
            ("dist", [arch @ ("arm64" | "x86_64")]) => Some(Task::Build(Mode::Dist, Some(arch.to_string()))),
            ("run", _) => Some(Task::Run(rest.to_vec())),
            ("help" | "-h" | "--help", _) => Some(Task::Help),
            _ => None,
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let done = match Task::parse(&args) {
        Some(Task::Build(mode, arch)) => build(mode, arch),
        Some(Task::Run(args)) => start(&args),
        Some(Task::Help) => {
            println!("{USAGE}");
            Ok(())
        }
        None => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The repository's root, the folder this crate is in.
fn root() -> Result<PathBuf> {
    let xtask = env::var_os("CARGO_MANIFEST_DIR").ok_or("run it as `cargo xtask`")?;
    Ok(Path::new(&xtask).parent().ok_or("xtask is not in a folder")?.to_path_buf())
}

fn build(mode: Mode, arch: Option<String>) -> Result<()> {
    if arch.is_some() && !cfg!(target_os = "macos") {
        return Err("a processor is chosen on macOS only".into());
    }
    // Paths are from the root from here on.
    env::set_current_dir(root()?).map_err(|e| e.to_string())?;
    let version = Version::read()?;
    if cfg!(target_os = "macos") {
        macos::build(mode, arch, &version)
    } else if cfg!(windows) {
        windows::build(mode, &version)
    } else if cfg!(target_os = "linux") {
        linux::build(mode, &version)
    } else {
        Err("Juku is built on macOS, Windows and Linux".into())
    }
}

/// Runs the app that was built last.
fn start(args: &[String]) -> Result<()> {
    let root = root()?;
    if cfg!(target_os = "macos") {
        return macos::start(&root, args);
    }
    let program = if cfg!(windows) { windows::PROGRAM } else { linux::PROGRAM };
    run(Command::new(root.join(program)).args(args))
}

/// The version (VERSION, spec §3.3): MAJOR.MINOR.PATCH, and -dev while it is
/// being made.
pub struct Version {
    pub number: String,
    pub dev: bool,
}

impl Version {
    fn read() -> Result<Version> {
        let text = files::read_text("VERSION")?;
        let text = text.trim();
        Version::parse(text).ok_or_else(|| format!("VERSION: {text} is not MAJOR.MINOR.PATCH, or that and -dev"))
    }

    fn parse(text: &str) -> Option<Version> {
        let (number, dev) = text.strip_suffix("-dev").map_or((text, false), |number| (number, true));
        let part = |p: &str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
        let parts: Vec<&str> = number.split('.').collect();
        (parts.len() == 3 && parts.into_iter().all(part)).then(|| Version { number: number.to_string(), dev })
    }

    /// The version with what is put between it and `dev`.
    pub fn with(&self, separator: &str) -> String {
        if self.dev { format!("{}{separator}dev", self.number) } else { self.number.clone() }
    }
}

/// `cargo build` of `package` with the build's flags: std built from source
/// and, but for debug builds, the release profile, without `Debug`
/// formatting. `flags` are the system's own. The flags are here rather than
/// in .cargo/config.toml, which would give them to `cargo test` too.
pub fn cargo(mode: Mode, package: &str, target: &str, flags: &[&str]) -> Command {
    let mut rustflags = flags.to_vec();
    rustflags.push("-Zlocation-detail=none");
    if mode != Mode::Debug {
        rustflags.push("-Zfmt-debug=none");
    }
    if mode == Mode::Tuned {
        rustflags.push("-Ctarget-cpu=native");
    }
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or("cargo".into()));
    cargo.env("RUSTFLAGS", rustflags.join(" "));
    // This one would be taken instead of RUSTFLAGS.
    cargo.env_remove("CARGO_ENCODED_RUSTFLAGS");
    cargo.args(["build", "-p", package, "--target", target, "-Zbuild-std=std"]);
    if mode != Mode::Debug {
        cargo.arg("--release");
    }
    cargo
}

/// The folder that has what `cargo` built.
pub fn cargo_output(mode: Mode, target: &str) -> PathBuf {
    let folder = env::var_os("CARGO_TARGET_DIR").map_or("target/cargo".into(), PathBuf::from);
    folder.join(target).join(if mode == Mode::Debug { "debug" } else { "release" })
}

/// Runs a program, whose failure is an error.
pub fn run(command: &mut Command) -> Result<()> {
    let status = command.status().map_err(|e| format!("cannot run {}: {e}", name(command)))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed ({status})", name(command))) }
}

/// Runs a program and returns what it writes.
pub fn output(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.output().map_err(|e| format!("cannot run {}: {e}", name(command)))?;
    if !output.status.success() {
        return Err(format!("{} failed ({}): {}", name(command), output.status, String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(output.stdout)
}

fn name(command: &Command) -> String {
    Path::new(command.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Whether there is a program of that name on the PATH.
pub fn on_path(program: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|folder| folder.join(program)).find(|path| fs::metadata(path).is_ok_and(|m| m.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Option<Task> {
        Task::parse(&line.split_whitespace().map(str::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn tasks() {
        assert_eq!(parse("build"), Some(Task::Build(Mode::Tuned, None)));
        assert_eq!(parse("build debug"), Some(Task::Build(Mode::Debug, None)));
        assert_eq!(parse("dist"), Some(Task::Build(Mode::Dist, None)));
        assert_eq!(parse("dist x86_64"), Some(Task::Build(Mode::Dist, Some("x86_64".into()))));
        assert_eq!(parse("run a.juk"), Some(Task::Run(vec!["a.juk".into()])));
        for line in ["", "debug", "build dist", "build arm64", "build debug debug", "dist x64", "dist arm64 x86_64"] {
            assert_eq!(parse(line), None, "{line}");
        }
    }

    #[test]
    fn versions() {
        let version = |text: &str| Version::parse(text).map(|v| (v.with("-"), v.with("~"), v.dev));
        assert_eq!(version("0.8.0"), Some(("0.8.0".into(), "0.8.0".into(), false)));
        assert_eq!(version("10.0.12-dev"), Some(("10.0.12-dev".into(), "10.0.12~dev".into(), true)));
        for text in ["", "1.2", "1.2.3.4", "01.2.3", "1.2.x", "1..3", "1.2.3-beta", "1.2.3-dev-dev", "v1.2.3"] {
            assert_eq!(version(text), None, "{text}");
        }
    }
}
