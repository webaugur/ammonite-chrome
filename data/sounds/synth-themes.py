#!/usr/bin/env python3
"""Synthesize the Ammonite Cherokee and Platinum UI sound themes.

Everything is generated from first principles (sines, filtered noise, damped
resonators) with a fixed seed: reproducible and free of third-party samples.

Cherokee: warm, organic, snappy cues in F# minor pentatonic (the usual
river-cane / cedar-flute scale): breathy cedar-flute intervals, a frame-drum
tap, river-stone taps, a woodblock, gourd-rattle seeds and a breeze.
Platinum: Mac OS 8.6-inspired crisp mechanical ticks, soft pops, whooshes and
a bright metallic ping (original sounds, no Apple samples).

Writes <out>/ammonite-cherokee and <out>/ammonite-platinum freedesktop sound
themes (48 kHz 16-bit mono WAV, peak-normalized, no clipping).
Usage: synth-themes.py [outdir]   (default: themes/ next to this script)

SPDX-License-Identifier: GPL-3.0-or-later
"""
import os
import sys
import wave

import numpy as np
from scipy import signal

SR = 48000
rng = np.random.default_rng(1821)  # the year Sequoyah's syllabary was completed
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "themes")

FS4, A4, B4, CS5, E5, FS5, A5 = 369.99, 440.0, 493.88, 554.37, 659.26, 739.99, 880.0


def tt(dur):
    return np.arange(int(SR * dur)) / SR


def env(n, attack, shape=2.0):
    e = np.ones(n)
    na = min(n, max(1, int(attack * SR)))
    e[:na] = np.sin(np.linspace(0, np.pi / 2, na)) ** 2
    if n > na:
        e[na:] = np.linspace(1, 0, n - na) ** shape
    return e


def bp(x, lo, hi):
    hi = min(hi, SR / 2 - 200)
    b, a = signal.butter(2, [lo / (SR / 2), hi / (SR / 2)], "band")
    return signal.lfilter(b, a, x)


def norm(x):
    return x / (np.max(np.abs(x)) + 1e-12)


def mix(*parts):
    n = max(int(o * SR) + len(x) for o, x in parts)
    y = np.zeros(n)
    for o, x in parts:
        i = int(o * SR)
        y[i:i + len(x)] += x
    return y


def pink(n):
    b = [0.049922035, -0.095993537, 0.050612699, -0.004408786]
    a = [1, -2.494956002, 2.017265875, -0.522189400]
    return signal.lfilter(b, a, rng.standard_normal(n))


def svf_bp(x, fc, q=1.0):
    y = np.zeros_like(x)
    low = band = 0.0
    damp = 1.0 / q
    for i in range(len(x)):
        f = 2 * np.sin(np.pi * min(fc[i], SR / 6) / SR)
        high = x[i] - low - damp * band
        band += f * high
        low += f * band
        y[i] = band
    return y


# ---- Cherokee voices
def flute(f, dur, attack=0.018, shape=1.7, breath=0.14, glide=None, vib=0.005):
    t = tt(dur)
    n = len(t)
    fi = f * (glide ** (t / dur)) if glide else np.full(n, f)
    fi = fi * (1 + vib * np.sin(2 * np.pi * 5.2 * t) * np.clip(t / 0.08, 0, 1))
    ph = 2 * np.pi * np.cumsum(fi) / SR
    tone = np.sin(ph) + 0.28 * np.sin(2 * ph + 0.3) + 0.10 * np.sin(3 * ph + 0.9) + 0.04 * np.sin(4 * ph)
    br = norm(bp(rng.standard_normal(n), f * 1.2, f * 4.0))
    e = env(n, attack, shape)
    return tone * e + breath * br * e * (0.4 + 0.6 * np.exp(-t / 0.05))


def drum(f=110, dur=0.26, drop=1.5, skin=0.25):
    t = tt(dur)
    fi = f * (1 + (drop - 1) * np.exp(-t / 0.02))
    ph = 2 * np.pi * np.cumsum(fi) / SR
    body = np.sin(ph) * np.exp(-t / 0.09) + 0.35 * np.sin(1.59 * ph) * np.exp(-t / 0.05)
    hit = norm(bp(rng.standard_normal(len(t)), 300, 1800) * np.exp(-t / 0.012))
    return (body + skin * hit) * np.clip(t / 0.002, 0, 1)


