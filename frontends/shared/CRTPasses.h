// The CRT display's passes, the functions both shaders run: Shaders.metal on
// the Mac and Shaders.hlsl on Windows include this file, and each declares
// only the entry points, which call a pass here with the pass's uniforms,
// textures and pixel, and the decode pass, whose input differs (spec §7.2).
// The constants and the uniforms are CRTShared.h's.
//
// It is written in what Metal and HLSL both read. The macros below give
// each language's way of passing the uniforms and the textures, of reading a
// texture, and of an out parameter; mix and fract are Metal's names, which
// HLSL takes as lerp and frac. The code keeps to fxc's rules, which are the
// stricter: a function returns once, as fxc otherwise can take an early
// return for a use of an uninitialized value; `line`, `flat` and `out` are
// HLSL keywords; pow warns of a base fxc cannot see is positive; and a for
// loop's variable stays declared after the loop, so a function's loops have
// names of their own. HLSL's loops are unrolled or kept as loops as
// CRT_UNROLL and CRT_LOOP say; Metal's compiler chooses for itself.

#ifndef CRT_PASSES_H
#define CRT_PASSES_H

// The shader includes CRTShared.h first: fxc's include handler looks for an
// include beside the shader, not beside the file that includes it.
#ifndef CRT_SHARED_H
#error "CRTShared.h is included before CRTPasses.h"
#endif

#if defined(__METAL_VERSION__)

#define CRT_UNIFORMS constant CRTUniforms &
#define CRT_TEXTURE texture2d<float>
#define CRT_OUT(type) thread type &
#define CRT_TABLE const
#define CRT_UNROLL
#define CRT_LOOP
#define CRT_TARGET(n) [[ color(n) ]]
#define CRT_SAMPLE(t, s, uv, lod) t.sample(s, uv, level(lod))
#define CRT_LOAD(t, at) t.read(uint2(at))

// The badge's bitmap: at the level the pixel's derivatives give.
#define CRT_SAMPLE_PLATE(t, uv, lod) ((void)(lod), t.sample(edgeClamp, uv))

constexpr sampler linearClamp(filter::linear, address::clamp_to_zero);
constexpr sampler mipClamp(filter::linear, mip_filter::linear, address::clamp_to_zero);
constexpr sampler edgeClamp(filter::linear, mip_filter::linear, address::clamp_to_edge);
constexpr sampler texelClamp(filter::nearest, address::clamp_to_zero);

float2 textureSize(CRT_TEXTURE t)
{
    return float2(t.get_width(), t.get_height());
}

// One texel of t, of `size` texels: black outside it. The sampler takes the
// nearest texel to the texel's middle, which is the texel, and gives black
// outside: a read with the bounds checked for it took 0.26 ms more of a
// 2276 × 1744 frame on an M1 Max, at ten texels a pixel.
float2 texelOf(CRT_TEXTURE t, float2 size, int x, int y)
{
    return t.sample(texelClamp, (float2(x, y) + 0.5) / size, level(0.0)).rg;
}

#else

#define mix lerp
#define fract frac
#define CRT_UNIFORMS CRTUniforms
#define CRT_TEXTURE Texture2D<float4>
#define CRT_OUT(type) out type
#define CRT_TABLE static const
#define CRT_UNROLL [unroll]
#define CRT_LOOP [loop]
#define CRT_TARGET(n) : SV_Target##n
#define CRT_SAMPLE(t, s, uv, lod) t.SampleLevel(s, uv, lod)
#define CRT_LOAD(t, at) t.Load(int3(at, 0))

// The badge's bitmap: fxc takes no derivatives in a branch, so at the level
// a pixel's size on the plate gives.
#define CRT_SAMPLE_PLATE(t, uv, lod) t.SampleLevel(edgeClamp, uv, lod)

// The static samplers of renderer.rs's root signature.
SamplerState linearClamp : register(s0);    // bilinear, black outside, level 0
SamplerState mipClamp : register(s1);       // trilinear, black outside
SamplerState edgeClamp : register(s2);      // trilinear, the edge's texels outside

float2 textureSize(CRT_TEXTURE t)
{
    float width, height;
    t.GetDimensions(width, height);
    return float2(width, height);
}

// One texel of t, of `size` texels: black outside it.
float2 texelOf(CRT_TEXTURE t, float2 size, int x, int y)
{
    float2 p = 0.0;

    if (x >= 0 && y >= 0 && x < int(size.x) && y < int(size.y)) {
        p = t.Load(int3(x, y, 0)).rg;
    }

    return p;
}

#endif

// ---- Pass 2: phosphor persistence ------------------------------------------
// r: the main phosphor response, g: a slow faint afterglow. Each decays from
// its previous value and is re-excited by the beam.
float2 persistPass(CRT_UNIFORMS u, CRT_TEXTURE beam, CRT_TEXTURE previous, float2 position)
{
    int2 p = int2(position);
    float s = CRT_LOAD(beam, p).r;
    float2 old = CRT_LOAD(previous, p).rg;
    return max(float2(s, s), old * float2(u.decayFast, u.decaySlow));
}

// ---- Passes 3 and 4: the scene and the picture ------------------------------
// The scene round the picture (fsh_scene: the room, the monitor's faceplate,
// the unlit glass and what it mirrors) is drawn when it changes, and the
// CRT pass (fsh_crt) puts the picture on it in every frame. What follows is
// for both.

// The raster's position, ±1 across and down, at the point s of the straight
// tube coordinates: each column moves across by its height squared, each
// row down by its width squared; and the linearity settings stretch the
// picture towards its edges, or its middle (kLinearityRange), the middles
// of the raster's edges staying at ±1. To first order in the two, as both
// are small.
float2 rasterOf(CRT_UNIFORMS u, float2 s)
{
    float2 bow = u.pincushion * float2(kColumnBow * s.y * s.y, kRowBow * s.x * s.x);
    float2 linearity = float2(u.hLinearity, u.vLinearity);
    return s * (1.0 + bow + linearity * s * s) / (1.0 + linearity);
}

// The phosphor at canvas position `texel`, bilinear; black outside the
// canvas.
float phosphorAt(CRT_UNIFORMS u, CRT_TEXTURE phosphor, float2 texel, float afterglow)
{
    float2 p = CRT_SAMPLE(phosphor, linearClamp, texel / u.canvas, 0.0).rg;
    return max(p.r, afterglow * p.g);
}

// One texel of the phosphor, read exactly; black outside the canvas.
float texelAt(CRT_UNIFORMS u, CRT_TEXTURE phosphor, int x, int y, float afterglow)
{
    float2 p = texelOf(phosphor, u.canvas, x, y);
    return max(p.r, afterglow * p.g);
}

// The Gaussian CDF, approximated by a logistic. Like the real one it has
// F(-t) = 1 - F(t), so pixel boxes of an even field still add up to exactly 1.
float edgeCdf(float t)
{
    return 1.0 / (1.0 + exp(-1.702 * t));
}

// Beam intensity along one raster line at canvas position x. Each pixel lights
// a box one pixel wide, softened by the beam spot (a Gaussian of sigma
// texels). A bright pixel's box is also widened by `spread` texels on each
// side: the beam blooms, so white on black looks bolder and a dark stroke in
// reverse video thinner. The phosphor saturates at 1.
float lineIntensity(CRT_UNIFORMS u, CRT_TEXTURE phosphor, float x, float row, float afterglow, float sigma, float spread)
{
    int y = int(row);
    int x0 = int(floor(x));
    float sum = 0.0;

    CRT_UNROLL
    for (int i = -2; i <= 2; i++) {
        float I = texelAt(u, phosphor, x0 + i, y, afterglow);

        if (I > 0.0) {
            float d = x - (float(x0 + i) + 0.5);
            float h = 0.5 + spread * I;
            sum += I * (edgeCdf((h - d) / sigma) + edgeCdf((h + d) / sigma) - 1.0);
        }
    }

    return min(sum, 1.0);
}

// The beam's light at canvas intensity I, as a share of the nominal
// white's: from the black level that the Brightness setting gives (u.black)
// to white's (u.phosphor.w), which Contrast adds to. Turned up past cutoff,
// the beam is not off for black any more, and the whole raster glows, lines
// and all; turned down, white goes dark too. The bloom and the phosphor's
// saturation take the beam's light, so a picture turned up blooms and
// flattens out.
float beamLevel(CRT_UNIFORMS u, float I)
{
    return u.black + (u.phosphor.w - u.black) * I;
}

float phosphorLight(float b)
{
    return b < kKnee ? b : 1.0 - (1.0 - kKnee) * exp(-(b - kKnee) / (1.0 - kKnee));
}

