# Juku emulator

A native emulator of the Juku E5101/E5104, an Estonian school computer from
the late 1980s (Intel 8080 class CPU, RomBios in ROM, EKDOS on floppies), for
macOS, Windows and Linux.

- `core/` is the emulation core: a Rust crate (`juku`) with no dependencies and
  no OS APIs. The macOS app talks to it only through the C ABI in
  `core/src/ffi.rs`, and to the debug server through
  `debugger/dap/src/ffi.rs`. Both are behind the feature `ffi`, which only
  the Mac app's build and the tests turn on (spec §3.1).
- `debugger/` is the guest debugger (spec §12): `dap/` is the crate
  `juku-dap`, a DAP server over TCP with no dependencies but the core and
  juku-sdk's `juku-json` (JSON and the message framing, below). The
  VS Code extension that connects to it is juku-sdk's (`../juku-sdk/vscode`,
  the extension `juku`): its launch settings are what the server takes, so
  a change to them goes into both. The Mac app links `juku-dap`'s static
  library, which holds the core and its C ABI too; the Windows app uses
  the crate's Rust API, as it uses the core's.
- The assembler, `juku-asm`, is part of juku-sdk, a repository of its own
  beside this one (`../juku-sdk`, crate `crates/asm`): a command, and a
  library the debug server's tests assemble the bounce demo with. The demo
  programs are juku-sdk's too (`demos/`), and the crate `juku-demos` has
  their sources and images: the core's raster tests and benchmark run
  them. The debug server's JSON is juku-sdk's crate `juku-json`, which the
  apps link. These are git dependencies on juku-sdk's GitHub repository at a
  release tag; `../.cargo/config.toml`, outside both repositories, patches
  in the copy beside this one (docs/Development.md, "juku-sdk").
- `frontends/macos/` is the macOS layer in Objective-C (`src/`), with Metal
  for the CRT display, and its own resources (`resources/`: the plist, the
  icon, `InfoPlist.strings`).
- `frontends/windows/` is the Windows layer: Rust with the `windows` crate,
  Win32 and Direct3D 12, calling the core's Rust API directly, described
  in spec §11. `frontends/windows/thumbnail/` is Explorer's thumbnail
  handler for snapshots, a DLL. The macOS app is the reference for
  behavior.
- `frontends/linux/` is the Linux layer (spec §13): Rust with
  the `gtk4` crate, the CRT display in OpenGL in a `GtkGLArea`. Its shaders are the Windows
  app's `Shaders.hlsl`, which its `build.rs` turns into GLSL.