def stone(dur=0.06, f1=2300, f2=3400, decay=0.012):
    t = tt(dur)
    y = np.sin(2 * np.pi * f1 * t) * np.exp(-t / decay) + 0.6 * np.sin(2 * np.pi * f2 * t) * np.exp(-t / (decay * 0.7))
    c = norm(bp(rng.standard_normal(len(t)), 1500, 7000) * np.exp(-t / 0.003))
    return (y + 0.5 * c) * np.clip(t / 0.0008, 0, 1)


def woodblock(f=900, dur=0.18):
    t = tt(dur)
    y = (np.sin(2 * np.pi * f * t) * np.exp(-t / 0.035) + 0.5 * np.sin(2 * np.pi * f * 2.71 * t) * np.exp(-t / 0.018)
         + 0.2 * np.sin(2 * np.pi * f * 4.9 * t) * np.exp(-t / 0.01))
    return y * np.clip(t / 0.0008, 0, 1)


def rattle(dur=0.32, grains=55, lo=2500, hi=7500):
    n = int(dur * SR)
    y = np.zeros(n)
    for start in np.sort(rng.beta(1.6, 2.6, grains)) * (dur - 0.02):
        gl = int(SR * rng.uniform(0.002, 0.006))
        i = int(start * SR)
        m = max(0, min(gl, n - i))
        g = rng.standard_normal(gl) * np.exp(-np.arange(gl) / (gl / 4)) * rng.uniform(0.3, 1.0)
        y[i:i + m] += g[:m]
    return bp(y, lo, hi) * env(n, 0.01, 1.2)


def breeze(dur=0.3, f0=500, f1=1400, q=1.2):
    t = tt(dur)
    fc = f0 * (f1 / f0) ** (t / dur)
    return norm(svf_bp(pink(len(t)), fc, q)) * np.sin(np.pi * np.clip(t / dur, 0, 1)) ** 1.5


# ---- Platinum voices
def tick(f=3000, dur=0.03):
    t = tt(dur)
    c = norm(bp(rng.standard_normal(len(t)), 2000, 9000) * np.exp(-t / 0.0015))
    return c + 0.6 * np.sin(2 * np.pi * f * t) * np.exp(-t / 0.006)


def pop(f0, f1, dur=0.08):
    t = tt(dur)
    ph = 2 * np.pi * np.cumsum(f0 * (f1 / f0) ** (t / dur)) / SR
    return np.sin(ph) * env(len(t), 0.003, 2.5)


def whoosh(f0, f1, dur=0.22):
    t = tt(dur)
    n = len(t)
    fc = f0 * (f1 / f0) ** (t / dur)
    e = np.clip(t / (dur * 0.7), 0, 1) ** 1.5 * np.clip((dur - t) / (dur * 0.3), 0, 1)
    return norm(svf_bp(0.5 * rng.standard_normal(n) + pink(n), fc, 0.8)) * e


def ping(f=1320, dur=0.35):
    t = tt(dur)
    y = sum(a * np.sin(2 * np.pi * f * r * t) * np.exp(-t / d)
            for r, a, d in [(1, 1, 0.12), (2.76, 0.45, 0.06), (5.40, 0.25, 0.03), (8.93, 0.12, 0.015)])
    return y * np.clip(t / 0.0008, 0, 1)


def c_alert():
    return mix((0, 0.8 * woodblock(880)), (0.005, 0.9 * flute(FS5, 0.34, attack=0.01, shape=2.0)))


def c_info():
    return mix((0, 0.5 * woodblock(1100)), (0.004, flute(CS5, 0.26, attack=0.01)))


def c_msg():
    return mix((0, flute(E5, 0.09)), (0.07, flute(A5, 0.18)))


def c_logout():
    return mix((0, flute(FS5, 0.14)), (0.1, flute(CS5, 0.14)), (0.2, flute(A4, 0.14)), (0.3, flute(FS4, 0.35)))


