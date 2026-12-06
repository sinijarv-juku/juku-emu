// The CRT display's constants and uniforms, shared by the shaders and the
// code that sets them up: Shaders.metal and Renderer.m on the Mac,
// Shaders.hlsl on Windows, and the core's crt module, which works out the
// uniforms for both (spec §2, §7.3). It is written in what Metal, HLSL and C
// all read, through the macros below. The core's build script,
// core/build.rs, reads it too and writes what is outside the shaders'
// section into Rust for the crt module (crt_shared.rs): the CRT_ENUM and
// CRT_CONSTANT lines, named in Rust's style (kTubeAspect is TUBE_ASPECT),
// and the uniforms, CrtUniforms.
//
// It has three sections: what both the shaders and the front-ends use, the
// front-ends' own values, and the shaders' own. Outside the shaders' section
// a value is made of numbers alone, a float's always with a decimal point
// and without a suffix: C cannot give a constant another's value, and
// build.rs copies the values into Rust as they are. Comments name a pass
// by its entry point in Shaders.metal: fsh_scene, which is Shaders.hlsl's
// ps_scene, runs CRTPasses.h's scenePass.

#ifndef CRT_SHARED_H
#define CRT_SHARED_H

#if defined(__METAL_VERSION__)
#include <simd/simd.h>
#define CRT_SHADER 1
#define CRT_HLSL 0
#define CRT_CONSTANT constant
#define CRT_ENUM(name, value) enum { name = value };
#elif defined(CRT_HLSL)
// build.rs defines CRT_HLSL. fxc has no enums.
#define CRT_SHADER 1
#define CRT_CONSTANT static const
#define CRT_ENUM(name, value) static const uint name = value;
#define simd_float2 float2
#define simd_float4 float4
#else
#include <simd/simd.h>
#define CRT_SHADER 0
#define CRT_HLSL 0
#define CRT_CONSTANT static const
#define CRT_ENUM(name, value) enum { name = value };
#endif

// ---- The shaders' and the front-ends' -----------------------------------------

// The rooms the Room setting chooses from, in its order (Settings.m,
// settings.rs).
CRT_ENUM(kRoomHome, 0)
CRT_ENUM(kRoomSchool, 1)
CRT_ENUM(kRoomNight, 2)
CRT_ENUM(kRoomCount, 3)

// The plastics the Material setting chooses from, in its order (Settings.m,
// settings.rs): the two of the VR201's CAD model, and the light gray of the
// light-cased МС6105s (The plastic, below).
CRT_ENUM(kMaterialSatin, 0)
CRT_ENUM(kMaterialGlossy, 1)
CRT_ENUM(kMaterialMatte, 2)
CRT_ENUM(kMaterialCount, 3)

// The room behind the monitor's front (fsh_room) is drawn once into a
// texture of this size: kRoomTexelsPerUnit texels to a half-height of the
// tube, centred on the middle of the glass. It reaches 5.0 half-heights to
// each side, beyond a 32:9 screen's edge at Whole Monitor (4.62), and 2
// above and below; the scene's pass clamps beyond it.
CRT_ENUM(kRoomTexelsPerUnit, 96)
CRT_ENUM(kRoomTextureWidth, 960)
CRT_ENUM(kRoomTextureHeight, 384)

// The visible part of the raster on a PAL-like monitor, the canvas the
// passes draw the beam into: 52 µs × 287 lines, sampled at 8 texels per µs
// (one texel = one Juku pixel). The glass is kGlassLines lines tall
// (kRasterScale, below).
CRT_ENUM(kCanvasWidth, 52 * 8)
CRT_ENUM(kCanvasHeight, 287)
CRT_ENUM(kGlassLines, 306)

// The МС6105's front and the front of its tube, after a CAD model of DEC's
// VR201's, which the МС6105 copies (DD §5.6, §8): the faceplate, the recess
// round the glass, and the glass. Where the МС6105's photos show it
// otherwise, it has what they show: the front's curve, the outline's shape
// and place, the corners' radii, the opening's height and its wall's lean,
// the edges' rounding and the badge's place. Lengths are in
// millimeters, x right, y down and z towards the viewer, from the middle of
// the faceplate's front on the camera's axis, which is level with the
// middle of the opening.
// tools/monitor_geometry.py works out what follows from the model for the
// camera, the values marked "derived": run it again after changing one, and
// copy them here.
//
// The camera is kCamera in front of the front, where a viewer sits at a
// desk, level with the middle of the opening, as in the model's reference
// render (which is 490 mm away). A point (x, y, z) shows on the screen at
// (x, y) / ((kCamera − z) kTan): the screen's unit, which the view
// (u.view), the room's texture and the Zoom setting's margins are measured
// in, is the glass's apparent half-height, kUnit deep in the opening.
CRT_CONSTANT float kCamera = 650.0;
CRT_CONSTANT float kTan = 0.132384;                 // derived
CRT_CONSTANT float kUnit = 88.11;                   // derived

// The middle of the raster on the screen, below the glass's: kRasterCentre's
// height (The monitor's geometry, below; derived). Real Size centers it.
CRT_CONSTANT float kRasterCentreY = 0.02286;            // derived

// The uniforms of the CRT passes, set for each draw (core/src/crt.rs,
// uniforms). The fields lie at the same offsets in Metal, in HLSL's
// constant buffer and in C and Rust: each float4 starts on 16 bytes and no
// field crosses a 16-byte boundary.
#if !CRT_HLSL
typedef struct CRTUniforms CRTUniforms;
#endif
struct CRTUniforms {
    simd_float4 view;       // tube area in drawable pixels: x, y, w, h
    simd_float4 active;     // the core's raster inside the canvas: x, y, w, h
    simd_float4 phosphor;   // linear phosphor colour, w = the beam's light for white, as a share of the nominal white's: Brightness and Contrast
    simd_float4 background; // linear colour of the unlit face (room light on the glass)
    simd_float4 frame;      // linear colour of the monitor's plastic: room light × its base colour; w = its reflectance
    simd_float4 raster;     // the raster's move across and down, in its nominal half-sizes, and its size against the nominal: the geometry controls
    simd_float2 canvas;     // raster canvas size: 8 texels per µs × lines
    simd_float2 output;     // drawable size in pixels
    float decayFast;        // per-draw decay of the main phosphor component
    float decaySlow;        // per-draw decay of the faint afterglow
    float afterglow;        // afterglow strength
    float pincushion;       // the picture's bow, 0 straight: (the Pincushion setting − 1) × kPictureBow
    float hLinearity;       // the picture's stretch towards its sides, 0 even: (the H-Linearity setting − 1) × kLinearityRange
    float vLinearity;       // and towards its top and bottom, from V-Linearity
    float scanline;         // beam sigma, in raster lines
    float bloom;            // beam widening with the beam's light
    float glow;             // halo strength
    float vignette;
    unsigned int glassOnly; // Zoom's Tube Only: black outside the glass
    float room;             // the room light, linear, which lights the plastic, the badge and the room
    float black;            // the beam's light for black, as a share of the nominal white's: the Brightness setting
    unsigned int environment; // the room round the monitor, the Room setting: kRoomHome, kRoomSchool or kRoomNight
    unsigned int glassReflections; // the glass mirrors the room: the Glass Reflections setting
    unsigned int material;  // the monitor's plastic, the Material setting: kMaterialSatin, kMaterialGlossy or kMaterialMatte
};

