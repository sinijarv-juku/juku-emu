# Juku display — description for modeling

This document describes the Juku's display as a whole: the video signal the computer sends, the Электроника МС6105 monitor that shows it, its tube, and what photos of working and switched-off monitors show of the picture, the glass and the case. It gathers everything known about the display, so that the emulator's picture can be modeled on it. How the emulator draws it is in `Emulator_spec.md` §7 ("spec"); this document says what it should look like and why. How the computer generates the picture (video memory, timers, address counter) is in `Juku_machine_description.md` §7 ("MD"), and §2 below gives only what the monitor sees of it.

As in the machine description, this is our best reconstruction, not established fact. The tags in brackets say where each statement comes from, and §9 lists what is still open.

Sources:
- **[MSP]** read from two editions of the МС6105 passport and album (2.048.000 ПС, "Видеомонитор Электроника МС6105, эксплуатационные документы, альбом"): one for an МС6105.02 of 1984 (52 pages) and one for an МС6105.01 made in December 1990, serial 102116 (58 pages, passport dated 1989, `Hardware/Monitor/ms6105.pdf`). They hold the technical data, the description of the circuit with oscillograms, the schematic, the parts list and the spare-parts list, and no drawing of the case. The 1990 album has no text layer; it was OCR'd and the figures and tables used here were checked by eye.
- **[TUBE]** read from the passport of the tube fitted to that 1990 monitor, 31ЛМ10Б-7С individual № 33420, the number entered in the monitor's acceptance certificate, bound into the same album (its last two pages).
- **[SCH]**, **[EMM]** as in the machine description: the 1987 schematic of the Juku's processor module, for the video output stage.
- **[VT240]** read from DEC's *VT240 Series Technical Manual*, EK-VT240-TM-001 (August 1984), §8.2–8.3, the VR201 monitor.
- **[MPH]** read from close-up photographs of an МС6105 used with an Агат computer (`Monitor/`): its badge and emblem.
- **[MBD]** read from close-up photographs of the badges of МС6105s of the kind used with the Juku, and checked against the Estonian computer museum's photo of its Juku (`Pictures/`).
- **[JPH]** measured on two photos of a working Juku at home, in the evening, in a room lit by a lamp behind and to the right of the camera (`Pictures/Screenshot 2026-11-15 at 21.31.30.png` and `21.33.34.png`): the RomBios banner and a game.
- **[PSH]** measured on a photo of an МС6105.01 showing another computer's picture, taken straight on from a little below the middle (`Pictures/Screenshot 2026-11-15 at 16.44.51.png`).
- **[TOP]** measured on a photo taken from above of an МС6105 taken apart, the tube with its front beside the case's back (`Hardware/Monitor/6105 tube and top.webp`, 540 × 960 px).
- **[PHO]** other photos and video frames of working and switched-off МС6105s and Jukus, among them the museum photos, and memory.
- **[INF]** inferred. Treat these as working assumptions.

*Paths refer to the private archive of Juku documents (§1 of the machine description), outside this repository.*

---

## 1. Overview

The Juku (E5101) produces a black-and-white composite video signal, one bit per pixel, 320 × 240 pixels in a 50 Hz, 313-line frame (MD §7). Sold as part of the E5104 terminal, it came with an **Электроника МС6105** monitor: a black-and-white 31 cm (12") monitor, a copy of DEC's VR201, made by the Запрудненский завод электровакуумных приборов. The two have the same case, 244 mm tall and about 295 mm wide, and weigh about 7 kg; the 60 Hz МС6105.02 has the VR201's picture area. [MSP][VT240]

On a desk the monitor stood on the disk unit E6502, a light gray metal box about 0.11 m tall and wider than the monitor, with the console's keyboard in front of it, as a photo of a Juku in the Estonian computer museum shows (`Pictures/002b-800x533.jpg`). [PHO]

The monitor's tube is a 31ЛМ10Б: 90° deflection, electrostatic focus, magnetic deflection, an aluminized screen with a white phosphor. Its picture is about 21 cm wide; the Juku's 320-pixel line fills about 78% of the glass's width. [MSP][TUBE][PHO]

## 2. The signal from the Juku [SCH][ROM]

What the monitor receives, with the BIOS's timer counts. MD §7.2 gives how the timers make it, and the second format, 384 × 200.

| Quantity | Value |
|---|---|
| Line | 64 µs (15.625 kHz), from the 1 MHz clock |
| Horizontal sync | about 5 µs (74123 one-shot), starting 8 µs into the line |
| Picture in the line | 40 µs, 320 pixels at 8 MHz, from 24 µs into the line: 16 µs after the start of sync |
| Horizontal blank | 24 µs |
| Frame | 313 lines, 20.03 ms (49.92 Hz), not interlaced |
| Vertical sync | about 3.5 lines (74123 one-shot), starting 25 lines into the frame |
| Picture in the frame | 241 lines, from the end of the 72-line vertical blank; the BIOS uses 240 |
| Pixel | 1 = lit, 0 = black; no gray levels |

The pixel goes through a gate to the output stage, where the sync is added: two XOR gates make SYNC and SIG, which two resistors mix into the base of an emitter follower (КТ315) driving the VIDEO output. The output's levels are not documented. The same two signals modulate an RF oscillator for a TV set. [SCH][EMM]

Against the monitor's input (§3.3) the Juku's signal has a horizontal sync of the right length, a horizontal blank more than twice the minimum, a frame period within tolerance, a vertical blank three times the minimum, and a vertical sync about 1.4 times the specified 2.5 lines, with no equalizing pulses, which the monitor's input allows. [MSP][INF]

## 3. The МС6105 monitor [MSP]

### 3.1 Models
- **МС6105.01:** 50 Hz frame, in a case. The Juku's model.
- **МС6105.02:** 60 Hz, in a case. Its working field may be made 130 × 205 mm by agreement with the customer.
- **МС6105.03:** 60 Hz, built in, without a case.

The 1984 album lists the tube as 31ЛМ10Б-3С. The 1989 passport lists 31ЛМ10Б-2 for the .01 and .02 and 31ЛМ10Б-5 for the .03; the 1990 monitor it came with has a 31ЛМ10Б-7С (§4). The monitor is meant for alphanumeric and graphic information in displays, computers and vision systems.

### 3.2 Technical data

| Item | Value |
|---|---|
| Tube | 31 cm diagonal |
| Working field of the screen | 150 × 210 mm, −5% (130 × 205 mm for a .02 by agreement); the VR201's is 5 × 8 in, 127 × 203 mm [VT240] |
| Information capacity | 286,720 dots at 50 Hz (1024 × 280), 245,760 at 60 Hz (1024 × 240) |
| Dots in a line | at most 1024 |
| Lines | at least 280 at 50 Hz, at least 240 at 60 Hz |
| Resolution | at least 3 lines/mm |
| Dot rate | at most 20 × 10⁶ dots/s |
| Gray levels | at least 8 (at least 6 between 1 and 5 °C or 40 and 50 °C) |
| Geometric distortion | at most 4% at the nominal size |
| Nonlinear distortion | at most 10% at the nominal size |
| Power | 12 V DC ±3%, at most 23 W |
| Size, .01 and .02 | 299.6 × 352.85 × 245.45 mm (длина × ширина × высота); in 1984 298 × 350 × 244 mm. Judging by photos, the длина is the front's width and the ширина the depth (the VR201's is 306 mm). |
| Size, .03 | 403 × 318.85 × 277.6 mm |
| Mass | at most 7 kg |
| Warm-up | 30 s, then Brightness and Contrast are set |
| Controls | Яркость (brightness, R77) and Контрастность (contrast, R44), on the outside; frame frequency (R10), frame size (R11) and linearity (R12), line frequency (R13) and phase (R51), focus (R68) and the modulator's range (R76) inside |