CHEROKEE = {
    "window-new": (-10, lambda: mix((0, flute(A4, 0.12, shape=1.2)), (0.07, flute(CS5, 0.20)))),
    "window-close": (-11, lambda: mix((0, flute(CS5, 0.11)), (0.065, flute(A4, 0.19, shape=2.2)))),
    "window-minimized": (-12, lambda: mix((0, flute(E5, 0.24, glide=B4 / E5, breath=0.25)), (0, 0.25 * breeze(0.24, 1400, 500)))),
    "window-unminimized": (-12, lambda: mix((0, flute(B4, 0.22, glide=E5 / B4, breath=0.2)), (0, 0.25 * breeze(0.22, 500, 1400)))),
    "window-maximized": (-9, lambda: drum(110, 0.26)),
    "window-unmaximized": (-10, lambda: drum(146.8, 0.20, drop=1.3)),
    "window-switch": (-22, lambda: stone()),
    "window-inactive-click": (-20, lambda: stone(f1=1900, f2=2900)),
    "desktop-switch-right": (-12, lambda: mix((0, 0.6 * breeze(0.30, 400, 1600)), (0.05, 0.5 * flute(FS4, 0.12, breath=0.3)), (0.12, 0.5 * flute(CS5, 0.17, breath=0.3)))),
    "desktop-switch-left": (-12, lambda: mix((0, 0.6 * breeze(0.30, 1600, 400)), (0.05, 0.5 * flute(CS5, 0.12, breath=0.3)), (0.12, 0.5 * flute(FS4, 0.17, breath=0.3)))),
    "overview-show": (-14, lambda: mix((0, breeze(0.28, 350, 1800)), (0.08, 0.25 * flute(FS5, 0.2)))),
    "overview-hide": (-15, lambda: mix((0, breeze(0.26, 1800, 350)), (0.04, 0.2 * flute(CS5, 0.18)))),
    "bell": (-7, c_alert),
    "bell-window-system": (-8, c_alert),
    "dialog-warning": (-7, c_alert),
    "dialog-information": (-10, c_info),
    "window-attention": (-10, c_info),
    "dialog-question": (-9, lambda: mix((0, 0.5 * woodblock(1000)), (0, flute(A4, 0.10)), (0.08, flute(E5, 0.22)))),
    "dialog-error": (-7, lambda: mix((0, 0.8 * woodblock(660)), (0, flute(B4, 0.10)), (0.09, flute(FS4, 0.26, shape=2.2)))),
    "trash-empty": (-9, lambda: rattle(0.32)),
    "complete": (-9, lambda: mix((0, 0.7 * rattle(0.22)), (0.04, flute(E5, 0.12)), (0.12, flute(A5, 0.22)))),
    "message": (-10, c_msg),
    "message-new-instant": (-10, c_msg),
    "audio-volume-change": (-14, lambda: woodblock(1200, 0.08)),
    "device-added": (-11, lambda: mix((0, 0.4 * stone()), (0, flute(A4, 0.10)), (0.07, flute(E5, 0.16)))),
    "device-removed": (-11, lambda: mix((0, 0.4 * stone()), (0, flute(E5, 0.10)), (0.07, flute(A4, 0.16)))),
    "power-plug": (-11, lambda: mix((0, 0.6 * drum(130, 0.2)), (0.03, flute(CS5, 0.18)))),
    "power-unplug": (-11, lambda: mix((0, 0.6 * drum(130, 0.2)), (0.03, flute(FS4, 0.18)))),
    "screen-capture": (-12, lambda: mix((0, stone(f1=2600, f2=3800)), (0.05, stone(f1=1800, f2=2700)))),
    "desktop-login": (-9, lambda: mix((0, flute(FS4, 0.14)), (0.1, flute(A4, 0.14)), (0.2, flute(CS5, 0.14)), (0.3, flute(FS5, 0.35)))),
    "desktop-logout": (-10, c_logout),
    "desktop-logoff": (-10, c_logout),
}


def p_alert():
    return ping(1320)