// ---- The front-ends' ----------------------------------------------------------
#if !CRT_SHADER

// The visible window starts kVisibleStartUs after the start of hsync and
// kVisibleStartLines after the start of vsync. The raster is kRasterScale
// of the glass's height tall, and kRasterAspect times as wide as that
// (below), which gives Juku pixels an aspect of about 0.96, whatever the
// video mode. The glass, as the monitor's model has it seen from the camera,
// is kTubeAspect times as wide as it is tall (derived), and shows about
// 54 µs: all of the raster, and black beyond it.
CRT_CONSTANT float kVisibleStartUs = 10.5;
CRT_CONSTANT float kVisibleStartLines = 23.0;
CRT_CONSTANT float kTubeAspect = 1.35234;               // derived

// The Zoom setting: how much of the monitor the view shows around the tube,
// the same in a window and in full screen, narrowest first, as margins in
// the screen's units, the glass's apparent half-height (core/src/crt.rs,
// ZOOM_MARGINS). A window keeps the tube's
// shape, kTubeAspect; a wider screen shows more at the sides.
//  0  Tube Only: the glass alone, with its rounded corners, on black: the
//     bezel and the room are not drawn. The view reaches just to the
//     glass's edges, with kGlassRoom for the edge's antialiasing.
//  1  Screen: the glass with kScreenMargin round it, so that its edges stay
//     clear of the view's: a narrow strip of the opening's wall shows.
//  2  Screen and Bezel: kBezelMargin round the glass, which shows the
//     opening's wall and lip and a strip of the front all round, stopping
//     short of the badge's recess even in a 4:3 view, a thumbnail's, which
//     shows more above and below.
//  3  Screen and Badge: down to just below the badge's recess
//     (kBadgeMiddle), kBadgeBottom, and above the glass as Screen and
//     Bezel. A window, of the tube's shape, then shows the front to its
//     sides, kBadgeSide, and a strip of the room beside them.
//  4  Whole Monitor: the monitor's front all round, with kFrontRoom of the
//     room at the sides. The front reaches the top and bottom edges: it goes
//     kFrontOver beyond them, so that the tube's rectangle, of whole pixels,
//     leaves no line of the room there.
// kFrontSide, kFrontTop and kFrontBottom are how far the front reaches
// beyond the glass's edges as seen, where its rounded outer edge turns
// away, at its wider side at its widest (derived). Snapshot thumbnails use
// Screen and Bezel, kZoomThumbnail, whatever the setting, so a file's
// picture stays large.
CRT_ENUM(kZoomLevels, 5)
CRT_ENUM(kZoomThumbnail, 2)
CRT_CONSTANT float kGlassRoom = 0.004;
CRT_CONSTANT float kScreenMargin = 0.04;
CRT_CONSTANT float kBezelMargin = 0.120;
CRT_CONSTANT float kBadgeSide = 0.25;
CRT_CONSTANT float kBadgeBottom = 0.3407;
CRT_CONSTANT float kFrontSide = 0.2872;                 // derived
CRT_CONSTANT float kFrontTop = 0.3230;                  // derived
CRT_CONSTANT float kFrontBottom = 0.4278;               // derived
CRT_CONSTANT float kFrontRoom = 0.08;
CRT_CONSTANT float kFrontOver = 0.01;

// The Juku shipped with a black-and-white monitor: a white P4 phosphor. Its
// sRGB colour, the decay times of the main response and of the faint
// afterglow, and the afterglow strength.
CRT_CONSTANT simd_float3 kPhosphorColour = { 232.0 / 255.0, 240.0 / 255.0, 1.0 };
CRT_CONSTANT float kPhosphorFastMs = 5.0;
CRT_CONSTANT float kPhosphorSlowMs = 60.0;
CRT_CONSTANT float kPhosphorAfterglow = 0.06;

// The unlit face of the МС6105 is not black: the room light (Room Light)
// comes back off the gray phosphor behind the glass. Its linear colour, a
// neutral gray with a slight green cast (from a photo of a switched-off Juku
// in daylight), scaled to unit luminance, and the share of the room light it
// gives back. Photos of such tubes in a lit room put the face at 1–4 % of
// white, video frames at up to 13 %.
CRT_CONSTANT simd_float3 kBackgroundColour = { 1.0 / 1.0164, 1.03 / 1.0164, 0.93 / 1.0164 };
CRT_CONSTANT float kFace = 0.1;

// The monitor's two knobs (DD §3.4, §4). Brightness sets the control
// grid's voltage, and so the beam's drive for black: at 0.5 it is just at
// cutoff, as a monitor is set up. Turned down to 0, it moves the drive
// kBrightnessDown of the nominal white's drive below cutoff, which leaves
// white with almost no light at the nominal Contrast; turned up to 1,
// kBrightnessUp above it, where the beam is not off for black any more
// and the whole raster glows at about two fifths of the nominal white.
// The nominal white's drive is the tube's modulation voltage, at most 30 V;
// the knob's real range, which R76 sets, is not known. Contrast is the
// video amplifier's gain, 1 nominal, from kContrastMin to kContrastMax:
// white's drive is the black's plus the gain. The tube gives out light as
// its drive above cutoff to the power kTubeGamma.
CRT_CONSTANT float kBrightnessDown = 0.9;
CRT_CONSTANT float kBrightnessUp = 0.7;
CRT_CONSTANT float kContrastMin = 0.25;
CRT_CONSTANT float kContrastMax = 1.3;
CRT_CONSTANT float kTubeGamma = 2.5;

