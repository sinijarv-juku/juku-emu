#!/usr/bin/env python3
"""Work out the monitor's derived sizes from its model.

    monitor_geometry.py

The CRT passes draw the МС6105's front and tube after a CAD model of the
DEC VR201's, which the МС6105 copies (DD §5.6, §8): the faceplate, its
recess round the glass and the front part of the tube, in millimeters. The
shaders hold the model's own dimensions; this prints what follows from them
for a camera 650 mm in front of the faceplate, a viewer's at a desk, level
with the middle of the opening, as the model's reference render has it
(from 490 mm): the screen's unit, the
glass's outline as seen, the front's, the badge's place and the Zoom
setting's margins. Copy them into frontends/shared/CRTShared.h, which the
shaders and the front-ends share, after changing a dimension.

Coordinates are the shaders': millimeters, x right, y down and z towards the
viewer, from the front of the faceplate on the camera's axis. The screen's
unit is the glass's apparent half-height: a point at (x, y, z) shows at
(x, y) / ((camera - z) tan), tan being kTan below. The faceplate's distance
functions are the shaders' (faceplate, arcBox, bulged, filleted), ported.
"""
import math

# ---- The model (DEC_VR201_model_v3.py, the CAD source of the faceplate) ----
# Where the МС6105 differs, its dimensions are those its photos show (DD
# §5.6): the front's curve, flatter at the bottom than the model's
# cylinder; the outline's height, its top and bottom edges' bulge, its
# sides' bow, its corners' radii (the model has 14 and 16 mm) and its
# straight sides as it draws out (the model's widen by 3 mm); its place,
# 0.6 mm left of the opening's middle; the opening, 1 mm less tall than
# the model's 185, with corners that widen down its wall (the model's
# shrink from 16 mm); the wall, which leans in from the front (the model's
# is straight for 14 mm); the edges' fillets; and the badge's place. The
# opening's size is given level with the front's middle: the front,
# curving back, cuts it at its sides where it has leaned in to about the
# model's width, 245 mm.
CAMERA = 650.0             # camera to the front, on the axis
CAMERA_Y = 5.0             # the camera's height in the model, the opening's middle
FRONT_X = -0.6             # the outline's and the badge's middle across, from the opening's
# The front: each level line across it an arc, of radius FRONT_R_TOP at the
# outline's top edge and FRONT_R_BOTTOM at its bottom one, its curvature
# changing evenly in between.
FRONT_R_TOP, FRONT_R_BOTTOM = 720.0, 1000.0
FRONT_TOP, FRONT_BOTTOM, FRONT_HALF_W, FRONT_CORNER = 118.0, -117.0, 143.5, 11.0
REAR_TOP, REAR_BOTTOM, REAR_HALF_W, REAR_CORNER = 122.0, -122.0, 143.5, 13.0
BULGE = 1.0                # the outline's top and bottom bulge, as 1 - (x / half width)^2
CASE_DEPTH = 46.0          # the front, on the axis, to the seam with the case
SIDE_R = 1800.0            # the outline's sides bow out as arcs of this radius
EDGE = 2.0                 # the outer edge's fillet: the МС6105's, the model's is 5 mm
OPENING_TOP, OPENING_BOTTOM, OPENING_HALF_W = 97.0, -87.0, 125.1
OPENING_CORNER_FRONT, OPENING_CORNER = 8.0, 13.0   # in the front, and DRAFT_DEPTH back
OPENING_SIDE_R = 1100.0
DRAFT, DRAFT_DEPTH = 5.0 / 20.0, 30.0   # the opening's wall leans in, 5 mm over 20 of depth
LIP = 2.0                  # the opening's edge's fillet: the МС6105's, the model's is 3 mm
TUBE_Y = 3.0               # the tube's axis, in the model's heights
FACE_DEPTH = 11.0          # the glass's front, on the axis
FACE_R = 700.0
GLASS_GAP = 1.0            # between the glass and the recess's back edge
BADGE_LEFT, BADGE_Y = -111.85, -101.5   # the badge's recess: its left edge, x right, and its middle
BADGE_DEPTH = 2.0