// ---- The monitor's geometry ----------------------------------------------------
// The signed distance from p to a rectangle of half-size `size` around the
// origin with corners of radius r: negative inside.
float roundedBox(float2 p, float2 size, float r)
{
    float2 q = abs(p) - (size - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// The signed distance from p to an outline of half-size `size` around the
// origin, negative inside, and its outward normal nearest p, in yz. Its top
// and bottom are straight, its sides arcs of radius `bow` through the
// middles of its sides, and its corners round over r, as the outline r
// inside it is grown by r: so the distance is that outline's less r. That
// outline's corner is k, and its sides' centres are (±c, 0). In w, how
// fast the distance grows as the outline shrinks, its size falling and r
// staying: 1 at the top and the sides, more round a corner, whose centre
// moves in both ways.
float4 arcBox(float2 p, float2 size, float r, float bow)
{
    float2 q = abs(p);
    float2 s = float2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    float h = size.y - r;
    float c = size.x - bow;
    float R = bow - r;
    float run = sqrt(R * R - h * h);
    float2 k = float2(c + run, h);
    float2 a = q - float2(c, 0.0);
    float top = q.y - h;
    float side = length(a) - R;
    float2 n = normalize(a);
    float4 result = top > side ? float4(top - r, 0.0, s.y, 1.0) : float4(side - r, n * s, n.x);

    // Beyond the corner, between the normals of the top and the side there.
    if (q.x > k.x && q.y * (k.x - c) > h * a.x) {
        n = normalize(q - k);
        result = float4(length(q - k) - r, n * s, n.x * (1.0 - h / run) + n.y);
    }

    return result;
}

// The ray from the camera through the screen point s.
float3 viewRay(float2 s)
{
    return normalize(float3(s * kTan, -1.0));
}

// How far along the ray d from the camera it meets, from in front, the
// sphere about kFaceCentre of the given radius.
float sphereHit(float3 d, float radius)
{
    float3 o = float3(0.0, 0.0, kCamera) - kFaceCentre;
    float b = dot(o, d);
    return -b - sqrt(max(b * b - dot(o, o) + radius * radius, 0.0));
}

// How deep the sphere about kFaceCentre of the given radius lies at q, across
// and down.
float sphereDepth(float2 q, float radius)
{
    float2 c = q - kFaceCentre.xy;
    return -kFaceCentre.z - sqrt(max(radius * radius - dot(c, c), 0.0));
}

// How fast the front's curvature across, one over its level line's
// radius, changes downwards, and the curvature at y down.
float frontCurvatureSlope()
{
    return (1.0 / kFrontRadiusBottom - 1.0 / kFrontRadiusTop) / (2.0 * kFrontHalf.y);
}

float frontCurvature(float y)
{
    return 1.0 / kFrontRadiusTop + frontCurvatureSlope() * (y - kFrontMiddle.y + kFrontHalf.y);
}

// How far along the ray d from the camera it meets, from in front, the
// front, or the surface `inset` behind it that follows it, each of its
// level lines an arc `inset` inside the front's. The arc is the one at the
// height where the ray met the last: the radius changes so slowly with
// height that the second is within a micrometer. Written so as not to
// subtract nearly equal numbers.
float frontHit(float3 d, float inset)
{
    float t = kCamera / -d.z;

    for (int i = 0; i < 2; i++) {
        float radius = 1.0 / frontCurvature(d.y * t);
        float o = kCamera + radius;
        float a = d.x * d.x + d.z * d.z;
        float b = o * d.z;
        float c = o * o - (radius - inset) * (radius - inset);
        t = c / (-b + sqrt(max(b * b - a * c, 0.0)));
    }

    return t;
}

// How far behind the front's middle the front lies at the point `at`,
// across and down.
float frontDepth(float2 at)
{
    float c = frontCurvature(at.y);
    return c * at.x * at.x / (1.0 + sqrt(max(1.0 - c * c * at.x * at.x, 0.0)));
}

// The front's surface normal at p, or that of the surface through p whose
// level lines are arcs about the same axes: the gradient of
// c(y) (x² + z²) + 2z, which is 0 on the front, halved.
float3 frontNormal(float3 p)
{
    float c = frontCurvature(p.y);
    return normalize(float3(c * p.x, 0.5 * frontCurvatureSlope() * (p.x * p.x + p.z * p.z), 1.0 + c * p.z));
}

// The point q of an outline of half-size `size` as arcBox takes it, for an
// outline whose top and bottom bulge by kFrontBulge at their middles,
// falling off as 1 − (x / size.x)² towards its sides: q drawn in towards
// the middle by as much.
float2 bulged(float2 q, float2 size)
{
    float x = q.x / size.x;
    float b = kFrontBulge * saturate(1.0 - x * x);
    return float2(q.x, q.y * size.y / (size.y + b));
}

// The raster's position, ±1 across and down, at the screen point s. The
// nominal raster, kRasterScale × kRasterAspect by kRasterScale half-units
// about kRasterCentre, is moved and scaled by the geometry controls
// (u.raster).
float2 screenRaster(CRT_UNIFORMS u, float2 s)
{
    float2 nominal = kRasterScale * float2(kRasterAspect, 1.0);
    return rasterOf(u, (s - kRasterCentre - u.raster.xy * nominal) / (nominal * u.raster.zw));
}

// The same for the phosphor at q, across and down: where it shows through
// the glass.
float2 phosphorRaster(CRT_UNIFORMS u, float2 q)
{
    return screenRaster(u, q / ((kCamera + sphereDepth(q, kFaceRadius) + kFaceplate) * kTan));
}

// The faceplate's outline at p's depth: the signed distance across its side
// and the side's outward normal (arcBox's, its top and bottom bulged), and
// in w how fast the distance grows towards the viewer, as the outline
// narrows.
float4 outline(float3 p)
{
    float t = saturate(-p.z / kCaseDepth);
    float2 size = mix(kFrontHalf, kRearHalf, t);
    float2 q = bulged(p.xy - mix(kFrontMiddle, kRearMiddle, t), size);
    float3 o = arcBox(q, size, mix(kFrontCorner, kRearCorner, t), kSideRadius).xyz;
    float grow = dot(abs(o.yz), kRearHalf - kFrontHalf) + dot(o.yz, kRearMiddle - kFrontMiddle);
    return float4(o, grow / kCaseDepth);
}

// The opening's outline `depth` behind the front's middle, at the point
// `at` across and down (arcBox): the wall has leaned in by then, and its
// corners have widened.
float4 openingOutline(float2 at, float depth)
{
    float corner = mix(kOpeningCornerFront, kOpeningCorner, saturate(depth / kDraftDepth));
    return arcBox(at, kOpening - kDraft * depth, corner, kOpeningSideRadius);
}

// The outline the front cuts the opening to, at the point `at` of the
// front: the lip rounds it off.
float4 lipOutline(float2 at)
{
    return openingOutline(at, frontDepth(at));
}

// Across the opening's wall at p: negative inside the opening, 0 on its
// wall, and the wall's outward normal across, in yz. In w, how fast that
// distance grows with depth, as the wall leans in: its lean, kDraft along
// the straight sides. The wall goes on kLip in front of the front's
// middle, for the lip, which rounds it off there.
float4 openingAt(float3 p)
{
    float4 o = openingOutline(p.xy, clamp(-p.z, -kLip, kDraftDepth));
    return float4(o.xyz, kDraft * o.w);
}

float opening(float3 p)
{
    return openingAt(p).x;
}

// The intersection of two solids, of signed distances a and b, whose
// surfaces' normals make an angle of cosine c, with the edge where they
// meet rounded over r: by an arc of radius r tangent to both, as a
// fillet is. The centre of the arc lies r inside both; the point is
// (w.x, w.y) times the two normals from it, and lies over the arc where
// both are positive.
float filleted(float a, float b, float c, float r)
{
    float2 v = float2(a, b) + r;
    float2 w = (v - c * v.yx) / (1.0 - c * c);
    float d = max(a, b);

    if (w.x > 0.0 && w.y > 0.0) {
        d = sqrt(w.x * w.x + w.y * w.y + 2.0 * c * w.x * w.y) - r;
    }

    return d;
}

// The cosines of the angles the front makes at p with the outline's side,
// o (outline), and with the opening's wall, w (openingAt): what the two
// rounded edges, the outer one and the lip, are filleted by. The wall
// leans, so the distance across it (w.x) is longer than the distance to
// it: z is what it is to be scaled by.
float3 edgeCosines(float3 p, float4 o, float4 w)
{
    float3 n = frontNormal(p);
    float3 side = float3(o.yz, o.w);
    float3 wall = float3(-w.yz, w.w);
    float steep = 1.0 / length(wall);
    return float3(dot(side, n) / length(side), dot(wall, n) * steep, steep);
}

// The faceplate's signed distance at p, for its outline o and opening w
// there and the edges' cosines c: its outline drawing out from the front
// towards the case, its outer edge rounded, the opening's wall, its lip,
// and the wall's end in front of the glass. It is taken as solid to the
// glass: nothing behind its front can be seen.
float faceplateOf(float3 p, float4 o, float4 w, float3 c)
{
    float radius = 1.0 / frontCurvature(p.y);
    float front = length(float2(p.x, p.z + radius)) - radius;
    float outer = filleted(o.x, front, c.x, kEdge);
    float inner = filleted(-w.x * c.z, front, c.y, kLip);
    float glass = kFaceRadius + kGlassGap - length(p - kFaceCentre);
    return max(max(outer, inner), glass);
}

float faceplate(float3 p)
{
    float4 o = outline(p);
    float4 w = openingAt(p);
    return faceplateOf(p, o, w, edgeCosines(p, o, w));
}

// The faceplate's surface normal at p, towards the viewer: the gradient of
// its distance with the edges' cosines held at p's. They change round a
// corner and not along a straight edge, so the distance's own gradient
// turns by a few degrees where the two meet, more the tighter the corner,
// which would break the edge's highlight there.
float3 faceplateNormal(float3 p)
{
    const float h = 0.01;
    const float2 k = float2(1.0, -1.0);
    float3 c = edgeCosines(p, outline(p), openingAt(p));
    float3 p0 = p + k.xyy * h;
    float3 p1 = p + k.yyx * h;
    float3 p2 = p + k.yxy * h;
    float3 p3 = p + k.xxx * h;
    return normalize(k.xyy * faceplateOf(p0, outline(p0), openingAt(p0), c) + k.yyx * faceplateOf(p1, outline(p1), openingAt(p1), c)
                   + k.yxy * faceplateOf(p2, outline(p2), openingAt(p2), c) + k.xxx * faceplateOf(p3, outline(p3), openingAt(p3), c));
}

// Where the ray d from the camera meets the faceplate, to within `close`,
// traced over the distances faceplate gives, which can be a little long
// round the opening's corners; in w, the least distance found on the way, below
// `close` for a hit. A ray that reaches the glass first, at tGlass, or
// misses gives the point where it came closest.
float4 traceFaceplate(float3 d, float tGlass, float close)
{
    float3 eye = float3(0.0, 0.0, kCamera);
    float t = (kCamera - 1.0) / -d.z;
    float best = 1e9;
    float bestT = t;

    CRT_LOOP
    for (int i = 0; i < 48 && t < tGlass; i++) {
        float f = faceplate(eye + d * t);

        if (f < best) {
            best = f;
            bestT = t;
        }

        if (f < close) {
            break;
        }

        t += 0.95 * f;
    }

    return float4(eye + d * min(bestT, tGlass), best);
}

// ---- Light on the faceplate -----------------------------------------------------
// The opening's wall faces the glass and is lit by it, and by the room's
// lamps as the front is (The light on the monitor, below).

// The light the face sends to a point of the wall at height h above the
// phosphor and `out` outside the opening's outline on the glass, over the
// point `foot` of that outline, whose outward normal is n; in millimeters.
// Both the lit phosphor and the unlit face (room light off the glass) count.
// It is for a surface square to the glass; the caller scales it for the
// surface's tilt.
//
// A point of the face at distance d from the wall and b along it lights the
// wall by d·h / (π (d² + b² + h²)²). Over b this is
// d·h / (2 (d² + h²)^{3/2}): half of the hemisphere, most of it from within a
// few h of the wall. Five taps sit at the middles of five equal shares of it,
// each spread along the wall over ±0.44 r, its quartiles there, and read from
// a phosphor mip level as wide as r, so a wall point sees a smooth average.
float3 faceLight(CRT_UNIFORMS u, CRT_TEXTURE phosphor, float2 foot, float2 n, float h, float beyond)
{
    CRT_TABLE float taps[5] = { 0.484, 1.020, 1.732, 3.180, 9.950 };
    float2 along = float2(-n.y, n.x);
    float lines = 0.5 * u.canvas.y / kUnit;    // canvas lines per millimeter
    float3 sum = 0.0;

    CRT_UNROLL
    for (int i = 0; i < 5; i++) {
        float d = taps[i] * h;
        float a = max(d - beyond, 0.0);    // into the glass
        float r = sqrt(d * d + h * h);
        float lod = log2(max(r * lines, 1.0));
        float I = 0.0;

        CRT_UNROLL
        for (int s = -1; s <= 1; s += 2) {
            float2 q = foot - n * a + along * (float(s) * 0.44 * r);
            float2 c = phosphorRaster(u, q) * 0.5 + 0.5;
            float2 v = CRT_SAMPLE(phosphor, mipClamp, c, lod).rg;
            I += 0.5 * max(v.r, u.afterglow * v.g);
        }

        float shade = mix(kRim, 1.0, smoothstep(0.0, kRimWidth, a / kUnit));
        sum += 0.1 * (u.phosphor.rgb * beamLevel(u, min(I, 1.0)) + u.background.rgb * shade);
    }

    return sum;
}

// The opening's wall at the point `at` of it, across and down, in
// millimeters. Its foot is the outline the opening has where the wall ends,
// in front of the glass (openingOutline): `foot` is the point of it the wall
// stands on there, and `normal` its outward normal. `height` is half the
// wall's depth, from the glass to the front, and `reach` half its width
// across, from its foot over the lip to the front. `lip` is how far the
// point is outside the outline the front cuts the opening to (lipOutline),
// kLip where the front begins, and `across` how far across the wall it is,
// from its foot (0) to the front (1).
struct Wall {
    float2 foot;
    float2 normal;
    float height;
    float reach;
    float lip;
    float across;
};

Wall wallAt(float2 at)
{
    float glass = sphereDepth(at, kFaceRadius + kGlassGap);
    float3 o = openingOutline(at, glass).xyz;
    float inside = max(o.x, 0.0);

    Wall wall;
    wall.lip = lipOutline(at).x;
    float outside = max(kLip - wall.lip, 0.0);
    wall.foot = at - o.yz * inside;
    wall.normal = o.yz;
    wall.height = 0.5 * (glass - frontDepth(at));
    wall.reach = 0.5 * (inside + outside);
    wall.across = inside / max(inside + outside, 1e-3);
    return wall;
}

// What the opening's wall at the point `at` of it, across and down, in
// millimeters, gives back of the face's light. The glow covers the wall
// evenly, as the face lights it from below over its whole height: it is
// taken half way up, from the wall's foot on the glass, fading by a third
// towards the front. Lit point by point at its own height and angle, it
// grows up the wall and falls away where the lip turns, a band with a dark
// stripe beyond it. The lip turns to face the viewer over its outer half,
// where the glow gives way: none of it is left at the front.
float3 wallGlow(CRT_UNIFORMS u, CRT_TEXTURE phosphor, float2 at)
{
    Wall wall = wallAt(at);
    float3 face = faceLight(u, phosphor, wall.foot, wall.normal, wall.height + kFaceplate, wall.reach);
    return kWallReflectance[u.material] * kWallGlowShare * face * (1.0 - kWallGlowFade * wall.across) * (1.0 - smoothstep(0.5 * kLip, kLip, wall.lip));
}

float2 wallPacked(float2 at)
{
    return at / kWallSpan + 0.5;
}

float2 wallUnpacked(float2 packed)
{
    return (packed - 0.5) * kWallSpan;
}

// Value noise, for the wood of the desk at night: cells 1 apart.
float cellNoise(float2 c)
{
    return fract(sin(dot(c, float2(127.1, 311.7))) * 43758.5453);
}

float valueNoise(float2 g)
{
    float2 i = floor(g);
    float2 f = g - i;
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(cellNoise(i), cellNoise(i + float2(1.0, 0.0)), f.x),
               mix(cellNoise(i + float2(0.0, 1.0)), cellNoise(i + 1.0), f.x), f.y);
}

// ---- The plastic -----------------------------------------------------------------
// Blender's hash of three integers, Bob Jenkins's lookup3 final mix.
uint blenderHash(uint3 k)
{
    uint a = 0xdeadbeefu + (3u << 2) + 13u;
    uint b = a;
    uint c = a;
    c += k.z;
    b += k.y;
    a += k.x;
    c ^= b; c -= (b << 14) | (b >> 18);
    a ^= c; a -= (c << 11) | (c >> 21);
    b ^= a; b -= (a << 25) | (a >> 7);
    c ^= b; c -= (b << 16) | (b >> 16);
    a ^= c; a -= (c << 4) | (c >> 28);
    b ^= a; b -= (a << 14) | (a >> 18);
    c ^= b; c -= (b << 24) | (b >> 8);
    return c;
}

float blenderGrad(uint hash, float3 f)
{
    uint h = hash & 15u;
    float a = h < 8u ? f.x : f.y;
    float b = h < 4u ? f.y : (h == 12u || h == 14u ? f.x : f.z);
    return ((h & 1u) != 0u ? -a : a) + ((h & 2u) != 0u ? -b : b);
}

// Blender's Perlin noise, signed, at p.
float blenderNoise(float3 p)
{
    float3 i = floor(p);
    float3 f = p - i;
    uint3 k = uint3(int3(i));
    float3 w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float n000 = blenderGrad(blenderHash(k), f);
    float n100 = blenderGrad(blenderHash(k + uint3(1, 0, 0)), f - float3(1.0, 0.0, 0.0));
    float n010 = blenderGrad(blenderHash(k + uint3(0, 1, 0)), f - float3(0.0, 1.0, 0.0));
    float n110 = blenderGrad(blenderHash(k + uint3(1, 1, 0)), f - float3(1.0, 1.0, 0.0));
    float n001 = blenderGrad(blenderHash(k + uint3(0, 0, 1)), f - float3(0.0, 0.0, 1.0));
    float n101 = blenderGrad(blenderHash(k + uint3(1, 0, 1)), f - float3(1.0, 0.0, 1.0));
    float n011 = blenderGrad(blenderHash(k + uint3(0, 1, 1)), f - float3(0.0, 1.0, 1.0));
    float n111 = blenderGrad(blenderHash(k + uint3(1, 1, 1)), f - float3(1.0, 1.0, 1.0));
    float n = mix(mix(mix(n000, n100, w.x), mix(n010, n110, w.x), w.y),
                   mix(mix(n001, n101, w.x), mix(n011, n111, w.x), w.y), w.z);
    return 0.982 * n;
}

// A corner of Blender's Perlin noise's cell: its gradient vector, and in w
// its value f from the corner.
float4 blenderCorner(uint hash, float3 f)
{
    uint h = hash & 15u;
    float3 a = h < 8u ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0);
    float3 b = h < 4u ? float3(0.0, 1.0, 0.0) : (h == 12u || h == 14u ? float3(1.0, 0.0, 0.0) : float3(0.0, 0.0, 1.0));
    float3 g = ((h & 1u) != 0u ? -a : a) + ((h & 2u) != 0u ? -b : b);
    return float4(g, dot(g, f));
}