At temperatures outside 5–40 °C the passport allows a worse picture: as few as 6 gray levels, a shifted raster, worse sync and focus.

### 3.3 Input signal

The input is a composite TV signal, positive (white up), as Fig. 1 of the passport shows it; the .01 and .03 also take a TV signal to ГОСТ 7845-79. It comes in on pin 12 of the 15-pin connector XP1, through a capacitor, which also carries the 12 V supply and passes the keyboard's signals through from the monitor's keyboard socket XS1 to the computer.

| Quantity | Value |
|---|---|
| Line period Tс | 64 ± 0.5 µs |
| Horizontal sync t5 | 4.7 ± 0.2 µs (4.7 ± 0.5 in the test signal of Fig. 5) |
| Front porch t1 | at least 1.4 µs (1.5 in the test signal) |
| Horizontal blank t2 | at least 10 µs (12 ± 0.5 µs in the test signal) |
| Frame period Tк | 20 ± 0.2 ms (16.7 ± 0.16 ms at 60 Hz) |
| Vertical blank t4 | at least 25 Tс (20 Tс at 60 Hz), equalizing pulses allowed |
| From the last picture line to vertical sync t3 | at least 2.5 Tс |
| Vertical sync | 160 ± 8 µs (2.5 lines) |
| White level | 1 ± 0.1 V above the sync tip |
| Black level | 0.3 ± 0.03 V above the sync tip |
| Sync tip | below 0.06 V (0.08 V in Fig. 5) |
| Picture | anywhere between black and white |

### 3.4 How it works

One board, the "блок разверток с видеоусилителем" (2.064.001), holds the whole circuit:
- **Supply regulator:** 10.5 ± 0.3 V from the 12 V input.
- **Sync separator and line oscillator:** a К174ХА11 separates the line and frame sync from the composite signal (after an inverting amplifier), and its own line oscillator follows the line sync with a phase-locked loop, compared with the flyback pulse; line frequency and phase are set by R13 and R51. Without a signal the oscillators run free.
- **Line deflection:** a switch of one transistor (КТ858А) and a diode, driven through a transformer, into the deflection yoke ОС-90.20П60 through a linearity regulator РЛС-90ПЦ10 (a saturable inductor), a correction inductance КИ-1 and coupling capacitors (S-correction). C45 sets the flyback time: the flyback pulse on the transistor's collector, 160–180 V, lasts **8.5–10 µs**. It starts shortly after the start of the sync pulse, delayed by the phase setting and the transistor's storage time. The line transformer ТДКС-8 also makes the anode voltage, **12.5 ± 1 kV**, and supplies of 400 V (accelerating and focus electrodes), 160 V, 40 V, −20 V and −40 V.
- **Frame deflection:** a К174ГЛ1А, synchronized by the frame pulses, drives the frame coils with a sawtooth of 0.55–0.65 A peak to peak, for a picture 130–150 mm tall; size and linearity are set by R11 and R12.
- **Video amplifier:** a cascode stage (КТ646А) amplifies the signal to 20–30 V, and an emitter follower drives the tube's **cathode**, with edges of **15–20 ns**. Contrast (R44) sets the amplifier's gain; the oscillograms show 25–35 V at the cascode's output at the largest signal.
- **Brightness** (R77) sets the voltage on the modulator (the control grid), within a range set by R76.
- **Dynamic focus:** a transistor adds parabolas at the line and frame rates to the focus voltage, since the best focus voltage changes across the screen as a parabola centered in the middle.

The passport's own data on the picture's geometry: the yoke "gives relatively small geometric distortions (no more than 4%)".

## 4. The tube [TUBE][MSP]

31ЛМ10Б-7С, from the passport of the one fitted to the 1990 monitor. The passports of the 31ЛМ10Б-2 and -5 the album lists are not in it; how far they differ is not known.

- A display tube "with a diffusely scattering outer surface of the screen, with a band, with the deflection system fixed to it, with electrostatic focusing and electromagnetic deflection, with a deflection angle of 90°, with an aluminized screen glowing white".
- A note under the acceptance certificate: "**An anti-glare coating has been applied to the tube's screen.** To avoid damaging it, do not touch the surface of the screen." It is to be wiped with a soft lint-free cloth, slightly moistened with distilled water, pure petrol or toluene.
- Base РШ20а: cathode on pin 2, modulator 1 and 5, heater 3 and 4, accelerating electrode 6, focus electrode 7, anode on the cone.

**At delivery** (anode 12 kV; anode current 60 µA for brightness, 20 µA for resolution):

| Parameter | Value |
|---|---|
| Brightness of the screen | at least 1?0 cd/m² (the middle digit is illegible; probably 160, as the limit in use, 128, is 80% of it) |
| Resolution with dynamic focus | at least 1000 TV lines along the long side, 750 along the short side |
| Resolution without dynamic focus | at least 800 and 600 TV lines |
| Reflection coefficient | at most 0.4 |
| Geometric distortion, pincushion | at most 3.5% horizontally and 3.5% vertically |
| Trapezium | at most 2% horizontally and 2% vertically |
| Parallelogram | at most 2.5% |
| Barrel | at most 3.5% |
| Cutoff voltage | −30 to −70 V |
| Modulation voltage | at most 30 V |
| Heater | 12 V, 0.128 A (+0.012, −0.013) |
| Line coils | 115 µH ± 8%, at most 0.3 Ω |
| Frame coils | 8.0 ± 0.8 mH, 4.8 ± 0.5 Ω |
| Focus voltage | 0–400 V |

