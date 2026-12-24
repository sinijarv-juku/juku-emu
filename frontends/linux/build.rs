//! Build script of the Linux app: compiles each entry point of the HLSL
//! shaders (`frontends/windows/src/Shaders.hlsl`, over the passes in
//! `frontends/shared`) to SPIR-V with glslang and turns that into GLSL 4.30
//! with SPIRV-Cross, in `$OUT_DIR/<entry point>.glsl`. Ubuntu has the two
//! tools in the packages glslang-tools and spirv-cross. It packs the app's icons
//! with glib-compile-resources, which GTK's development package brings, and
//! shows the version and the copyright to the crate, as JUKU_VERSION and
//! JUKU_COPYRIGHT.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const SHADERS: &str = "../windows/src/Shaders.hlsl";

/// The list of the app's icons, and their folder.
const ICONS: &str = "src/icons.gresource.xml";
const ICONS_FOLDER: &str = "src/icons";

/// The entry points, and whether each draws to the window.
const ENTRY_POINTS: [(&str, bool); 8] = [
    ("vs_fullscreen", false),
    ("ps_decode", false),
    ("ps_persist", false),
    ("ps_downsample", false),
    ("ps_room", false),
    ("ps_scene", false),
    ("ps_crt", true),
    ("ps_flat", true),
];

/// GLSL's name for the output of an entry point that returns one value.
const OUTPUT: &str = "_entryPointOutput";

/// What a pass that draws to the window gets after it. The pass gives
/// linear light, which Metal and Direct3D encode as they write it to an sRGB
/// target; GtkGLArea's texture is not one.
const WINDOW_MAIN: &str = "
void main()
{
    pass_main();
    vec3 c = clamp(_entryPointOutput.rgb, 0.0, 1.0);
    _entryPointOutput = vec4(mix(12.92 * c, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c)), 1.0);
}
";

fn run(command: &mut Command) {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.output().unwrap_or_else(|e| panic!("{program}: {e} (packages glslang-tools, spirv-cross and libgtk-4-dev)"));

    if !output.status.success() {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        panic!("{program}:\n{}{}", text(&output.stdout), text(&output.stderr));
    }
}

/// Makes `$OUT_DIR/<entry>.glsl`.
fn compile(entry: &str, window: bool, out: &Path) {
    let stage = if entry.starts_with("vs_") { "vert" } else { "frag" };
    let spirv = out.join(format!("{entry}.spv"));
    let glsl = out.join(format!("{entry}.glsl"));

    // HLSL numbers buffers, textures and samplers each from 0; SPIR-V has
    // one numbering, so the textures are moved to 1 and the samplers to 5.
    // The renderer finds them by name.
    run(Command::new("glslang")
        .args(["-D", "-V", "--target-env", "vulkan1.1", "-DCRT_HLSL=1", "-S", stage, "-e", entry])
        .args(["--shift-texture-binding", "1", "--shift-sampler-binding", "5", "-o"])
        .args([&spirv, Path::new(SHADERS)]));
    run(Command::new("spirv-cross").arg(&spirv).args(["--version", "430", "--no-es", "--output"]).arg(&glsl));

    if window {
        // OpenGL counts a window's rows from the bottom; the passes count
        // them from the top.
        let text = fs::read_to_string(&glsl).unwrap();
        let (version, body) = text.split_once('\n').unwrap();
        assert!(body.contains(&format!("out vec4 {OUTPUT};")), "{entry}: no output named {OUTPUT}");
        assert_eq!(body.matches("void main()").count(), 1, "{entry}: main");
        let body = body.replace("void main()", "void pass_main()");
        fs::write(&glsl, format!("{version}\nlayout(origin_upper_left) in vec4 gl_FragCoord;\n{body}{WINDOW_MAIN}")).unwrap();
    }
}

/// The version from the repository's VERSION (spec §3.3), a -dev build's
/// with its commit, and the copyright from the Mac app's Info.plist.
fn set_version(version_file: &str, plist: &str) {
    let version = fs::read_to_string(version_file).unwrap();
    let version = version.trim();
    let commit = Command::new("git").args(["rev-parse", "--short", "HEAD"]).output().ok().filter(|o| o.status.success());

    match commit {
        Some(o) if version.ends_with("-dev") => println!("cargo:rustc-env=JUKU_VERSION={version}+g{}", String::from_utf8_lossy(&o.stdout).trim()),
        _ => println!("cargo:rustc-env=JUKU_VERSION={version}"),
    }

    let text = fs::read_to_string(plist).unwrap();
    let (_, value) = text.split_once("<key>NSHumanReadableCopyright</key>").unwrap();
    let (_, value) = value.split_once("<string>").unwrap();
    println!("cargo:rustc-env=JUKU_COPYRIGHT={}", value.split_once("</string>").unwrap().0.trim());

    for file in [version_file, plist, "../../.git/HEAD", "../../.git/refs/heads"] {
        println!("cargo:rerun-if-changed={file}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SHADERS}");
    println!("cargo:rerun-if-changed=../shared/CRTPasses.h");
    println!("cargo:rerun-if-changed=../shared/CRTShared.h");
    println!("cargo:rerun-if-changed={ICONS}");
    println!("cargo:rerun-if-changed={ICONS_FOLDER}");
    set_version("../../VERSION", "../macos/resources/Info.plist");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    for (entry, window) in ENTRY_POINTS {
        compile(entry, window, &out);
    }

    run(Command::new("glib-compile-resources").args(["--sourcedir", "src", "--target"]).arg(out.join("icons.gresource")).arg(ICONS));
}