// Blender's Perlin noise's gradient at p, and in w the noise itself
// (blenderNoise): the corners' gradients, mixed as their values are, and
// the values' differences across the cell times the slopes of the weights
// that mix them.
float4 blenderNoiseSlope(float3 p)
{
    float3 i = floor(p);
    float3 f = p - i;
    uint3 k = uint3(int3(i));
    float3 w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float3 dw = 30.0 * f * f * (f - 1.0) * (f - 1.0);
    float4 c000 = blenderCorner(blenderHash(k), f);
    float4 c100 = blenderCorner(blenderHash(k + uint3(1, 0, 0)), f - float3(1.0, 0.0, 0.0));
    float4 c010 = blenderCorner(blenderHash(k + uint3(0, 1, 0)), f - float3(0.0, 1.0, 0.0));
    float4 c110 = blenderCorner(blenderHash(k + uint3(1, 1, 0)), f - float3(1.0, 1.0, 0.0));
    float4 c001 = blenderCorner(blenderHash(k + uint3(0, 0, 1)), f - float3(0.0, 0.0, 1.0));
    float4 c101 = blenderCorner(blenderHash(k + uint3(1, 0, 1)), f - float3(1.0, 0.0, 1.0));
    float4 c011 = blenderCorner(blenderHash(k + uint3(0, 1, 1)), f - float3(0.0, 1.0, 1.0));
    float4 c111 = blenderCorner(blenderHash(k + uint3(1, 1, 1)), f - float3(1.0, 1.0, 1.0));
    float4 x00 = mix(c000, c100, w.x);
    float4 x10 = mix(c010, c110, w.x);
    float4 x01 = mix(c001, c101, w.x);
    float4 x11 = mix(c011, c111, w.x);
    float4 y0 = mix(x00, x10, w.y);
    float4 y1 = mix(x01, x11, w.y);
    float4 n = mix(y0, y1, w.z);
    float3 across = float3(mix(mix(c100.w - c000.w, c110.w - c010.w, w.y), mix(c101.w - c001.w, c111.w - c011.w, w.y), w.z),
                           mix(x10.w - x00.w, x11.w - x01.w, w.z), y1.w - y0.w);
    return 0.982 * float4(n.xyz + dw * across, n.w);
}