PLATINUM = {
    "window-new": (-11, lambda: mix((0, 0.6 * tick()), (0.01, pop(500, 1100)))),
    "window-close": (-12, lambda: mix((0, 0.6 * tick()), (0.01, pop(1000, 450)))),
    "window-minimized": (-11, lambda: mix((0, whoosh(2500, 600)), (0.2, 0.5 * tick(2400)))),
    "window-unminimized": (-11, lambda: mix((0, 0.5 * tick(2400)), (0.01, whoosh(600, 2500)))),
    "window-maximized": (-12, lambda: mix((0, tick()), (0.02, pop(700, 1400, 0.07)), (0.045, tick()))),
    "window-unmaximized": (-12, lambda: mix((0, tick()), (0.02, pop(1400, 700, 0.07)), (0.045, tick()))),
    "window-switch": (-22, lambda: tick()),
    "window-inactive-click": (-20, lambda: tick(2200)),
    "desktop-switch-right": (-13, lambda: whoosh(800, 3000, 0.2)),
    "desktop-switch-left": (-13, lambda: whoosh(3000, 800, 0.2)),
    "overview-show": (-14, lambda: mix((0, whoosh(500, 2500, 0.25)), (0.2, 0.4 * pop(900, 1300, 0.05)))),
    "overview-hide": (-14, lambda: mix((0, whoosh(2500, 500, 0.25)), (0.2, 0.4 * pop(1300, 900, 0.05)))),
    "bell": (-8, p_alert),
    "bell-window-system": (-9, p_alert),
    "dialog-warning": (-8, p_alert),
    "dialog-information": (-11, lambda: ping(1760, 0.3)),
    "window-attention": (-11, lambda: ping(1760, 0.3)),
    "dialog-question": (-10, lambda: mix((0, ping(1320, 0.15)), (0.09, ping(1760, 0.25)))),
    "dialog-error": (-8, lambda: mix((0, ping(880, 0.15)), (0.1, ping(880, 0.25)))),
    "trash-empty": (-10, lambda: rattle(0.35, 120, 800, 5000)),
    "complete": (-10, lambda: mix((0, ping(1320, 0.15)), (0.1, ping(1760, 0.25)))),
    "message": (-10, lambda: mix((0, ping(1568, 0.12)), (0.08, ping(2093, 0.22)))),
    "message-new-instant": (-10, lambda: mix((0, ping(1568, 0.12)), (0.08, ping(2093, 0.22)))),
    "audio-volume-change": (-14, lambda: mix((0, tick()), (0, 0.5 * pop(900, 900, 0.04)))),
    "device-added": (-11, lambda: mix((0, tick()), (0.01, pop(600, 1200)))),
    "device-removed": (-11, lambda: mix((0, tick()), (0.01, pop(1200, 600)))),
    "power-plug": (-11, lambda: mix((0, tick()), (0.01, pop(400, 800, 0.1)))),
    "power-unplug": (-11, lambda: mix((0, tick()), (0.01, pop(800, 400, 0.1)))),
    "screen-capture": (-12, lambda: mix((0, tick(3500)), (0.06, tick(2500)))),
    "desktop-login": (-9, lambda: mix((0, ping(1047, 0.2)), (0.1, ping(1319, 0.2)), (0.2, ping(1568, 0.4)))),
    "desktop-logout": (-10, lambda: mix((0, ping(1568, 0.2)), (0.1, ping(1319, 0.2)), (0.2, ping(1047, 0.4)))),
    "desktop-logoff": (-10, lambda: mix((0, ping(1568, 0.2)), (0.1, ping(1319, 0.2)), (0.2, ping(1047, 0.4)))),
}


def finish(y, peak_db):
    y = y - np.mean(y)
    nf = min(len(y), int(0.004 * SR))
    y[-nf:] *= np.linspace(1, 0, nf)
    ni = min(len(y), int(0.0005 * SR))
    y[:ni] *= np.linspace(0, 1, ni)
    return norm(y) * 10 ** (peak_db / 20)


def write_theme(theme, title, desc, table):
    d = os.path.join(OUT, theme, "stereo")
    os.makedirs(d, exist_ok=True)
    longest = 0.0
    for name, (peak_db, fn) in sorted(table.items()):
        y = finish(fn(), peak_db)
        pcm = np.round(np.clip(y, -1, 1) * 32767).astype("<i2")
        with wave.open(os.path.join(d, name + ".wav"), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(SR)
            w.writeframes(pcm.tobytes())
        longest = max(longest, len(y) / SR)
    with open(os.path.join(OUT, theme, "index.theme"), "w") as f:
        f.write("[Sound Theme]\nName=%s\nComment=%s\nInherits=freedesktop\nDirectories=stereo\n\n[stereo]\nOutputProfile=stereo\n" % (title, desc))
    print("%s: %d sounds, longest %.0f ms" % (theme, len(table), longest * 1000))


write_theme("ammonite-cherokee", "Ammonite Cherokee", "Warm cedar flute, frame drum, river stone, woodblock and gourd rattle", CHEROKEE)
write_theme("ammonite-platinum", "Ammonite Platinum", "Crisp classic-Mac-inspired ticks, pops, whooshes and pings", PLATINUM)