// The room light, at the top of the Room Light setting, as a fraction of full
// white: it lights the monitor's plastic, the badge and the room around it.
// The plastic reflects of it what the Material setting's plastic does, its
// base colour (The plastic, below), linear. The monitor's model's two: the
// satin black, a warm gray, 0.76% in all, and the glossy brown 0.69%, near
// black, as the dark МС6105s' bezels are (DD §5.6), so that what they
// mirror of the room shows, and the room around them is brighter. And the
// matte light gray of the light-cased МС6105s, 35%, a little warm, after
// photos of them (DD §5.6): about three times as bright as the unlit face.
CRT_CONSTANT simd_float3 kFrameColour[kMaterialCount] = {
    { 0.0085, 0.0074, 0.0063 },
    { 0.0100, 0.0062, 0.0050 },
    { 0.362, 0.348, 0.345 },
};
CRT_CONSTANT float kRoomMax = 0.4;

// The colour of the room's light on the unlit face, at unit luminance, for
// each Room setting: at home it is as the colours above are tuned; at school
// the fluorescent tubes' light, a little green (kTubeLight, below); at home
// at night an incandescent lamp's, warm, 4000 K (kIncandescent). The plastic and
// the badge are lit by the room's lamps, in their own colours (The light on
// the monitor, below).
CRT_CONSTANT simd_float3 kRoomLight[kRoomCount] = {
    { 1.0, 1.0, 1.0 },
    { 0.97, 1.02, 0.93 },
    { 1.415, 0.924, 0.533 },
};

// How bright the light on the monitor is for each Room setting, against the
// Room Light setting's (The light on the monitor, below): at school the
// room light is the level of the CAD model's stage, 2.5 times the
// setting's, so that the top of the setting gives the exposure of the
// model's render, in which the unlit face shows 0.10, kFace; at home by day
// 1.75 times, softer than the school's; at night half, the lamps' light
// alone.
CRT_CONSTANT float kRoomLevel[kRoomCount] = { 1.75, 2.5, 0.5 };

// The picture's bow at the Pincushion setting's ends: at 2 its rows bow out
// by about 0.9% of its height and its columns by 0.15%, as a photo of an
// МС6105's picture shows them (DD §5.5; kRowBow, kColumnBow), and at 0 they
// bow in as much. At 1, the default, the picture is straight.
CRT_CONSTANT float kPictureBow = 0.022;

// The picture's linearity at the H-Linearity and V-Linearity settings'
// ends, which are even at 1, the default: across, a point x from the
// middle shows the raster at x (1 + f x²), over 1 + f so the middles of
// the raster's edges stay where they are, f being kLinearityRange times
// the setting less 1, and down the same. Above 1 the middle is magnified
// against the edges, as with a fisheye lens, by 4–6% across the
// RomBios picture at 2, and below 1 the edges against the middle. At 1.5
// it is the stretch the tube's curvature gave the picture before the bow
// was measured apart from it (the Pincushion setting).
CRT_CONSTANT float kLinearityRange = 0.044;

// The raster at the ends of the monitor's geometry controls, which are
// straight at 1, the default, as the Pincushion setting is: H-Position and
// V-Position move it by up to kPositionRange of its nominal half-width or
// half-height, a tenth of its width or height, and H-Size and V-Size make
// it up to kSizeRange larger or smaller.
CRT_CONSTANT float kPositionRange = 0.2;
CRT_CONSTANT float kSizeRange = 0.15;

// Beam sigma in raster lines at the two ends of the Scanlines setting: a soft
// beam whose lines just touch, and a thin one with wide dark gaps.
CRT_CONSTANT float kScanlineSoft = 0.42;
CRT_CONSTANT float kScanlineSharp = 0.15;

#endif

// ---- The shaders' -------------------------------------------------------------
#if CRT_SHADER

// ---- The picture --------------------------------------------------------------
// The picture's bow, k (CRTUniforms' pincushion: the Pincushion setting
// less 1, times kPictureBow): straight at 0, the default.
// Above it the rows and columns bow out, as a barrel, and at the setting's
// top as a photo of an МС6105.01's picture shows them (DD §5.5): its top
// and bottom bow out by about 0.9% of the picture's height, and its sides
// only about 0.15%, the deflection having straightened them. Below it they
// bow in, as a pincushion. A row bows as kRowBow × k x² and a column as
// kColumnBow × k y². The bow does not stretch the picture: along the middle
// row and column it stays linear, as the deflection's linearity controls
// set it, so its pixels are as wide at its edges as in its middle, and the
// middles of the raster's edges stay at ±1.
CRT_CONSTANT float kRowBow = 1.4;
CRT_CONSTANT float kColumnBow = 0.2;

// The phosphor's light for a beam of b, as a share of the nominal white's:
// the beam's level up to kKnee, then rising ever more slowly towards 1, as
// a phosphor saturates. The scanline profile is scaled so that a white
// field averages about 1, so a sharp line's middle goes well over 1: cut
// off there, it was flat on top across 59% of each line at Scanlines
// 0.68, where photos show white short of clipping (DD §5.1).
// Smoothly, the line keeps a rounded top, and a bright area's glow is not
// lost in the cut.
CRT_CONSTANT float kKnee = 0.7;

// Halation: light from the phosphor that meets the faceplate's polished
// outer surface beyond the critical angle, 41° for glass of index 1.52, is
// reflected back whole onto the phosphor, which scatters it again. Through
// 10 mm of glass it comes back at 2 · 10 mm · tan θ from where it left, so
// a bright point is ringed by a faint glow from 17 mm outwards, with
// nothing nearer but the much weaker partial reflection. The phosphor
// sends out light as cos θ, so the trapped light is spread evenly over
// sin² θ from 1/1.52² to 1: its two halves come back about kHalationNear
// and kHalationFar out, in millimeters on the phosphor. Each ring is read
// in kHalationTaps taps from the phosphor mip level whose texels are about
// as far apart as the taps, so the rings come out smooth. Over an even
// field the halation is as bright as the field, and it is added at
// kHalation of the Glow setting: what the glass's tint and the phosphor
// let come back is not documented.
CRT_CONSTANT float kHalation = 0.5;
CRT_CONSTANT float kHalationNear = 23.3;
CRT_CONSTANT float kHalationFar = 49.0;
CRT_ENUM(kHalationTaps, 8)

