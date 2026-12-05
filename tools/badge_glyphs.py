#!/usr/bin/env python3
"""Write the lettering of the monitor's Электроника badge into the core.

    badge_glyphs.py

The badge on the Juku's МС6105 reads ЭЛЕКТРОНИКА in a bold sans serif,
narrow and with small counters (DD §5.8). The core draws it into the
badge's bitmap (core/src/badge.rs), which every front-end's CRT pass lays
on the monitor's front, as strokes: line segments whose distance gives the
letters, with no font. The shapes and widths were measured off a close-up
photo of the badge.

This lays out the word, in cap heights, x from the start of the word and y
up from the baseline, and writes it between the `badge strokes` markers of
core/src/badge.rs. Each path is the centre line of a stroke 2 S wide,
inside its letter's box: badge.rs's STROKE is S. Run it again after
changing a letter.
"""
import math
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / 'core/src/badge.rs'
WORD = 'ЭЛЕКТРОНИКА'

# Half the stroke, and the centre lines of the top and bottom strokes. The
# strokes have square ends, and badge.rs cuts the letters off at the
# baseline and at the cap height, so strokes that end there run past them
# (to LOW or HIGH) and end flat, as the diagonals of К, И and А do.
S = 0.085
TOP = 1.0 - S
BOTTOM = S
LOW = -0.02
HIGH = 1.02


def arc(cx, cy, rx, ry, start, end, steps, n=2.0):
    """Points along a superellipse of exponent n (2: an ellipse) from angle
    `start` to `end`, in degrees. A larger n squares the curve off, as the
    round letters of a grotesque are."""
    points = []

    for i in range(steps + 1):
        a = math.radians(start + (end - start) * i / steps)
        c, s = math.cos(a), math.sin(a)
        points.append((cx + rx * math.copysign(abs(c) ** (2 / n), c), cy + ry * math.copysign(abs(s) ** (2 / n), s)))

    return points


def inset(a, b, d, at_end=True):
    """The segment from a to b, shortened by d at its start and, unless
    `at_end` is false, at its end. A square end reaches half the stroke
    beyond its point, so a stroke that ends inside another is shortened
    so as not to poke out of it."""
    length = math.hypot(b[0] - a[0], b[1] - a[1])
    ux, uy = (b[0] - a[0]) / length, (b[1] - a[1]) / length
    e = d if at_end else 0.0
    return [(a[0] + d * ux, a[1] + d * uy), (b[0] - e * ux, b[1] - e * uy)]


def full_diagonal(width):
    """A diagonal from the bottom left to the top right of a letter `width`
    wide, from below the baseline to above the cap height, placed so that
    where it is cut at the baseline and the cap height its outer edges are
    those of the letter's stems: a slanted stroke is wider across than 2 S,
    S / sin of its slope on each side."""
    x = S

    for _ in range(20):
        slope = math.atan2(1.0, width - 2 * x)
        x = S / math.sin(slope)

    # The centre line at the baseline and at the cap height is x in from the
    # sides; the ends run on to LOW and HIGH along the same line.
    run = width - 2 * x
    return [(x + run * LOW, LOW), (x + run * HIGH, HIGH)]


# Each letter: where it starts in the word and its paths, in cap heights, x
# from its left edge. The widths are the photo's; the places are not. On
# the photographed badge the gaps after Э and before А are wider than the
# rest, as hand-set lettering leaves them, and they are evened out here:
# each pair of letters has the same white area between them, 0.218 cap
# heights on average over the cap height, a row's gap counted up to 0.25
# (the depth an eye takes in past an open side, as in Т or between the
# diagonals of К and А), and no two letters nearer than 0.09 anywhere, which
# holds К–Т, Т–Р and К–А a little wider (0.23).
ROUND = 2.6

