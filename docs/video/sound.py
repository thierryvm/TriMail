"""Original soundtrack for the TriMail presentation video.

Everything is synthesised here from sine/saw/noise waves, so the music and
sound effects are our own work: no sample, no licence to track.
The cue times match composition.html. Run: python3 sound.py  (needs numpy)
Writes soundtrack.wav (44.1 kHz, stereo, 46 s).
"""

import wave
from pathlib import Path

import numpy as np

SR = 44100
DUR = 46.0
N = int(SR * DUR)
rng = np.random.default_rng(7)
out_l = np.zeros(N)
out_r = np.zeros(N)


def t_axis(sec):
    return np.arange(int(sec * SR)) / SR


def env(n, a=0.005, r=0.2, curve=4.0):
    """Attack/exponential-release envelope over n samples."""
    t = np.arange(n) / SR
    e = np.minimum(1.0, t / max(a, 1e-4))
    return e * np.exp(-curve * np.maximum(0, t - a) / max(r, 1e-4))


def add(sig, at, gain=1.0, pan=0.0):
    i = int(at * SR)
    if i >= N:
        return
    sig = sig[: N - i]
    out_l[i : i + len(sig)] += sig * gain * np.sqrt((1 - pan) / 2) * 1.414
    out_r[i : i + len(sig)] += sig * gain * np.sqrt((1 + pan) / 2) * 1.414


def lowpass(x, cutoff):
    """One-pole low-pass; cutoff may be a scalar or an array (sweeps)."""
    c = np.broadcast_to(np.asarray(cutoff, dtype=float), x.shape)
    a = 1 - np.exp(-2 * np.pi * c / SR)
    y = np.empty_like(x)
    acc = 0.0
    for i in range(len(x)):
        acc += a[i] * (x[i] - acc)
        y[i] = acc
    return y


def saw(freq, sec, detune=0.0):
    t = t_axis(sec)
    s = np.zeros_like(t)
    for d in (-detune, 0.0, detune):
        s += 2 * ((t * freq * (1 + d)) % 1) - 1
    return s / 3


def note(m):
    return 440.0 * 2 ** ((m - 69) / 12)


# ---------------------------------------------------------------- music
BPM = 100
BEAT = 60 / BPM
BAR = 4 * BEAT
# Am - F - C - G, voiced around middle C.
CHORDS = [[57, 60, 64], [53, 57, 60], [48, 55, 64], [55, 59, 62]]
ROOTS = [45, 41, 48, 43]


def pad(chord, sec, bright):
    s = sum(saw(note(m), sec, 0.004) for m in chord) / 3
    n = len(s)
    cutoff = np.linspace(bright * 0.8, bright, n)
    s = lowpass(s, cutoff)
    e = np.minimum(1, np.arange(n) / (0.35 * SR)) * np.minimum(1, (n - np.arange(n)) / (0.4 * SR))
    return s * e


def section_gain(t):
    """Music level over time: quiet intro, full body, gentle outro."""
    if t < 4.6:
        return 0.55
    if t < 41.5:
        return 1.0
    return 0.8


def drums_on(t):
    return 5.0 <= t < 41.2