// Blender's Noise Texture, fBM, normalized, of a whole number of octaves
// (its Detail + 1), each `roughness` of the one before and of twice its
// frequency: its Fac, 0 to 1 about 0.5. Only the first `drawn` octaves are
// drawn, the finer ones being filtered out, as their mean is 0.
float blenderFbm(float3 p, int octaves, int drawn, float roughness)
{
    float sum = 0.0;
    float amp = 1.0;
    float total = 0.0;

    // A loop in HLSL: unrolled, each call's octaves are a copy of
    // blenderNoise, which made ps_scene a third larger. The scene is drawn
    // only when it changes.
    CRT_LOOP
    for (int i = 0; i < octaves; i++) {
        if (i < drawn) {
            sum += amp * blenderNoise(p);
        }

        total += amp;
        amp *= roughness;
        p *= 2.0;
    }

    return 0.5 * sum / total + 0.5;
}

float4 plasticAt(CRT_UNIFORMS u, float3 p, float pixel, CRT_OUT(float3) tilt)
{
    float x = p.x - kFrontMiddle.x;
    float3 o = float3(x, -p.z, kModelHeight - p.y) * 0.001;
    int fine = int(clamp(floor(log2(kStreakPeriod / pixel)) + 1.0, 0.0, 7.0));
    float wander = saturate((blenderFbm(16.0 * o, 5, 2, 0.5) - 0.35) / 0.3);
    float streak = 0.0;

    if (fine > 0) {
        streak = saturate((blenderFbm(40.0 * o * float3(1.0, 60.0, 60.0), 7, fine, 0.6) - 0.68) / 0.12);
    }

    float2 r = kRoughness[u.material];
    float rough = min(mix(r.x, r.y, wander) + streak * kStreakRoughness[u.material], 1.0);

    // The nearest corner's sink mark: a smooth step up from its middle.
    float2 from = float2(abs(x) - kSinkAt.x, p.y - (p.y < 0.5 * (kSinkAt.y + kSinkAt.z) ? kSinkAt.y : kSinkAt.z));
    float d = length(from);
    float t = saturate(d / kSinkReach);
    float2 sink = from * (kSinkDepth[u.material] * 6.0 * t * (1.0 - t) / (kSinkReach * max(d, 1e-4)));
    tilt = float3(x < 0.0 ? -sink.x : sink.x, sink.y, 0.0);

    if (kBumpRipple[u.material] > 0.0) {
        float3 q = 420.0 * o;
        float3 g = 0.0;

        // A loop in HLSL, as blenderFbm's.
        CRT_LOOP
        for (int i = 0; i < 3; i++) {
            float shown = saturate(log2(kBumpPeriod / pixel) - float(i) - 0.5);

            if (shown > 0.0) {
                g += shown * blenderNoiseSlope(q).xyz;
            }

            q *= 2.0;
        }

        tilt += kBumpRipple[u.material] * float3(g.x, -g.z, -g.y);
    }

    return float4(mix(float3(1.0, 1.0, 1.0), kStreakColour[u.material], 0.6 * streak), rough);
}

// The normal n of a surface whose bump's height has the gradient `tilt`:
// it leans against the gradient's part along the surface.
float3 bumped(float3 n, float3 tilt)
{
    return normalize(n - tilt + dot(tilt, n) * n);
}

// ---- The light on the monitor --------------------------------------------------------
// One edge's part of a polygon's form factor, for the unit vectors a and b
// to its ends from the point that sees it, whose normal is z: the angle
// between them times the z of the unit normal of their plane, over 2π.
// The angle over its sine comes from Heitz's rational fit (Real-Time
// Polygonal-Light Shading with Linearly Transformed Cosines, 2016).
float edgeShare(float3 a, float3 b)
{
    float x = dot(a, b);
    float y = abs(x);
    float v = (0.8543985 + (0.4965155 + 0.0145206 * y) * y) / (3.4175940 + (4.1616724 + y) * y);
    float t = x > 0.0 ? v : 0.5 * rsqrt(max(1.0 - x * x, 1e-7)) - v;
    return (a.x * b.y - a.y * b.x) * t;
}

// Where light from the direction r, mirrored towards `view`, falls in GGX's
// lobe of roughness alpha on a surface whose normal is n and tangents t1
// and t2: the half vector's slopes over alpha, with 1, as a unit vector.
float3 lobeAt(float3 r, float3 view, float3 t1, float3 t2, float3 n, float alpha)
{
    float3 h = r * rsqrt(dot(r, r)) + view;
    return normalize(float3(dot(h, t1), dot(h, t2), alpha * dot(h, n)));
}

// Smith's shadowing term for GGX of roughness alpha, for a direction of
// cosine c to the normal.
float smithLambda(float c, float alpha)
{
    return 0.5 * (sqrt(1.0 + alpha * alpha * (1.0 - c * c) / (c * c)) - 1.0);
}

// A panel's corner q, which is `a` in front of the surface's plane, with
// its neighbours qp and qn, ap and an in front of it: where the corner is
// behind the plane, the point where the nearer of its two edges that come
// out in front of the plane crosses it. With no such edge, qn.
float3 cutCorner(float3 q, float3 qp, float3 qn, float a, float ap, float an)
{
    float tp = ap > 0.0 ? a / (a - ap) : 2.0;
    float tn = an > 0.0 ? a / (a - an) : 1.0;
    float3 moved = tp < tn ? mix(q, qp, tp) : mix(q, qn, tn);
    return a > 0.0 ? q : moved;
}

// The light of the room's lamps (`room`, the Room setting) on a surface at
// p, in millimeters, whose normal is n, seen from the direction `view`:
// what it mirrors, with GGX's lobe of roughness alpha (the model's
// roughness squared) and the reflectance f0 facing the viewer; and in
// `lit` what a white diffuse surface there would show. Both are shares of
// the room light. `inside` is 1
// for a surface inside the opening, 0 for one on the front: inside, a
// surface that mirrors the monitor's own inside, the opening's wall and
// the glass, does not see the table or the room there.
//
// What a rough surface mirrors of a panel is the panel's light times the
// share of the lobe that the panel covers. The lobe depends on the half
// vector h between the light's direction and the view's, and in the plane
// of h's slopes against the normal GGX's distribution is
// alpha² / (π (alpha² + s²)²): the form factor of a patch of that plane
// seen from alpha above it. So the share is the form factor of the panel's
// outline taken into that plane, a sum over its edges (edgeShare), with no
// approximation of the lobe: its long tail, which gives the satin plastic
// its broad sheen far from a lamp's mirror image, is GGX's. A straight
// edge bends a little in that plane, so the large panels' edges are taken
// in two pieces. The
// rest of the reflectance, Fresnel's and the shadowing term, changes
// slowly, and is taken at the panel's middle. A panel partly behind the
// surface is cut off at the surface's plane first, keeping it four-sided:
// a corner behind the plane moves along an edge to it (cutCorner), which
// is exact unless one corner alone is behind. The diffuse light
// changes slowly too: it is the panel's taken as a point's at its middle,
// A cos cos' / (π d² + A) of its light, for its area A at the distance d,
// which stays within a few percent of its form factor's.
//
// The table is wide, and only its far edge crosses the lobe: the near one
// lies almost under the front, far out in the lobe's tail. A straight edge
// far to both sides cuts the slope plane in two, and the lobe's share
// beyond a line d from its middle is (1 − d / √(alpha² + d²)) / 2. So the
// table's share is that, for the far edge's line, found from two points of
// the edge where the mirrored ray heads. The rest of the reflectance is
// taken at the edge where the lobe's middle misses the table, and at the
// mirrored ray where the table takes the lobe in.
//
// On the front this is within about 5% of Cycles' render of the model's
// stage on the satin plastic, with the model's roughness for it, and 9%
// on the glossy brown.
float3 stageLight(uint room, float3 p, float3 n, float3 view, float alpha, float f0, float inside, CRT_OUT(float3) lit)
{
    Stage stage = kStages[room];
    float3 t1 = normalize(cross(abs(n.y) > 0.9 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0), n));
    float3 t2 = cross(n, t1);
    float nv = max(dot(n, view), 1e-3);
    float grazing = max(1.0 - sqrt(alpha), f0);
    float3 r = 2.0 * dot(n, view) * n - view;
    float open = mix(1.0, smoothstep(0.0, 0.2, r.z), inside);
    float away = 1.0 - min(nv, 1.0);
    float3 gloss = open * stage.world * (f0 + (grazing - f0) * away * away * away * away * away);
    float lambda = 1.0 + smithLambda(nv, alpha);

    lit = stage.ambient;

    // The glass under a surface inside the opening, as a flat mirror: its
    // outward normal there, and how far the surface is in front of it.
    float3 glass = p - kFaceCentre;
    float over = length(glass) - kFaceRadius;
    glass = normalize(glass);
    int count = inside > 0.5 ? 2 * stage.lamps : stage.lamps;

    CRT_LOOP
    for (int j = 0; j < count; j++) {
        int i = j < stage.lamps ? j : j - stage.lamps;
        StageLamp lamp = kLamps[room][i];
        float3 m = lamp.middle - p;
        float3 face = cross(lamp.across, lamp.up);
        bool shown = true;

        // The lamp's image in the glass, dimmed by the glass's reflectance
        // for its middle.
        if (j >= stage.lamps) {
            float before = dot(m, glass) + over;
            shown = before > 0.0;
            m -= 2.0 * before * glass;
            lamp.across -= 2.0 * dot(lamp.across, glass) * glass;
            lamp.up -= 2.0 * dot(lamp.up, glass) * glass;
            face -= 2.0 * dot(face, glass) * glass;
            float skim = 1.0 - saturate(-dot(m, glass) * rsqrt(dot(m, m)));
            lamp.light *= kGlassR0 + (1.0 - kGlassR0) * skim * skim * skim * skim * skim;
        }

        // A panel glows from one side.
        float towards = -dot(m, face);
        float3 q0 = m - lamp.across - lamp.up;
        float3 q1 = m + lamp.across - lamp.up;
        float3 q2 = m + lamp.across + lamp.up;
        float3 q3 = m - lamp.across + lamp.up;
        float4 above = float4(dot(q0, n), dot(q1, n), dot(q2, n), dot(q3, n));

        if (shown && towards > 0.0 && any(above > 0.0)) {
            // The panel in front of the surface's plane. A corner with both
            // its neighbours behind the plane too joins the next one.
            float3 c0 = cutCorner(q0, q3, q1, above.x, above.w, above.y);
            float3 c1 = cutCorner(q1, q0, q2, above.y, above.x, above.z);
            float3 c2 = cutCorner(q2, q1, q3, above.z, above.y, above.w);
            float3 c3 = cutCorner(q3, q2, q0, above.w, above.z, above.x);
            c0 = max(above.x, max(above.w, above.y)) > 0.0 ? c0 : c1;
            c1 = max(above.y, max(above.x, above.z)) > 0.0 ? c1 : c2;
            c2 = max(above.z, max(above.y, above.w)) > 0.0 ? c2 : c3;
            c3 = max(above.w, max(above.z, above.x)) > 0.0 ? c3 : c0;

            float3 s0 = lobeAt(c0, view, t1, t2, n, alpha);
            float3 s1 = lobeAt(c1, view, t1, t2, n, alpha);
            float3 s2 = lobeAt(c2, view, t1, t2, n, alpha);
            float3 s3 = lobeAt(c3, view, t1, t2, n, alpha);
            float share;

            if (i >= stage.large) {
                share = edgeShare(s0, s1) + edgeShare(s1, s2) + edgeShare(s2, s3) + edgeShare(s3, s0);
            } else {
                float3 s01 = lobeAt(c0 + c1, view, t1, t2, n, alpha);
                float3 s12 = lobeAt(c1 + c2, view, t1, t2, n, alpha);
                float3 s23 = lobeAt(c2 + c3, view, t1, t2, n, alpha);
                float3 s30 = lobeAt(c3 + c0, view, t1, t2, n, alpha);
                share = edgeShare(s0, s01) + edgeShare(s01, s1) + edgeShare(s1, s12) + edgeShare(s12, s2)
                      + edgeShare(s2, s23) + edgeShare(s23, s3) + edgeShare(s3, s30) + edgeShare(s30, s0);
            }

            float d2 = dot(m, m);
            float3 l = m * rsqrt(d2);
            float3 h = normalize(l + view);
            float nl = dot(n, l);
            float vh = saturate(dot(view, h));
            float off = 1.0 - vh;
            float fresnel = f0 + (1.0 - f0) * off * off * off * off * off;
            gloss += lamp.light * (abs(share) * fresnel * vh / (nv * max(dot(n, h), 1e-3) * (lambda + smithLambda(max(nl, 1e-3), alpha))));
            lit += lamp.light * (max(nl, 0.0) * 4.0 * towards * rsqrt(d2) / (3.14159265 * d2 + 4.0 * length(face)));
        }
    }

    // The table: the far edge's point where the mirrored ray heads, and the
    // edge's line in the slope plane through the points 50 mm to each side
    // of it.
    float2 to = float2(kStageTableAt - p.y, stage.tableEnd - p.z);
    float3 e = float3(clamp(r.x / max(length(r.yz), 1e-3), -1.0, 1.0) * length(to), to);
    float3 le = normalize(e);
    float3 he = normalize(le + view);
    float nle = dot(n, le);
    float nhe = max(dot(n, he), 1e-3);
    float3 h1 = normalize(e - float3(50.0, 0.0, 0.0)) + view;
    float3 h2 = normalize(e + float3(50.0, 0.0, 0.0)) + view;
    float2 e1 = float2(dot(h1, t1), dot(h1, t2)) / max(dot(h1, n), 1e-3);
    float2 e2 = float2(dot(h2, t1), dot(h2, t2)) / max(dot(h2, n), 1e-3);
    float de = (e1.x * e2.y - e1.y * e2.x) / max(length(e2 - e1), 1e-6);
    float tableShare = 0.5 * (1.0 + de / sqrt(alpha * alpha + de * de));
    float vhe = saturate(dot(view, he));
    float offe = 1.0 - vhe;
    float atEdge = (f0 + (1.0 - f0) * offe * offe * offe * offe * offe) * vhe / (nv * nhe * (lambda + smithLambda(max(nle, 1e-3), alpha)));
    float mirrored = (f0 + (1.0 - f0) * away * away * away * away * away) / (2.0 * lambda - 1.0);
    gloss += open * stage.table * (tableShare * mix(atEdge, mirrored, tableShare) * smoothstep(0.0, 0.2, nle));
    return gloss;
}