LETTERS = [
    ('Э', 0.0, [arc(0.2925, 0.5, 0.2925 - S, 0.5 - S, 145, -145, 16, ROUND), [(0.27 + S, 0.5), (0.585 - S, 0.5)]]),
    # Л: the right stem, the top bar, and a left leg that comes down from
    # it and turns a little to the left at the foot.
    ('Л', 0.675, [[(0.54 - S, LOW), (0.54 - S, TOP), (0.27, TOP), (0.215, 0.88), (0.2, 0.7),
                  (0.19, 0.4), (0.17, 0.2), (0.13, 0.08), (0.06, LOW)]]),
    ('Е', 1.431, [[(0.49 - S, TOP), (S, TOP), (S, BOTTOM), (0.54 - S, BOTTOM)], [(S, 0.52), (0.40 - S, 0.52)]]),
    # К: the upper arm starts in the stem, shortened as И's diagonal is.
    ('К', 2.084, [[(S, LOW), (S, HIGH)], inset((0.16, 0.45), (0.57 - S, HIGH), S, False), [(0.25, 0.52), (0.575 - S, LOW)]]),
    ('Т', 2.71, [[(S, TOP), (0.585 - S, TOP)], [(0.30, TOP), (0.30, LOW)]]),
    ('Р', 3.385, [[(S, LOW), (S, TOP), (0.29, TOP)] + arc(0.29, 0.6475, 0.54 - S - 0.29, TOP - 0.6475, 90, -90, 10, ROUND)
                  + [(S, 0.37)]]),
    ('О', 4.083, [arc(0.2925, 0.5, 0.2925 - S, 0.5 - S, 0, 360, 24, ROUND)]),
    ('Н', 4.858, [[(S, LOW), (S, HIGH)], [(0.54 - S, LOW), (0.54 - S, HIGH)], [(S, 0.61), (0.54 - S, 0.61)]]),
    # И: its diagonal runs the full height, from the foot of the left stem to
    # the top of the right one, cut flat at the baseline and the cap height,
    # its outer edges flush with the stems' there.
    ('И', 5.616, [[(S, LOW), (S, HIGH)], [(0.54 - S, LOW), (0.54 - S, HIGH)], full_diagonal(0.54)]),
    ('К', 6.374, [[(S, LOW), (S, HIGH)], inset((0.16, 0.45), (0.57 - S, HIGH), S, False), [(0.25, 0.52), (0.575 - S, LOW)]]),
    ('А', 7.038, [[(0.07, LOW), (0.2925, HIGH), (0.515, LOW)], [(0.15, 0.28), (0.435, 0.28)]]),
]
WIDTH = 7.638


def word_segments():
    """The word's segments, and for each which of its ends ends its path: bit
    0 its start, bit 1 its end. Those ends are square. Where segments meet,
    and all round a closed path, the strokes are round, so curves stay
    smooth."""
    assert ''.join(letter for letter, _, _ in LETTERS) == WORD
    out = []
    ends = []

    for _, x, paths in LETTERS:
        for path in paths:
            # A square end needs a direction: no segment of length 0.
            points = [path[0]] + [b for a, b in zip(path, path[1:]) if math.hypot(b[0] - a[0], b[1] - a[1]) > 1e-6]
            closed = math.hypot(points[0][0] - points[-1][0], points[0][1] - points[-1][1]) < 1e-6
            last = len(points) - 2

            for i, ((x0, y0), (x1, y1)) in enumerate(zip(points, points[1:])):
                out.append((x + x0, y0, x + x1, y1))
                ends.append(0 if closed else int(i == 0) | int(i == last) << 1)

    return out, ends


def main():
    word, ends = word_segments()
    rows = '\n'.join(f'    [{", ".join(f"{c:.3f}" for c in seg)}],' for seg in word)
    block = ('// badge strokes: made by tools/badge_glyphs.py, not edited by hand\n'
             f'// The word, {WIDTH:.2f} cap heights wide.\n'
             f'const TEXT: [[f32; 4]; {len(word)}] = [\n{rows}\n];\n'
             f'const ENDS: [u8; {len(ends)}] = [{", ".join(str(e) for e in ends)}];\n'
             '// end of badge strokes')
    text = OUT.read_text(encoding='utf-8')
    new, count = re.subn(r'// badge strokes:.*?// end of badge strokes', lambda _: block, text, flags=re.S)

    if count != 1:
        raise SystemExit(f'{OUT}: no badge strokes markers')

    OUT.write_text(new, encoding='utf-8', newline='\n')
    print(f'{OUT.relative_to(ROOT)}: {len(word)} segments, the word {WIDTH:.2f} cap heights wide')


if __name__ == '__main__':
    main()
