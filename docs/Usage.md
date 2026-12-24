# Using Juku

This guide covers the emulator's menus, windows and settings. The Mac,
Windows and Linux versions work the same way and have the same menus.
Where they differ, the guide says so.

On Windows and Linux, the left Alt key does what the Command key (⌘) does
on the Mac: ⌘K on the Mac is Alt+K there. All shortcuts are listed in
[Keyboard shortcuts](#keyboard-shortcuts) at the end.

- [Getting started](#getting-started)
- [Disks](#disks)
- [The keyboard](#the-keyboard)
- [The mouse](#the-mouse)
- [The printer](#the-printer)
- [The display](#the-display)
- [The machine](#the-machine)
- [Snapshots](#snapshots)
- [Settings](#settings)
- [Keyboard shortcuts](#keyboard-shortcuts)

## Getting started

When Juku starts, the machine is already switched on. RomBios, the
Juku's built-in monitor program, shows its banner and waits at the `*`
prompt. At the prompt, a single letter is a command.

To start EKDOS, the Juku's disk operating system:

1. Put a system disk in drive A:. Choose Disks → A: → Insert…, or drag
   the disk image onto the Juku window.
2. Type `T` (boot), `D` (from disk) and `D` (double-sided).

EKDOS loads and shows its `A>` prompt. EKDOS is compatible with CP/M, so
commands such as `DIR` work as they do there.

Disk images are not included with Juku. See the README's
[Installation](../README.md#installation) section for where to find them.

## Disks

The Juku has two floppy drives, A: and B:. The Disks menu has a submenu
for each, titled with the name of the disk in it.

| Command | What it does |
|---|---|
| Insert… | Puts a disk image in the drive. |
| New Disk | Puts in a new, formatted, empty disk. |
| Recent Images | Lists the last 10 images you used. |
| Save Disk… | Saves the disk to an image file. |
| Eject | Takes the disk out. |
| Write Protect | Stops programs from writing to the disk. |
| Swap Disks | Exchanges the disks in A: and B:. |

On the Mac and Linux, the title bar has a button for each drive, which
opens the same menu. The drive on it is faint while there is no disk in
it, and its red light is on while the drive works. On Linux, a small
window has no room for the buttons.

You can also drag a disk image onto the Juku window. It goes in A:, or
in B: if you hold Option (Mac) or Alt (Windows and Linux) as you drop it.

Juku reads `.juk` images and raw sector images named `.img`, `.dsk` or
`.cpm`, of 800 KB (double-sided) or 400 KB (single-sided).

### Saving your changes

When you insert a disk, Juku reads the image into memory. Programs then
write to the copy in memory, never to the file. To keep what they wrote,
choose Save Disk…. You can save over the original file or save a new
one.

A disk with unsaved changes has a dot after its name in the Disks menu,
for example `A: prog.juk •`. Before such a disk leaves its drive, or
before Juku quits, Juku asks whether to save it. A new disk that has not
been saved yet has its name in square brackets: `B: [Untitled.juk]`.

Swap Disks keeps each disk's unsaved changes: they move with it to the
other drive.

Write Protect protects the disk in memory from programs, as the tab on a
real floppy does. Your image file is safe either way, so Write Protect
is off for every disk you insert.

Juku remembers which image files were in the drives and puts them back
the next time it starts.

## The keyboard

Keys are mapped to the Juku keyboard by their position, not by the
letter printed on them. The Juku's layout is laid over your keyboard:
on a US keyboard, Ü, Õ, Ö and Ä are on the `[`, `]`, `;` and `'` keys.
The Juku's Caps Lock follows yours.

To see which key to press, choose Input → Keyboard (⌘K or Alt+K). The
Keyboard window shows the Juku keyboard:

- Keys go down as you type, so you can see what the Juku receives.
- Where the key to press on your keyboard is not the one the Juku key's
  legend suggests, a blue tag on the Juku key names it. The Mac Keys
  menu (PC Keys on Windows and Linux) shows the tags where different, on all keys
  or on none.
- Point at a key to see the keys for it on your keyboard, below the
  picture.
- Click a key to press it. Hold the mouse button to hold the key down.
  A click on SHIFT or CTRL keeps it down until you press the next key.
- The LAT, RUS and CAPS lights show RomBios's keyboard mode.

The Keyboard window stays in front of the Juku window but does not take
the keyboard from it, so you can keep typing while it is open.

![The Keyboard window, with the `* :` key under the pointer](images/keyboard.png)

## The mouse

When a program that uses the Juku mouse is running, click in the Juku
window to capture the mouse. The pointer disappears and your mouse moves
the Juku's. Press ⌘M (Alt+M on Windows and Linux) to release it. Switching to
another app also releases it.

Input → Capture Mouse captures and releases the mouse at any time.
Settings → General → Mouse Speed sets how fast the Juku's pointer moves.

## The printer

Juku emulates an Epson FX-800 dot matrix printer on the Juku's user
port. It prints on A4 sheets at the speed of the real printer.

To see the printer, choose Window → Printer on the Mac or View → Printer
on Windows and Linux (⇧⌘P or Alt+Shift+P). The window shows the sheet coming out
of the printer as it prints.

![The Printer window printing an EKDOS help file, with one printed page in the list](images/printer.png)

### Printing

The usual way to print is to start EKDOS and load a printer driver
from the disk first. There are two:

| Driver | Printer | On |
|---|---|---|
| FX800.COM | Epson FX-800 | the programs disk JUKPROG1 and a few others |
| COMPU.COM | Compute-mate 160 | most of the school disks |

Type `fx800` (or `compu`) at the `A>` prompt. The driver asks for the
character set: press 1 for the standard set, or 2 to print the Estonian
letters. It sets up the printer port, resets the printer and returns to
EKDOS, and stays in memory. Programs can then print, and CTRL+P sends
everything shown on the screen to the printer as well, until you press
CTRL+P again.

The drivers also send the Juku's Cyrillic letters to where the printer
has them. With the Estonian set, Ä, Ö and Ü print from the printer's
German characters. The printer has no Õ: FX800.COM prints Ø in its
place, and COMPU.COM an O with a ^ over it. Both drivers work with the
emulated printer.

With a driver loaded, CTRL+SHIFT+F1 prints the screen as a picture,
about 11 × 8.5 cm. So do ERASE (Home on your keyboard), ESC and P
pressed one after another. The bottom eight rows of dots stay in the
printer until something more is printed: press CTRL+P, RETURN and
CTRL+P again in EKDOS to print them. GTR, the graphics editor, prints
its picture the same way with its priNt command, and the driver then
asks for the size: 0 for normal, 1 for twice as large.

Without a driver, RomBios's own printer routine is used. It sends the
characters as they are, so Cyrillic and Estonian letters do not print
as such, and it has to set up the printer port before anything can be
printed. At the `*` prompt, press CTRL+P twice: the first turns on the
echo to the printer and the second turns it off again. After that,
programs can print, and CTRL+P in EKDOS works as above.

The printer understands the FX-800's commands: draft and NLQ (near
letter quality) text, its print styles, bit-image graphics, and the
Cyrillic and Estonian letters that the Juku's printer drivers send. Its
typefaces are the emulator's own, not copies of the FX-800's.

### Printed pages

A sheet leaves the printer when a program sends a form feed, or when you
click Eject Sheet. The pages printed are listed on the right side of the
window. The menu above the list (an icon on the Mac and Linux) sets their
order: oldest or newest first.

- Click a page to view it in place of the printer. Click the printer at
  the top of the list to go back to it.
- Use the buttons above a page to go to the previous or next page, zoom in
  and out, and fit the page or its width to the window. On the Mac, the
  left and right arrow keys also turn the pages.
- Command-click (Ctrl-click on Windows and Linux) or Shift-click selects several
  pages.
- Export… saves the selected pages as one PDF file or as PNG pictures at
  300 dpi. On Linux its menu has the two formats. With no page selected,
  the button is Export All… and saves every page.
- Remove deletes the selected pages from the list.

On the Mac, Export… is the share button above the list. On Linux it is
the arrow button under the list. On both, Remove is the trash button under
the list, and you can drag the list's left edge to make the pages in it
larger.

The pages are kept until Juku quits. The Printer window does not take
the keyboard from the Juku window, so you can type while it prints. On
the Mac, a page you view does take it: press Esc or click the printer in
the list to go back to the printer and type again.

## The display

Juku shows the Juku's picture on a model of its monitor, the МС6105,
with a curved glass tube, scanlines and phosphor glow. View → CRT
Effects (⌘E or Alt+E) turns the monitor off and shows the Juku's pixels
as they are.

- **Window size:** the View menu sets the window to 1×, 1.5×, 2×, 2.5×
  or 3×. A size too large for your screen is gray. You can also resize
  the window by dragging its edge.
- **Zoom:** Zoom In and Zoom Out (⌘+ and ⌘−) step through how much of
  the monitor you see: the tube only, the screen, the screen and the
  bezel, the screen and the badge, or the whole monitor. On the Mac
  and Linux, the magnifying glass in the title bar has a menu of the five.
- **Real Size** (⌘0) fills the screen with the monitor shown at the size
  of the real one. Choose it again to go back.
- **Full screen:** View → Enter Full Screen (⌃⌘F on the Mac, Alt+Enter
  on Windows and Linux).

The monitor's controls, its plastic and the room around it are set in
[Settings → Display](#display).

### CRT profiles

A CRT profile is a saved set of the display settings: everything in
Settings → Display except CRT Effects. Choose one from View → CRT
Profile, from the Profile menu in Settings → Display or, on the Mac and
Linux, from the screen button in the title bar. There, Display Settings…
in the same menus opens Settings → Display. Profiles can
only be chosen while CRT Effects is on.

Four profiles come with Juku. They cannot be changed.

| Profile | What it is |
|---|---|
| Default | The default settings. Choose it to reset the picture. |
| Classroom | The default picture in the school computer class, with the brightness and contrast set for that room. |
| Night | The default picture at home at night, with the brightness and contrast set for a dark room. |
| Raster | The glass alone, without the monitor around it, for when you want to use the Juku rather than look at it. |

To make your own, set up the picture in Settings → Display and choose
View → CRT Profile → Save Profile As…. Once you change a setting, the
profile's name shows "(modified)". Choose the profile again to undo
the changes, or, for one of your own, choose Save Profile to keep them.

Choosing a profile normally leaves the zoom as it is. If Restore Zoom
with Profile is on when you save a profile, choosing it sets the zoom
too. Raster does this.

Your profiles are `.jukucrt` files, in `~/Library/Application
Support/Juku/CRT Profiles` on the Mac, in
`%LOCALAPPDATA%\Juku\CRT Profiles` on Windows and in
`~/.local/share/juku/CRT Profiles` on Linux. Show Profiles in Finder
(Show Profiles in Explorer on Windows, Open Profiles Folder on Linux)
opens the folder. Rename or
delete profiles there. A profile file works on all three systems, so you can
share it.

## The machine

The Machine menu controls the Juku itself.

- **Reset** (⌘R) presses the Juku's reset button: the running program
  stops and RomBios starts again.
- **Power Cycle** (⇧⌘R) switches the Juku off and on again.
- **Pause** (⌘P) stops the machine; choose it again to continue.
- **Warp Speed** (⌘W) runs the machine up to 20 times faster than the
  real one, without sound, for when you are waiting for a program.
- **System ROM** chooses the Juku's built-in software. RomBios 3.43m is
  the default. RomBios 3.43 and JMON 3.3, an earlier monitor with BASIC,
  are also included, and Other… loads a ROM file of your own. Changing
  the ROM restarts the machine.
- **Expansion ROM** plugs in an extra ROM, such as JBASIC. Choose
  Other… to pick the file, then type `A` at the `*` prompt to start it.
  Choose None to remove it. Changing it restarts the machine.
- **RAM Disk** adds the 192 KB of extra RAM that some Juku main boards
  had. EKDOS 2.29 and 2.30 use it as drive C:. Few machines had it, so it
  is off by default. Changing it restarts the machine. Files on C: survive
  a Reset and are saved in snapshots, but are lost with Power Cycle and
  when Juku quits.

## Snapshots

A snapshot saves the complete state of the machine to a file: memory,
the screen, the disks in the drives with their unsaved changes, and the
ROMs in use. Opening it later puts the machine back exactly as it was.

- **Save Snapshot…** (⇧⌘S) saves a snapshot to a `.jukusnap` file.
- **Open Snapshot…** (⌘O) opens one. You can also double-click a
  snapshot file, or drag it onto the Juku window.
- **Quick Save** (⌘S) and **Quick Load** (⌘L) save and load a single
  snapshot without asking for a file name. Each Quick Save replaces the
  previous one.
- **Save Quick Save As…** keeps the current quick save as a snapshot
  file of its own.

If a disk in a drive has unsaved changes, Juku asks about it before
opening a snapshot. Finder, Explorer and GNOME's Files show the Juku screen saved in a
snapshot as its icon.

A snapshot saved by another version of Juku may not open.

## Settings

Open Settings from the Juku menu (⌘, or Alt+,). It has four panes:
General, Display, Sound and Machine. Changes take effect at once.

### General

| Setting | What it does |
|---|---|
| Mouse Speed | How fast the Juku mouse moves when you move yours. |
| Language | English or Estonian (Eesti), or the system's language. Takes effect the next time Juku starts. |
| Appearance | Windows and Linux only: light or dark windows, or the same as the system. |
| Files | Windows only: Register File Types makes Explorer open `.juk` disk images and `.jukusnap` snapshots in Juku and show snapshots' pictures. The installer does this for you; the button is for the zip version. |

### Display

**CRT Effects** turns the monitor model on and off. The other settings
on this pane apply only with it on.

**Profile** chooses a [CRT profile](#crt-profiles). The buttons below it
save the current settings to it, save them as a new profile, and show
the folder where your profiles are kept.

The monitor's controls, like the knobs on a real monitor:

| Setting | What it does |
|---|---|
| Brightness | The tube's brightness. Turned up, the dark background starts to glow. |
| Contrast | The strength of the picture. |
| H-Position, V-Position | Move the picture across and up and down. |
| H-Size, V-Size | Make the picture wider or narrower, taller or shorter. |
| H-Linearity, V-Linearity | Spread the picture more toward its edges or toward its middle. |
| Pincushion | Bow the picture's edges in or out. |
| Show Test Pattern | Shows a crosshatch pattern in place of the Juku's picture, to set the controls by. It is off again the next time Juku starts. |

The tube:

| Setting | What it does |
|---|---|
| Scanlines | How visible the gaps between the picture's lines are. |
| Glow | The faint glow around the bright parts of the picture. |

The monitor and the room:

| Setting | What it does |
|---|---|
| Zoom | How much of the monitor you see: Tube Only, Screen, Screen and Bezel, Screen and Badge or Whole Monitor. |
| Restore Zoom with Profile | Whether a profile saved now also sets the zoom when it is chosen. |
| Material | The monitor's plastic: Satin Black, Glossy Brown or Matte Light Gray. |
| Room | Where the monitor stands: At Home, At Home at Night or At School. |
| Room Light | How bright the room is. |
| Reflections on the Glass | Whether the room shows in the glass. |

### Sound

| Setting | What it does |
|---|---|
| Key Click | The click RomBios makes for each key. With some ROMs it cannot be changed, and the checkbox is dimmed. |
| Drive Sounds | The sounds of the disk drives: motor, head and door. |
| Drive Volume | Their volume. |
| Drive Separation | How far apart drives A: and B: sound in stereo. On the real Juku the two drives sat side by side under the monitor, A: on the left. |
| Fade Out the Motor When Idle for 10 s | RomBios leaves the drive motors running. This fades out their sound after 10 seconds without disk activity. |
| Printer Sounds | The sounds of the printer. |
| Printer Volume | Their volume. |
| Printer Width | How far the sound moves from left to right as the print head crosses the line. |

### Machine

| Setting | What it does |
|---|---|
| System ROM | The Juku's built-in software, as in the Machine menu. Changing it restarts the machine. |
| Expansion ROM | An extra ROM such as JBASIC, as in the Machine menu. Changing it restarts the machine. |
| RAM Disk | The 192 KB of extra RAM used as drive C:, as in the Machine menu. Changing it restarts the machine. |
| Timer T3.2 | Runs one of the Juku's timers at 1.23 MHz. Some programs, such as RDEM, need this, but RomBios's stopwatch then runs too fast. |
| Debugger | Lets VS Code connect to Juku to debug Juku programs. Connections are accepted only from the same computer; the port is shown below the checkbox. See [Debugging Juku programs](Development.md#debugging-juku-programs). |

## Keyboard shortcuts

| Command | Mac | Windows and Linux |
|---|---|---|
| Reset | ⌘R | Alt+R |
| Power Cycle | ⇧⌘R | Alt+Shift+R |
| Insert a disk in A: / B: | ⌘1 / ⌘2 | Alt+1 / Alt+2 |
| Eject A: / B: | ⇧⌘1 / ⇧⌘2 | Alt+Shift+1 / Alt+Shift+2 |
| Recent images for A: / B: | ⌥⌘1 / ⌥⌘2 | Alt+D, A, R / Alt+D, B, R |
| Quick Save / Quick Load | ⌘S / ⌘L | Alt+S / Alt+L |
| Save Snapshot / Open Snapshot | ⇧⌘S / ⌘O | Alt+Shift+S / Alt+O |
| Pause | ⌘P | Alt+P |
| Warp Speed | ⌘W | Alt+W |
| CRT Effects on and off | ⌘E | Alt+E |
| Zoom In / Zoom Out | ⌘+ / ⌘− | Alt++ / Alt+− |
| Real Size | ⌘0 | Alt+0 |
| Capture and release the mouse | ⌘M | Alt+M |
| Show and hide the Keyboard window | ⌘K | Alt+K |
| Show and hide the Printer window | ⇧⌘P | Alt+Shift+P |
| Full screen | ⌃⌘F | Alt+Enter |
| Settings | ⌘, | Alt+, |

On Windows and Linux, Alt+D, A, R opens Disks → A: → Recent Images: press Alt+D,
then A, then R. In full screen, where the menu bar is hidden, press F10
instead of Alt+D: F10, D, A, R.