// The badge in the front, seen along the ray d, which meets the front at
// `atFront`, over the front's `diffuse` light and its `gloss`. `pixel` is
// the size of a drawable pixel in millimeters.
float3 badge(CRT_UNIFORMS u, CRT_TEXTURE badgeMask, float3 d, float3 atFront,
             float3 diffuse, float3 gloss, float pixel)
{
    float recess = roundedBox(atFront.xy - kBadgeMiddle, 0.5 * kBadgePlate + kBadgeClearance, kBadgeBevel + kBadgeClearance);
    float inside = 1.0 - smoothstep(-0.5 * pixel, 0.5 * pixel, recess);
    float3 front = diffuse + gloss;
    float3 result = front;

    if (inside > 0.0) {
        // The plate, from its top left corner: the aluminium, mirroring the
        // room, softly; black paint on it, where the core's bitmap says.
        float3 p = float3(0.0, 0.0, kCamera) + d * frontHit(d, kBadgeSink);
        float2 hs = 0.5 * kBadgePlate;
        float2 b = p.xy - (kBadgeMiddle - hs);
        float edge = roundedBox(b - hs, hs, kBadgeBevel);
        float plate = 1.0 - smoothstep(-0.5 * pixel, 0.5 * pixel, edge);
        float rim = smoothstep(-kBadgeBevel, 0.0, edge);
        float3 normal = frontNormal(p);
        float3 view = normalize(float3(0.0, 0.0, kCamera) - p);

        // The room's lamps, in the metal's lobe; the paint gives back its
        // share of their light. The bitmap's level is the one a pixel's
        // size on the plate gives (CRT_SAMPLE_PLATE).
        float3 lit;
        float3 metal = u.room * kMetal * stageLight(u.environment, p, normal, view, kMetalAlpha, 1.0, 0.0, lit) * (1.0 + 0.15 * rim);
        float3 paint = u.room * kPaint * lit;
        float lod = max(log2(pixel * textureSize(badgeMask).x / kBadgePlate.x), 0.0);
        float tone = CRT_SAMPLE_PLATE(badgeMask, b / kBadgePlate, lod).r;
        float3 recessFloor = kRecessShade * diffuse;
        result = mix(front, mix(recessFloor, mix(paint, metal, tone), plate), inside);
    }

    return result;
}

// The faceplate at p, where the ray d from the camera meets it, whose
// surface normal is `normal`: the front, its rounded outer edge, the badge,
// or the opening's lip and wall, lit by the room's lamps. `pixel` is a
// pixel's size in millimeters. The wall is lit by the face too, which
// changes with the picture, so the CRT pass adds that (wallGlow): `wall`
// gets the point of the wall, packed (wallPacked), and zero off the wall.
float3 faceplateLight(CRT_UNIFORMS u, CRT_TEXTURE badgeMask,
                      float3 d, float3 p, float3 normal, float pixel, CRT_OUT(float2) wall)
{
    float3 tilt;
    float4 plastic = plasticAt(u, p, pixel, tilt);
    normal = bumped(normal, tilt);
    float lip = lipOutline(p.xy).x;
    wall = 0.0;

    // The lamps' light, for the surface's own normal everywhere: the edge
    // and the lip catch them as the model's do.
    float3 lit;
    float3 gloss = u.room * stageLight(u.environment, p, normal, normalize(float3(0.0, 0.0, kCamera) - p), plastic.w * plastic.w,
                                       kPlasticF0, lip < kLip ? 1.0 : 0.0, lit);
    float3 diffuse = u.frame.rgb * plastic.rgb * lit;
    float3 result = diffuse + gloss;

    if (lip >= kLip) {
        if (outline(p).x <= -kEdge) {
            result = badge(u, badgeMask, d, p, diffuse, gloss, pixel);
        }
    } else {
        // The wall, from its foot on the glass over the lip to the front.
        // The lamps light all of it: the opening is some ten times as wide
        // as the wall is deep, so its other side stands in the way only of
        // light that comes almost along the front, and no lamp is there.
        wall = wallPacked(p.xy);
    }

    return result;
}

// ---- The room behind the monitor ---------------------------------------------
// A number from 0 to 1 that changes from pixel to pixel, for dithering.
float pixelNoise(float2 position)
{
    return fract(52.9829189 * fract(dot(position, float2(0.06711056, 0.00583715))));
}

// c dithered by half a step of the 8-bit sRGB output, so that dim gradients
// do not band: the room's, and the glass's, where the room in it and the
// unlit face meet. `position` is the pixel's.
float3 dither(float3 c, float2 position)
{
    float3 s8 = pow(abs(c), 1.0 / 2.2) + (pixelNoise(position) - 0.5) / 255.0;
    return pow(abs(s8), 2.2);
}

// A soft step from 0 to 1 as x passes 0, `w` wide: the scene's edges are
// softened a little before the blur, so that its taps do not show.
float soft(float x, float w)
{
    return smoothstep(-w, w, x);
}

// The room at p, sharp. `frontSize` and `frontMiddle` place the monitor's
// front, for its shadow.
float3 roomSharp(float2 p, float2 frontSize, float2 frontMiddle)
{
    // The lamp: light out of the shade's open ends, in cones up and down the
    // wall, and a broad pool round it.
    float2 l = p - kShadeAt;
    float top = kShadeSize.x * (1.0 - kShadeTaper);
    float up = -l.y - kShadeSize.y;
    float down = l.y - kShadeSize.y;
    float coneUp = soft(up, 0.03) * soft(top + kConeSpread * up - abs(l.x), 0.06) / (1.0 + 2.5 * up * up);
    float coneDown = soft(down, 0.03) * soft(kShadeSize.x + kConeSpread * down - abs(l.x), 0.06) / (1.0 + 2.5 * down * down);
    float2 r = l / kPoolReach;
    float pool = 1.0 + dot(r, r);
    float lamp = kCone * (coneUp + 0.8 * coneDown) + kPool / (pool * sqrt(pool));

    // The monitor stands in the lamp's way.
    float s = roundedBox(p - frontMiddle - kShadowOffset, frontSize + kShadowGrow, kFrontSeenCorner + kShadowGrow);
    lamp *= 0.2 + 0.8 * soft(s, kShadowBlur);

    float3 light = lamp * kLampColour + kAmbient * kAmbientColour;
    float stripes = 1.0 + kStripeDepth * smoothstep(-0.3, 0.3, sin(6.2831853 * p.x / kStripes));
    float3 c = kWall * stripes * light;

    // The shade, glowing through its fabric, brightest in the middle.
    float hw = kShadeSize.x * (1.0 - kShadeTaper * (0.5 - 0.5 * l.y / kShadeSize.y));
    float shade = soft(hw - abs(l.x), 0.008) * soft(kShadeSize.y - abs(l.y), 0.008);
    float across = abs(l.x) / hw;
    float3 glow = kShadeGlow * kLampColour * (1.0 - 0.5 * across * across) * float3(1.0, 0.96, 0.90);
    return mix(c, glow, shade);
}