// ---- The monitor's geometry ----------------------------------------------------
// In the axes and lengths given with kCamera, above.
// The faceplate. Its front curves back towards the sides: each level line
// across it is an arc, of radius kFrontRadiusTop at the outline's top edge
// and kFrontRadiusBottom at its bottom one, its curvature changing evenly
// in between, so the outline's top corners lie 14 mm behind the front's
// middle and its bottom ones 10 mm. Its outline is given at the front's
// middle and at its seam with the case, kCaseDepth behind, towards which
// it draws out: its sides bow out, arcs of radius kSideRadius, its top and
// bottom bulge by kFrontBulge, and its corners are rounded. Its outer edge
// is rounded over kEdge. The VR201's model has a cylinder of 720 mm for
// the front and an outline 1 mm taller, with a straight top and bottom,
// sides of 1250 mm that widen by 3 mm towards the seam, corners of 14 and
// 16 mm, and edges rounded over 5 mm, and 3 mm at the lip (kLip). These
// are the МС6105's, as the museum's photo shows them (DD §5.6), and so is
// the outline's place, kFrontMiddle, 0.6 mm left of the opening's middle.
CRT_CONSTANT float kFrontRadiusTop = 720.0;
CRT_CONSTANT float kFrontRadiusBottom = 1000.0;
CRT_CONSTANT float2 kFrontMiddle = float2(-0.6, 4.5);
CRT_CONSTANT float2 kFrontHalf = float2(143.5, 117.5);
CRT_CONSTANT float kFrontCorner = 11.0;
CRT_CONSTANT float kFrontBulge = 1.0;
CRT_CONSTANT float2 kRearMiddle = float2(-0.6, 5.0);
CRT_CONSTANT float2 kRearHalf = float2(143.5, 122.0);
CRT_CONSTANT float kRearCorner = 13.0;
CRT_CONSTANT float kCaseDepth = 46.0;
CRT_CONSTANT float kSideRadius = 1800.0;
CRT_CONSTANT float kEdge = 2.0;

// The opening: kOpening (half) level with the front's middle, its sides
// bowing out as arcs of radius kOpeningSideRadius and its corners rounded
// over kOpeningCornerFront. Its wall leans in from there, kDraft per
// millimeter of depth (to kDraftDepth, deeper than it reaches), its
// corners widening to kOpeningCorner there, and ends kGlassGap in front of
// the glass, following its curve. The front, which curves back, cuts it
// where it has leaned in already: at its sides it is 245.6 mm wide in the
// front, and its top and bottom edges there bow, 1 mm closer at the top
// and 0.7 mm at the bottom 75 mm from the middle. The front rounds into it
// over kLip. The wall is deeper above and below the glass than at its
// sides, 16 mm against 11, so it reaches further in there: 4 mm, against
// 3. The opening's height, its corners and the lean from the front are the
// МС6105's: the VR201 model's opening is 185 mm tall, with a wall straight
// for 14 mm whose corners, of 16 mm, tighten as it leans (DD §5.6).
CRT_CONSTANT float2 kOpening = float2(125.1, 92.0);
CRT_CONSTANT float kOpeningCornerFront = 8.0;
CRT_CONSTANT float kOpeningCorner = 13.0;
CRT_CONSTANT float kOpeningSideRadius = 1100.0;
CRT_CONSTANT float kDraft = 0.25;
CRT_CONSTANT float kDraftDepth = 30.0;
CRT_CONSTANT float kLip = 2.0;
CRT_CONSTANT float kGlassGap = 1.0;

// The glass is a sphere of radius kFaceRadius about kFaceCentre, 11 mm behind
// the front's middle on the tube's axis, which is 2 mm below the camera's.
// The phosphor lies behind 10 mm of it, of index about 1.52, which looks
// kFaceplate deep.
CRT_CONSTANT float3 kFaceCentre = float3(0.0, 2.0, -711.0);
CRT_CONSTANT float kFaceRadius = 700.0;
CRT_CONSTANT float kFaceplate = 6.6;

// The visible raster, 52 µs × 287 lines, is kRasterScale of the glass's
// height tall, so that the glass is 306 lines tall (kGlassLines), and kRasterAspect times as wide as that, which gives the
// Juku's pixels an aspect of about 0.96 (§7.3a of the spec); the glass,
// 1.35 times as wide as it is tall, shows about 54 µs, a little more than
// the raster, black beyond it. So the widest pictures, 400 pixels, 50 µs
// from 11 µs after sync, as in MODX's 80-column mode, lie inside the
// glass, about 1.5 µs from its left edge, and the 320 × 240 picture spans
// about 74% of its width and 78% of its height (DD §5.4). The deflection
// centers the raster on the tube's axis, at kRasterCentre on the screen
// (derived).
CRT_CONSTANT float kRasterScale = float(kCanvasHeight) / float(kGlassLines);
CRT_CONSTANT float kRasterAspect = 1.39;
CRT_CONSTANT float2 kRasterCentre = float2(0.0, kRasterCentreY);

// ---- Light on the faceplate -----------------------------------------------------
// The camera's distance, in metres, and the screen's units in a metre seen
// from a metre away (1 / kTan): everything the shader places in metres, the
// rooms and what the glass and the plastic mirror of them, is scaled by it.
CRT_CONSTANT float kViewMetres = 0.65;
CRT_CONSTANT float kViewDistance = 1.0 / kTan;

// The unlit face fades to `kRim` of its level at the edge of the glass, in the
// shadow of the faceplate, over the outer `kRimWidth` (in screen units).
CRT_CONSTANT float kRim = 0.8;
CRT_CONSTANT float kRimWidth = 0.08;

// What the wall gives back of the face's light, for each of the Material
// setting's plastics: its diffuse reflectance, about 2% for the dark ones
// (DD §5.6), and its gloss, which near grazing, as the wall is seen,
// reflects the face more strongly, spread by the surface's roughness into
// a glow. Together about 0.15 for the dark ones: beside a white screen the
// wall is about 6% as bright, and with a dark picture near the edge it is
// darker than the front. The matte light gray gives back 35% diffusely
// and a little by its gloss, 0.4 in all: beside a white screen its wall
// is about a sixth as bright.
CRT_CONSTANT float kWallReflectance[kMaterialCount] = { 0.15, 0.15, 0.4 };
CRT_CONSTANT float kWallGlowShare = 0.76;    // 1 − cos 76°: the leaning wall's share of the face's light
CRT_CONSTANT float kWallGlowFade = 0.35;     // how much less of it reaches the lip

