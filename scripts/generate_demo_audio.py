#!/usr/bin/env python3
"""Generate docs/media/demo.mp3 from the real bundled sound packs.

Simulates velocity-sensitive typing without needing the app: the same
recorded switch samples are mixed at soft vs. slam gain/pitch, mirroring
what Klickr's velocity tiers do (quieter + slightly lower pitch when soft,
louder + slightly higher pitch when slammed). Deterministic (fixed seed),
so re-running produces the same demo.

Timeline (~18 s):
  0.0s  Holy Panda, soft typing      (velocity: Soft)
  3.5s  Holy Panda, slam typing      (velocity: Slam, same pack)
  7.0s  Cherry MX Blue, medium      (clicky)
 10.5s  Topre, medium                (thocky)
 14.0s  Holy Panda, velocity ramp    (Soft -> Slam, accelerating)

Requires: python3 (stdlib only) + ffmpeg on PATH for MP3 encoding.
Usage:    python3 scripts/generate_demo_audio.py
"""
import math
import random
import struct
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKS = ROOT / "Klickr/Sources/KlickrCore/Resources/SoundPacks"
OUT = ROOT / "docs/media/demo.mp3"
SR = 44100
DURATION = 18.5


def load_wav(path: Path):
    with wave.open(str(path), "rb") as w:
        assert w.getframerate() == SR and w.getsampwidth() == 2, path
        ch, n = w.getnchannels(), w.getnframes()
        raw = w.readframes(n)
    samples = struct.unpack(f"<{n * ch}h", raw)
    if ch == 1:
        return [(s / 32768.0, s / 32768.0) for s in samples]
    return [(samples[i] / 32768.0, samples[i + 1] / 32768.0)
            for i in range(0, len(samples), ch)]


class Pack:
    def __init__(self, name: str):
        base = PACKS / name
        self.press = [load_wav(p) for p in sorted((base / "press").glob("alpha_*.wav"))]
        self.space = load_wav(base / "press/space.wav")
        self.enter = load_wav(base / "press/enter.wav")
        self.release = load_wav(base / "release/alpha_1.wav")
        assert self.press, name


def mix(buf, clip, start_s, gain, pitch=1.0, pan=0.0):
    """Add clip into stereo float buffer with linear-interp pitch shift."""
    start = int(start_s * SR)
    lg, rg = gain * (1.0 - max(pan, 0.0) * 0.5), gain * (1.0 + min(pan, 0.0) * 0.5)
    out_len = int(len(clip) / pitch)
    for i in range(out_len):
        pos = start + i
        if pos >= len(buf):
            break
        src = i * pitch
        j = int(src)
        frac = src - j
        a = clip[j]
        b = clip[j + 1] if j + 1 < len(clip) else a
        buf[pos][0] += (a[0] + (b[0] - a[0]) * frac) * lg
        buf[pos][1] += (a[1] + (b[1] - a[1]) * frac) * rg


def type_phrase(buf, pack, t, keys, interval, gain, pitch, rng, jitter=0.03):
    """Type `keys` keystrokes; returns end time. Space/enter every ~7 keys."""
    for i in range(keys):
        pan = rng.uniform(-0.5, 0.5)
        if i % 7 == 6:
            clip = pack.enter if i % 14 == 13 else pack.space
        else:
            clip = pack.press[rng.randrange(len(pack.press))]
        mix(buf, clip, t, gain * rng.uniform(0.9, 1.05),
            pitch * rng.uniform(0.98, 1.02), pan)
        mix(buf, pack.release, t + rng.uniform(0.07, 0.13),
            gain * 0.45, pitch, pan)
        t += interval * rng.uniform(1 - jitter / interval, 1 + jitter / interval)
    return t


def main() -> int:
    rng = random.Random(20261226)
    buf = [[0.0, 0.0] for _ in range(int(DURATION * SR))]
    panda, blue, topre = Pack("holy-panda"), Pack("cherry-mx-blue"), Pack("topre")

    type_phrase(buf, panda, 0.3, 14, 0.22, gain=0.32, pitch=0.94, rng=rng)   # soft
    type_phrase(buf, panda, 3.8, 14, 0.22, gain=1.00, pitch=1.06, rng=rng)   # slam
    type_phrase(buf, blue, 7.3, 14, 0.22, gain=0.70, pitch=1.00, rng=rng)    # clicky
    type_phrase(buf, topre, 10.8, 14, 0.22, gain=0.70, pitch=1.00, rng=rng)  # thocky
    # Velocity ramp: gain/pitch rise while typing accelerates.
    t = 14.3
    for i in range(16):
        f = i / 15
        mix(buf, panda.press[rng.randrange(len(panda.press))], t,
            gain=0.3 + 0.7 * f, pitch=0.94 + 0.12 * f, pan=rng.uniform(-0.5, 0.5))
        t += 0.26 - 0.13 * f

    peak = max(max(abs(l), abs(r)) for l, r in buf) or 1.0
    scale = 0.89 / peak  # ~-1 dBFS ceiling, no clipping
    frames = b"".join(
        struct.pack("<hh", int(max(-1, min(1, l * scale)) * 32767),
                    int(max(-1, min(1, r * scale)) * 32767))
        for l, r in buf)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as tmp:
        tmp_path = tmp.name
    with wave.open(tmp_path, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(frames)
    subprocess.run(
        ["ffmpeg", "-y", "-v", "error", "-i", tmp_path,
         "-codec:a", "libmp3lame", "-b:a", "160k",
         "-metadata", "title=Klickr demo - velocity-sensitive keyboard sounds",
         "-metadata", "artist=Klickr (SanjeevAryanUni)",
         str(OUT)], check=True)
    Path(tmp_path).unlink(missing_ok=True)
    print(f"Wrote {OUT} ({OUT.stat().st_size} bytes, {DURATION:.1f}s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