bar_t = 0.0
i = 0
while bar_t < DUR:
    k = i % 4
    g = section_gain(bar_t)
    bright = 700 if bar_t < 4.6 else (1800 if bar_t < 41.5 else 1100)
    add(pad(CHORDS[k], BAR + 0.4, bright), bar_t, 0.16 * g, pan=-0.2)
    add(pad([m + 12 for m in CHORDS[k]], BAR + 0.4, bright * 0.7), bar_t, 0.06 * g, pan=0.3)
    # Bass: root on each beat, eighth-note pulse once the logo lands.
    for b in range(8 if bar_t >= 5.0 else 4):
        step = BEAT / 2 if bar_t >= 5.0 else BEAT
        tt = bar_t + b * step
        if tt >= DUR:
            break
        f = note(ROOTS[k] - 12 + (12 if b % 4 == 3 else 0))
        tb = t_axis(step * 0.95)
        s = np.sin(2 * np.pi * f * tb) + 0.3 * np.sin(4 * np.pi * f * tb)
        add(s * env(len(tb), 0.004, step * 0.6, 3), tt, 0.20 * g)
    # Arpeggio sparkle in the body of the film.
    if 8.0 <= bar_t < 41.5:
        arp = [CHORDS[k][j % 3] + 24 for j in (0, 1, 2, 1, 0, 2, 1, 2)]
        for j, m in enumerate(arp):
            tt = bar_t + j * BEAT / 2
            ta = t_axis(0.35)
            s = np.sin(2 * np.pi * note(m) * ta) * env(len(ta), 0.003, 0.12, 4)
            add(s, tt, 0.045, pan=0.5 if j % 2 else -0.5)
    # Drums
    for b in range(4):
        tt = bar_t + b * BEAT
        if not drums_on(tt):
            continue
        tk = t_axis(0.35)
        kick = np.sin(2 * np.pi * (45 + 90 * np.exp(-tk * 30)) * tk) * env(len(tk), 0.001, 0.18, 4)
        add(kick, tt, 0.32)
        th = t_axis(0.06)
        hat = lowpass(rng.standard_normal(len(th)), 9000) - lowpass(rng.standard_normal(len(th)), 3000)
        add(hat * env(len(th), 0.001, 0.03, 4), tt + BEAT / 2, 0.06, pan=0.4)
        if b in (1, 3):
            ts = t_axis(0.25)
            snare = (rng.standard_normal(len(ts)) * 0.6 + np.sin(2 * np.pi * 190 * ts)) * env(len(ts), 0.001, 0.09, 4)
            add(lowpass(snare, 5000), tt, 0.14)
    bar_t += BAR
    i += 1

# ---------------------------------------------------------------- effects


def click(at, gain=0.5):
    tc = t_axis(0.05)
    s = rng.standard_normal(len(tc)) * env(len(tc), 0.0005, 0.006, 4) + np.sin(2 * np.pi * 2400 * tc) * env(len(tc), 0.0005, 0.01, 4)
    add(lowpass(s, 7000), at, gain, pan=0.15)


def pop(at, pitch=880, gain=0.25, pan=0.0):
    tp = t_axis(0.18)
    f = pitch * (1 + 0.6 * np.exp(-tp * 40))
    s = np.sin(2 * np.pi * np.cumsum(f) / SR) * env(len(tp), 0.002, 0.06, 4)
    add(s, at, gain, pan)


def whoosh(at, sec=0.7, gain=0.35, rising=True, pan=0.0):
    tw = t_axis(sec)
    x = np.linspace(0, 1, len(tw))
    shape = np.sin(np.pi * x) ** 2
    cut = 400 + 5000 * (x if rising else 1 - x)
    s = lowpass(lowpass(rng.standard_normal(len(tw)), cut), cut) * shape
    add(s, at, gain * 0.8, pan)


def chime(at, notes=(76, 79, 84), gain=0.22, gap=0.06):
    for j, m in enumerate(notes):
        tc = t_axis(1.6)
        f = note(m)
        s = (np.sin(2 * np.pi * f * tc) + 0.4 * np.sin(2 * np.pi * 2.01 * f * tc) + 0.15 * np.sin(2 * np.pi * 3.98 * f * tc))
        add(s * env(len(tc), 0.002, 0.7, 4), at + j * gap, gain, pan=(-0.3, 0.0, 0.3)[j % 3])


def impact(at, gain=0.6):
    ti = t_axis(1.8)
    boom = np.sin(2 * np.pi * (38 + 60 * np.exp(-ti * 12)) * ti) * env(len(ti), 0.002, 0.9, 4)
    air = lowpass(rng.standard_normal(len(ti)), 2500) * env(len(ti), 0.002, 0.35, 4)
    add(boom + 0.25 * air, at, gain)


def riser(start, end, gain=0.3):
    sec = end - start
    tr = t_axis(sec)
    x = tr / sec
    f = 220 * 2 ** (2 * x)
    tone = np.sin(2 * np.pi * np.cumsum(f) / SR) * 0.3
    noise = lowpass(rng.standard_normal(len(tr)), 300 + 6000 * x ** 2)
    add((tone + noise) * x ** 2, start, gain)


