# Juku

An emulator of the Juku E5101/E5104, the Estonian school computer of the
late 1980s, for macOS, Windows and Linux. The Juku has an Intel 8080 class CPU,
RomBios in ROM and EKDOS, a CP/M compatible system, on 5.25" floppies.

![RomBios at its prompt, on the emulated monitor](docs/images/boot.png)

## Features

- **Hardware emulation:** the 8080 CPU with its instruction timings, the
  video and sound timers, the interrupt controller, the floppy disk
  controller, the keyboard and the mouse. It is based on the Juku's ROMs,
  disk images, documentation and schematics, and programs that
  synchronize with the video beam should run as they would on the real
  machine. The 192 KB RAM disk that some main boards had, EKDOS's drive
  C:, can be turned on. The cassette interface, the school network and
  the external memory pages are not emulated.
- **Display:** a model of the Juku's МС6105 monitor, with a curved tube,
  scanlines and phosphor glow, its brightness, contrast and picture
  controls, and a choice of plastics and rooms around it. CRT profiles
  save the picture's settings. The monitor can also be turned off to show
  plain pixels.
- **Floppy drives:** two drives, with sounds for the motor, the head and
  the door.
- **Printer:** an Epson FX-800 dot matrix printer that prints on A4
  sheets at the real printer's speed, with sounds. The pages can be saved
  as PDF or PNG.
- **Snapshots:** the complete state of the machine, disks included,
  saved to a file, with quick save and quick load. Finder, Explorer
  and GNOME's Files show the screen as the file's thumbnail.
- **ROMs:** RomBios 3.43m (the default) and 3.43, and the earlier JMON 3.3
  monitor with BASIC, are included. Other system ROMs and expansion ROMs,
  such as JBASIC, can be loaded.
- **Keyboard and mouse:** the Juku's keyboard layout, Estonian letters
  included, mapped to your keys by position, and the Juku mouse. The
  Keyboard window shows which key to press for each Juku key.
- **Debugger:** Juku programs can be debugged in VS Code (see
  [Development](docs/Development.md#debugging-juku-programs)).
- **Languages:** English and Estonian.

| | |
|---|---|
| ![A raster demo: a bouncing bar with scrolling text](docs/images/scroller.png) | ![EKDOS booted from a floppy](docs/images/ekdos.png) |

## Installation

Download the latest release from the
[Releases](https://github.com/sinijarv-juku/juku-emu/releases) page.

- **macOS 14 or later:** open `Juku-<version>-macos-arm64.dmg` on a Mac
  with Apple silicon, or `Juku-<version>-macos-x64.dmg` on one with an
  Intel processor, and drag Juku to Applications. To see which you have,
  choose Apple menu → About This Mac: it names the chip or the processor.
  The Intel version has not been tried on an Intel Mac yet; if it does not
  work there, please report it on the
  [Issues](https://github.com/sinijarv-juku/juku-emu/issues) page.
- **Windows 10 or 11**, x64: run `Juku-<version>-windows-x64-setup.exe`,
  or unpack the `.zip` anywhere and run `Juku.exe`. The installer makes
  Juku open `.juk` disk images and `.jukusnap` snapshots; with the zip,
  Settings has a button for that. The Windows downloads are not signed
  yet, so Windows may warn that it does not know the publisher: choose
  More info, then Run anyway.
- **Linux with GTK 4.12 or later**, such as Ubuntu 24.04, and OpenGL 4.3:
  install `Juku-<version>-linux-x64.deb`, or `-arm64.deb` on an ARM
  computer, with `sudo apt install ./Juku-<version>-linux-x64.deb`. On a
  distribution without `.deb` packages, unpack the `.tar.gz` into
  `~/.local`: `tar -xzf Juku-<version>-linux-x64.tar.gz -C ~/.local`.

Disk images are not included. The
[juku3000](https://github.com/infoaed/juku3000) project, which preserves
the Juku's software and documents, collects them, and its software catalog
lists where to download them. Juku reads `.juk` images, and raw sector
images as `.img`, `.dsk` or `.cpm`. juku3000 also has the ROMs, among them the JBASIC 1.1
expansion ROM, which is not included here.

## Getting started

Juku starts with the machine switched on. RomBios, the Juku's built-in
monitor program, waits at its `*` prompt.

To start EKDOS, put a system disk in drive A: (Disks → A: → Insert…, or
drag the disk image onto the window). Then type `T`, `D` and `D`: boot,
from disk, double-sided. EKDOS starts at its `A>` prompt.

[Using Juku](docs/Usage.md) describes the disks, the keyboard and the
mouse, the printer, the display, snapshots, the settings and the
keyboard shortcuts.

## More

- [Using Juku](docs/Usage.md): how to use the emulator, its menus,
  settings and keyboard shortcuts.
- [Development](docs/Development.md): building Juku, its tests, and
  debugging Juku programs in VS Code.
- [The Juku](docs/Juku_machine_description.md): our best understanding
  of how the real machine works, its memory and ports, devices, keyboard,
  video and RomBios, and where each piece of it comes from.
- [The display](docs/Juku_display_description.md): the МС6105 monitor and
  its tube, from their documents and photos, as the emulator's picture is
  modeled on them.
- [The emulator's design](docs/Emulator_spec.md): how it is built, and the
  decisions taken.
- [juku3000](https://github.com/infoaed/juku3000) (in Estonian): the
  Juku's history and documents, its operating system EKDOS, disk images,
  ROMs and a catalog of the software recovered from old disks, tapes and
  ROMs.
- [juku-sdk](https://github.com/sinijarv-juku/juku-sdk): the assembler, a
  disk image tool and the VS Code extension, for writing Juku programs.

## License

MIT, see [LICENSE](LICENSE). The ROM images in `resources/roms` are not
covered by it; their [README](resources/roms/README.md) says where they
come from and why they are included. The keyboard window's lettering is
made from Sofia Sans, under the SIL Open Font License
([core/src/keyboard/Sofia-Sans-OFL.txt](core/src/keyboard/Sofia-Sans-OFL.txt)).