- `frontends/shared/` is what the Windows and Linux apps share: the crate
  `juku-frontend` (settings, CRT profiles, ROMs, drives, snapshot files,
  strings, the keyboard's table; spec §2, "Shared Rust code"), which has no
  OS APIs. What differs by system is its trait `Platform`, which each app
  implements in its `platform.rs`. The two CRT headers there are not part
  of the crate: the Mac app and the core use them too.
- `resources/` holds what the front-ends share: the ROM images in `roms/`
  (`ekta31.bin`, `ekta37.bin`, `jmon33.bin`, 16 KB each; `ekta37.bin` is
  the default) and the UI strings in `strings/`. The user can also pick a ROM
  file of their own, and an expansion ROM such as JBASIC, which is not
  bundled.

## Documentation

Read the relevant section before changing behavior, and update it in the same
change. The documents are kept in step with the code. Write them as a
professional technical writer would: neutral and factual, with no hype or
marketing tone, in American spelling (behavior, color, center, gray,
catalog, startup). Describe the code as it is: when it changes, rewrite
the description instead of adding an "as built" note beside it, and keep
the reason for a choice, not the history of how it was reached (git has
that). Nothing has been tried on a real machine, so do not
state that the emulation matches the hardware: say what it is based on,
or that programs should behave as they would there.

- `docs/Emulator_spec.md`: how the emulator is built (layout, build, core
  architecture, FFI, macOS layer, rendering, tests, decisions taken, the
  Windows front-end in §11, the Linux one in §13).
- `docs/Juku_machine_description.md`: how the real machine works (memory and
  I/O maps, devices, keyboard, video, boot, RomBios interface). The spec cites
  it as "MD §n".
- `docs/Juku_display_description.md`: the display, for modeling it: the
  Juku's video signal as the monitor sees it, the МС6105 monitor's and its
  tube's documented data, and what photos show of the picture, the glass
  and the case. All display information goes here; the spec cites it as
  "DD §n".
- `README.md`: for people using the app: its features, installation,
  how to start, and the screenshots in `docs/images/`.
- `docs/Usage.md`: the user's guide: the menus, windows and settings,
  and the shortcuts on each system. Plain, readable English for users,
  not the spec's detail: short sentences, a table where settings or
  commands are listed.
- `docs/Development.md`: building, the tests, juku-sdk as a git dependency
  and debugging Juku programs; for people working on the code.

What the real machine shows (its ROMs, disks, flux dumps, documents) always
comes before MAME, which is not always right. MAME's `juku` driver is the
behavioral reference only for what nothing real settles.

## Commands

```sh
cargo xtask build         # release build tuned for this computer, on any system; on the Mac -> target/Juku.app
cargo xtask build debug   # unoptimized build with debug info
cargo xtask dist          # release build for other computers; on the Mac, dist x86_64 for Intel Macs
cargo xtask run           # run what was built last, on the Mac with its log stream attached

cargo test                                                 # all tests: the core's, the debug server's, juku-frontend's and xtask's
cargo test -p juku --test boot                             # one test file of the core
cargo test -p juku --test cpu_exercisers -- --ignored      # 8080EXM, ~20 s; the test programs are downloaded
cargo test -p juku-dap                                     # the debug server, with a DAP client over a socket
cargo test -p juku-frontend                                # what the Windows and Linux apps share, on any system
python3 ../juku-sdk/vscode/package.py && code --install-extension ../juku-sdk/target/juku.vsix   # the VS Code extension, juku-sdk's
cargo run -p juku --profile test --example bench           # emulation speed, × real time
cargo run -p juku --release -Z build-std=std --target $(rustc -vV | sed -n 's/^host: //p') --example bench   # the same as the app is built: use this to compare before and after

CODE_SIGN_IDENTITY=<hash> ./package.sh [arm64|x86_64]   # signed target/Juku-<version>-macos-{arm64,x64}.dmg, its window laid out by Finder (spec §3.4)

(cd ../juku-sdk && cargo xtask install)                    # the SDK's commands, juku-asm too, on the PATH
juku-asm [-l] [-s] [-g] [-o out.bin] <source.asm>            # assemble to source.bin; -g also writes source.dbg, the debug information (spec §12.6)
juku-disk ls|get|put|rm|new <image> ...                     # files on EKDOS disk images: juku-sdk's, ../juku-sdk/target/bin
juku-dis [-s] [-i rombios.inc] [-p] [-b 0] [-r start-end] <file>   # disassemble: juku-sdk's; base 100 (COM) by default, -s source
python3 tools/scpdisk.py <image.scp> [-t CYL.SIDE | -o out.juk]   # decode a flux dump: per-track summary, a track's bytes, or a sector image
```

On Windows:

```text
cargo xtask build         # -> target\windows\Juku.exe, JukuThumbnail.dll
cargo xtask build debug   # a console program: its log shows in the terminal
cargo xtask dist          # and target\Juku-<version>-windows-x64.zip,
                          # and with Inno Setup 6 installed, ...-setup.exe
powershell -ExecutionPolicy Bypass -File frontends\windows\resources\make_artwork.ps1   # Juku.ico and the installer's images from the Mac icon
cd ..\juku-sdk && cargo xtask install         # the SDK's commands, juku-asm too, on the PATH
```

On Linux:

```text
cargo xtask build            # -> target/linux/{bin,share}
cargo xtask dist             # and target/Juku-<version>-linux-<x64|arm64>.{tar.gz,deb}
cargo build -p juku-linux    # target/cargo/debug/juku, while working on it
cargo test -p juku-linux     # its unit tests
```

- The build needs nightly Rust (`-Z build-std`, `panic = "immediate-abort"`)
  with `rust-src`, pinned by date in `rust-toolchain.toml`, the same date
  as juku-sdk's: change both together; on macOS Xcode's Metal Toolchain component, on Windows the
  Visual Studio Build Tools (the MSVC linker) and the Windows SDK (`rc.exe`),
  on Linux the packages that docs/Development.md names.
  The Windows installer needs Inno Setup 6 (`winget install JRSoftware.InnoSetup`);
  without it `cargo xtask dist` makes the zip only.
- Plain cargo cannot use the release profile, because `immediate-abort` needs
  `build-std`. Run examples with `--profile test`, for example
  `cargo run -p juku --profile test --example boot_dump -- <seconds> <out.pbm>`.
- The Rust crates are one workspace, the root `Cargo.toml`: one
  `Cargo.lock`, the profiles there and in no crate's manifest.
  `.cargo/config.toml` puts cargo's output in `target/cargo`, so `cargo
  clean` leaves the app and the packages in `target/` alone. Plain cargo
  takes the core, the debug server, `juku-frontend` and `xtask`; the Windows
  crates build on Windows only and the Linux one on Linux only, named with
  `-p` (`cargo xtask` does).
- **The build program is `xtask/`** (spec §3.2), std only: `main.rs` has the
  command line and the flags for cargo, `macos.rs`, `windows.rs` and
  `linux.rs` a system's app each, all compiled on every system. A build with
  nothing changed must write nothing in `target/`: write files with
  `files.rs` (`write`, `link`, or `make` with every file and flag the
  output depends on), and get each path in the app from the `Tree`, which
  removes the files that no longer belong there.
- **rust-analyzer on a Mac** checks the whole workspace (`cargo check
  --workspace`), so it shows errors from the Windows crates and the
  `windows` crate's sources. Set `rust-analyzer.check.workspace = false` in
  the editor: it then checks only the package of the file being saved. To
  work on the Windows crates on a Mac, set `rust-analyzer.cargo.target =
  "x86_64-pc-windows-msvc"`; their build script still cannot run there.

## Tests and disk images

- The disk, drive sound, mouse, RAM disk, printer, ZOO and RDEM tests boot from `jukprog1.juk` and
  `jukgame1.juk`, and the JBASIC test needs `jbasic11.bin`. These files are
  not in the repository. `JUKU_TEST_DISKS` names the directory holding them, and the
  tests are skipped when it is not set.
- A skipped test still reports as passed. After touching the floppy
  controller, disk, mouse, video or memory map code, run with the variable
  set. If local
  copies exist in `floppies/` (git-ignored):
  `JUKU_TEST_DISKS=../floppies cargo test -p juku`
  (a relative path is resolved from `core/`).

## Things that are easy to get wrong

- **Single translation unit.** All Objective-C is compiled through
  `frontends/macos/src/Main.m`. A new `.m` file must be `#import`ed there
  (and start with `#pragma once`); the build does not list source files.
  The exception is `frontends/macos/src/thumbnail/`, the Quick Look
  extension, which `cargo xtask` builds as a binary of its own.
- **Quick Look keeps its extension list.** After the thumbnail extension is
  first installed or renamed, Finder shows snapshot thumbnails only after
  logging out and in: the thumbnail agent cannot be restarted (SIP).
- **Resources are hard-linked into the bundle.** A build links any
  ROM, strings or `.lproj` file that was replaced or added again, and
  removes the ones deleted from the sources.
- **Two UI languages.** Every user-visible string goes through `localized()`
  and needs an entry in both `resources/strings/en.strings` and
  `resources/strings/et.strings`. The front-ends share these files; the Mac build
  puts each into the bundle as `<language>.lproj/Localizable.strings`.
- **The ROM images are not ours.** The MIT license covers the code and docs
  only; see `resources/roms/README.md`. Do not add other third-party ROMs,
  disk images or software to the repository.
- **Assembly source is lower case**: mnemonics, registers, directives,
  labels and hex digits (`mvi a, 0ffh`), a space after each operand comma.
  A name made with `equ` is upper case only for a constant, such as a
  count, size, mask or character (`ROWS equ 4`, `ESC equ 1bh`); one for an
  address, a port or an offset is lower case, as a label is (`tto equ
  0ffd9h`, `screen equ 0d800h`), and so are RomBios's, EKDOS's and the
  ports' names in juku-sdk's include files and `resources/symbols/`. Names are
  case-sensitive in juku-asm, so a use must match its definition. RomBios's,
  EKDOS's and the ports' names come from juku-sdk's include files, each
  under a namespace: `include 'rombios.inc' as rb`, `include 'ekdos.inc'
  as dos` and `include 'ports.inc' as io`, then `call rb.tto`, `call
  dos.bdos`, `out io.t2_1`. An anonymous label (`@:`, `jnz
  @-`) only where a name would be noise, one that would have to be made up
  (`.ok`, `.wait2` beside `.wait`). The debug server's tests find
  juku-sdk's `demos/bounce.asm`'s lines by their text (`bounce_line`).
- **System symbols are juku-sdk's.** `resources/symbols/rombios.dbg` and
  `ekdos.dbg` hold the names and values of juku-sdk's `include/rombios.inc`
  and `ekdos.inc`; the test `system_symbols_are_the_sdks` checks it. Change
  both together.
- **Dotfiles are ignored.** `.gitignore` ignores everything starting with a
  dot except itself, `.gitattributes`, `.github/` and `.cargo/`; another
  dotfile needs its own exception. `.cargo/config.toml` sets the target
  directory and the `cargo xtask` alias; the build flags stay in `xtask/`,
  since they depend on the mode and would otherwise apply to `cargo test` too.
- **The keyboard and printer pictures are the core's.**
  `core/src/keyboard/drawing.rs` draws the Keyboard window, and
  `core/src/printer/drawing.rs` the printer in the Printer window, as
  drawing commands that the front-ends only replay (spec §6.4, §6.10);
  change the look there, not in a front-end.
  The keyboard's lettering, `core/src/keyboard/glyphs.rs`, is made by `tools/keycap_glyphs.py`: run it again after
  changing a legend (docs/Development.md), never edit it.
- **The CRT display's host side is the core's.** `core/src/crt.rs`
  works out the uniforms of a draw, the Zoom setting's margins, the
  tube's place and the View menu's window sizes, and `crt/profile.rs`
  reads and writes CRT profiles' files; both front-ends call it (spec §2).
  Change them there, not in `Renderer.m`, `Main.m`, `Profiles.m` or their
  Windows modules. `Core.m` declares `JukuCrtSettings`, `TubeMargins` and
  `JukuProfileValues` as the core lays them out, and checks
  `CRTUniforms`' offsets against `crt::CrtUniforms`.
- **What a snapshot's `meta` section says is the core's**
  (`core/src/snapshot/meta.rs`), and so are matching an expansion ROM's
  file to a snapshot's (`expansion.rs`) and a host key to a keycap's legend
  (`Keycap::says`). `Core.m` declares `JukuSnapshotMeta` as `ffi.rs` lays it
  out. Spec §2, "Which crate shared code goes in", says what else belongs
  there.
- **The monitor badge's lettering and emblem are the core's.**
  `core/src/badge.rs` draws them into a bitmap that both CRT passes use as
  a texture; the shaders only light it. Its letters are made by
  `tools/badge_glyphs.py`: run it again after changing one, never edit
  them.
- **Blender renders on the GPU.** Cycles uses the CPU unless told
  otherwise, even from the command line; render with the GPU: `blender -b
  file.blend -f 1 -- --cycles-device OPTIX` on Windows (its NVIDIA card),
  `METAL` on the Mac. Without the flag, a script run with `-P` has to set
  `scene.cycles.device = 'GPU'` and the Cycles preferences'
  `compute_device_type` itself.
- **One copy of the shaders, for Metal and HLSL.** The CRT passes are
  `frontends/shared/CRTPasses.h`'s, and their constants and uniforms
  `frontends/shared/CRTShared.h`'s; `Shaders.metal` and `Shaders.hlsl`
  hold only the entry points and the decode pass (spec §2). `Renderer.m`
  includes `CRTShared.h` too, and `core/build.rs` writes the core's
  `crt` module's constants from it: change a constant there, never in a
  shader or a front-end. Both headers must stay what Metal and HLSL (and for
  `CRTShared.h`, C) read: a texture is read through `CRT_SAMPLE` or
  `CRT_LOAD`, the uniforms passed as `CRT_UNIFORMS u`, an out parameter
  is `CRT_OUT(type)`; outside `CRTShared.h`'s shaders' section a value is
  numbers alone, a float's with a decimal point and no `f`. The HLSL is
  compiled by `build.rs` with warnings as errors, so the code keeps to
  fxc's rules: `line`, `flat` and `out` are HLSL keywords, and fxc takes
  an early return in a function for a use of an uninitialized value. The
  Linux build compiles the same HLSL with `glslang`, which reads `uint` but
  not `unsigned int`. A change compiles with fxc on Windows only; build the
  Mac app to check Metal.
- **The Windows artwork is made, not drawn.** `frontends/windows/resources/Juku.ico`
  and the installer's `Wizard*Image-*.png` come from the Mac's `Juku.icon`
  through `make_artwork.ps1`; after changing the Mac icon, run it and commit
  what it writes. The Linux icon is put together by `xtask/src/linux.rs` from
  the same layers.
- **Explorer holds the thumbnail DLL.** Once it has drawn snapshot
  thumbnails, `target\windows\JukuThumbnail.dll` stays loaded for a while
  and `cargo xtask` cannot replace it until it is let go. The DLL's class ID is
  written in `frontends/windows/thumbnail/src/lib.rs` and in
  `frontends/windows/src/file_types.rs`; keep them the same.
- **Strings the Mac does not use** go at the end of both `.strings` files,
  under the `/* Not on the Mac */` comment. Their keys are new; the shared
  keys are the Mac's English titles. A Windows or Linux menu item also
  needs its title with the underlined letter marked, keyed `&` plus the
  English title (`"&Machine" = "Ma&chine";`), in the menu-title block at
  the end. The menu bar's letters must not be Alt shortcut letters (spec
  §11.3).
