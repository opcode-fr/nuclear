"""Draws the README images: python3 docs/images/generate.py (standard library only)."""
import math
import os
import random

OUT = os.path.dirname(os.path.abspath(__file__))
BG, LINE, INK, MUTE = '#0f1519', '#33414a', '#f3ecdc', '#aab5b9'
NUC, GLU, PIO, PHO, BAD = '#f6a63c', '#45c4b0', '#f283a5', '#f7e08a', '#ff6257'
f = lambda v: f'{v:.1f}'.rstrip('0').rstrip('.') if '.' in f'{v:.1f}' else f'{v:.1f}'


def doc(name, w, h, title, desc, body):
    rnd = random.Random(name)
    # A few stray bubbles and the fiducial crosses of a bubble-chamber plate.
    dust = ''.join(f'M{rnd.randrange(12, w - 12)} {rnd.randrange(12, h - 12)}h0' for _ in range(int(w * h / 9000)))
    cross = ''.join(f'M{x - 7} {y}h14M{x} {y - 7}v14' for x in (24, w - 24) for y in (24, h - 24))
    s = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-labelledby="t d">
<title id="t">{title}</title>
<desc id="d">{desc}</desc>
<style>
text{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Helvetica,Arial,sans-serif;font-size:19px;fill:{INK}}}
.h{{font-size:25px;font-weight:700}}
.m{{fill:{MUTE}}}
.c{{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,"Liberation Mono",monospace;font-size:19px}}
.mid{{text-anchor:middle}}
.end{{text-anchor:end}}
path,line{{fill:none;stroke-linecap:round;stroke-linejoin:round}}
</style>
<rect width="{w}" height="{h}" rx="14" fill="{BG}"/>
<path d="{dust}" stroke="{INK}" stroke-opacity=".22" stroke-width="2"/>
<path d="{cross}" stroke="{MUTE}" stroke-opacity=".55" stroke-width="1.5"/>
{body}
</svg>
'''
    open(f'{OUT}/{name}.svg', 'w').write(s)


def text(x, y, s, cls='', fill=None):
    c = f' class="{cls}"' if cls else ''
    # style, not an attribute: the stylesheet would win over a fill attribute
    st = f' style="fill:{fill}"' if fill else ''
    return f'<text x="{f(x)}" y="{f(y)}"{c}{st}>{s}</text>\n'


def nucleon(x, y, r, col=NUC):
    q = ''.join(f'<circle cx="{f(x + .43 * r * math.cos(a))}" cy="{f(y + .43 * r * math.sin(a))}" r="{f(.27 * r)}"/>'
                for a in (-math.pi / 2, math.pi / 6, 5 * math.pi / 6))
    return f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(r)}" fill="{col}"/><g fill="{BG}" fill-opacity=".55">{q}</g>\n'


def gluon(x, y, r, col=GLU, w=3, n=12, gap=0):
    d, big, steps = r * .2, r * .84, n * 14
    pts = []
    for i in range(steps + 1):
        t = 2 * math.pi * i / steps * (1 - gap) + gap * math.pi
        pts.append(f'{f(x + big * math.cos(t) + d * math.cos(n * t))} {f(y + big * math.sin(t) + d * math.sin(n * t))}')
    return f'<path d="M{"L".join(pts)}" stroke="{col}" stroke-width="{w}"/>\n'


def pion(x, y, r=9):
    return (f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(r)}" fill="{PIO}"/>'
            f'<path d="M{f(x - .42 * r)} {f(y)}h0M{f(x + .42 * r)} {f(y)}h0" stroke="{BG}" stroke-opacity=".6" stroke-width="{f(.5 * r)}"/>\n')


def track(d, col, w=3, gap=7, op=1):
    return f'<path d="{d}" stroke="{col}" stroke-width="{w}" stroke-dasharray="0 {gap}" stroke-opacity="{op}"/>\n'


def line(d, col=LINE, w=2):
    return f'<path d="{d}" stroke="{col}" stroke-width="{w}"/>\n'


def photon(x1, y1, x2, y2, amp=9, wl=22, w=3, head=True):
    L = math.hypot(x2 - x1, y2 - y1)
    ux, uy = (x2 - x1) / L, (y2 - y1) / L
    n = int(L / 3)
    p = []
    for i in range(n + 1):
        s = L * i / n
        e = min(1, s / 25, (L - s) / 25)
        a = amp * e * math.sin(2 * math.pi * s / wl)
        p.append(f'{f(x1 + ux * s - uy * a)} {f(y1 + uy * s + ux * a)}')
    out = f'<path d="M{"L".join(p)}" stroke="{PHO}" stroke-width="{w}"/>'
    if head:
        a = math.atan2(uy, ux)
        h = [(x2 - 11 * math.cos(a + k), y2 - 11 * math.sin(a + k)) for k in (.55, -.55)]
        out += f'<path d="M{f(h[0][0])} {f(h[0][1])}L{f(x2)} {f(y2)}L{f(h[1][0])} {f(h[1][1])}" stroke="{PHO}" stroke-width="{w}"/>'
    return out + '\n'


def source(x, y, r):
    return (f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(r)}" fill="{BG}" stroke="{INK}" stroke-width="3"/>'
            f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(r * .42)}" fill="{INK}"/>\n')


def spiral(x, y, a0, r0, turns, size, sign=1):
    """A charged particle losing energy: starts straight, then curls in."""
    pts, a = [(x, y)], a0
    n = int(90 * turns)
    for i in range(n):
        k = (i / n)
        step = size * (1 - k) ** 1.1 + .5
        a += sign * (2 * math.pi * turns / n) * (.25 + 1.5 * k)
        x, y = x + step * math.cos(a), y + step * math.sin(a)
        pts.append((x, y))
    return 'M' + 'L'.join(f'{f(px)} {f(py)}' for px, py in pts)


# ------------------------------------------------------------------ banner
W, H = 960, 380
b = ''
vx, vy = 668, 142
b += track(f'M{vx} {vy}L20 {vy - 118}', MUTE, 2.5, 8, .55)
for a, t, s, sg, col, w in [(-.55, 2.6, 5.6, 1, NUC, 3.6), (.35, 3.1, 4.7, -1, GLU, 3.6), 
                            (1.75, 2.0, 2.9, -1, GLU, 3), (-1.5, 2.4, 3.0, 1, PIO, 3), (-2.75, 2.3, 1.9, 1, NUC, 3)]:
    b += track(spiral(vx, vy, a, 0, t, s, sg), col, w, 6.5)
b += track(f'M{vx} {vy}Q820 170 950 280', INK, 2.4, 8, .6) + track(f'M{vx} {vy}Q760 60 800 0', INK, 2.4, 8, .6)
b += photon(vx + 8, vy - 3, 930, 96, 8, 24)
b += f'<circle cx="{vx}" cy="{vy}" r="15" fill="{INK}" fill-opacity=".16"/><circle cx="{vx}" cy="{vy}" r="6" fill="{INK}"/>\n'
L = {'N': ('M0 84V0L56 84V0', 56), 'U': ('M0 0V55a28 29 0 0 0 56 0V0', 56),
     'C': ('M60 16A36 42 0 1 0 60 68', 60), 'L': ('M0 0V84H46', 46), 'E': ('M48 0H0V84H48M0 42H40', 48),
     'A': ('M0 84L31 0L62 84M12 56H50', 62), 'R': ('M0 84V0H30a24 24 0 0 1 0 48H0M30 48L54 84', 54)}
x = 58
for ch in 'NUCLEAR':
    d, w = L[ch]
    b += f'<path d="{d}" transform="translate({x} 196)" stroke="{BG}" stroke-width="30"/><path d="{d}" transform="translate({x} 196)" stroke="{INK}" stroke-width="13"/>\n'
    x += w + 27
b += '<text x="52" y="334" style="font-size:25px">Millions of small, pure computations, on machines already switched on.</text>\n'
doc('banner', W, H, 'Nuclear', 'A particle collision photographed in a bubble chamber: colored tracks curl away from one point, behind the word Nuclear.', b)

# --------------------------------------------------------------- particles
W, H = 960, 372
b = ''
cols = [('Nucleon', 'a task', NUC, ['One slice of a pure', 'computation']),
        ('Gluon', 'a worker', GLU, ['A program or a browser', 'tab that computes']),
        ('Pion', 'a signed result', PIO, ['Carries one answer back', 'and says who found it']),
        ('Photon', 'a signed announcement', PHO, ['Says where a calculation', 'needs help'])]
for i, (n, t, c, ls) in enumerate(cols):
    x = 130 + i * 233.5
    b += text(x, 232, n, 'h mid', c) + text(x, 262, t, 'mid')
    b += text(x, 304, ls[0], 'mid m') + text(x, 329, ls[1], 'mid m')
b += nucleon(130, 120, 50)
b += gluon(363.5, 120, 60, w=4)
b += track('M530 164Q560 150 590 122', PIO, 4, 9) + pion(608, 108, 22)
b += photon(752, 142, 912, 98, 15, 34, 4)
doc('particles', W, H, 'The four particles', 'Nucleon: a task. Gluon: a worker. Pion: a signed result. Photon: a signed announcement.', b)

# ---------------------------------------------------------------- reaction
W, H = 960, 560
b = ''
ys = [100, 195, 290, 385]
cy = sum(ys) / 4
pts = [(0, 0)] + [(27 * math.cos(k * math.pi / 3), 27 * math.sin(k * math.pi / 3)) for k in range(6)] + \
      [(50 * math.cos(k * math.pi / 4.5 + .3), 50 * math.sin(k * math.pi / 4.5 + .3)) for k in range(9)]
for y in ys:
    b += line(f'M168 {f(cy)}C250 {f(cy)} 220 {y} 268 {y}', NUC, 2)
    b += line(f'M306 {y}H420', NUC, 2)
for px, py in reversed(pts):
    b += nucleon(108 + px, cy + py, 17)
for k, y in enumerate(ys):
    b += nucleon(286, y, 18) + gluon(470, y, 42, w=3) + nucleon(470, y, 18)
    b += text(270, y + 40, f'[{k * 500}, {k * 500 + 500})', 'c m')
f1, f2 = (ys[0] + ys[1]) / 2, (ys[2] + ys[3]) / 2
for y, t in zip(ys, (f1, f1, f2, f2)):
    b += track(f'M522 {y}C590 {y} 580 {f(t)} 640 {f(t)}', PIO, 3.2, 8) + pion(562, y + (3 if t > y else -3), 9)
for t in (f1, f2):
    b += track(f'M682 {f(t)}C750 {f(t)} 740 {f(cy)} 790 {f(cy)}', PIO, 3.2, 8)
    b += f'<circle cx="661" cy="{f(t)}" r="21" fill="{PIO}"/>' + line(f'M650 {f(t - 7)}L661 {f(t)}L650 {f(t + 7)}M661 {f(t)}H673', BG, 3)
b += f'<circle cx="826" cy="{f(cy)}" r="36" fill="{PIO}"/>' + line(f'M808 {f(cy - 13)}L826 {f(cy)}L808 {f(cy + 13)}M826 {f(cy)}H846', BG, 4)
b += text(826, cy + 72, '3.243f6a88…', 'mid c')
b += text(826, cy + 98, 'π, in base 16', 'mid m')
for x, h, s, c in [(170, 'Fission', 'cut the range', NUC), (470, 'Compute', 'one slice per core', GLU), (742, 'Fusion', 'join the results, in pairs', PIO)]:
    b += text(x, 490, h, 'h mid', c) + text(x, 518, s, 'mid m')
doc('reaction', W, H, 'A reaction', 'A nucleus splits into four slices, each slice is computed inside a gluon, and the results fuse two by two into one answer: the hexadecimal digits of pi.', b)

# ----------------------------------------------------------------- cascade
W, H = 960, 560
b = ''
sx, sy = 540, 66
cx = [220 + i * 80 for i in range(9)]
for i, x in enumerate(cx):
    b += line(f'M{sx} {sy}L{x} 206', '#7d8c94', 1.6)
    for k in range(9):
        gx = x - 32 + 8 * k
        b += line(f'M{x} 206L{gx} 350', '#2f6d66', 1.1)
b += track('M' + 'M'.join(f'{x - 32} 352H{x + 33}' for x in cx), GLU, 6, 8)
for row in range(5):
    b += track(f'M{186 + (row % 2) * 3} {440 + row * 9}H894', GLU, 3.2, 6, .85 - row * .13)
for x in cx:
    for k in (-1, 0, 1):
        b += line(f'M{x + 24 * k} 362L{x + 24 * k + 7 * k} 430', '#24534f', 1)
b += source(sx, sy, 22)
for x in cx:
    b += f'<circle cx="{x}" cy="206" r="19" fill="{BG}"/>' + gluon(x, 206, 19, w=2.2, n=10) + f'<circle cx="{x}" cy="206" r="6" fill="{INK}"/>\n'
for y, n, s in [(60, '1', 'source'), (200, '100', 'coordinators'), (346, '10,000', 'gluons'), (456, '1,000,000', 'one level more')]:
    b += text(44, y, n, 'h') + text(44, y + 25, s, 'm')
b += line('M756 56v44M749 91l7 9l7-9', NUC, 3) + text(774, 84, 'ranges go down', '', NUC)
b += line('M314 100v-44M307 65l7-9l7 9', PIO, 3) + text(296, 84, 'pions come up', 'end', PIO)
b += text(540, 524, 'Each node talks to about 100 others, however large the network gets.', 'mid')
doc('cascade', W, H, 'The cascade', 'A tree that looks like a particle shower: one source, a hundred coordinators, ten thousand gluons, a million with one level more. Ranges go down, pions come up.', b)

# ------------------------------------------------------------ entanglement
W, H = 960, 540
b = line('M400 60V480', LINE, 2)


def link(x1, x2, y, col, broken=False):
    s = photon(x1, y, x2, y, 7, 20, 2.4, False).replace(PHO, col)
    return s


b += text(214, 56, 'Coherent', 'h mid', GLU) + text(680, 56, 'Decoherence', 'h mid', BAD)
b += line('M214 122C214 180 124 160 124 196M214 122C214 180 304 160 304 196', NUC) + nucleon(214, 108, 26)
b += link(172, 256, 246, INK)
for x in (124, 304):
    b += gluon(x, 246, 44) + nucleon(x, 246, 18) + track(f'M{x} 298V338', PIO, 3.2, 8) + text(x, 368, '9e41c7', 'mid c')
b += text(214, 368, '=', 'mid h', GLU)
b += text(214, 432, 'Two gluons, one nucleon.', 'mid') + text(214, 460, 'Same hash: accepted.', 'mid')
xs = [494, 618, 742, 866]
for x in xs:
    b += line(f'M680 122C680 176 {x} 156 {x} 196', NUC)
b += nucleon(680, 108, 26)
for x1, x2 in zip(xs[:2], xs[1:3]):
    b += link(x1 + 46, x2 - 46, 246, INK)
b += line('M792 246h8M810 238l-5 16M816 246h8', BAD, 2.6)
for x in xs[:3]:
    b += gluon(x, 246, 40) + nucleon(x, 246, 16) + track(f'M{x} 298V338', PIO, 3.2, 8) + text(x, 368, '9e41c7', 'mid c')
b += gluon(866, 246, 40, BAD, gap=.12) + nucleon(866, 246, 16, BAD) + track('M866 298V338', BAD, 3.2, 8) + text(866, 368, '05b3fa', 'mid c', BAD)
b += text(680, 432, 'Hashes differ: more copies, until three agree.', 'mid')
b += text(680, 460, 'The odd one out is banned, its work redone.', 'mid')
doc('entanglement', W, H, 'Entanglement and decoherence', 'Left: two gluons compute the same nucleon and return the same hash, so it is accepted. Right: one hash differs, more copies are asked for until three agree, and the gluon that lied is banned.', b)

# ----------------------------------------------------------------- arrival
W, H = 960, 570
b = ''
for y in (190, 370):
    b += line(f'M44 {y}H916', LINE, 1.6)
# local network
y = 106
b += source(76, y, 20)
for r in (56, 92, 128):
    a = .5
    b += f'<path d="M{f(76 + r * math.cos(a))} {f(y - r * math.sin(a))}A{r} {r} 0 0 1 {f(76 + r * math.cos(a))} {f(y + r * math.sin(a))}" stroke="{PHO}" stroke-width="3"/>\n'
b += photon(222, y, 372, y, 9, 24)
for gx, gy in ((430, y), (516, y - 34), (516, y + 38)):
    b += gluon(gx, gy, 30, w=2.6, n=11)
# link
y = 280
b += source(76, y, 20) + photon(110, y, 178, y, 8, 22)
b += f'<rect x="192" y="{y - 25}" width="172" height="50" rx="8" fill="none" stroke="{PHO}" stroke-width="2.4"/>' + text(278, y + 7, 'nuclear:…', 'mid c', PHO)
b += photon(378, y, 440, y, 8, 22)
b += f'<rect x="456" y="{y - 46}" width="116" height="92" rx="8" fill="none" stroke="{MUTE}" stroke-width="2.4"/>' + line(f'M456 {y - 26}H572M468 {y - 36}h0M479 {y - 36}h0M490 {y - 36}h0', MUTE, 2.4)
b += gluon(514, y + 10, 29, w=2.6, n=11)
# relay
y = 470
b += source(76, y, 20) + gluon(516, y, 34, w=2.6, n=11)
for x in (152, 432):
    b += line(f'M{x} {y - 46}V{y - 16}M{x} {y + 16}V{y + 46}', MUTE, 5)
b += line(f'M104 {y - 8}H474M104 {y + 8}H474', INK, 2) + track(f'M118 {y}H462', PIO, 3.4, 9)
b += f'<rect x="246" y="{y - 32}" width="92" height="64" rx="10" fill="{BG}" stroke="{INK}" stroke-width="2.6"/>' + text(292, y + 6, 'relay', 'mid')
for y, h, l1, l2 in [(106, 'On the local network', 'The source calls out;', 'native gluons hear it.'),
                     (280, 'Through a link', 'The same photon, as text.', 'A browser’s way in.'),
                     (470, 'Across the Internet', 'A relay passes sealed', 'frames it cannot read.')]:
    b += text(636, y - 22, h, 'h') + text(636, y + 9, l1, 'm') + text(636, y + 34, l2, 'm')
doc('arrival', W, H, 'Three ways for a gluon to arrive', 'On the local network the source calls out by multicast. Through a link, the same announcement travels as text to a browser. Across the Internet, a relay between two firewalls passes encrypted frames it cannot read.', b)