// A point of the wall, across and down, as the scene's texture holds it
// (fsh_scene): kWallSpan millimeters to its range, the camera's axis in
// its middle; zero stands for no point of the wall, and is none.
CRT_CONSTANT float kWallSpan = 400.0;

// ---- The plastic -----------------------------------------------------------------
// The faceplate is one plastic, which the Material setting chooses (u.material):
// the two of the monitor's CAD model (DD §8), its satin black, after the
// Электроника МС6105s', and its glossy dark brown, after the museum photos'
// (DD §5.6); or the matte light gray of the light-cased МС6105s, after
// photos of them (DD §5.6). Each is a dielectric of index 1.49, which reflects kPlasticF0
// facing the viewer and more towards grazing, and gives back diffusely its
// base colour's share of the light (kFrameColour), under 1%
// for the model's two and 35% for the light gray. Its surface's roughness spreads what it
// mirrors: GGX's, of the model's roughness r, spreads it over about
// 1.3 r² radians, the half width of its lobe, and its Fresnel rise is held
// to 1 − r (Schlick's approximation, as for a rough surface lit by its
// surroundings), for the room's glow; the room's lamps it mirrors through
// GGX's lobe itself (The light on the monitor, below).
//
// The model textures both alike, with Blender's noise in its own
// coordinates, which the shader works out exactly (blenderFbm): the
// roughness wanders over patches about 6 cm across (noise of scale 16, 4
// octaves, roughness 0.5) between kRoughness's two values, and fine
// horizontal streaks, about 25 mm long and a few tenths of a millimeter
// tall (noise of scale 40 on coordinates stretched 60 times up and in
// depth, 6 octaves, roughness 0.6, from 0.68 to 0.8), change the roughness
// by kStreakRoughness and the colour towards kStreakColour times the
// base's, by up to 0.6. On the satin the streaks are a little darker and
// shinier; on the glossy brown lighter and duller, like wiping marks. They
// cover well under 1% of the front. The model's bump tilts the surface a
// little (plasticAt). The satin's roughness is not the model's, 0.34 to
// 0.46, with which the front showed the room's window and lamps as a
// smooth sheen and looked wet: at 0.50 to 0.62 it is dull, with no picture
// of them. The light gray is not the model's: it has the
// model's patches, between a roughness of 0.60 and 0.72, matte, so that it
// mirrors the lamps as a faint, broad sheen over its own light, and no
// streaks. The glass is plain polished glass, kGlassR0 facing the viewer (The
// glass, below).
CRT_CONSTANT float kGlassR0 = 0.045;
CRT_CONSTANT float kPlasticF0 = 0.039;
CRT_CONSTANT float2 kRoughness[kMaterialCount] = { float2(0.50, 0.62), float2(0.14, 0.26), float2(0.60, 0.72) };
CRT_CONSTANT float kStreakRoughness[kMaterialCount] = { -0.14, 0.22, 0.0 };
CRT_CONSTANT float3 kStreakColour[kMaterialCount] = { float3(0.8235, 0.8108, 0.7937), float3(3.0, 3.871, 4.0), float3(1.0, 1.0, 1.0) };

// The plastic at p: its colour, as a share of its base colour, and in w its
// roughness. The model's object coordinates are in meters, x right, y into
// the monitor and z up, from the outline's middle across (kFrontMiddle),
// the camera's axis kModelHeight up. The streaks'
// octaves are drawn down to those whose period across them, kStreakPeriod
// for the first, is a pixel (`pixel`, in millimeters), and none in a window
// whose pixels are larger than that; of the roughness's, the first two,
// which carry most of it. The shader samples the texture once per pixel,
// and drawing all the octaves added 2.7 ms to the scene's pass on an M1 Max
// at Whole Monitor in a large window.
//
// `tilt` is the slope of the model's bump there, the gradient of its
// height, in the shader's axes: the surface's normal leans against it
// (bumped). The model's height has four parts. Two are drawn. The fine
// noise, of scale 420, a ripple kBumpPeriod across with two finer octaves,
// each drawn where its period is more than a pixel and a half, tilts the
// glossy brown by about 0.14° (kBumpRipple times the three octaves'
// gradients): it makes the edges of what the plastic mirrors waver, as in
// the model's render. Its three octaves take 1.2 ms of the scene's pass
// on an M1 Max at Whole Monitor in a large window. The sink marks, dips
// kSinkDepth deep and kSinkReach in radius at the front's four corners,
// kSinkAt from the camera's axis, tilt it by up to 0.5°. Two are left out, as is the ripple on the satin,
// whose lobe is some ten times as wide as these tilts: the waviness of
// scale 16, which moves what the plastic mirrors by a millimeter or two
// over centimeters, and the grain of scale 1800, about half a millimeter
// across and finer, which a pixel averages; a render of the model without
// its bump differs from one with it by under 2% on the satin.
CRT_CONSTANT float kModelHeight = 105.0;
CRT_CONSTANT float kStreakPeriod = 1.0 / 2.4;
CRT_CONSTANT float kBumpPeriod = 1000.0 / 420.0;
CRT_CONSTANT float kBumpRipple[kMaterialCount] = { 0.0, 0.00144, 0.0 }; // 0.5 / 1.75 × 420 × the model's 12 µm
CRT_CONSTANT float kSinkDepth[kMaterialCount] = { 0.04, 0.05, 0.04 };
CRT_CONSTANT float kSinkReach = 9.0;
CRT_CONSTANT float3 kSinkAt = float3(133.75, -100.2, 104.2);            // across; up; down

// What the badge's black paint gives back of the room light (u.room, the
// Room Light setting); the metal plate's is below (kMetal). Neither depends
// on the plastic, the Material setting: only the plastic itself, u.frame,
// does.
CRT_CONSTANT float kPaint = 0.03;

