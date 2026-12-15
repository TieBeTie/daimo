"""Generates the three interface sounds into ./sounds (no downloads, no licences to check).

    mic_on   rising sweep with a shimmer: the assistant is listening
    mic_off  falling sweep: the assistant has closed the microphone
    sent     two soft blips: your phrase was understood and sent

Run again after changing the numbers below; the files are plain 16-bit WAV.
"""

import wave
from pathlib import Path

import numpy as np

RATE = 44100
OUT = Path(__file__).resolve().parent / "sounds"


def sweep(f0, f1, dur, fm_hz=38.0, fm_depth=2.2, curve=2.0):
    t = np.arange(int(RATE * dur)) / RATE
    x = (t / dur) ** curve if curve != 1 else t / dur
    freq = f0 + (f1 - f0) * x
    phase = 2 * np.pi * np.cumsum(freq) / RATE
    tone = np.sin(phase + fm_depth * np.sin(2 * np.pi * fm_hz * t))
    tone += 0.45 * np.sin(2 * phase) + 0.2 * np.sin(3 * phase)
    attack = np.minimum(1, t / 0.012)
    release = np.minimum(1, (dur - t) / (dur * 0.55))
    return tone * attack * release


def echo(x, taps=((0.09, 0.38), (0.19, 0.2))):
    out = np.zeros(len(x) + int(RATE * 0.25))
    out[: len(x)] += x
    for delay, gain in taps:
        d = int(RATE * delay)
        out[d : d + len(x)] += gain * x
    return out


def blip(freq, dur=0.055):
    t = np.arange(int(RATE * dur)) / RATE
    env = np.minimum(1, t / 0.004) * np.exp(-t * 55)
    return (np.sin(2 * np.pi * freq * t) + 0.3 * np.sin(4 * np.pi * freq * t)) * env


def save(name, x, peak):
    x = x / np.max(np.abs(x)) * peak
    OUT.mkdir(exist_ok=True)
    with wave.open(str(OUT / f"{name}.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes((x * 32767).astype(np.int16).tobytes())


if __name__ == "__main__":
    save("mic_on", echo(sweep(380, 1900, 0.26, curve=1.8)), 0.55)
    save("mic_off", echo(sweep(1500, 260, 0.34, fm_hz=24, fm_depth=1.6, curve=0.7)), 0.55)
    gap = np.zeros(int(RATE * 0.045))
    save("sent", echo(np.concatenate([blip(1760), gap, blip(2640)]), taps=((0.07, 0.25),)), 0.32)
    print("written:", ", ".join(sorted(p.name for p in OUT.glob("*.wav"))))