**In use** (the limits as the tube ages): brightness at least 128 cd/m², modulation voltage at most 35 V, resolution without dynamic focus at least 700 and 600 TV lines.

**Limits:** heater 10.8–13.2 V; focus electrode −200 to 1000 V; accelerating electrode 200–700 V; anode 11.5–15 kV; modulator down to −150 V; mean anode current at most 100 µA. Life at least 1500 h. Size 222 × 282 × 283 mm, mass at most 3.1 kg.

**Recommendations:** dynamic focus for an even focus over the working field, with parabolas of 0–100 V at the frame rate and 0–200 V at the line rate; a correction magnet for the geometric distortions.

The passport gives no phosphor type, color coordinates or persistence; "white" is all it says.

## 5. The picture and the case, as photos show them [PHO][JPH][PSH][TOP][MBD][MPH]

### 5.1 Phosphor, white and the beam
- **Phosphor:** white, slightly bluish. Video recordings often show it as cyan; that comes from the camera's white balance, not the tube.
- **White:** video of a working Juku clips it; in photos of similar monitors at a normal exposure it is a slightly bluish white, well short of clipping.
- **Beam bloom:** slight. Solid white areas show no gaps between lines; dithered areas show rows of dots. Overexposed video makes white look bold and dark letters in reverse video thin; a photo of a similar monitor taken at a normal exposure shows one-pixel dark strokes on white staying dark and crisp.

### 5.2 The unlit face
Not black. Room light comes back off the gray screen. Video frames put it at 5–13% of full white in a lit room, but the camera brightened them; a few percent looks right. It is the same inside and outside the picture, so it is reflected light, not the beam's black level. Switched off in daylight, the face is a neutral gray with a slight green cast. It darkens to about 60% toward the bezel, in the bezel's shadow. The tube's passport allows a reflection coefficient of up to 0.4 (§4).

### 5.3 The glass [JPH]
On the Juku's monitor the glass mirrors the room. Two photos of a working Juku in a room lit by a lamp, behind and to the right of the camera, show the lamp as a small bright spot in the upper right of the glass, dust on the glass sparkling round it, and the room behind the camera (a desk, papers, a shelf of books) clearly in the glass, soft but recognizable. The reflection is not faint: across the face, the unlit glass ranges from about 0.035 (linear, in the photo's sRGB) where it mirrors dark parts of the room to 0.10–0.15 where it mirrors lamp-lit paper and books, against about 0.77 for the lit picture's white. So the face's own gray is at most about 4–5% of white, and the room in the mirror adds up to three times that. Uncoated glass of index about 1.54 reflects 4.5% straight on; at that, the lamp-lit surfaces behind the camera were about as bright as the picture's white, as lamp-lit white paper is. The photos cannot give the reflectance by themselves, since nothing in them shows the mirrored room directly; 4.5% fits what they show.

This disagrees with the tube passport in the 1990 album, whose 31ЛМ10Б-7С has an anti-glare coating and a diffusely scattering outer surface (§4); such a surface would blur the room into a glow. Either the Juku's monitors had a tube without it, such as the 31ЛМ10Б-2 the passport lists for the .01, or the coating was not as matte as "diffusely scattering" suggests. Someone who used the machines remembers the glass as having no anti-reflective coating, and the photos agree. [INF]