- **Windows dialogs have an icon.** Every alert, message box and task
  dialog shows the icon for what it says: the error icon for something
  that could not be done, the question mark for a question
  (`IDI_QUESTION`; task dialogs have no `TD_` constant for it, see
  `disks::ask_to_save`), the warning or information icon otherwise, and
  the app's icon for About.

## Identifiers

The version is the file `VERSION`, and nowhere else: the app's bundle, the
Quick Look extension, the Windows exe and installer and the Linux packages take it from there
when built. The crates have none (Cargo's 0.0.0). It is a semantic
version, `MAJOR.MINOR.PATCH`, with `-dev` while the next version is being
made (0.5.0-dev after release 0.4.0). The OS fields take numbers only:
they get `MAJOR.MINOR.PATCH` and the build number, 0 for `-dev` and 1 for a
release; the app shows the version, a `-dev` build with its commit. While
it is 0.x, a release need not be compatible with earlier ones; spec §3.3
says what each part means from 1.0.0. To release, first check that
`README.md` and `docs/Usage.md` cover what users see changed since the
last tag (`git log vX.Y.Z..`), then drop `-dev` in a commit of its own,
`build: bump the version to X.Y.Z`, and tag it `vX.Y.Z`; the next commit
starts `X.Y+1.0-dev`. The tag's workflow drafts the GitHub
release with the Windows and Linux files; the signed macOS disk image is added from
the Mac (docs/Development.md, "Releasing").

The draft's notes have the introduction and the Downloads section, which
stay as `release.yml` writes them, and a TODO in place of the changes,
written before the release is published:

- Only what a user of the app sees changed: no refactoring, no code moved,
  no internal crates, no changes to tests, the build or the documentation.
- Neutral and factual, as a technical writer would put it: say what was
  added or changed, in plain items, with no marketing tone, no bold labels
  and no tour of a feature's details; a new feature is a line, with a link
  to the documentation that describes it.
- Installation instructions only for the whole released package, as the
  Downloads section has them; anything narrower is in the README or the
  docs.

The bundle identifier is `io.github.sinijarv-juku.juku-emu`, from the GitHub
organization `sinijarv-juku`, and the document types use the same prefix
(`io.github.sinijarv-juku.juku-emu.disk-image`, `.raw-disk-image`,
`.snapshot`). It names the app's settings, so it does not change once
released. Windows' ProgIDs allow no hyphens and at most 39 characters:
they are `SinijarvJuku.JukuEmu.DiskImage` and `.Snapshot`.

## Commits

- Subject line in the Neovim repository's style: `type(scope): subject`, with
  type one of `build ci docs feat fix perf refactor revert test`, an optional
  scope, imperative voice, under 72 characters.
- A single line most of the time. Add a body only when something about the
  change is not obvious.
- No AI attribution: no `Co-Authored-By` or "generated with" lines.
- Branches are named `type/name`, the type being the commit type of the
  branch's main change: `feat/keyboard-window`, `fix/disk-eject`.