# The Электроника plate: core/src/badge.rs's SIZE, in half-heights of the
# glass, taken as 89.5 mm.
BADGE_HH = (0.69, 0.134)
BADGE_CLEARANCE = 0.5      # the recess round the plate


def model_y(y):
    """The model's height y as the shaders' y, down from the camera's axis."""
    return CAMERA_Y - y


FRONT_MIDDLE = model_y(0.5 * (FRONT_TOP + FRONT_BOTTOM))
FRONT_HALF = (FRONT_HALF_W, 0.5 * (FRONT_TOP - FRONT_BOTTOM))
REAR_MIDDLE = model_y(0.5 * (REAR_TOP + REAR_BOTTOM))
REAR_HALF = (REAR_HALF_W, 0.5 * (REAR_TOP - REAR_BOTTOM))
OPENING_MIDDLE = model_y(0.5 * (OPENING_TOP + OPENING_BOTTOM))
OPENING = (OPENING_HALF_W, 0.5 * (OPENING_TOP - OPENING_BOTTOM))
FACE_CENTRE = (0.0, model_y(TUBE_Y), -(FACE_DEPTH + FACE_R))
CURVATURE_TOP = 1.0 / FRONT_R_TOP
CURVATURE_SLOPE = (1.0 / FRONT_R_BOTTOM - 1.0 / FRONT_R_TOP) / (FRONT_TOP - FRONT_BOTTOM)


def mix(a, b, t):
    return a + (b - a) * t


def clamp(x, lo, hi):
    return max(lo, min(hi, x))


def arc_box(px, py, hx, hy, r, bow):
    """Signed distance to an outline of half-size (hx, hy) whose sides are
    arcs of radius bow and whose corners round over r, its outward normal,
    and how fast the distance grows as the outline shrinks, its corners
    keeping their radius."""
    qx, qy = abs(px), abs(py)
    sx = -1.0 if px < 0 else 1.0
    sy = -1.0 if py < 0 else 1.0
    h = hy - r
    cx = hx - bow
    rr = bow - r
    run = math.sqrt(rr * rr - h * h)
    kx = cx + run
    if qx > kx and qy * (kx - cx) > h * (qx - cx):
        dx, dy = qx - kx, qy - h
        ln = math.hypot(dx, dy)
        return ln - r, sx * dx / ln, sy * dy / ln, (dx * (1.0 - h / run) + dy) / ln
    top = qy - h
    ln = math.hypot(qx - cx, qy)
    side = ln - rr
    if top > side:
        return top - r, 0.0, sy, 1.0
    return side - r, sx * (qx - cx) / ln, sy * qy / ln, (qx - cx) / ln


def curvature(y):
    """The front's curvature across at y."""
    return CURVATURE_TOP + CURVATURE_SLOPE * (y - (FRONT_MIDDLE - FRONT_HALF[1]))


def front(x, y, z):
    r = 1.0 / curvature(y)
    return math.hypot(x, z + r) - r


def front_depth(x, y):
    """How far behind the front's middle the front lies at (x, y)."""
    c = curvature(y)
    return c * x * x / (1.0 + math.sqrt(1.0 - c * c * x * x))


def front_normal(x, y, z):
    c = curvature(y)
    n = (c * x, 0.5 * CURVATURE_SLOPE * (x * x + z * z), 1.0 + c * z)
    ln = math.sqrt(sum(v * v for v in n))
    return tuple(v / ln for v in n)


def bulged(qx, qy, hx, hy):
    """The point (qx, qy) of an outline of half-size (hx, hy) as arc_box takes
    it, for an outline whose top and bottom bulge by BULGE."""
    b = BULGE * clamp(1.0 - (qx / hx) ** 2, 0.0, 1.0)
    return qx, qy * hy / (hy + b)