### 5.4 Picture size and position
- The 320-pixel line fills about 78% of the glass width.
- The line's flyback lasts 8.5–10 µs and starts shortly after the sync pulse (§3.4), so the beam traces about 54–55 µs of each 64 µs line, from about 10 µs after the start of sync. The Juku's picture starts 16 µs after the start of sync and lasts 40 µs, so it lies about in the middle of the trace. The glass shows a little less than the trace: 40 µs filling 78% of it gives about 51 µs across the glass. [MSP][INF]
- At 50 Hz the frame sawtooth makes a picture 130–150 mm tall, adjustable, for the at least 280 lines of the working field; the Juku shows 241 of its 313 lines. [MSP][INF]
- **One Juku's picture, measured** [JPH]: on the photo of the RomBios banner, the banner's box, which covers pixels 8–261 and lines 8–75 of the 320 × 240 picture, spans 15.2–78.1% of the glass's width and 12.4–37.3% of its height. Scaled up from it, the whole picture spans **13.1–92.9% of the width** (80%) and **9.6–97.9% of the height** (88%): larger than the emulator's (74% and 78%), right of the middle by 3% of the width and low, reaching almost to the bottom of the glass. The game photo agrees: its play area lies right of the middle and low. As a raster, the glass showed about 50 µs of the line from 9.5 µs after the start of horizontal sync, and about 272 lines from 21 lines after the start of vertical sync. The glass's edges are measurable to about ±0.5%.
- The size and position are set inside the monitor (frame size R11, line phase R51, and the line's width by the deflection and the anode voltage), so they varied from monitor to monitor; one monitor's setting is no more the Juku's than another's. The emulator centers the raster on the tube and shows the picture at about 74% of the glass's width and 78% of its height, a little smaller than the МС6105s measured, so that a program's widest picture, 50 µs, fits inside the glass (§7). [INF]

### 5.5 Picture shape [PSH]
A photo of an МС6105.01 showing another computer's picture, taken straight on from a little below the middle, shows its sides straight and its top and bottom bowing out a little. Measured on its edges (fitted with a parabola, to within 1–5 px): the bottom bows out by 11.3 px over 1116 px of its width and the top by 2.1 px, the left side by 2.4 px over 750 px of its height and the right by 0.1 px, with the picture 783 px tall: about 0.9% of the picture's height for the top and bottom, on average, and 0.15% for the sides. The difference between top and bottom is likely the camera's height. A wide camera lens would bow the sides more than the top and bottom, not less, so the sides' straightness is the monitor's: the deflection is set up to straighten them. This is well within the tube's limits of 3.5% for barrel and pincushion distortion and the monitor's 4% (§3.2, §4). [INF]

### 5.6 The bezel
The front and the bezel's inner walls are one molding of one plastic, so they have the same color, the same diffuse reflectance and the same gloss. Some МС6105s have a dark brown-gray one, as the Juku in the Estonian computer museum (arvutimuuseum.ee) does; others, like the VR201, have light gray or beige, as the Juku in the Estonian electronics museum's collection does. Its front stands about 1 cm in front of the edge of the glass: measured in photos, about 0.115 half-heights of the glass (10 mm), with the wall leaning out about 32° from the line of sight, as photos taken close up suggest; the VR201's drawing (below) shows it steeper, only about 0.04 wide straight on. Straight on, the band is 0.07–0.12 half-heights wide, about 0.095 (8.5 mm) on average; the front around it is about 24 mm wide at the sides and at the top, with the badge on a wider strip below. The inner wall leans out from the glass and rounds over into the front with no sharp edge, so a viewer in front of the screen sees it as a band around the glass, about a twentieth of the screen height wide. The wall is lit by the glow of the screen face: dimly by the unlit face, and more where lit picture lies near the edge. Photos of working monitors show no mirror image of the picture in it; seen at about 80° from its normal, a glossy wall mirrors the face through the curved faceplate, which shows it only a strip along the face's edge, mostly the dark margin round the picture.

**Proportions** [PHO][VT240]: measured from the glass's edges, taken where the window reflections in it end, to the front's outer edges, in half-heights of the glass. DEC's field maintenance print set for the VR201 (MP-01410, 1982, `Hardware/Monitor/MP01410_VR201_Schematic_May82_text.pdf`) gives no dimensions, but its bezel assembly (sheet 11) has a front view drawn to scale, as the VR201's front, 306 mm wide, is about 1.24 times as tall: the opening is drawn with two lines about 0.04 apart, where the front turns into the inner wall and where the wall meets the glass, and the inner one is taken. The E5104 showing МЕНЯ ЗОВУТ ЮКУ (2046 px wide) is taken straight on, and the light-cased Juku in the Estonian electronics museum (`Pictures/Baltijetsi_Juku_E5104_Elektroonikamuuseumi_raalikogus.jpg`, 645 px) was read as if it were: its monitor is tilted back, and the camera is about 16° below the line its front faces along, which shortens its heights by 4% and hides the opening's bottom wall behind the lip (The camera fitted, below); the one in the Estonian computer museum (arvutimuuseum.ee, 900 px), in even light, from the left and above, so that only its heights can be measured. Two close-ups of an МС6105 with the other badge, taken from the left, are measured after mapping the glass's edges onto a rectangle 1.39 times as wide as tall. Three more МС6105s show their whole fronts (`Hardware/Monitor/`): a light-cased one with the Juku's badge, in low sun, from a little above (`elektronika_ms6105_3-144988144.jpg`, 3.5 px/mm); a dark-screened one in a flash photo taken on the tube's axis, where the flash's reflection sits in the middle of the glass (`MC6105_BP_2.jpg`, 1.7 px/mm); and a light-cased one without its badge, from 10–16° above, of which only the widths are used (`MC6105_BP.jpg`, 2.3 px/mm).

| | VR201 drawing | E5104 | Electronics museum | Computer museum | Close-ups | Whole fronts | Emulator (§7) |
|---|---|---|---|---|---|---|---|
| Glass opening, width ÷ height | 1.41 | 1.39 | 1.39 | – | – | 1.37, 1.37 and about 1.39 | 1.35 |
| Front at the sides, from the glass | 0.32 | 0.33 and 0.28 | 0.31 | – | 0.34–0.37 | 0.28–0.31 | 0.287 on the left and 0.274 on the right, at its widest |
| Above the glass | 0.35 | 0.39 | at most 0.36 | 0.31 | 0.35–0.43 | 0.33–0.35 | 0.323 |
| Below the glass, with the badge | 0.44 | 0.44 | 0.38 | 0.45 | 0.38–0.44 | 0.43–0.44 | 0.428 |
| Front, width ÷ height | 1.24 | 1.20 | 1.24 | – | – | 1.19 and 1.21 | 1.19 |
| Glass corner radius | 0.08–0.10 | – | – | – | – | – | 0.14 (12 mm) |
| Glass's edges | Top and bottom straight, sides bowed out 0.033 | Top and bottom straight, sides bowed out a little | – | – | Top and bottom straight, sides bowed out a little | Over 150 mm, sides bowed out 4.9 and 5.0 mm, top 1.8 and 2.3 mm | Sides bowed out with the opening's and the wall's lean, and top and bottom from the wall's lean; over 150 mm, 4.5 and 1.5 mm |
| Front's outer edges | Top and bottom straight, sides bowed out about 0.03 | – | – | – | – | Bottom straight; over 150 mm, sides bowed out 2.2–2.4 mm, arcs of radius 1170–1260 mm | Top and bottom bulging 1 mm, sides bowed out 3.2 mm (0.04), arcs of radius 1800 mm, 1.6 mm over 150 mm |

The case is 298 × 244 mm, 1.22 (§3.2). So the glass's opening is a little wider than 4:3, about the working field's shape (210 × 150 mm, 1.4), the front is about as wide above the glass as at its sides, perhaps a little wider, and clearly wider below, where the badge is. In the E5104's photo, taken from a little above, the front's rounded top edge catches the light as a lighter band 0.11 wide. Seen from above, the glass, about 1 cm behind the front, looks a little lower, by about 0.04 at 20°, which makes the front above it look wider and below it narrower; the close-ups, which show the top wall wide, were taken from below its top. Three monitors at the back of a classroom photo, seen from the side and above, and a frame of a video taken close up and from below give 0.42–0.44 above the glass. The emulator's column gives its faceplate (§7) as its camera sees it, from 650 mm in front of the front's middle, the glass's edges where the opening's wall meets it; the front's outer 2 mm round over into the case and are counted only up to where they turn away from the camera. The glass's sides bow out, as in the photos and the drawing, and its top and bottom a little, as the whole fronts' photos show them, where the drawing and the other photos, read by eye, have them straight. The VR201's case is 306 mm wide in its specifications and 293 mm in its CAD model (§8); the МС6105's is 298 mm (§3.2). [INF]

**The opening and the glass** [PHO]: measured in the three whole fronts' photos from the brightness steps across each side, in millimeters, scaled so that the front is 281.5 mm wide as seen, about the emulator's. The opening in the front, at the lip, is 240–247 mm wide and 178–184 mm tall, 242 × 181 mm in the photo taken on the axis. The glass, to where the wall meets it, is 230–234 mm wide and 168–170 mm tall; the emulator's is 232.7 × 172.1 mm as seen. The front reaches 23–26 mm beyond the glass at the sides, 27–29 mm above it and 34–38 mm below it; the emulator's 24.7, 27.8 and 36.8 mm. The wall's band between the lip and the glass, read the same way in each, is 4–8 mm wide above and below the glass and 3–7 mm at its sides. Over 150 mm, the opening's top and bottom edges in the front bow out 0.9–2.0 mm, more than the front's curve alone shows from where the photos were taken (0.6–0.8 mm), and its sides 2.2–2.8 mm, arcs of radius 1000–1290 mm. A wall that leans in from the front, as a molding's draft does, 5 mm in 20 mm, gives all of these: 16 mm deep above and below the glass, it reaches 4 mm in, and 11 mm deep at the sides, where the front curves back, 3 mm; and the curved front cuts it where it has leaned in, so the opening's top and bottom edges in the front bow about 1 mm over 150 mm. The emulator's wall leans so from the front, and its opening is 184 mm tall, as the electronics museum's photo shows it (The camera fitted, below). [INF]

**The camera fitted** [PHO]: the electronics museum's photo of the light-cased Juku (1.08 px/mm at the monitor) shows the front at a slant, so it is compared with a model of the faceplate as a camera would see it. The photo's edges, where its brightness changes most steeply, are found all round the front's outline, the lip and the glass's edge, and a camera is fitted to them, the model's edges seen from it matched with the photo's: the outline as the silhouette of the front's rounded edge and its sides, and the lip where its rounding faces 45°, between the front and the wall. The camera stands 1.3 m from the front, 16° below the line the front faces along and 2.5° right of its middle. With the faceplate the emulator draws (§7), 366 points along its edges lie within 0.58 px (rms) of the photo's, about half a millimeter. By side, the photo's edge lies further out than the model's (+) or further in (−) by, on average: the front's outline 0.0 mm at the top, +0.2 at the bottom, +0.4 on the left and +0.2 on the right; the lip +0.1 above the glass, −0.1 below, −0.2 on the left and +0.6 on the right; and the glass's edge −0.2 above, −0.6 below, −0.4 on the left and −0.7 on the right. The fit gives:
- **The front's curve** (§5.7): flatter towards the bottom, each level line across it an arc of radius 720 mm at the outline's top edge and 1000 mm at its bottom one, the curvature changing evenly in between. The badge's lettering, which runs level along the plate, slopes in the photo by 0.56 px over 60 px, and by 0.76 px on this front; on a cylinder of 720 mm it slopes by 1.00 px.
- **The outline:** 235 mm tall, its middle 4.5 mm below the opening's and 0.6 mm to its left, which puts the lip's left and right sides where the photo has them. Its sides are arcs of 1800 mm, bowing out 3.2 mm, and go straight back to the seam. Its top and bottom edges bulge, about 1 mm at their middles: between its ends the photo's bottom edge bows 1.4 px, the model's 0.8 px, and its top edge 5.8 px, the model's 5.3 px, most of it the front's curve seen from below.
- **The opening:** 184 mm tall and 250.2 mm wide on the plane of the front's middle, a millimeter wider fitting clearly worse. Its corners are 8 mm in the front, widening down the leaning wall to 13 mm 30 mm back, about 12 mm at the glass; 5 mm fits as well as 8, and 13 mm all the way down worse. Along the diagonals of the bottom two and the top right corners, the photo's lip lies 1–2.5 px further out than the model's, where the glass's corners fit: the photo shows a thin highlight along the lip there, which may be what is measured.

The badge's plate, between the thin shadows round it, is 61 × 11.4–12 mm, within 0.6 mm of the emulator's at its ends and 0.5 mm at its top and bottom (§5.8). [INF]

**Edges** [PHO]: the electronics museum's photo (about 1.07 px/mm at the front) shows the faceplate's edges sharp. Across the middle of each side, its brightness changes from the room to the front, and from the front into the opening, within one or two pixels, with a highlight one pixel wide along the lip above the glass. The VR201's CAD model's roundings, 5 mm on the outer edge and 3 mm at the lip (§8), seen from the same camera, shade over four to six pixels and three, and with the 3 mm lip the wall above the glass shows about 7 mm wide, where the photo shows about 10 mm. Rounded over 2 mm, the edges fit the photo; it cannot tell radii under about 2 mm apart, nor one edge's from the other's, and a molding is likely to have the same on both. The emulator rounds both over 2 mm. [INF]

**Corners** [PHO]: measured in photos of МС6105s (`Hardware/Monitor/`) by tracing an edge round a corner and fitting two straight lines and the arc that joins them to it; the radius given is the arc's length along either line. Read by eye, as where an arc seems to leave its edge, the same corners come out a quarter to a half tighter. The front's outer corners: 12.6 and 10.8 mm at the top of a yellowed one (`6105_2.webp`, 2.9 px/mm), 11.2 mm on a light-cased one (`6105_3.webp`), 10–12 mm on a dark one's close-up (`MC6105_2.jpg`, 10 px/mm, where only the arc is in the picture), and 8–9.5 mm at the two top corners of another light-cased one, at a lower resolution (`elektronika_ms6105_3-144988144.jpg`, 3.5 px/mm), against the VR201's CAD model's 14 mm (§8). Its bottom corners look rounder than its top ones in the yellowed one's photo and one of the light-cased ones'. The glass's corners, where the wall meets it: 12.7–14.1 mm at the four corners of `MC6105_2.jpg`, 13.4 mm in the middle, with the camera's place fitted to the opening's outline, taken as 245 mm wide, and 12–14 mm at two corners of a video's frame of a dark one with the Juku's badge (`Screenshot 2026-11-29 at 21.46.57.png`). The VR201's drawing gives less, 0.08–0.10 half-heights, 7–9 mm. The line where the front turns into the wall, a highlight along the lip on the dark one and the wall's shadow on a light one: 13.5–14.1 mm at three corners of `MC6105_2.jpg` and 11.0 mm at one of `6105.webp` (4.1 px/mm), about the glass's corner's radius. The emulator draws 11 mm for all four of the front's corners, and for the opening's 8 mm in the front, widening down its wall to about 12 mm at the glass, as the electronics museum's photo fits best (The camera fitted, above): tighter along the lip than these photos read.

**Material and reflectance** [PHO]: a museum photo of a switched-off МС6105 with a dark front, in a room with white walls and ceiling lights (`Hardware/Monitor/museum monitor.png`, 333 × 259 px), shows the plastic dark brown and glossy. Measured in linear light against the white wall beside the monitor, about 0.15:
- **Diffuse reflectance about 1–3%.** The darkest plastic, on the front's right side where it mirrors nothing bright, is about 0.006, 4% of the wall; with the wall's own reflectance of about 0.7 and much the same light on both, the plastic gives back at most about 3%, part of it its mirror of the room. Its color there is warm, about 1 : 0.75 : 0.75 in linear light, from a small, compressed photo.
- **Glossy.** Ceiling lights and windows show on the front as soft streaks and highlights a few pixels across, below the glass and on the top left corner, and the left inner wall, facing the room at a slant, is about two and a half times as bright as the darkest front (0.015) from what it mirrors. The glass beside it shows the same lights as sharp points. So the plastic mirrors the room clearly but not sharply: blurred over a few degrees.
- **Specular reflectance:** not measurable in the photo, as the mirrored lights are clipped; a plastic of index about 1.55 reflects about 4.5% straight on, rising towards grazing as Fresnel has it. With a diffuse reflectance this low, the plastic's look is mostly what it mirrors: the room at 4.5% matches or outshines its own 1–3%.
- **The glass** of the same monitor mirrors the room too: ceiling lights as sharp points and the window's frame, as on the Juku's monitors (§5.3).

The light cases' plastic [PHO]: the electronics museum's photo of the light-cased Juku, cut out on a white background, shows it light gray and matte. The photo's blue is low: the disk unit's gray front reads 1.00 : 1 : 0.85 in linear light, and against it the monitor's plastic is 1.04 : 1 : 0.99, nearly neutral, a little warm. Where the light falls on it fully, below the glass and at the sides, it is 0.65–0.72 of the photo's white, and 0.53 along the top, which leans away from the light; the photo's exposure is not known, so the reflectance is taken from how bright the front is against the unlit glass beside it, which the photo's exposure does not change. It shows no highlights and no images of the lamps, where the glass beside it mirrors two bright discs: the plastic's look is its own diffuse light. The opening's top wall, in the lip's shade, is 0.30, about 0.4 of the front below the glass, and the unlit glass 0.25–0.30: the front is about 2.4 times as bright as the glass. Three more photos of light-cased МС6105s, indoors and in low sun (`6105.webp`, `6105_3.webp`, `elektronika_ms6105_3-144988144.jpg`), show the front 1.5–3 times as bright as the unlit glass in linear light, and neutral to a little cool indoors. The glass also mirrors the room, which makes it brighter than its own diffuse light, so the front's diffuse reflectance is taken at the top of that range: about 35%, a mid-light gray, which the emulator draws about 3.3 times as bright as its unlit face. It is blotchy, from age or dirt, which the emulator does not draw. [INF]

### 5.7 The front [TOP][PHO]
The front is not flat: it bows out a little across its width, its sides turning slightly away from the viewer. The VR201's CAD model (§8) makes it part of an upright cylinder of radius 720 mm, after DEC's assembly drawing. The electronics museum's photo shows the МС6105's flatter towards the bottom (§5.6, The camera fitted), and the emulator makes each level line across it an arc, of radius 720 mm at the top edge and 1000 mm at the bottom one, the curvature changing evenly in between: its sides lie 14 mm behind its middle at the top, turning about 11.5°, and 10 mm at the bottom, turning about 8°. A photo taken from above, of a front off its case beside the tube, shows the front's top edge as a circular arc (within about 0.5% of the width): it stands out about 4.2% of the front's width (about 12 mm) in the middle, from the line between its ends, a radius of about 3.0 widths (about 0.9 m), so the sides turn about 10°. The front's back edge, in the same photo, is straight to within 0.6 px over 420 px, so the lens adds little; the photo is only 540 px wide, and the measure is good to about 10%.

The plastic is a warm brown-gray; some photos show a fine stipple in it, while the museum's monitor's is glossy (§5.6). In photos taken in room light or with a flash, the light falls off broadly across the front, the walls that face away from the light (the top and the left in those photos) lie in shadow, darker than the front, and the rounded lip catches a thin line of light. The plastic is not fully matte: museum photos show the front reflecting the room's windows and lights softly, and its rounded outer edges catching bright lines.

### 5.8 The badge [MBD][MPH]
A brushed aluminium plate at the bottom left of the front, about 5.1 times as wide as it is tall, about 62 mm wide in photos taken straight on, with a black block at its left end, about a sixth of the plate's width, which holds the Электроника emblem. In the three photos of whole fronts (§5.6), scaled as there, the plate's left edge is 25–28 mm from the front's left edge as seen, about 12 mm inside the line of the opening's left side, and the front is 9–10 mm wide below the plate and 7–9 mm above it, to the lip's rounding; the plate is 62.0 × 11.9 mm in the sharpest of them, and the recess of the one that has lost its badge 61.5 × 12 mm. The VR201's CAD model has its own badge's recess 5 mm further right and 1.5 mm lower (§8). On the electronics museum's light-cased Juku, seen from 16° below with the front fitted to the photo (§5.6, The camera fitted), the plate lies within 0.6 mm of that place; the emulator keeps it, against the front's outline. МС6105s carry one of two designs.
- On the Juku's monitors [MBD], as on the one in the Estonian computer museum: the emblem, in light metal, is the mark of the Lviv television factory in a ring: a tick in a basket, whose handle is a half circle and whose body has a flat top, notched where the tick's point dips into it, and a foot like a bat's wings, two concave arcs meeting in a point. The close-ups of the badge are too small to show more than its outline; the shapes are those of the factory's mark. To its right, ЭЛЕКТРОНИКА in black capitals, in a bold, narrow sans serif with small counters, about 0.45 of the plate's height, with strokes about 0.17 of the cap height. Э and О have squared-off curves; Л's left leg turns a little to the left at its foot; К's arm and leg are straight, from a point at the middle of the stem.
- On some others, such as one used with an Агат [MPH]: the emblem in light lines, a tall frame round a spire that narrows to a point at the top and flares out at the foot, which stands on an arch, between a small Э and С. To its right, электроника in black, in a bold geometric sans serif with every letter as tall as a capital, about 0.41 of the plate's height, with strokes about 0.18 of it and square ends. э and е are round, as lowercase ones are; л's left leg ends in a hook; к's arm leaves a short bar from the middle of the stem and curves up into a vertical stroke at the top right, and its leg runs from the same point to the bottom right.

## 6. Derived quantities [INF]

Worked out from the data above, for modeling.

- **Scale.** The emulator draws the monitor in millimeters, after the VR201's CAD model (§8), from a camera 650 mm in front of the front's middle, where a viewer sits at a desk. On the screen it measures in the glass's apparent half-height: the glass is 176 mm tall and 240 mm wide where the opening's wall meets it, 15–20 mm behind the front's middle, so a unit is about 88 mm there, and a meter seen from a meter away is 7.55 units. Everything the shader places in meters (the rooms, what the glass and the plastic mirror) follows this scale.
- **Pixel and spot.** The Juku's picture is about 162 mm wide (78% of the glass width, §5.4), so a pixel is about 0.5 mm wide and 125 ns long. A line is about 0.5 mm apart at 50 Hz (150 mm for about 290 traced lines). The tube resolves 600–1000 TV lines over its working field (§4): a spot of about 0.2–0.25 mm, well under a pixel or a line pitch at the low currents of the test. At a picture's full brightness the spot grows (bloom), and photos show solid white with no gaps between lines (§5.1).
- **Halation.** Light from the phosphor that meets the faceplate's polished outer surface (§5.3) beyond the critical angle, about 41° for glass of index 1.52, is reflected back whole onto the phosphor, which scatters it again: through 10 mm of glass, the emulator's (§7; the tube's own thickness is not documented), it lands 2 × 10 mm × tan θ from where it left, 17 mm or more. A bright area is therefore ringed by a faint glow that starts about 17 mm out and fades over several centimeters, with only the much weaker partial reflection (about 4.5%) nearer. A Lambertian phosphor sends 1/1.52², 43%, of the light it sends into the glass within the critical angle; the rest, 57%, is trapped, half of it landing between 17 and 32 mm out, round 23 mm, and half beyond, round 49 mm. How much of it comes back out depends on the glass's tint and the phosphor's reflectance, which are not documented. The phosphor layer itself scatters light only over tens of micrometers, well under a pixel, so nothing on the tube spreads a pixel's light over a millimeter or two beyond the beam spot and its skirt. [INF]
- **Edges.** The video amplifier's edges of 15–20 ns are an eighth of a pixel or less; the spot, not the amplifier, softens the pixels' edges.
- **Brightness.** White is at least 128–160 cd/m² at a mean anode current of 60 µA (§4), far brighter than room-lit surfaces of a few tens of cd/m²; the unlit face reflects up to 40% of the light falling on it.
- **Distortion.** The picture's edges bow by under 1% (§5.5), so its distortion is mostly left to the curve of the glass seen in perspective.

## 7. How the emulator models it

What the emulator's picture uses, and where it comes from. The spec (§7.3a) gives the details.

| Property | Emulator | Basis |
|---|---|---|
| Line and frame timing | Exact: 64 µs lines, 313-line frames, from the emulated 8253s | §2, MD §7.2 |
| Visible raster | 52 µs × 287 lines, from 10.5 µs after the start of horizontal sync and 23 lines after the start of vertical sync | §5.4: the trace about 54–55 µs from about 10 µs after sync |
| Picture width and position | 320 pixels = 40 µs of the 52 µs visible raster, which is 94% of the glass's height tall and 1.39 times as wide as that: about 74% of the glass's width as seen, which shows about 54 µs; 240 of 306 lines, 78% of its height; the raster centered on the tube's axis, 2 mm below the middle of the opening. The widest pictures, 400 pixels (50 µs from 11 µs after sync, as in MODX's 80-column mode), lie inside the glass, about 1.5 µs from its left edge, which sets the size; the МС6105's glass shows about 51 µs (§5.4). One measured Juku showed it 80% × 88%, right of the middle and low (§5.4), a setting that varied between monitors | §5.4 |
| Phosphor | `#E8F0FF`; main decay 5 ms, afterglow 60 ms at 0.06 | §5.1 for the color; the decays are assumed [INF] |
| Beam | Gaussian line profile, σ 0.42–0.15 lines (Scanlines), bloom 0.15; horizontal spot σ 0.3 pixel | §5.1, §6 |
| White | Saturates smoothly above 0.7, short of clipping | §5.1 |
| Halo and halation | The beam spot's skirt, about a pixel and a line round each pixel, and the faceplate's halation, two rings 23 and 49 mm out; both at the Glow setting, the halation at half of it | §5 (Halation); the skirt's size and both strengths are assumed [INF] |
| Unlit face | 10% of the room light, falling to 80% at the edge of the glass | §5.2 |
| Glass | Polished, 4.5% straight on (Schlick), a sphere of radius 700 mm, 10 mm thick over the phosphor, seen from 650 mm in front of the front's middle, mirroring the room behind the viewer | §5.3, §8 |
| Height | The monitor stands on its disk unit (about 0.11 m), on the table, as photos of Jukus show it: the middle of the glass about 0.99 m above the floor, in the classroom | [PHO] |
| Picture shape | Straight by default; the Pincushion setting bows it out, as a barrel, up to the photo's 0.89% of the picture's height for the rows and 0.14% for the columns, or in as much, as a pincushion; linear along its middle row and column, its pixels as wide at its edges as in its middle | §5.5 |
| Bezel | The VR201's CAD model's, with the МС6105's opening and wall (§5.6): the opening 246 × 184 mm in the front, its sides bowing out, its corners of radius 8 mm, widening to about 12 mm down its wall, which leans in from the front, 5 mm over 20 mm, to the glass, 15–20 mm behind the front's middle at its edges; a lip of radius 2 mm, the МС6105's, where the model's is 3 mm (§5.6) | §5.6, §8 |
| Glass opening | Where the wall meets the glass: 1.35 times as wide as it is tall as seen; its sides bowed out with the opening's, and all its edges by the wall's lean, as the glass lies deeper towards its corners | §5.6, §8 |
| Front | The CAD model's, with the МС6105's curve, outline, corners and edge, as the electronics museum's photo shows them (§5.6, §5.7): each level line an arc, of radius 720 mm at the top edge and 1000 mm at the bottom one, its sides 14 and 10 mm behind its middle; 287 × 235 mm, 0.6 mm left of the opening's middle, its sides bowing out 3.2 mm and its top and bottom 1 mm, corners of radius 11 mm, where the model has 14 mm, its outer edge rounded over 2 mm, where the model's is 5 mm; as seen 0.287 and 0.274 of the glass's half-height beyond the glass on the left and the right, at its widest, 0.323 above and 0.428 below | §5.6, §5.7, §8 |
| Plastic | One of three (Material). The CAD model's two: satin black, a warm gray, or glossy dark brown, with the model's roughness, varying over patches, and its fine horizontal streaks, the satin rougher than the model's (0.50–0.62 for its 0.34–0.46), so that it looks dull; its diffuse reflectance its base color's, 0.76% on the satin and 0.69% on the brown; 3.9% straight on (Schlick, index 1.49), mirroring the room behind the viewer that the glass mirrors, blurred over about 0.4 rad on the satin and 0.04 rad on the glossy brown, and by the camera's focus. Or the light cases' matte light gray, after photos of light-cased МС6105s: 35%, a little warm, of roughness 0.60–0.72, with no streaks, so that it shows the lamps only as a faint, broad sheen | §5.6, §5.7, §8 |
| Bezel wall | The front's plastic, lit by the room's lamps as the front is, down to its foot, and by the face by its diffuse reflectance and its gloss together, about 0.15 for the dark plastics, so the picture glows on it faintly, and 0.4 for the light gray; its lip turns into the front with the front's light and reflection. It does not mirror the face | §5.6 |
| Badge | The Juku's design, 61.75 × 11.99 mm, in a recess 2 mm deep, as the VR201's front has for its own badge, where the МС6105's photos show it, 5 mm further left and 1.5 mm higher against the front's outline (§5.8), following the front's curve; dull aluminium mirroring the room, not brushed; the letters evenly spaced, not as hand-set on the badge | §5.8, §8 |
| Brightness and Contrast | The modulator's voltage (the beam's black level) and the video amplifier's gain | §3.2, §3.4 |