// ---- The light on the monitor --------------------------------------------------------
// The monitor is lit by lamps in front of it, round and behind the viewer:
// each a flat four-sided panel that glows evenly from one side, with its
// middle and half its two sides in the shader's coordinates, in
// millimeters, and its light. The plastic mirrors them through its
// roughness (stageLight), which is what shows it to be plastic: the glossy
// brown shows a panel's blurred picture where it mirrors it, the satin a
// broad sheen round that, and the lip and the outer edge catch them as
// lines. The glass mirrors them too (The glass, below). Each room has its
// own (kLamps, kStages):
//
// At school, the lamps of the CAD model's lighting stage (DD §8), whose
// render is the reference for how the two plastics look: a key, 0.8 m
// square, up on the left behind the viewer; a fill, 1.2 m square and
// dimmer, at the right; and a top light, 0.4 m square, over the monitor, a
// little in front of it. A panel of power P and area A glows P / (π A) in
// Blender's units, times its colour. The table the monitor stands on gives
// back a tenth of the lamps' light on it. The levels are the model's, in
// which the unlit face shows 0.10 (Cycles' render): taken as shares of the
// room light (u.room), of which the app's unlit face gives back as much
// (kFace), they make the plastic as bright against the face
// as in the model's render. A white card on the front would show 1.44.
//
// At home the room behind the viewer has a window in its back wall, to the
// left, 1.25 m square, 2 m behind the viewer, where the glass mirrors the
// whole of it (stageInGlass); a floor lamp to the right, which lights a
// patch of that wall 1.2 m wide and 1.0 m tall; and a white ceiling. Their light is softer than the school's:
// larger panels, further away, with more of the room's own glow between
// them. By day the window is the brightest, in daylight, the lamp's patch
// warm beside it, and the ceiling, 1.2 m square over the viewer, lights
// the front from above, where the lip and the outer edge catch it as
// lines. The front's top mirrors the window left of its middle and the
// lamp's patch at its right corner, and its sides catch them.
//
// At night, the mildest, the lamp's patch is the room's light, the window
// a dim blue beside it and the ceiling dark: the front's right side is
// warm, its left faintly blue. The table is the desk in the pool of the
// desk lamp that lights the curtain behind the monitor (kNightLamp).
//
// The levels at home are chosen for the look, against the unlit face's: by
// day a white card on the front would show about 0.75, at night about 0.6
// of a room light that is under a third of the day's (kRoomLevel). The home's lamps by day were checked against a Cycles
// render of the same panels round the CAD model: over the front the
// shader is within about 6% of it.
//
// In each room the table the monitor stands on, kStageTableAt below the
// front's middle, reaches `tableEnd` in front of it and far to both sides
// and glows `table`, what it gives back of the lamps' light: the plastic
// mirrors it, low on the front. The rest of the room glows `world`, and
// what the room gives back of the lamps lights the plastic evenly,
// `ambient` with the world's. The first `large` panels are large enough as
// the monitor sees them for their straight edges to bend in the lobe
// (stageLight).
struct StageLamp {
    float3 middle;
    float3 across;
    float3 up;
    float3 light;
};

struct Stage {
    int lamps;
    int large;
    float3 table;
    float tableEnd;
    float3 world;
    float3 ambient;
};

CRT_CONSTANT int kStageLamps = 3;
CRT_CONSTANT StageLamp kLamps[kRoomCount][kStageLamps] = {
    {
        { float3(-900.0, -430.0, 2600.0), float3(625.0, 0.0, 0.0), float3(0.0, -625.0, 0.0), float3(5.3, 6.1, 7.3) },
        { float3(1300.0, -350.0, 2600.0), float3(600.0, 0.0, 0.0), float3(0.0, -500.0, 0.0), float3(4.6, 3.9, 3.1) },
        { float3(0.0, -1500.0, 1000.0), float3(600.0, 0.0, 0.0), float3(0.0, 0.0, -600.0), float3(3.0, 2.9, 2.7) },
    },
    {
        { float3(-900.0, -895.5, 800.0), float3(269.4, 0.0, 295.68), float3(175.2, -322.24, -159.6), float3(22.38, 21.48, 20.14) },
        { float3(1000.0, -295.5, 700.0), float3(350.58, 0.0, -486.9), float3(-113.52, -583.44, -81.78), float3(2.785, 2.940, 3.095) },
        { float3(0.0, -1195.5, 200.0), float3(200.0, 0.0, 0.0), float3(0.0, -36.2, -196.7), float3(35.81, 35.81, 35.81) },
    },
    {
        { float3(-900.0, -430.0, 2600.0), float3(625.0, 0.0, 0.0), float3(0.0, -625.0, 0.0), float3(1.7, 2.3, 3.7) },
        { float3(1300.0, -350.0, 2600.0), float3(600.0, 0.0, 0.0), float3(0.0, -500.0, 0.0), float3(18.7, 12.2, 7.1) },
        { float3(0.0, 0.0, 0.0), float3(0.0, 0.0, 0.0), float3(0.0, 0.0, 0.0), float3(0.0, 0.0, 0.0) },
    },
};
CRT_CONSTANT Stage kStages[kRoomCount] = {
    { 3, 2, float3(0.20, 0.18, 0.15), 200.0, float3(0.25, 0.25, 0.26), float3(0.25, 0.25, 0.26) },
    { 3, 2, float3(0.28, 0.28, 0.28), 1700.0, float3(0.03, 0.03, 0.03), float3(0.15, 0.15, 0.15) },
    { 2, 2, float3(1.25, 0.75, 0.37), 200.0, float3(0.10, 0.066, 0.041), float3(0.10, 0.066, 0.041) },
};
CRT_CONSTANT float kStageTableAt = 226.5;

// The Электроника badge: an aluminium plate, kBadgePlate (core/src/badge.rs's
// SIZE, in millimeters), 0.5 mm thick, in a recess kBadgeClearance wider all
// round and 2 mm deep in the front, below the glass on the left: its face is
// kBadgeSink behind the front's, following the front's curve. The VR201's
// front has a recess for its smaller badge there, and this one is as deep;
// its place is the МС6105's, as its photos show it: against the front's
// outline, 5 mm further left than the VR201's left edge and 1.5 mm higher
// than its middle (DD §5.8; derived). The plate's
// lettering and emblem come from the core as a bitmap (`badgeMask`,
// Renderer.m; renderer.rs's badge texture), the plate's tone at each point: 1 bare metal, the emblem a
// little less, 0 black paint.
CRT_CONSTANT float2 kBadgeMiddle = float2(-80.475, 106.5);
CRT_CONSTANT float2 kBadgePlate = float2(61.75, 11.99);
CRT_CONSTANT float kBadgeClearance = 0.5;
CRT_CONSTANT float kBadgeSink = 1.5;
CRT_CONSTANT float kBadgeBevel = 0.36;       // the plate's rounded corners and its bevel