def filleted(a, b, c, r):
    vx, vy = a + r, b + r
    s = 1.0 - c * c
    wx, wy = (vx - c * vy) / s, (vy - c * vx) / s
    if wx > 0.0 and wy > 0.0:
        return math.sqrt(wx * wx + wy * wy + 2.0 * c * wx * wy) - r
    return max(a, b)


def outline(x, y, z):
    t = clamp(-z / CASE_DEPTH, 0.0, 1.0)
    hx, hy = mix(FRONT_HALF[0], REAR_HALF[0], t), mix(FRONT_HALF[1], REAR_HALF[1], t)
    return arc_box(*bulged(x - FRONT_X, y - mix(FRONT_MIDDLE, REAR_MIDDLE, t), hx, hy), hx, hy,
                   mix(FRONT_CORNER, REAR_CORNER, t), SIDE_R)


def opening(x, y, z):
    """Across the opening's wall: the distance, the wall's outward normal
    across, and how fast the distance grows with depth, as the opening
    narrows."""
    depth = clamp(-z, -LIP, DRAFT_DEPTH)
    inset = DRAFT * depth
    corner = mix(OPENING_CORNER_FRONT, OPENING_CORNER, clamp(depth / DRAFT_DEPTH, 0.0, 1.0))
    w, wx, wy, rate = arc_box(x, y - OPENING_MIDDLE, OPENING[0] - inset, OPENING[1] - inset, corner, OPENING_SIDE_R)
    return w, wx, wy, DRAFT * rate


def faceplate(x, y, z):
    o, ox, oy, _ = outline(x, y, z)
    rate = abs(ox) * (REAR_HALF[0] - FRONT_HALF[0]) + abs(oy) * (REAR_HALF[1] - FRONT_HALF[1]) \
        + oy * (REAR_MIDDLE - FRONT_MIDDLE)
    wz = rate / CASE_DEPTH
    wl = math.sqrt(ox * ox + oy * oy + wz * wz)
    nx, ny, nz = front_normal(x, y, z)
    f = front(x, y, z)
    outer = filleted(o, f, (ox * nx + oy * ny + wz * nz) / wl, EDGE)
    w, wx, wy, lean = opening(x, y, z)
    steep = math.sqrt(wx * wx + wy * wy + lean * lean)
    inner = filleted(-w / steep, f, (lean * nz - wx * nx - wy * ny) / steep, LIP)
    glass = FACE_R + GLASS_GAP - math.dist((x, y, z), FACE_CENTRE)
    return max(outer, inner, glass)


def hits(sx, sy, tan):
    """Whether the ray through the screen point (sx, sy) meets the faceplate's
    outer part (the trace stops at the case's depth)."""
    d = (sx * tan, sy * tan, -1.0)
    ln = math.sqrt(d[0] ** 2 + d[1] ** 2 + 1.0)
    d = (d[0] / ln, d[1] / ln, d[2] / ln)
    t = CAMERA - 1.0
    for _ in range(4000):
        p = (d[0] * t, d[1] * t, CAMERA + d[2] * t)
        if p[2] < -CASE_DEPTH:
            return False
        f = faceplate(*p)
        if f < 1e-4:
            return True
        t += 0.9 * f
    return False


def solve(f, lo, hi, n=60):
    flo = f(lo)
    for _ in range(n):
        mid = 0.5 * (lo + hi)
        fm = f(mid)
        if (fm > 0) == (flo > 0):
            lo, flo = mid, fm
        else:
            hi = mid
    return 0.5 * (lo + hi)


def cut_depth(x, y):
    """Depth of the surface the recess's back edge follows, GLASS_GAP in front
    of the glass, at (x, y)."""
    r = FACE_R + GLASS_GAP
    return -FACE_CENTRE[2] - math.sqrt(r * r - (x - FACE_CENTRE[0]) ** 2 - (y - FACE_CENTRE[1]) ** 2)