// How long a metre looks at distance d, in half-heights.
float metre(float d)
{
    return kViewDistance / d;
}

// Where something h metres above the floor at distance d shows, y down.
float heightAt(float h, float d)
{
    return (kEyeHeight - h) * metre(d);
}

// The out-of-focus disc's radius for distance d.
float blurAt(float d)
{
    return kBlur * (1.0 / kViewMetres - 1.0 / d) / (1.0 / kViewMetres - 1.0 / 1.5);
}

// The outer wall, 3.2 m away, x right and y down, in half-heights: tall
// windows in white frames, three sashes and a transom each, with trees and
// the sky beyond, piers between them, and below the sills the wall's oil
// paint and the radiators.
float3 classWall(float2 p)
{
    float m = metre(kWallAt);
    float3 tubes = kTubesOnWall * kTubeLight;

    // The wall: whitewash above, paint below; the radiator under the window.
    float paintTop = heightAt(kPaintTop, kWallAt);
    float3 c = mix(kWhitewash, kWallPaint, soft(p.y - paintTop, 0.01)) * tubes;
    c = mix(c, c * 0.6, soft(p.y - paintTop, 0.004) * (1.0 - soft(p.y - paintTop - 0.02, 0.004)));

    // A window's middle is half a bay from a pier, and there is a pier
    // behind the monitor.
    float w = p.x - kBay * m * (floor(p.x / (kBay * m)) + 0.5);
    float reach = 0.5 * kWindow * m;
    float sill = heightAt(kSill, kWallAt);
    float below = p.y - sill;
    float radiator = soft(below - 0.12 * m, 0.01) * soft(heightAt(0.25, kWallAt) - p.y, 0.01) * soft(0.5 * m - abs(w), 0.01);
    float ribs = 0.75 + 0.25 * smoothstep(-0.4, 0.4, sin(6.2831853 * w / (0.06 * m)));
    c = mix(c, kWhitewash * 0.8 * tubes * ribs * (0.6 + 0.4 * soft(below - 0.2 * m, 0.05)), radiator);

    // The sill, a white board catching the light from above.
    float board = soft(below + 0.03 * m, 0.004) * (1.0 - soft(below, 0.004)) * soft(reach + 0.08 * m - abs(w), 0.004);
    c = mix(c, kWhitewash * kTubesFromAbove * kTubeLight, board);

    float glass = soft(reach - abs(w), 0.005) * (1.0 - soft(below + 0.03 * m, 0.004));

    if (glass > 0.0) {
        // Beyond the glass: the sky, lighter higher up, over a line of trees.
        float trees = heightAt(8.0, 30.0) - 0.20 * sin(1.7 * p.x + 1.3) - 0.10 * sin(4.3 * p.x + 0.4)
                    - 0.05 * sin(11.0 * p.x + 2.0);
        float3 sky = kSky * kDaylight * (0.9 + 0.1 * clamp(-p.y, 0.0, 1.0));
        float3 outside = mix(sky, float3(0.14, 0.17, 0.12) * kSky * kDaylight, soft(p.y - trees, 0.03));

        // The frames, lit by the tubes and the daylight round them.
        float sash = abs(abs(w) - reach / 3.0);
        float frame = max(max(1.0 - soft(sash - kMullion * m, 0.004), 1.0 - soft(abs(p.y - heightAt(kTransom, kWallAt)) - kMullion * m, 0.004)),
                          max(1.0 - soft(reach - abs(w) - 2.0 * kMullion * m, 0.004), 1.0 - soft(-below - 2.0 * kMullion * m, 0.004)));
        float3 frames = kWhitewash * (tubes + 0.4 * kDaylight);
        c = mix(c, mix(outside, frames, frame), glass);
    }

    return c;
}

// The near layer, from about 0.6 to 1.6 m away: the tables, the backs of
// the other row's monitors, and the shade round the foot of this monitor,
// whose front `frontSize` and `frontMiddle` place. `o` is the blur's tap, from the unit
// disc: the lacquer is not a mirror, and blurs what it reflects more.
float4 classNear(float2 p, float2 frontSize, float2 frontMiddle, float2 o)
{
    float3 tubes = kTubesOnWall * kTubeLight;
    float edge = heightAt(kTableHeight, kTableEnd);
    float covered = soft(p.y - edge, 0.004);
    float3 c = 0.0;

    if (covered > 0.0) {
        // The tables: wood lit from above, its grain along the rows, under
        // lacquer that reflects the wall beyond, more and more towards the
        // far edge, which the camera sees at a grazing angle (Schlick's
        // Fresnel, from 4% facing it). The point of the table at p is d
        // away; the ray from the camera reflects off it and meets the wall
        // at height h. A seam where the two rows meet.
        float drop = kEyeHeight - kTableHeight;
        float d = drop * kViewDistance / max(p.y, edge);
        float x = p.x * d / kViewDistance;
        float n = 0.7 * valueNoise(float2(0.8 * x, 12.0 * d)) + 0.3 * valueNoise(float2(2.0 * x, 40.0 * d) + 5.3);
        float3 wood = kTable * kTubesFromAbove * kTubeLight * (0.85 + 0.3 * n);
        float c0 = 1.0 - drop / sqrt(drop * drop + d * d);
        float fresnel = kLacquer * (0.04 + 0.96 * c0 * c0 * c0 * c0 * c0);
        float h = kTableHeight + drop * (kWallAt - d) / d;
        float3 top = mix(wood, classWall(float2(p.x, heightAt(h, kWallAt)) + kLacquerBlur * o), fresnel);
        float seam = heightAt(kTableHeight, 1.0);
        top *= 1.0 - 0.5 * (1.0 - soft(abs(p.y - seam) - 0.006, 0.004));

        // Shade round this monitor's foot, the light from above kept off by it.
        float s = roundedBox(p - frontMiddle, frontSize, kFrontSeenCorner);
        top *= 1.0 - 0.45 * exp(-max(s, 0.0) / 0.18) * soft(p.y - 0.9, 0.2);
        c = top;
    }

    // The other row's disk units, from behind: light gray metal boxes,
    // wider than the monitors on them.
    float du = kMonitorsAt - 0.05;
    float m = metre(du);
    float side = p.x < 0.0 ? -1.0 : 1.0;
    float2 k = float2(p.x - side * kStation * m, p.y - heightAt(kTableHeight + 0.5 * kDiskUnit, du));
    float diskUnit = 1.0 - soft(roundedBox(k, float2(0.21, 0.5 * kDiskUnit) * m, 0.005 * m), 0.005);
    c = mix(c, kDiskUnitGray * tubes * (1.1 - 0.2 * k.y / (0.5 * kDiskUnit * m)), diskUnit);
    covered = max(covered, diskUnit);

    // The other row's monitors beside the one opposite, on their disk units,
    // from behind: the back of the case, its vents in rows, lighter towards
    // the top.
    m = metre(kMonitorsAt);
    float2 b = float2(p.x - side * kStation * m, p.y - heightAt(kTableHeight + kDiskUnit + kCaseHalf.y, kMonitorsAt));
    float hood = roundedBox(b, kCaseHalf * m, 0.04 * m);
    float vents = 1.0 - 0.35 * smoothstep(-0.3, 0.3, sin(6.2831853 * b.y / (0.02 * m))) * soft(0.1 * m - abs(b.x), 0.01) * soft(0.08 * m - abs(b.y + 0.02 * m), 0.01);
    float3 mc = kCasePlastic * tubes * vents * (1.3 - 0.6 * clamp(b.y / (kCaseHalf.y * m), -1.0, 1.0) * 0.5);
    float case_ = 1.0 - soft(hood, 0.005);
    c = mix(c, mc, case_);
    covered = max(covered, case_);

    return float4(c, covered);
}

// The classroom at p, out of focus: each layer blurred by its own disc,
// the near one over the wall.
float3 classroom(float2 p, float2 frontSize, float2 frontMiddle)
{
    float3 far = 0.0;
    float4 near = 0.0;
    float rFar = blurAt(kWallAt);
    float edge = heightAt(kTableHeight, kTableEnd);
    float table = (kEyeHeight - kTableHeight) * kViewDistance / max(p.y, edge);
    float rNear = mix(blurAt(kMonitorsAt), blurAt(table), smoothstep(edge - 0.1, edge + 0.1, p.y));

    CRT_LOOP
    for (int i = 0; i < kBlurTaps; i++) {
        float t = (float(i) + 0.5) / float(kBlurTaps);
        float a = float(i) * 2.3999632;
        float2 o = sqrt(t) * float2(cos(a), sin(a));
        far += classWall(p + rFar * o);
        float4 n = classNear(p + rNear * o, frontSize, frontMiddle, o);
        near += float4(n.rgb * n.a, n.a);
    }

    far /= float(kBlurTaps);
    near /= float(kBlurTaps);
    return far * (1.0 - near.a) + near.rgb;
}

// ---- At home at night ------------------------------------------------------------
// The lamp's light on a surface at `at` (across, height and distance from
// the camera, in metres) whose normal is n, in the same terms, in room
// light.
float3 nightLampOn(float3 at, float3 n)
{
    float3 l = kNightLamp - at;
    float d = length(l);
    l /= d;
    float3 axis = normalize(kNightLampAxis);
    float shade = smoothstep(cos(kShadeCutoff), cos(kShadeCutoff - 0.25), dot(-l, axis));
    return kNightLampPower * kIncandescent * shade * max(dot(n, l), 0.0) / (d * d);
}