## 8. The VR201 [VT240]

The МС6105 copies DEC's VR201 monochrome monitor: the same case and, for the 60 Hz МС6105.02, the same picture area, 5 × 8 in (127 × 203 mm), the .02's alternative working field. Where this document has no МС6105 data, the VR201's may stand in for it.

**The CAD model** (`Hardware/Monitor/DEC_VR201_model_v3.py`, a CadQuery script, with its STL and STEP exports and `DEC_VR201_faceplate_v3_with_tube.blend`): the VR201's faceplate and the front of its tube, made from photos, the field maintenance print set's bezel drawing and DEC's assembly drawing, scaled to DEC's 293 × 244 mm, and checked against them by eye in a render. The emulator draws the monitor after it (§7), with the МС6105's in place of its own where photos show them to differ (§5.6, §5.7, §5.8): the front's curve, its outline's size, shape and place, its corners' radii and its edges' rounding, the opening's height, its corners and its wall's lean, and the badge's place; and with a rougher satin (§7). In millimeters, from the middle of the front, its most forward point:
- **The faceplate:** its front part of an upright cylinder of radius 720 mm, about 14 mm back at the sides. Its outline, 287 × 236 mm on the plane of the front's middle, has straight top and bottom edges, sides that are arcs of radius 1250 mm, and corners of radius 14 mm; it draws out to 293 × 244 mm, corners 16 mm, at its seam with the case 46 mm behind. Its outer edge is rounded over 5 mm.
- **The opening:** 245 × 185 mm, its sides arcs of radius 1100 mm, corners of radius 16 mm, its middle 4.5 mm above the faceplate's; its edge rounded over 3 mm. Its wall is straight to 14 mm behind the front's middle, then leans in 5 mm over 20 mm, and ends 1 mm in front of the glass, following its curve.
- **The tube:** after Philips' M31 series of 12-inch, 90° monitor tubes (279 × 227 mm at most, a useful screen of 254 × 202 mm, mounting lugs on a 267.5 × 204.4 mm rectangle). Its axis is 1.5 mm below the opening's middle. The glass's front is a sphere of radius 700 mm (assumed), 11 mm behind the front's middle on the axis; the glass is 10 mm thick, its inside a sphere of radius 690 mm about the same point, with the phosphor on it, 255 × 197 mm, corners of radius about 29 mm.
- **The plastics:** two, both of index 1.49, with Blender's noise in the model's coordinates. *Black plastic, satin (Elektronika MS 6105)*, which the faceplate has: base color linear 0.0085 : 0.0074 : 0.0063, roughness 0.34–0.46 over patches about 6 cm across. *Glossy dark-brown plastic (MS 6105 museum photos)*: base color 0.010 : 0.0062 : 0.0050, roughness 0.14–0.26. Fine horizontal streaks on both, about 25 mm long and a few tenths of a millimeter tall, covering well under 1%, change the roughness (−0.14 on the satin, +0.22 on the brown) and the color (darker on the satin, about three times lighter on the brown). A bump map tilts the surface, its height the sum of four parts, given here for the satin and the brown: a waviness about 6 cm across (noise of scale 16, 0.12 and 0.2 mm), a ripple 2.4 mm across (scale 420, 8 and 12 µm), a grain about 0.5 mm across (scale 1800, 10 and 3 µm), and sink marks at the front's four corners, 9 mm in radius, 40 and 50 µm deep.
- **The badge recess:** 32.5 × 10.5 mm, 2 mm deep, following the front's curve, its middle 90 mm left of the faceplate's middle and 107.5 mm below the opening's, for DEC's badge.
- **The reference render's camera:** 490 mm in front of the front's middle, level with the opening's middle.
- **The lighting stage,** which the render comparing the two plastics uses (`DEC_VR201_faceplate_materials_compare.png`, Cycles, 256 samples, the AgX view transform): three area lamps, each square and lit from one side. A key of 45 W, 0.8 m square, slightly warm (linear 1 : 0.96 : 0.9), 0.9 m left of the front's middle, 0.9 m above it and 0.8 m in front of it, facing the monitor; a fill of 14 W, 1.2 m square, slightly cool (0.9 : 0.95 : 1), 1.0 m right, 0.3 m above and 0.7 m in front; a top light of 18 W, 0.4 m square, white, 1.2 m above and 0.2 m in front, facing down. The monitor stands on a box 100 mm high, on a floor 4 m square of reflectance 0.1, 227 mm below the front's middle; the world glows 0.03 : 0.03 : 0.035. In the render's linear values a white card on the front would show 1.44, the unlit face shows about 0.10, the satin front about 0.04 and the glossy brown front about 0.02, with the lamps' images up to several times that. The file also holds a window behind the viewer and two ceiling strips, which neither the render nor the emulator uses.

## 9. Open points

- **The glass's surface.** The 1990 monitor's tube has an anti-glare coating and a diffusely scattering surface (§4); the photos of a Juku show a clear mirror (§5.3). Which tubes the Juku's monitors had, and what a 31ЛМ10Б-2's surface is like, is not known.
- **The phosphor.** No type, color coordinates or persistence are documented; the color is from photos and the decay is assumed. A slow-motion video of a working monitor, or the tube's technical conditions ОДО.335.608 ТУ, would settle it.
- **The curve of the glass.** Not documented; the emulator's radius is an estimate. A photo of the tube from the side, or its drawing, would give it.
- **The video output's levels.** The Juku's output stage is known from the early schematic only, with no levels; the monitor expects 1 V from sync tip to white, with black at 0.3 V (§3.3).
- **Irregular timing.** How the monitor's PLL follows a line rate or sync moved in the middle of a frame (MD §7.5) is not known; its line oscillator is locked to the sync with a time constant the passport does not give.
- **The picture's size on a Juku.** One monitor measured (§5.4); the factory setting, if there was one, is not known.