# The opening's half-width in the front, at the middles of its sides, and
# where the recess's wall meets the glass, at the middles of its edges.
lip_side = solve(lambda x: x + DRAFT * front_depth(x, OPENING_MIDDLE) - OPENING[0], 100, 130)
side_x = solve(lambda x: opening(x, OPENING_MIDDLE, -cut_depth(x, OPENING_MIDDLE))[0], 100, 130)
side_d = cut_depth(side_x, OPENING_MIDDLE)
top_y = solve(lambda y: opening(0.0, y, -cut_depth(0.0, y))[0], -100, -80)
top_d = cut_depth(0.0, top_y)
bottom_y = solve(lambda y: opening(0.0, y, -cut_depth(0.0, y))[0], 80, 100)
bottom_d = cut_depth(0.0, bottom_y)

# The screen's unit: the glass's apparent half-height, the mean of its top
# and bottom edges'. Its sides are widest level with the opening's middle,
# a little below the camera's axis: the apparent width is the widest.
top_tan = -top_y / (CAMERA + top_d)
bottom_tan = bottom_y / (CAMERA + bottom_d)
tan = 0.5 * (top_tan + bottom_tan)
aspect = side_x / (CAMERA + side_d) / tan
front_mm = CAMERA * tan    # a unit, in mm at the front's middle

# The front as seen: where the rays stop meeting it, its widest to the left
# and to the right, and its top and bottom on the axis.
front_left = front_right = 0.0
for y in range(-60, 61, 10):
    sy = y / front_mm
    front_right = max(front_right, solve(lambda sx: 1.0 if hits(sx, sy, tan) else -1.0, 1.4, 1.9, 40))
    front_left = max(front_left, solve(lambda sx: 1.0 if hits(-sx, sy, tan) else -1.0, 1.4, 1.9, 40))
front_side = max(front_left, front_right)
front_top = -solve(lambda sy: 1.0 if hits(0.0, sy, tan) else -1.0, -1.1, -1.6, 40)
front_bottom = solve(lambda sy: 1.0 if hits(0.0, sy, tan) else -1.0, 1.1, 1.6, 40)

# The badge's recess: the plate and a clearance round it.
badge = (BADGE_HH[0] * 89.5, BADGE_HH[1] * 89.5)
recess = (badge[0] + 2 * BADGE_CLEARANCE, badge[1] + 2 * BADGE_CLEARANCE)
recess_middle = (BADGE_LEFT + 0.5 * recess[0], model_y(BADGE_Y))
recess_y = (recess_middle[1] - 0.5 * recess[1], recess_middle[1] + 0.5 * recess[1])
recess_ends = (recess_middle[0] - 0.5 * recess[0], recess_middle[0] + 0.5 * recess[0])
recess_bottom = max(recess_y[1] / ((CAMERA + front_depth(x, recess_y[1])) * tan) for x in recess_ends)
recess_top = min(recess_y[0] / ((CAMERA + front_depth(x, recess_y[0])) * tan) for x in recess_ends)

print('the glass, where the wall meets it (mm, depth):')
print(f'  sides  x {side_x:8.3f}  depth {side_d:6.3f}')
print(f'  top    y {top_y:8.3f}  depth {top_d:6.3f}')
print(f'  bottom y {bottom_y:8.3f}  depth {bottom_d:6.3f}')
print(f'  half-height {0.5 * (bottom_y - top_y):.3f} mm, apparent top {top_tan / tan:.5f}, bottom {bottom_tan / tan:.5f}')
print(f'kTan            = {tan:.6f}   (kViewDistance {1 / tan:.4f})')
print(f'kTubeAspect     = {aspect:.5f}')
print(f'kUnit           = {0.5 * (bottom_y - top_y):.2f}')
print(f'unit at front   = {front_mm:.4f} mm')
print(f'kRasterCentre y = {FACE_CENTRE[1] / ((CAMERA + FACE_DEPTH) * tan):.5f} units')
print(f'kFaceCentre     = (0, {FACE_CENTRE[1]}, {FACE_CENTRE[2]})')
print(f'front, seen     = left {front_left:.4f}, right {front_right:.4f}, top {front_top:.4f}, bottom {front_bottom:.4f}'
      ' units from the middle')