// The plate is dull aluminium: a metal, so it gives back only what it
// mirrors, nothing diffusely, kMetal of it (aluminium reflects about 91% at
// any angle, slightly cool, with no Fresnel rise worth drawing). Its fine
// matte finish spreads the mirror image: the room's lamps in a GGX lobe of
// roughness kMetalAlpha (stageLight). So it follows the room: bright under
// the school's lamps, dim at night. Its rim, a slight bevel, catches a
// little more. The recess's floor, round it, lies in the shadow of its
// walls and the plate: kRecessShade of the front's light, without its
// gloss.
CRT_CONSTANT float3 kMetal = float3(0.89, 0.91, 0.93);
CRT_CONSTANT float kMetalAlpha = 0.27;
CRT_CONSTANT float kRecessShade = 0.4;

// ---- The room behind the monitor ---------------------------------------------
// The Room setting chooses it (u.environment): a room at home or a computer
// class at school.
//
// A room at home, a metre or two behind the monitor, out of focus: the camera
// is focused on the screen. On the left a lamp with a fabric shade stands
// beside the monitor; its light comes out of the shade's open top and bottom
// in two cones on the wall, the shade itself glows, and the monitor throws a
// soft shadow to the right. Away from the lamp the wall is in the cooler
// daylight of the rest of the room, from the window behind the viewer. The scene is drawn sharp and then
// blurred, as a lens out of focus blurs it: averaged over a disc. Distances
// are in half-heights of the tube, from the middle of the glass, y down.
CRT_CONSTANT float3 kWall = float3(0.54, 0.51, 0.45);       // the wallpaper, linear
CRT_CONSTANT float kStripes = 0.21;                         // its stripes, apart
CRT_CONSTANT float kStripeDepth = 0.10;
CRT_CONSTANT float3 kLampColour = float3(1.0, 0.84, 0.66);  // a bulb's, against the room's
CRT_CONSTANT float3 kAmbientColour = float3(0.84, 0.95, 1.18);
CRT_CONSTANT float kAmbient = 0.30;
CRT_CONSTANT float2 kShadeAt = float2(-1.97, -0.58);        // the middle of the lamp's shade
CRT_CONSTANT float2 kShadeSize = float2(0.21, 0.15);        // half its width at the bottom, half its height
CRT_CONSTANT float kShadeTaper = 0.35;                      // how much narrower its top is
CRT_CONSTANT float kShadeGlow = 2.0;                        // of the room light, through the fabric
CRT_CONSTANT float kCone = 0.85;                            // of the room light, on the wall in the cones
CRT_CONSTANT float kConeSpread = 0.75;                      // the cones' widening, per unit of height
CRT_CONSTANT float kPool = 0.31;                            // of the room light, round the lamp
CRT_CONSTANT float kPoolReach = 1.0;
CRT_CONSTANT float2 kShadowOffset = float2(0.30, 0.16);     // the monitor's shadow, from its front
CRT_CONSTANT float kShadowGrow = 0.06;
CRT_CONSTANT float kShadowBlur = 0.30;
CRT_CONSTANT float kBlur = 0.11;                            // the out-of-focus disc's radius
CRT_CONSTANT int kBlurTaps = 128;

// The monitor's front as the rooms take it, for the shadows round it: its
// outline as seen, its half size, middle and corners, in screen units
// (derived).
CRT_CONSTANT float2 kFrontSeenHalf = float2(1.6330, 1.3754);
CRT_CONSTANT float2 kFrontSeenMiddle = float2(-0.0066, 0.0524);
CRT_CONSTANT float kFrontSeenCorner = 0.1278;

// A computer class at school, lit by fluorescent tubes on the ceiling. The
// tables, of lacquered wood, stand in two long rows, back to back, with the
// computers on both: the pupils of the other row sit facing this one, each
// behind a monitor of their own, and beyond them, with their backs to it, is
// the outer wall with tall windows. The stations are kStation apart, and the
// pupils sit so close behind their monitors that none of them is in view:
// the one opposite is behind this monitor, and their neighbours' monitors
// show further out, from behind. The tubes are above, out of the picture,
// and light everything from there, evenly: the front of the monitor too,
// which the windows behind it do not reach.
//
// Each monitor stands on its disk unit, the E6502, kDiskUnit tall, on the
// table, as photos of a Juku show it, the keyboard in front. The camera is
// at the height of the middle of the glass, kEyeHeight above the floor:
// the table's kTableHeight, the disk unit, and about 0.13 m from the
// monitor's foot to the middle of its glass. The scene is in perspective
// from there, in metres: a
// metre at a distance D from the camera looks kViewDistance / D
// half-heights long, kViewDistance being kViewMetres. It is drawn in two
// layers, each blurred by how far it is out of focus, as the disc of
// confusion of a lens focused on the glass grows, with 1 / kViewMetres −
// 1 / D: the near one, the tables and the other row's monitors, and the
// outer wall, 3.35 m away. The disc is kBlur at 1.5 m, as at home. The
// tables reach from beside this monitor, about 0.75 m away, to kTableEnd,
// so the near layer's disc is the table's at the height of the pixel,
// growing towards its far edge; above it, where only the monitors stand,
// it is theirs, at kMonitorsAt.
CRT_CONSTANT float kEyeHeight = 0.99;
CRT_CONSTANT float kDiskUnit = 0.11;                        // the E6502's height, from a photo
CRT_CONSTANT float kStation = 0.8;                          // between the stations of a row
CRT_CONSTANT float kMonitorsAt = 1.30;                     // the other row's monitors' backs
CRT_CONSTANT float kWallAt = 3.35;
CRT_CONSTANT float3 kTubeLight = float3(0.97, 1.02, 0.93);  // the tubes', a little green; kRoomLight's too
CRT_CONSTANT float3 kDaylight = float3(0.86, 0.98, 1.18);
CRT_CONSTANT float kTubesOnWall = 1.0;                      // of the room light, on what faces the camera, as on the monitor's front
CRT_CONSTANT float kTubesFromAbove = 1.8;                   // on what faces up, under the tubes
CRT_CONSTANT float kSky = 4.0;                              // of the room light, through the glass
CRT_CONSTANT float3 kWhitewash = float3(0.70, 0.70, 0.66);  // the wall above kPaintTop
CRT_CONSTANT float3 kWallPaint = float3(0.36, 0.48, 0.40);  // its oil paint below, pale green
CRT_CONSTANT float kPaintTop = 1.6;
CRT_CONSTANT float kSill = 0.85;
CRT_CONSTANT float kTransom = 2.2;
CRT_CONSTANT float kBay = 2.5;                              // a window and a pier
CRT_CONSTANT float kWindow = 1.8;
CRT_CONSTANT float kMullion = 0.03;                         // half a frame's width
CRT_CONSTANT float3 kTable = float3(0.45, 0.25, 0.10);     // the wood under the lacquer
CRT_CONSTANT float kLacquer = 0.5;                          // how much of a mirror's reflection it gives
CRT_CONSTANT float2 kLacquerBlur = float2(0.25, 0.45);      // its reflection's blur, on the wall
CRT_CONSTANT float kTableHeight = 0.75;
CRT_CONSTANT float kTableEnd = 1.75;                        // the other row's far edge, from the camera
CRT_CONSTANT float3 kCasePlastic = float3(0.080, 0.071, 0.062);
CRT_CONSTANT float2 kCaseHalf = float2(0.1435, 0.122);      // half the case at its seam with the front, 287 × 244 mm
CRT_CONSTANT float3 kDiskUnitGray = float3(0.45, 0.46, 0.47);