// The curtain at p (half-heights from the middle of the glass, y down),
// sharp.
float3 nightCurtain(float2 p)
{
    float m = metre(kCurtainAt);
    float x = p.x / m;
    float h = kEyeHeight - p.y / m;

    // The folds: their pitch wanders a little, and each turns its face
    // left and right across it.
    float phase = 6.2831853 * x / kFoldPitch + 1.6 * valueNoise(float2(x / 0.5, 0.3));
    float3 n = normalize(float3(0.75 * sin(phase), 0.0, -1.0));
    float3 lamp = nightLampOn(float3(x, h, kCurtainAt), n);
    float hollow = 0.75 + 0.25 * cos(phase);
    return kCurtain * (kNightBounce * kIncandescent * hollow + lamp);
}

// The desk at p, and how much of p it covers: varnished wood lit by the
// lamp's pool, from its far edge, against the curtain, to the camera.
float4 nightDesk(float2 p)
{
    float drop = kEyeHeight - kTableHeight;
    float edge = heightAt(kTableHeight, kDeskFront + kNightDesk);
    float covered = soft(p.y - edge, 0.004);
    float4 result = 0.0;

    if (covered > 0.0) {
        float d = drop * kViewDistance / max(p.y, edge);
        float x = p.x * d / kViewDistance;
        float grain = 0.85 + 0.3 * valueNoise(float2(0.8 * x, 14.0 * d));
        float3 lamp = nightLampOn(float3(x, kTableHeight, d), float3(0.0, 1.0, 0.0));
        result = float4(kNightDeskWood * grain * (kNightBounce * kIncandescent + lamp), covered);
    }

    return result;
}

// At home at night at p, out of focus: the curtain blurred by its disc, the
// desk by its own, which grows towards the curtain.
float3 nightRoom(float2 p)
{
    float3 far = 0.0;
    float4 near = 0.0;
    float rFar = blurAt(kCurtainAt);
    float edge = heightAt(kTableHeight, kDeskFront + kNightDesk);
    float rNear = blurAt((kEyeHeight - kTableHeight) * kViewDistance / max(p.y, edge));

    CRT_LOOP
    for (int i = 0; i < kBlurTaps; i++) {
        float t = (float(i) + 0.5) / float(kBlurTaps);
        float a = float(i) * 2.3999632;
        float2 o = sqrt(t) * float2(cos(a), sin(a));
        far += nightCurtain(p + rFar * o);
        float4 n = nightDesk(p + rNear * o);
        near += float4(n.rgb * n.a, n.a);
    }

    far /= float(kBlurTaps);
    near /= float(kBlurTaps);
    return far * (1.0 - near.a) + near.rgb;
}

// At home by day at p, out of focus: the lens's disc, in taps on a spiral.
float3 homeRoom(float2 p)
{
    float3 sum = 0.0;

    CRT_LOOP
    for (int i = 0; i < kBlurTaps; i++) {
        float t = (float(i) + 0.5) / float(kBlurTaps);
        float a = float(i) * 2.3999632;
        sum += roomSharp(p + kBlur * sqrt(t) * float2(cos(a), sin(a)), kFrontSeenHalf, kFrontSeenMiddle);
    }

    return sum / float(kBlurTaps);
}

// The room is the same for every view of it but for the room light, so it
// is drawn once, at a room light of 1, into a texture that the scene's pass
// scales: kRoomTexelsPerUnit texels to a half-height, centred on the middle
// of the glass (CRTShared.h), and again when the Room setting changes.
// Blurring it for a 3456 × 2234 drawable took 5 ms on an M-series GPU.
float4 roomPass(CRT_UNIFORMS u, float2 position)
{
    float2 p = (position - 0.5 * float2(kRoomTextureWidth, kRoomTextureHeight)) / float(kRoomTexelsPerUnit);
    float3 c;

    if (u.environment == kRoomSchool) {
        c = classroom(p, kFrontSeenHalf, kFrontSeenMiddle);
    } else if (u.environment == kRoomNight) {
        c = nightRoom(p);
    } else {
        c = homeRoom(p);
    }

    return float4(c, 1.0);
}

// The room at p, at the room light, from fsh_room's texture. `position` is
// the pixel's, for dithering.
float3 roomBehind(CRT_UNIFORMS u, CRT_TEXTURE room, float2 p, float2 position)
{
    float2 uv = p * float(kRoomTexelsPerUnit) / float2(kRoomTextureWidth, kRoomTextureHeight) + 0.5;
    return dither(u.room * CRT_SAMPLE(room, edgeClamp, uv, 0.0).rgb, position);
}

// The monitor outside the glass, along the ray d from the camera through the
// screen point s: the faceplate where the ray meets it, before the glass at
// tGlass, else the room behind the monitor. `pixel` is a pixel's size in
// screen units. `wall` gets the point of the opening's wall the ray meets,
// packed, or zero (faceplateLight).
//
// The ray meets the front where the shader can work it out (frontHit);
// only the lip, the wall and the outer edge are traced. A ray that
// meets the front outside the outline misses the faceplate: deeper, the ray
// spreads out faster than the outline draws out. The outer edge's
// silhouette is drawn where the ray passes it: a ray that misses passes the
// faceplate at the distance the trace found closest, and one that meets the
// edge, of radius kEdge, at a normal of cosine c to it, passes
// kEdge (1 − √(1 − c²)) inside where it would have just touched it.
float3 monitor(CRT_UNIFORMS u, CRT_TEXTURE roomTexture, CRT_TEXTURE badgeMask,
               float2 s, float3 d, float tGlass, float pixel, float2 position, CRT_OUT(float2) wall)
{
    float3 room = roomBehind(u, roomTexture, s, position);
    float3 result = room;
    wall = 0.0;
    float mm = pixel * kTan * kCamera;
    float3 p = float3(0.0, 0.0, kCamera) + d * frontHit(d, 0.0);
    float outer = outline(p).x;

    if (outer <= mm) {
        // The lip reaches less than kLip over the front: the wall leans, and
        // meets the front at more than a right angle.
        float3 normal = frontNormal(p);
        float cover = 1.0;

        if (outer > -kEdge - mm || opening(p) < kLip + mm) {
            float4 hit = traceFaceplate(d, tGlass, 0.2 * mm);
            p = hit.xyz;
            normal = faceplateNormal(p);

            if (outer > -kEdge - mm) {
                float c = dot(normal, d);
                float passes = hit.w < 0.2 * mm ? -kEdge * (1.0 - sqrt(saturate(1.0 - c * c))) : hit.w;
                cover = 1.0 - smoothstep(-0.5 * mm, 0.5 * mm, passes);
            }
        }

        // The wall is well inside the outer edge: where it shows, the
        // faceplate covers the pixel.
        if (cover > 0.0) {
            result = mix(room, faceplateLight(u, badgeMask, d, p, normal, mm, wall), cover);
        }
    }

    return result;
}

// ---- The glass ---------------------------------------------------------------
// How much of a strip that reaches `reach` to each side of its middle, x
// from it, shows when its edges are softened over `blur`: less than all of
// it if the strip is narrower than the blur.
float strip(float x, float reach, float blur)
{
    return soft(x + reach, blur) - soft(x - reach, blur);
}

// The glass seen at the screen point s, in millimeters.
float3 glassAt(float2 s)
{
    float3 d = viewRay(s);
    return float3(0.0, 0.0, kCamera) + d * sphereHit(d, kFaceRadius);
}

// The ray the glass seen at s mirrors towards the viewer, and how much of the
// light along it the glass gives back, in w.
float4 glassRay(float2 s)
{
    float3 d = viewRay(s);
    float3 normal = normalize(float3(0.0, 0.0, kCamera) + d * sphereHit(d, kFaceRadius) - kFaceCentre);
    float3 r = d - 2.0 * dot(d, normal) * normal;
    float c = 1.0 - saturate(dot(-d, normal));
    return float4(r, kGlassR0 + (1.0 - kGlassR0) * c * c * c * c * c);
}

// The room's lamps along the ray r from `at`, in millimeters, as a mirror
// shows them: each one's light where the ray meets its panel from the
// side that glows, its edges softened over kGlassSpread.
float3 stageInGlass(uint room, float3 at, float3 r)
{
    float3 sum = 0.0;

    CRT_LOOP
    for (int i = 0; i < kStages[room].lamps; i++) {
        StageLamp lamp = kLamps[room][i];
        float3 n = normalize(cross(lamp.across, lamp.up));
        float towards = dot(r, n);

        if (towards < -1e-3) {
            float t = dot(lamp.middle - at, n) / towards;
            float3 hit = at + r * t - lamp.middle;
            float blur = kGlassSpread * t / max(-towards, 0.2);
            float a = length(lamp.across);
            float b = length(lamp.up);
            float2 on = float2(dot(hit, lamp.across) / a, dot(hit, lamp.up) / b);
            bool window = room != kRoomSchool && i == 0;
            float frame = window ? kWindowFrame : 0.0;
            float shown = soft(a - frame - abs(on.x), blur) * soft(b - frame - abs(on.y), blur) * step(0.0, t);

            // The window's panes meet a third of the way from the casement's
            // side, which is the panel's left: their two frames there, and
            // the casement's lever beside them.
            if (window) {
                float meet = on.x + a / 3.0;
                float lever = strip(meet + frame + 0.5 * kWindowLever.x, 0.5 * kWindowLever.x, blur)
                            * strip(on.y, 0.5 * kWindowLever.y, blur);
                shown *= soft(abs(meet) - frame, blur) * (1.0 - lever);
            }

            sum += lamp.light * shown * kLampInGlass[room][i];
        }
    }

    return sum;
}

// What the glass seen at the screen point p gives back of the room behind
// the viewer.
float3 glassReflection(CRT_UNIFORMS u, float2 p)
{
    float4 ray = glassRay(p);
    float3 r = ray.xyz;
    float3 at = glassAt(p);
    float3 env = kStageInGlass * stageInGlass(u.environment, at, r);

    // The opening's wall leans in from the front to the glass. The ray rises
    // from inside the opening; it meets the wall if it is outside it where
    // the wall meets the lip, kLip behind the front: the ray is straight,
    // and the wall only widens towards the front, so it cannot have crossed
    // it and come back. Measured along the ray, this follows the rounded
    // corners.
    float z = -frontDepth(at.xy) - kLip;
    float wall = smoothstep(-0.9, 0.9, opening(at + r * ((z - at.z) / max(r.z, 1e-3))));
    return ray.w * mix(u.room * env, u.frame.rgb, wall);
}

