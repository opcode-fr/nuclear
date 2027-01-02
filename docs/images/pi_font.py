#!/usr/bin/env python3
"""Draws site/pi.woff, a font with a single letter: π.

    pip install fonttools==4.60.1 && python3 docs/images/pi_font.py

Many system fonts draw π almost like an n. This one has a wavy bar, a flared left
foot and a hooked right one, and looks the same on every machine.
"""
import math
import os

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../site/pi.woff")
WIDTH = 640
# Each stroke: a start, then cubic curves; and its thickness at both ends.
STROKES = [
    ([(48, 385), (85, 480), (130, 497), (215, 497), (330, 497), (450, 497), (590, 497)], 62, 88),
    ([(238, 480), (238, 300), (215, 130), (128, 32)], 74, 92),
    ([(428, 480), (420, 330), (404, 200), (410, 115), (416, 10), (530, 5), (588, 98)], 80, 62),
]


def outline(points, w0, w1, steps=14):
    line = []
    for i in range(0, len(points) - 1, 3):
        p = points[i:i + 4]
        for s in range(0 if i == 0 else 1, steps + 1):
            t = s / steps
            k = ((1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t ** 3)
            line.append(tuple(sum(a * q[c] for a, q in zip(k, p)) for c in (0, 1)))
    n, left, right = len(line) - 1, [], []
    for i, (x, y) in enumerate(line):
        (ax, ay), (bx, by) = line[max(0, i - 1)], line[min(n, i + 1)]
        a, r = math.atan2(by - ay, bx - ax), (w0 + (w1 - w0) * i / n) / 2
        left.append((x + r * math.sin(a), y - r * math.cos(a)))
        right.append((x - r * math.sin(a), y + r * math.cos(a)))
        if i == 0:
            start = [(x + r * math.cos(a + math.pi / 2 + j * math.pi / 8), y + r * math.sin(a + math.pi / 2 + j * math.pi / 8)) for j in range(1, 8)]
        if i == n:
            end = [(x + r * math.cos(a - math.pi / 2 + j * math.pi / 8), y + r * math.sin(a - math.pi / 2 + j * math.pi / 8)) for j in range(1, 8)]
    return [(round(x), round(y)) for x, y in reversed(left + end + right[::-1] + start)]


def main():
    pen = TTGlyphPen(None)
    for stroke in STROKES:
        first, *rest = outline(*stroke)
        pen.moveTo(first)
        for p in rest:
            pen.lineTo(p)
        pen.closePath()
    font = FontBuilder(870, isTTF=True)  # under 1000: a little larger than the text
    font.setupGlyphOrder([".notdef", "pi"])
    font.setupCharacterMap({0x3C0: "pi"})
    glyph = pen.glyph()
    glyph.flags[0] |= 0x40  # the strokes overlap
    font.setupGlyf({".notdef": TTGlyphPen(None).glyph(), "pi": glyph})
    font.setupHorizontalMetrics({".notdef": (WIDTH, 0), "pi": (WIDTH, glyph.xMin)})
    font.setupHorizontalHeader(ascent=800, descent=-200)
    font.setupNameTable({"familyName": "Nuclear Pi", "styleName": "Regular"})
    font.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    font.setupPost()
    font.font.recalcTimestamp = False
    font.font["head"].created = font.font["head"].modified = 0
    font.font.flavor = "woff"
    font.save(OUT)


if __name__ == "__main__":
    main()