// ---- At home at night ------------------------------------------------------------
// The monitor at home at night, on its disk unit on a wooden desk
// kNightDesk deep, against a thick, dark yellowish brown curtain hung just
// behind the desk. The only light is an incandescent desk lamp, out of the
// picture on the left, a little behind the glass: it lights the curtain and
// the desk from the side and from behind the monitor, and the room gives
// back a little of its light, diffusely, which is all that reaches the
// monitor's front. So the room light is that bounced light, a third of
// what the Room Light setting gives by day (kRoomLevel), and
// the curtain, in the lamp's direct light, is much brighter than the
// monitor's front, which stands against it almost as a silhouette.
// Distances are in metres, from the camera, as the classroom's are (metre,
// heightAt).
//
// The curtain hangs kCurtainAt from the camera, in deep vertical folds
// about kFoldPitch apart. The lamp, at kNightLamp (across, height,
// distance), shines down through its shade, which cuts its light off above kShadeCutoff from
// its axis, kNightLampAxis; what reaches the curtain falls off with the
// square of the distance and with the angle the light meets each fold at,
// so the folds facing the lamp are lit and those facing away are dark. The
// desk, wood under varnish, lies in the lamp's pool. Its far edge is just
// below the picture: only on a tall view does it show.
CRT_CONSTANT float kCurtainAt = 1.10;
CRT_CONSTANT float kNightDesk = 0.6;
CRT_CONSTANT float kDeskFront = 0.45;                       // the desk's front edge, from the camera
CRT_CONSTANT float3 kCurtain = float3(0.24, 0.14, 0.06);    // its cloth, dark yellowish brown, linear
CRT_CONSTANT float kFoldPitch = 0.15;
CRT_CONSTANT float3 kNightLamp = float3(-1.0, 1.3, 0.90);
CRT_CONSTANT float3 kNightLampAxis = float3(0.35, -0.9, 0.25);    // across, up, away from the camera
CRT_CONSTANT float kShadeCutoff = 0.95;                     // radians from the axis
CRT_CONSTANT float kNightLampPower = 4.9;                   // the curtain's light at 1 m, in room light
CRT_CONSTANT float3 kIncandescent = float3(1.415, 0.924, 0.533);  // the lamp's light, unit luminance, 4000 K on the blackbody curve; kRoomLight's too
CRT_CONSTANT float kNightBounce = 0.7;                      // the room's diffuse light, the room light
CRT_CONSTANT float3 kNightDeskWood = float3(0.30, 0.16, 0.06);

// ---- The glass ---------------------------------------------------------------
// The faceplate is plain polished glass, so it mirrors the room in front of
// the monitor, behind the viewer: kGlassR0 facing the viewer, for faceplate
// glass of index about 1.54 with no coating, and more towards its edges
// (Schlick's approximation of Fresnel). Photos of a working Juku show the
// room in the glass, with no coating to dim it (DD §5.3). It is convex, a
// sphere of radius kFaceRadius (70 cm, as the model has it), so it shows a
// wide view of the room, squeezed: its upper part mirrors the ceiling far
// behind the viewer. Where the opening's wall stands in the way of the
// reflected ray, near the edge, the glass mirrors the wall's plastic.
//
// What it mirrors is the room's lamps, the panels that light the plastic
// (The light on the monitor, above): at school the key in its upper left
// corner and the fill along its right side, the top one being too high to
// show; at home the window on its left, with its frame, and the floor
// lamp's patch on its right, dimmer (kLampInGlass, below).
// A plain mirror would show them at full strength, brighter than the
// picture; the glass shows kStageInGlass of that, toned down so that they
// do not stand in the picture's way. At home the floor lamp's patch, on the
// glass's right beside the picture, is toned down further, the glass alone
// (kLampInGlass): by day to 0.4 of that, and at night, when it is the
// room's light and would show brighter than the unlit face, to 0.15. The
// plastic still mirrors it in full.
//
// The camera is focused on the glass. The glass is a convex mirror, of
// focal length kFaceRadius / 2 (35 cm), so what it mirrors of a room
// metres away lies about 35 cm behind it, about 1.0 m from the camera, and
// is out of focus as the room behind the monitor would be there (kBlur at
// 1.5 m, blurAt): by kGlassBlur of the glass. Across kGlassBlur of the
// glass the mirrored ray turns by kGlassSpread, with the glass's curve and
// the view's: a lamp's edges are softened over that.
//
// The window at home is square, of two panes: a fixed one, two thirds of
// its width, and a casement that opens, the third on the right as the
// window is seen from the room, which is the glass's left: the window is
// behind the viewer. Each pane has a frame kWindowFrame wide all round
// it, so the two stand side by side between the panes, and the casement's
// lever, kWindowLever long and thick, lies across its frame there at half
// the window's height, over its pane. They are dark against the daylight.
// The plastic's roughness blurs them away; the glass shows them.
CRT_CONSTANT float kGlassBlur = 0.06;
CRT_CONSTANT float kGlassSpread = kGlassBlur * kUnit * (2.0 / kFaceRadius + 1.0 / kCamera);
CRT_CONSTANT float kStageInGlass = 0.25;
CRT_CONSTANT float kLampInGlass[kRoomCount][kStageLamps] = {
    { 1.0, 0.4, 1.0 },
    { 1.0, 1.0, 1.0 },
    { 1.0, 0.15, 1.0 },
};
CRT_CONSTANT float kWindowFrame = 45.0;
CRT_CONSTANT float2 kWindowLever = float2(130.0, 30.0);
#endif

#endif
