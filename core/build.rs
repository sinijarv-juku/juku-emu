//! Build script of the core: writes `$OUT_DIR/crt_shared.rs` for `crt`, the
//! constants and uniforms of `frontends/shared/CRTShared.h` that the
//! front-ends use (spec §7.3), in Rust. The header is the one the shaders
//! and the Mac app include, so the Rust side takes its values from it rather
//! than keeping a copy.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const HEADER: &str = "../frontends/shared/CRTShared.h";

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={HEADER}");
    write_shared(Path::new(HEADER), &out);
}

/// A C name in Rust's style: the constant kTubeAspect as TUBE_ASPECT, the
/// field glassOnly as glass_only.
fn rust_name(name: &str, constant: bool) -> String {
    let name = if constant { name.strip_prefix('k').unwrap_or(name) } else { name };
    let mut out = String::new();
    let mut previous = '_';
    for c in name.chars() {
        if c.is_ascii_uppercase() && (previous.is_ascii_lowercase() || previous.is_ascii_digit()) {
            out.push('_');
        }
        out.push(if constant { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() });
        previous = c;
    }
    out
}

/// The Rust type of a C type: float, simd_floatN or unsigned int.
fn rust_type(c: &str) -> String {
    match c {
        "float" => "f32".into(),
        "unsigned int" => "u32".into(),
        _ => match c.strip_prefix("simd_float") {
            Some(n) => format!("[f32; {n}]"),
            None => panic!("CRTShared.h: no Rust type for {c}"),
        },
    }
}

/// A value made of numbers alone, as C has it, in Rust: its braces become
/// brackets. A float needs its decimal point in Rust, and an integer must
/// have none.
fn rust_value(name: &str, value: &str, float: bool) -> String {
    if let Some(c) = value.chars().find(|c| !"0123456789. +-*/{},".contains(*c)) {
        panic!("CRTShared.h: {name}'s value has `{c}`: it must be numbers alone");
    }
    for number in value.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter(|n| !n.is_empty()) {
        if number.contains('.') != float {
            panic!("CRTShared.h: {name}: {number} is not written as {}", if float { "a float" } else { "an integer" });
        }
    }
    value.replace('{', "[").replace('}', "]")
}

/// Writes `crt_shared.rs` from CRTShared.h's lines outside the shaders'
/// section (`#if CRT_SHADER`): each CRT_ENUM as a u32 constant, each
/// CRT_CONSTANT as an f32 constant or an array of them, and the CRTUniforms
/// struct as CrtUniforms. It stops at any other line, so that what `crt`
/// gets is all the header has.
fn write_shared(header: &Path, out: &Path) {
    let text = fs::read_to_string(header).expect("CRTShared.h");
    let mut rust = String::from("// Written by core/build.rs from frontends/shared/CRTShared.h.\n\n");
    let mut depth = 0;
    let mut shaders = 0;
    let mut lines = text.lines().map(|l| l.split("//").next().unwrap().trim());

    while let Some(line) = lines.next() {
        if line.starts_with("#if") {
            depth += 1;
            if line == "#if CRT_SHADER" {
                shaders = depth;
            }
            continue;
        }
        if line.starts_with("#endif") {
            if shaders == depth {
                shaders = 0;
            }
            depth -= 1;
            continue;
        }
        if shaders != 0 || line.is_empty() || line.starts_with('#') || line.starts_with("typedef ") {
            continue;
        }

        if let Some(args) = line.strip_prefix("CRT_ENUM(").and_then(|l| l.strip_suffix(')')) {
            let (name, value) = args.split_once(',').expect("CRT_ENUM(name, value)");
            let value = rust_value(name, value.trim(), false);
            rust += &format!("pub const {}: u32 = {value};\n", rust_name(name, true));
        } else if let Some(declaration) = line.strip_prefix("CRT_CONSTANT ") {
            let mut declaration = declaration.to_string();
            while !declaration.ends_with(';') {
                declaration += " ";
                declaration += lines.next().expect("CRTShared.h: a constant without its `;`");
            }
            let (left, value) = declaration.trim_end_matches(';').split_once(" = ").expect("CRT_CONSTANT type name = value;");
            let (ty, name) = left.rsplit_once(' ').unwrap();
            let (name, ty) = match name.split_once('[') {
                Some((name, count)) => {
                    (name, format!("[{}; {} as usize]", rust_type(ty), rust_name(count.trim_end_matches(']'), true)))
                }
                None => (name, rust_type(ty)),
            };
            let value = rust_value(name, value.trim(), true);
            rust += &format!("pub const {}: {ty} = {value};\n", rust_name(name, true));
        } else if line == "struct CRTUniforms {" {
            rust += "\n#[repr(C)]\n#[derive(Clone, Copy, Default)]\npub struct CrtUniforms {\n";
            for field in lines.by_ref().take_while(|l| *l != "};") {
                let (ty, name) = field.trim_end_matches(';').rsplit_once(' ').expect("CRTUniforms: type name;");
                rust += &format!("    pub {}: {},\n", rust_name(name, false), rust_type(ty));
            }
            rust += "}\n\n";
        } else {
            panic!("CRTShared.h: build.rs cannot read `{line}`");
        }
    }

    fs::write(out.join("crt_shared.rs"), rust).unwrap();
}