print(f'  beyond glass  = left {front_left - aspect:.4f}, right {front_right - aspect:.4f}, top {front_top - 1:.4f},'
      f' bottom {front_bottom - 1:.4f}')
print(f'  kFrontSeen    = half ({0.5 * (front_left + front_right):.4f}, {0.5 * (front_top + front_bottom):.4f}),'
      f' middle ({0.5 * (front_right - front_left):.4f}, {0.5 * (front_bottom - front_top):.4f}),'
      f' corner {FRONT_CORNER / front_mm:.4f}')
print(f'front outline   = middle ({FRONT_X}, {FRONT_MIDDLE:.3f}), half {FRONT_HALF[0]:.1f} x {FRONT_HALF[1]:.1f}, r {FRONT_CORNER};'
      f' {front_depth(FRONT_HALF[0], FRONT_MIDDLE - FRONT_HALF[1]):.1f} mm back at the top corners,'
      f' {front_depth(FRONT_HALF[0], FRONT_MIDDLE + FRONT_HALF[1]):.1f} at the bottom ones')
print(f'rear outline    = middle ({FRONT_X}, {REAR_MIDDLE:.3f}), half {REAR_HALF[0]:.1f} x {REAR_HALF[1]:.1f}, r {REAR_CORNER}')
print(f'opening         = middle y {OPENING_MIDDLE:.3f}, half {OPENING[0]:.1f} x {OPENING[1]:.1f},'
      f' r {OPENING_CORNER_FRONT} to {OPENING_CORNER}; at the front {2 * lip_side:.1f} wide,'
      f' {front_depth(lip_side, OPENING_MIDDLE):.1f} mm back')
print(f'badge plate     = {badge[0]:.2f} x {badge[1]:.2f} mm, recess {recess[0]:.2f} x {recess[1]:.2f}'
      f' x {BADGE_DEPTH} deep, middle ({recess_middle[0]:.3f}, {recess_middle[1]:.3f})')
print(f'  recess bottom = {recess_bottom:.4f} units, {recess_bottom - 1:.4f} below the glass')
print(f'  recess top    = {recess_top:.4f} units, {recess_top - 1:.4f} below the glass')

# The Zoom setting's margins, beyond the glass's apparent edges, in units:
# the lip's outer edge, where the opening's fillet meets the front, is at
# most LIP outside the opening.
lip_side_x = lip_side + LIP
bezel_top = (OPENING[1] - OPENING_MIDDLE + LIP) / front_mm - 1.0
bezel_side = lip_side_x / ((CAMERA + front_depth(lip_side_x, OPENING_MIDDLE)) * tan) - aspect
# As much of the front beyond the lip as stays short of the badge's recess:
# a 4:3 view (a snapshot's thumbnail, or a window of that shape) of the
# tube's width shows (0.75 * 2 * aspect - 2) / 2 more of each unit of
# height above and below, and the bezel and that stay 0.01 above the
# recess's top, at its far end; rounded down to 0.005.
extra = 0.75 * aspect - 1.0
bezel = math.floor(((recess_top - 0.01) / (1.0 + extra) - 1.0) * 200.0) / 200.0
assert bezel > max(bezel_top, bezel_side / aspect) + 0.01
badge_bottom = recess_bottom - 1.0 + 0.03
badge_side = 0.5 * (2.0 + bezel + badge_bottom) * aspect - front_side
print(f'zoom: bezel {bezel:.4f} (wall and lip {bezel_top:.4f} above, {bezel_side:.4f} at the sides);'
      f' a 4:3 view shows {bezel + extra * (1.0 + bezel):.4f} below the glass')
print(f'      badge bottom {badge_bottom:.4f}; a window of the glass\'s shape then shows {badge_side:.4f} beyond the front\'s sides')
print(f'      whole side {front_side - aspect + 0.08:.4f}, top {front_top - 1 - 0.01:.4f}, bottom {front_bottom - 1 - 0.01:.4f}')
