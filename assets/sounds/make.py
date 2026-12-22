#!/usr/bin/env python3
"""Makes Flottille's notification sounds from nothing but sine waves: they are ours, under the
licence of the repository (AGPL-3.0-only), with nothing sampled or taken from anywhere. Short,
mono, 16 bits, 22.05 kHz, and quiet (a peak of at most 0.2 of full scale, so that a volume setting
only has to lower them). Each starts and ends at silence on a curve, so that none clicks.

    python3 assets/sounds/make.py

writes the files beside this script, and the phone's copies of them (Android wants a resource of
its own, named with `_`); the same script, run again, writes the same bytes.
"""

import math
import struct
import wave
from pathlib import Path

RATE = 22_050


def silence(seconds):
    return [0.0] * int(seconds * RATE)


def tone(samples, partials, start=0.0, attack=0.01, decay=10.0, level=1.0):
    """Adds a note at `start`: its `partials` (frequency, share, how much faster than the note it
    dies), a raised-cosine attack and an exponential decay."""
    first = int(start * RATE)
    for i in range(first, len(samples)):
        t = (i - first) / RATE
        rise = 0.5 - 0.5 * math.cos(math.pi * min(1.0, t / attack))
        samples[i] += level * rise * sum(
            share * math.exp(-t * decay * faster) * math.sin(2 * math.pi * frequency * t)
            for frequency, share, faster in partials
        )


def soft_chime():
    """The default: two low notes, C5 then G4, nearly pure, that swell in and fade."""
    out = silence(0.55)
    tone(out, [(523.25, 1.0, 1.0), (1046.5, 0.06, 2.0)], 0.0, 0.03, 8.0, 0.8)
    tone(out, [(392.0, 1.0, 1.0), (784.0, 0.06, 2.0)], 0.11, 0.04, 8.0)
    return out, 0.16


def glass():
    """A glass tapped: high, its own uneven partials, the highest gone first."""
    out = silence(0.5)
    tone(out, [(1244.5, 1.0, 1.0), (2890.0, 0.18, 2.5), (5010.0, 0.05, 5.0)], 0.0, 0.004, 10.0)
    return out, 0.12


def pop():
    """A bubble: one short note whose pitch rises."""
    out = silence(0.13)
    phase = 0.0
    for i in range(len(out)):
        t = i / RATE
        phase += 2 * math.pi * (280 + 420 * min(1.0, t / 0.07)) / RATE
        rise = 0.5 - 0.5 * math.cos(math.pi * min(1.0, t / 0.012))
        out[i] = rise * math.exp(-t * 28.0) * math.sin(phase)
    return out, 0.2


def bell():
    """A small bell: one note, its hum an octave below and its uneven partials."""
    out = silence(0.58)
    tone(
        out,
        [(330.0, 0.35, 0.8), (659.25, 1.0, 1.0), (789.0, 0.2, 1.6), (1318.5, 0.25, 2.2), (1780.0, 0.1, 3.5)],
        0.0,
        0.006,
        7.0,
    )
    return out, 0.15


def tick():
    """A tick of a wooden clock: over almost before it is heard."""
    out = silence(0.11)
    tone(out, [(1050.0, 1.0, 1.0), (1730.0, 0.35, 1.6)], 0.0, 0.002, 75.0)
    return out, 0.16


SOUNDS = {
    "soft-chime": soft_chime,
    "glass": glass,
    "pop": pop,
    "bell": bell,
    "tick": tick,
}


def finished(samples, peak):
    """At its peak, its last 60 ms (at most a third of it) brought down to silence."""
    tail = min(int(0.06 * RATE), len(samples) // 3)
    for i in range(tail):
        samples[-1 - i] *= 0.5 - 0.5 * math.cos(math.pi * i / tail)
    loudest = max(abs(sample) for sample in samples)
    return [sample / loudest * peak for sample in samples]


def write(path, samples):
    with wave.open(str(path), "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(b"".join(struct.pack("<h", round(s * 32767)) for s in samples))


def main():
    here = Path(__file__).resolve().parent
    phone = here.parent.parent / "apps/android/app/src/main/res/raw"
    phone.mkdir(exist_ok=True)
    for name, make in SOUNDS.items():
        samples = finished(*make())
        write(here / f"{name}.wav", samples)
        write(phone / f"{name.replace('-', '_')}.wav", samples)


main()