# Scene 1: mails raining in, each one a tiny notification blip.
card_rng = np.random.default_rng(3)
for at in np.sort(card_rng.uniform(0.2, 3.8, 22)):
    pop(at, pitch=card_rng.choice([1320, 1480, 1760, 1980]), gain=0.07, pan=card_rng.uniform(-0.8, 0.8))
for at in np.arange(1.1, 3.6, 0.09):  # counter ticking up
    click(at, 0.05)
whoosh(0.5, 0.6, 0.18)  # headline
# Scene 2: everything is sucked in, the logo lands.
riser(3.9, 5.0, 0.28)
impact(5.0, 0.65)
chime(5.05, (69, 76, 81, 88), 0.14, 0.09)
pop(5.9, 660, 0.18)
whoosh(6.6, 0.5, 0.1)
# Window flies in.
whoosh(7.85, 1.0, 0.32, rising=False)
# Captions.
for at in (8.6, 15.2, 23.1, 31.1, 36.1):
    whoosh(at - 0.05, 0.45, 0.14)
    pop(at + 0.1, 520, 0.12)
# Cursor clicks.
for at in (9.95, 16.3, 23.85, 24.4, 24.95, 26.75, 27.85, 32.0, 32.4, 32.8, 33.2, 36.9, 38.05):
    click(at, 0.38)
# Progress bars filling.
for a, b in ((10.2, 12.5), (16.5, 18.9), (38.2, 39.2)):
    for at in np.arange(a, b, 0.12):
        click(at, 0.03)
# Badges.
chime(13.0, (76, 81), 0.12)
chime(28.3, (79, 83, 86), 0.12)
chime(34.0, (74, 78, 81), 0.12)
# Category chips bursting out.
for j in range(10):
    pop(17.9 + j * 0.07, 700 + j * 70, 0.11, pan=-0.6 + j * 0.13)
whoosh(19.05, 0.5, 0.15, rising=False)
# The big tidy-up.
impact(39.45, 0.5)
chime(39.45, (72, 76, 79, 84, 88), 0.18, 0.07)
for j in range(14):
    pop(39.5 + j * 0.05, 1500 + (j % 5) * 220, 0.05, pan=((j * 37) % 17) / 8.5 - 1)
# Outro.
whoosh(41.2, 0.9, 0.25, rising=False)
impact(41.6, 0.35)
chime(41.7, (69, 76, 81), 0.12, 0.1)
for j in range(3):
    pop(43.2 + j * 0.15, 620 + j * 120, 0.1)

# ---------------------------------------------------------------- mix


def reverb(x):
    """Cheap stereo room: a few feedback combs."""
    y = np.zeros_like(x)
    for d, g in ((1557, 0.6), (1617, 0.58), (1491, 0.56), (1422, 0.55)):
        buf = np.zeros(len(x) + d)
        for start in range(0, len(x), d):
            dry = x[start : start + d]
            seg = dry + g * buf[start : start + len(dry)]
            buf[start + d : start + d + len(seg)] = seg
        y += buf[d : d + len(x)]
    return y / 4


wet_l, wet_r = reverb(out_l), reverb(out_r)
mix_l = out_l + 0.18 * wet_l
mix_r = out_r + 0.18 * wet_r
# Remove DC and sub-rumble below ~25 Hz.
mix_l -= lowpass(mix_l, 25)
mix_r -= lowpass(mix_r, 25)
fade = np.ones(N)
fi, fo = int(0.3 * SR), int(1.2 * SR)
fade[:fi] = np.linspace(0, 1, fi)
fade[-fo:] = np.linspace(1, 0, fo)
stereo = np.stack([mix_l * fade, mix_r * fade], axis=1)
stereo = np.tanh(stereo / np.max(np.abs(stereo)) * 1.6) * 0.89  # soft limiter
pcm = (stereo * 32767).astype("<i2")
target = Path(__file__).with_name("soundtrack.wav")
with wave.open(str(target), "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(SR)
    w.writeframes(pcm.tobytes())
print(f"wrote {target}")