// ---- The scene ---------------------------------------------------------------
// The room, the faceplate and what the glass mirrors do not change with the
// picture, so they are drawn once, into two textures the size of the
// drawable, and again when the view or a setting they depend on changes
// (core/src/crt.rs, scene_changed); the CRT pass adds the picture to them.
// Drawn in every frame, they took 5 ms of the 7 ms an M1 Max took for a
// 2276 × 1744 frame at Whole Monitor, 6.5 of 8 with the glossy plastic.
//
// `still` is the light that stays, linear, in 16-bit floats: outside the
// glass the monitor and the room, on the glass the unlit face and what it
// mirrors, mixed at the glass's edge; its alpha is the glass's share of the
// pixel, which is what the pixel shows of the picture, the rest being what
// it shows of the wall's glow. `wall` is for the opening's wall, which the
// picture lights: the point of the wall the pixel shows, packed
// (wallPacked) into two 16-bit numbers, a step of 6 µm, so that the glow
// the CRT pass works out from it (wallGlow) is the one the point has; zero
// off the wall.
struct Scene {
    float4 still CRT_TARGET(0);
    float4 wall CRT_TARGET(1);
};

Scene scenePass(CRT_UNIFORMS u, CRT_TEXTURE room, CRT_TEXTURE badgeMask, float2 position)
{
    // The screen point: the view is the glass's apparent outline's bounds,
    // ±1 down and ±its aspect across.
    float2 uv = (position - u.view.xy) / u.view.zw;
    float2 extent = float2(u.view.z / u.view.w, 1.0);
    float2 s = (uv * 2.0 - 1.0) * extent;

    // The glass shows where the ray passes the opening's wall: where it
    // meets the surface the wall's end follows, kGlassGap in front of the
    // glass, it is inside the opening. It cannot have met the wall before:
    // going in, the opening narrows and the ray spreads out. `edge` is how
    // far outside it is there, in screen units: negative where the glass
    // shows.
    float3 d = viewRay(s);
    float tGlass = sphereHit(d, kFaceRadius + kGlassGap);
    float3 end = float3(0.0, 0.0, kCamera) + d * tGlass;
    float edge = opening(end) / ((kCamera - end.z) * kTan);
    float pixel = 2.0 / u.view.w;
    float mask = 1.0 - smoothstep(-pixel, pixel, edge);
    float3 frame = 0.0;
    float2 wall = 0.0;
    float3 glass = 0.0;

    // Outside the glass: the faceplate and the room, or with Tube Only,
    // black.
    if (mask < 1.0 && u.glassOnly == 0) {
        frame = monitor(u, room, badgeMask, s, d, tGlass, pixel, position, wall);
    }

    if (mask > 0.0) {
        // The unlit face: room light off the glass, fading towards the bezel.
        glass = u.background.rgb * mix(kRim, 1.0, smoothstep(0.0, kRimWidth, -edge));

        if (u.glassReflections != 0) {
            glass += glassReflection(u, s);
        }
    }

    Scene scene;
    scene.still = float4(mix(frame, glass, mask), mask);
    scene.wall = float4(wall, 0.0, 0.0);
    return scene;
}

// ---- The picture ---------------------------------------------------------------
// The CRT pass: the scene's light, with the face's glow on the opening's
// wall and the picture on the glass.
float4 crtPass(CRT_UNIFORMS u, CRT_TEXTURE phosphor, CRT_TEXTURE still, CRT_TEXTURE walls, float2 position)
{
    int2 at = int2(position);
    float4 scene = CRT_LOAD(still, at);
    float2 wall = CRT_LOAD(walls, at).xy;
    float3 rgb = scene.rgb;
    float mask = scene.a;

    if (wall.x > 0.0) {
        rgb += (1.0 - mask) * wallGlow(u, phosphor, wallUnpacked(wall));
    }

    float4 result = float4(rgb, 1.0);

    if (mask > 0.0) {
        // The screen point, as the scene has it, and the raster's position
        // there, barrel-distorted (screenRaster).
        float2 uv = (position - u.view.xy) / u.view.zw;
        float2 extent = float2(u.view.z / u.view.w, 1.0);
        float2 cc = screenRaster(u, (uv * 2.0 - 1.0) * extent);
        float2 c = (cc * 0.5 + 0.5) * u.canvas;     // raster canvas position

        // Vertical beam profile: Gaussian per raster line, widened by
        // brightness. Below ~3 drawable pixels per line the profile is
        // blended towards a flat field, so small windows do not alias.
        float linesPx = u.view.w / u.canvas.y;
        float base = floor(c.y - 0.5);
        float lit = 0.0;
        float flatField = 0.0;

        CRT_UNROLL
        for (int i = 0; i < 2; i++) {
            float row = base + i;
            float I = beamLevel(u, lineIntensity(u, phosphor, c.x, row, u.afterglow, 0.3, 0.5 * u.bloom * u.phosphor.w));
            float d = c.y - (row + 0.5);
            float sigma = u.scanline * (1.0 + u.bloom * I);
            lit += I * exp(-d * d / (2.0 * sigma * sigma));
            flatField += I * max(0.0, 1.0 - abs(d));
        }

        float scan = smoothstep(2.0, 4.0, linesPx);
        float norm = 1.0 / (u.scanline * 2.5066);   // flat field ≈ 1 after the profile
        float beam = mix(flatField, lit * norm, scan);

        // Halo: the beam spot's faint skirt round its core, a blur of the
        // phosphor over about a pixel and a line (binomial weights,
        // bilinear taps).
        float halo = 0.0;
        CRT_TABLE float hw[3] = { 1.0, 2.0, 1.0 };

        CRT_UNROLL
        for (int y = -1; y <= 1; y++) {
            CRT_UNROLL
            for (int x = -1; x <= 1; x++) {
                float w = hw[x + 1] * hw[y + 1];
                halo += w * phosphorAt(u, phosphor, c + float2(x, y), u.afterglow);
            }
        }

        beam += u.glow * beamLevel(u, halo / 16.0);

        // Halation: two rings of taps round the point, kHalationNear and
        // kHalationFar out on the phosphor, the second turned by half a tap.
        float2 perMm = 1.0 / (2.0 * kRasterScale * kUnit * float2(kRasterAspect, 1.0));    // canvas uv per millimeter
        float linesPerMm = perMm.y * u.canvas.y;
        float wide = 0.0;

        CRT_UNROLL
        for (int ring = 0; ring < 2; ring++) {
            float radius = ring == 0 ? kHalationNear : kHalationFar;
            float lod = log2(6.2831853 * radius / float(kHalationTaps) * linesPerMm);

            CRT_UNROLL
            for (int t = 0; t < int(kHalationTaps); t++) {
                float angle = 6.2831853 * (float(t) + 0.5 * float(ring)) / float(kHalationTaps);
                float2 v = CRT_SAMPLE(phosphor, mipClamp, c / u.canvas + radius * perMm * float2(cos(angle), sin(angle)), lod).rg;
                wide += max(v.r, u.afterglow * v.g) / float(2 * kHalationTaps);
            }
        }

        beam = phosphorLight(beam + u.glow * kHalation * beamLevel(u, wide));

        float vignette = 1.0 - u.vignette * dot(cc, cc) * 0.5;
        rgb += mask * u.phosphor.rgb * beam * vignette;
        result = float4(dither(rgb, position), 1.0);
    }

    return result;
}

// ---- Mipmaps -------------------------------------------------------------------
// The phosphor's mipmaps, for the light on the bezel's wall and the
// halation: each level is drawn from the one above it. A texel is the average of the box it stands
// for in the level above, in the texture's coordinates: 2 × 2 texels where
// that level's size is even, a little over 2 where it is odd, each texel
// weighted by how much of it the box covers. So every level keeps the light
// of the one above, in the same place. The canvas's sizes are odd at most
// levels, and generateMipmaps does neither there: a bar moving down the face
// lit the wall in jumps.
float2 downsamplePass(CRT_TEXTURE above, float2 position)
{
    float2 size = textureSize(above);
    float2 ratio = size / max(floor(size * 0.5), 1.0);
    float2 lo = floor(position) * ratio;
    float2 hi = lo + ratio;
    float2 sum = 0.0;

    // The box is at most 3 texels long, so it touches at most 4 of them.
    for (int j = 0; j < 4; j++) {
        float y = floor(lo.y) + float(j);
        float wy = max(min(hi.y, y + 1.0) - max(lo.y, y), 0.0);

        for (int i = 0; i < 4; i++) {
            float x = floor(lo.x) + float(i);
            float wx = max(min(hi.x, x + 1.0) - max(lo.x, x), 0.0);

            if (wx * wy > 0.0) {
                sum += wx * wy * CRT_LOAD(above, min(int2(x, y), int2(size) - 1)).rg;
            }
        }
    }

    return sum / (ratio.x * ratio.y);
}

// ---- CRT effects off ----------------------------------------------------------
// Sharp-bilinear scaling of the beam canvas: crisp pixels without the uneven
// widths of nearest-neighbour at non-integer scales.
float4 flatPass(CRT_UNIFORMS u, CRT_TEXTURE beam, float2 position)
{
    float2 uv = (position - u.view.xy) / u.view.zw;
    float4 result = float4(0.0, 0.0, 0.0, 1.0);

    if (all(uv >= 0.0) && all(uv < 1.0)) {
        // The view shows what the glass does, the raster's middle 54 µs and
        // 306 lines (kRasterAspect, kRasterScale), as the CRT pass draws it.
        float2 span = u.canvas * float2(u.view.z / (u.view.w * kRasterAspect), 1.0) / kRasterScale;
        float2 texel = (uv - 0.5) * span + 0.5 * u.canvas;
        // Whole pixels per texel at the View sizes, where the division is a
        // hair under a whole number in floating point.
        float2 scale = max(floor(u.view.zw / span + 0.001), 1.0);
        float2 centre = fract(texel) - 0.5;
        float2 range = 0.5 - 0.5 / scale;
        float2 f = (centre - clamp(centre, -range, range)) * scale + 0.5;
        float I = beamLevel(u, CRT_SAMPLE(beam, linearClamp, (floor(texel) + f) / u.canvas, 0.0).r);
        result = float4(u.phosphor.rgb * I, 1.0);
    }

    return result;
}

#endif
