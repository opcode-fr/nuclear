#!/usr/bin/env python3
"""Prepares the sounds of the page: demo/web/sound-*.mp3 (committed). Needs ffmpeg and numpy.

    python3 demo/sounds.py

Real instruments, taken from VCSL (Versilian Studios, CC0, public domain):
https://github.com/sgossner/VCSL, at a pinned commit. Nothing else is downloaded.
"""
import os
import subprocess
import urllib.parse
import urllib.request

import numpy as np

VCSL = "https://raw.githubusercontent.com/sgossner/VCSL/c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e/"
WEB = os.path.join(os.path.dirname(os.path.abspath(__file__)), "web")
HZ = 32000
HITS = "Membranophones/Struck Membranophones/"
HIHAT = "Idiophones/Struck Idiophones/Hi-Hat Cymbal/HiHat_"
SHAKER = "Idiophones/Struck Idiophones/Shaker, Small/Mid_Shaker"

# name: (file, start s, duration s, measured pitch deviation, in semitones). The name of an
# instrument carries its MIDI note. 40 kbit/s is enough: the "cassette" cuts off at 6.5 kHz.
SOUNDS = {
    **{f"piano{12 * (o + 2) + pc}": (f"Chordophones/Zithers/Upright Piano, Knight/Sustains/Player_vl2_rr1_{n}{o}.wav", 0,
                                     4.5 if o < 3 else 3.5, 0)
       for o in range(6) for n, pc in (("A", 9), ("C#", 1), ("F", 5)) if 37 <= 12 * (o + 2) + pc < 89},
    **{f"electric{m}": (f"Electrophones/TX81Z/FM Piano/FMPiano_{n}_vl2.wav", 0, 4, 0)
       for m, n in ((48, "C3"), (56, "G#3"), (64, "E4"), (72, "C5"), (80, "G#5"))},
    **{f"vibraphone{m}": (f"Idiophones/Struck Idiophones/Vibraphone/Soft Mallets/Vibes_soft_{n}_v2_rr1_Main.wav", 0, 3.5, 0)
       for m, n in ((67, "G3"), (74, "D4"), (81, "A4"), (88, "E5"))},
    **{f"kalimba{m}": (f"Idiophones/Plucked Idiophones/Kalimba, Kenya/Mbira6_Normal_MainSpirit_{n}_vl3_rr2.wav", 0, 1.5, gap)
       for m, n, gap in ((61, "C#3_k7", .2), (66, "F#3_k10", .13), (71, "B3_k12", .18), (75, "D#4_k13", .27), (81, "A4_k1", -.37))},
    "glass75": ("Idiophones/Friction Idiophones/Wine Glasses/Sustains/Fast/glass1_D#4_Fast_1_main.wav", 2, 9, .3),
    "bass-drum": (HITS + "Bass Drum 1/BDrumNew_hit_v3_rr1_Sum.wav", 0, .6, 0),
    "snare1": (HITS + "Snare Drum, Modern 2/Snare3M_HitSN_v3_rr1_Mid.wav", 0, .5, 0),
    "snare2": (HITS + "Snare Drum, Modern 2/Snare3M_HitSN_v3_rr2_Mid.wav", 0, .5, 0),
    "stick": (HITS + "Snare Drum, Modern 2/Snare3M_Xstick_v2_rr1_Mid.wav", 0, .4, 0),
    "hihat1": (HIHAT + "HitC_v2_rr1_Mid.wav", 0, .3, 0),
    "hihat2": (HIHAT + "HitC_v2_rr2_Mid.wav", 0, .3, 0),
    "shaker1": (SHAKER + "LowFaster_Down_rr1.wav", 0, .2, 0),
    "shaker2": (SHAKER + "LowFaster_Up_rr1.wav", 0, .15, 0),
}


def ffmpeg(*args, **kw):
    return subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True, stdout=subprocess.PIPE, **kw).stdout


def prepare(name, path, begin, duration, gap):
    url = VCSL + urllib.parse.quote(path)
    raw = urllib.request.urlopen(url).read()
    x = np.frombuffer(ffmpeg("-i", "pipe:0", "-ac", "1", "-ar", str(HZ), "-f", "f32le", "-", input=raw), "<f4")
    x = x[int(begin * HZ):]
    if not name.startswith("glass"):
        x = x[int(np.argmax(np.abs(x) > np.abs(x).max() * .03)):]  # the attack at the very start
    if gap:
        x = np.interp(np.arange(0, len(x) - 1, 2 ** (-gap / 12)), np.arange(len(x)), x)
    x = x[:int(duration * HZ)].copy()
    x *= np.minimum(1, np.arange(len(x), 0, -1) / (len(x) * .4))  # fade-out
    if name.startswith(("piano", "electric", "vibraphone", "kalimba")):
        x *= .11 / np.sqrt((x[:HZ // 2] ** 2).mean())  # same loudness from one note to the next
        x *= min(1, .97 / np.abs(x).max())
    else:
        x *= .8 / np.abs(x).max()
    ffmpeg("-f", "f32le", "-ar", str(HZ), "-ac", "1", "-i", "pipe:0", "-map_metadata", "-1", "-b:a", "40k" if name[-2:].isdigit() else "64k",
           os.path.join(WEB, f"sound-{name}.mp3"), input=x.astype("<f4").tobytes())


for name, s in SOUNDS.items():
    prepare(name, *s)