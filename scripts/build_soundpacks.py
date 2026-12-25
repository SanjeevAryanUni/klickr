#!/usr/bin/env python3
"""Build Klickr's studio-recorded SoundPacks library (Schema v2).

Decodes verified open-license keyboard recording sources with macOS `afconvert`,
applies DC removal, crisp transient onset trimming (< 0.5 ms lead silence),
natural tail trimming with cosine fade-outs, consistent peak-capped RMS
normalization (zero clipping), writes verbatim per-pack LICENSE files and
Schema v2 `manifest.json` files, and runs a full automated QA verification pass.

Usage:
    python3 scripts/build_soundpacks.py --sources-dir /tmp/klickr_sources
    python3 scripts/build_soundpacks.py --verify-only
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import wave
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple

SAMPLE_RATE = 44100
NUM_CHANNELS = 2
SAMPLE_WIDTH = 2  # 16-bit LE PCM
INT16_MAX = 32767
CLIP_THRESHOLD = 32760

# Peak ceiling: -2.5 dBFS (leaves ample headroom for AVAudioEngine chord summing).
PEAK_CEILING_DBFS = -2.5
PEAK_CEILING_LINEAR = 10.0 ** (PEAK_CEILING_DBFS / 20.0)  # ~0.74989
MAX_GAIN_DB = 30.0
MAX_GAIN_LINEAR = 10.0 ** (MAX_GAIN_DB / 20.0)

# Target RMS levels (dBFS) for consistent pack-to-pack loudness balancing.
TARGET_RMS_DBFS: Dict[Tuple[str, str], float] = {
    ("press", "alpha"): -25.5,
    ("press", "space"): -24.5,
    ("press", "enter"): -24.8,
    ("press", "backspace"): -25.8,
    ("press", "modifier"): -26.5,
    ("release", "alpha"): -30.5,
    ("release", "space"): -29.5,
    ("release", "enter"): -29.8,
    ("release", "backspace"): -30.5,
    ("release", "modifier"): -31.2,
}

# Trimming constants
LEAD_THRESHOLD_RATIO = 0.02   # 2% of peak marks transient onset
LEAD_PRE_ROLL_FRAMES = 4      # 0.09 ms at 44.1 kHz
MICRO_FADE_IN_FRAMES = 4      # 0.09 ms anti-click ramp
TRAIL_THRESHOLD_RATIO = 0.008 # -42 dB relative to peak
TRAIL_POST_ROLL_MS = 15.0
MAX_FADE_OUT_MS = 8.0
MIN_DURATION_MS = 10.0
DEFAULT_MAX_PRESS_MS = 220.0
DEFAULT_MAX_LARGE_PRESS_MS = 280.0
DEFAULT_MAX_RELEASE_MS = 180.0
MAX_BUNDLE_BYTES = 10 * 1024 * 1024  # 10 MB budget

REQUIRED_KEY_GROUPS = ["alpha", "modifier", "space", "enter", "backspace"]


@dataclass(frozen=True)
class DerivedSpec:
    """Subtle acoustic variation used only when a source lacks a dedicated key."""
    source_rel: str
    pitch_ratio: float
    lowpass_cutoff_hz: Optional[float] = None


@dataclass(frozen=True)
class PackSpec:
    pack_id: str
    name: str
    switch_type: str
    description: str
    author: str
    license_name: str
    source_url: str
    source_kind: str  # "kbsim" | "neo"
    source_subdir: str
    press_alpha: Sequence[str]
    press_space: str | DerivedSpec
    press_enter: str | DerivedSpec
    press_backspace: str | DerivedSpec
    press_modifier: str | DerivedSpec
    release_alpha: Sequence[str] = field(default_factory=tuple)
    release_space: Optional[str | DerivedSpec] = None
    release_enter: Optional[str | DerivedSpec] = None
    release_backspace: Optional[str | DerivedSpec] = None
    release_modifier: Optional[str | DerivedSpec] = None
    enter_max_ms: float = DEFAULT_MAX_LARGE_PRESS_MS


def _kbsim_pack(
    pack_id: str,
    name: str,
    switch_type: str,
    description: str,
    subdir: str,
    has_dedicated_large_keys: bool = True,
    extra_release_alpha: Sequence[str] = (),
    press_alpha_override: Optional[Sequence[str]] = None,
) -> PackSpec:
    alpha_press = (
        tuple(press_alpha_override)
        if press_alpha_override is not None
        else tuple(f"press/GENERIC_R{i}.mp3" for i in range(5))
    )
    alpha_rel = ("release/GENERIC.mp3",) + tuple(extra_release_alpha)

    if has_dedicated_large_keys:
        p_space: str | DerivedSpec = "press/SPACE.mp3"
        p_enter: str | DerivedSpec = "press/ENTER.mp3"
        p_back: str | DerivedSpec = "press/BACKSPACE.mp3"
        r_space: Optional[str | DerivedSpec] = "release/SPACE.mp3"
        r_enter: Optional[str | DerivedSpec] = "release/ENTER.mp3"
        r_back: Optional[str | DerivedSpec] = "release/BACKSPACE.mp3"
    else:
        # Cherry MX Blue in tplai/kbsim provides 5 alpha takes + 1 alpha release only.
        # Derive subtle, acoustically distinct larger-key profiles rather than duplicating alpha_1.
        p_space = DerivedSpec("press/GENERIC_R2.mp3", pitch_ratio=0.84, lowpass_cutoff_hz=4200.0)
        p_enter = DerivedSpec("press/GENERIC_R3.mp3", pitch_ratio=0.90, lowpass_cutoff_hz=5200.0)
        p_back = DerivedSpec("press/GENERIC_R4.mp3", pitch_ratio=0.94, lowpass_cutoff_hz=6400.0)
        r_space = DerivedSpec("release/GENERIC.mp3", pitch_ratio=0.84, lowpass_cutoff_hz=3800.0)
        r_enter = DerivedSpec("release/GENERIC.mp3", pitch_ratio=0.90, lowpass_cutoff_hz=4800.0)
        r_back = DerivedSpec("release/GENERIC.mp3", pitch_ratio=0.94, lowpass_cutoff_hz=5800.0)

    # tplai/kbsim does not include a separate modifier key recording; derive a subtle
    # warmer/heavier stabilized key variation from GENERIC_R1/release GENERIC.
    p_mod = DerivedSpec("press/GENERIC_R1.mp3", pitch_ratio=0.95, lowpass_cutoff_hz=6000.0)
    r_mod = DerivedSpec("release/GENERIC.mp3", pitch_ratio=0.96, lowpass_cutoff_hz=5600.0)

    return PackSpec(
        pack_id=pack_id,
        name=name,
        switch_type=switch_type,
        description=description,
        author="Thomas Lai (kbsim)",
        license_name="MIT",
        source_url="https://github.com/tplai/kbsim",
        source_kind="kbsim",
        source_subdir=subdir,
        press_alpha=alpha_press,
        press_space=p_space,
        press_enter=p_enter,
        press_backspace=p_back,
        press_modifier=p_mod,
        release_alpha=alpha_rel,
        release_space=r_space,
        release_enter=r_enter,
        release_backspace=r_back,
        release_modifier=r_mod,
    )


PACK_SPECS: List[PackSpec] = [
    # --- Tactile (3) ---
    _kbsim_pack(
        pack_id="holy-panda",
        name="Holy Panda",
        switch_type="Tactile",
        description="Deep, rounded tactile bump with crisp bottom-out thock.",
        subdir="holypanda",
    ),
    _kbsim_pack(
        pack_id="cherry-mx-brown",
        name="Cherry MX Brown",
        switch_type="Tactile",
        description="Gentle everyday tactile bump with balanced, subdued clack.",
        subdir="mxbrown",
    ),
    _kbsim_pack(
        pack_id="topre",
        name="Topre",
        switch_type="Tactile",
        description="Electrostatic capacitive dome delivering velvety, deep thock.",
        subdir="topre",
    ),
    # --- Clicky (3) ---
    _kbsim_pack(
        pack_id="cherry-mx-blue",
        name="Cherry MX Blue",
        switch_type="Clicky",
        description="Iconic click-jacket switch with sharp tactile snap.",
        subdir="mxblue",
        has_dedicated_large_keys=False,
    ),
    _kbsim_pack(
        pack_id="kailh-box-navy",
        name="Kailh Box Navy",
        switch_type="Clicky",
        description="Heavy click-bar switch with thick, resonant double click.",
        subdir="boxnavy",
    ),
    _kbsim_pack(
        pack_id="skcm-blue-alps",
        name="SKCM Blue Alps",
        switch_type="Clicky",
        description="Vintage tactile click-leaf switch prized for woody crispness.",
        subdir="bluealps",
        extra_release_alpha=("release/GENERIC_long.mp3",),
    ),
    # --- Linear (6) ---
    _kbsim_pack(
        pack_id="gateron-black-ink",
        name="Gateron Black Ink",
        switch_type="Linear",
        description="Deep, muted smoky-housing linear with creamy bottom-out.",
        subdir="blackink",
        # Upstream press/GENERIC_R2.mp3 and GENERIC_R3.mp3 are byte-identical; skip R3.
        press_alpha_override=(
            "press/GENERIC_R0.mp3",
            "press/GENERIC_R1.mp3",
            "press/GENERIC_R2.mp3",
            "press/GENERIC_R4.mp3",
        ),
    ),
    _kbsim_pack(
        pack_id="gateron-red-ink",
        name="Gateron Red Ink",
        switch_type="Linear",
        description="Lightweight, fluid linear switch with clean housing acoustics.",
        subdir="redink",
    ),
    _kbsim_pack(
        pack_id="alpaca",
        name="Alpaca",
        switch_type="Linear",
        description="Smooth custom linear with crisp, poppy nylon top-out.",
        subdir="alpaca",
    ),
    _kbsim_pack(
        pack_id="nk-cream",
        name="NovelKeys Cream",
        switch_type="Linear",
        description="All-POM housing linear known for its signature woody clack.",
        subdir="cream",
    ),
    _kbsim_pack(
        pack_id="cherry-mx-black",
        name="Cherry MX Black",
        switch_type="Linear",
        description="Heavy, classic linear bottom-out with solid resonance.",
        subdir="mxblack",
    ),
    _kbsim_pack(
        pack_id="turquoise-tealios",
        name="Tealios V2",
        switch_type="Linear",
        description="Silky-smooth custom linear with bright, clean acoustics.",
        subdir="turquoise",
    ),
    # --- Vintage (2) ---
    _kbsim_pack(
        pack_id="buckling-spring",
        name="Buckling Spring",
        switch_type="Vintage",
        description="Classic IBM Model M buckling spring with metallic ping.",
        subdir="buckling",
    ),
    PackSpec(
        pack_id="typewriter",
        name="1960s Typewriter",
        switch_type="Vintage",
        description="Authentic 1960s mechanical typewriter strike with carriage return.",
        author="Spring_Tide (Freesound) via neo-typewriter-sounds",
        license_name="CC0-1.0",
        source_url="https://freesound.org/s/259498/",
        source_kind="neo",
        source_subdir="1960s-mechanical-typewriter",
        # down_1 == backspace_down_0 and down_2 == backspace_down_1 upstream; exclude duplicates.
        press_alpha=("down_0.wav", "down_3.wav", "down_4.wav", "down_5.wav"),
        press_space="space_down_1.wav",
        press_enter="return_down_0.wav",
        press_backspace="backspace_down_0.wav",
        press_modifier="modifier_down_0.wav",
        # up_*.wav in the upstream pack are 20 ms of digital silence; omit releases honestly.
        release_alpha=(),
        enter_max_ms=380.0,
    ),
]


def default_output_dir() -> Path:
    repo_root = Path(__file__).resolve().parent.parent
    return repo_root / "Klickr" / "Sources" / "KlickrCore" / "Resources" / "SoundPacks"


def decode_to_stereo_float(src_path: Path, tmp_dir: Path, tag: str) -> List[Tuple[float, float]]:
    """Decode any audio file supported by macOS afconvert into 44.1 kHz stereo floats."""
    if not src_path.is_file():
        raise FileNotFoundError(f"Missing source audio file: {src_path}")

    tmp_wav = tmp_dir / f"{tag}.wav"
    cmd = [
        "afconvert",
        "-f",
        "WAVE",
        "-d",
        f"LEI16@{SAMPLE_RATE}",
        "-c",
        str(NUM_CHANNELS),
        str(src_path),
        str(tmp_wav),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"afconvert failed for {src_path}: {proc.stderr.strip()}")

    with wave.open(str(tmp_wav), "rb") as wav:
        if (
            wav.getframerate() != SAMPLE_RATE
            or wav.getnchannels() != NUM_CHANNELS
            or wav.getsampwidth() != SAMPLE_WIDTH
        ):
            raise RuntimeError(f"Unexpected decoded WAV format for {src_path}")
        raw = wav.readframes(wav.getnframes())

    if not raw:
        raise ValueError(f"Decoded audio is empty: {src_path}")

    ints = struct.unpack(f"<{len(raw) // 2}h", raw)
    scale = 1.0 / 32768.0
    frames: List[Tuple[float, float]] = [
        (ints[i] * scale, ints[i + 1] * scale) for i in range(0, len(ints), 2)
    ]
    return frames


def remove_dc_offset(frames: List[Tuple[float, float]]) -> List[Tuple[float, float]]:
    if not frames:
        return frames
    n = float(len(frames))
    mean_l = sum(l for l, _ in frames) / n
    mean_r = sum(r for _, r in frames) / n
    return [(l - mean_l, r - mean_r) for l, r in frames]


def apply_pitch_and_lowpass(
    frames: List[Tuple[float, float]],
    pitch_ratio: float,
    lowpass_cutoff_hz: Optional[float],
) -> List[Tuple[float, float]]:
    """Resample cleanly using Catmull-Rom cubic interpolation + gentle one-pole lowpass."""
    n = len(frames)
    if n < 4:
        return frames

    def _cubic(y0: float, y1: float, y2: float, y3: float, t: float) -> float:
        a0 = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3
        a1 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3
        a2 = -0.5 * y0 + 0.5 * y2
        a3 = y1
        return ((a0 * t + a1) * t + a2) * t + a3

    out_len = max(1, int(round(n / pitch_ratio)))
    resampled: List[Tuple[float, float]] = []
    for i in range(out_len):
        pos = i * pitch_ratio
        idx = int(math.floor(pos))
        t = pos - idx
        i0 = max(0, min(n - 1, idx - 1))
        i1 = max(0, min(n - 1, idx))
        i2 = max(0, min(n - 1, idx + 1))
        i3 = max(0, min(n - 1, idx + 2))
        l = _cubic(frames[i0][0], frames[i1][0], frames[i2][0], frames[i3][0], t)
        r = _cubic(frames[i0][1], frames[i1][1], frames[i2][1], frames[i3][1], t)
        resampled.append((l, r))

    if lowpass_cutoff_hz is None:
        return resampled

    dt = 1.0 / SAMPLE_RATE
    rc = 1.0 / (2.0 * math.pi * lowpass_cutoff_hz)
    alpha = dt / (rc + dt)
    yl, yr = 0.0, 0.0
    filtered: List[Tuple[float, float]] = []
    for l, r in resampled:
        yl += alpha * (l - yl)
        yr += alpha * (r - yr)
        filtered.append((yl, yr))
    return filtered


def trim_and_fade(
    frames: List[Tuple[float, float]],
    max_duration_ms: float,
) -> List[Tuple[float, float]]:
    if not frames:
        raise ValueError("Cannot trim empty audio")

    peak = max(max(abs(l), abs(r)) for l, r in frames)
    if peak < 1e-6:
        raise ValueError("Audio contains only digital silence")

    # 1. Trim leading silence to < 0.5 ms before transient onset.
    lead_thresh = max(peak * LEAD_THRESHOLD_RATIO, 1e-4)
    onset = 0
    for i, (l, r) in enumerate(frames):
        if max(abs(l), abs(r)) >= lead_thresh:
            onset = i
            break
    start = max(0, onset - LEAD_PRE_ROLL_FRAMES)

    # 2. Trim excessive trailing silence while preserving natural ring.
    trail_thresh = max(peak * TRAIL_THRESHOLD_RATIO, 1e-4)
    last_active = len(frames) - 1
    for i in range(len(frames) - 1, start, -1):
        l, r = frames[i]
        if max(abs(l), abs(r)) >= trail_thresh:
            last_active = i
            break

    post_roll = int(round(TRAIL_POST_ROLL_MS * SAMPLE_RATE / 1000.0))
    end = min(len(frames), last_active + 1 + post_roll)

    max_frames = int(round(max_duration_ms * SAMPLE_RATE / 1000.0))
    min_frames = min(len(frames) - start, int(round(MIN_DURATION_MS * SAMPLE_RATE / 1000.0)))
    end = min(end, start + max_frames)
    end = max(end, start + min_frames)
    end = min(end, len(frames))

    trimmed = list(frames[start:end])
    n = len(trimmed)

    # 3. Tiny anti-click micro-fade-in kept strictly within pre-roll so an onset
    # already sitting at frame 0 is never attenuated below the onset threshold.
    pre_roll_actual = onset - start
    if pre_roll_actual > 0:
        fade_in = min(MICRO_FADE_IN_FRAMES, pre_roll_actual, n // 4)
        for i in range(fade_in):
            gain = (i + 1) / float(fade_in + 1)
            l, r = trimmed[i]
            trimmed[i] = (l * gain, r * gain)

    # 4. Smooth cosine fade-out (up to 8 ms, or 20% for very short upstrokes).
    max_fade_out = int(round(MAX_FADE_OUT_MS * SAMPLE_RATE / 1000.0))
    fade_out = max(16, min(max_fade_out, int(n * 0.20)))
    fade_out = min(fade_out, n)
    if fade_out > 1:
        for i in range(fade_out):
            pos = i / float(fade_out - 1)
            gain = 0.5 * (1.0 + math.cos(math.pi * pos))
            idx = n - fade_out + i
            l, r = trimmed[idx]
            trimmed[idx] = (l * gain, r * gain)

    return trimmed


def normalize_frames(
    frames: List[Tuple[float, float]],
    target_rms_dbfs: float,
) -> List[Tuple[float, float]]:
    peak = max(max(abs(l), abs(r)) for l, r in frames)
    if peak < 1e-6:
        raise ValueError("Cannot normalize silent audio")

    sq_sum = sum(l * l + r * r for l, r in frames)
    rms = math.sqrt(sq_sum / (2.0 * len(frames)))
    target_rms = 10.0 ** (target_rms_dbfs / 20.0)

    desired_gain = target_rms / max(rms, 1e-8)
    peak_limited_gain = PEAK_CEILING_LINEAR / peak
    gain = min(desired_gain, peak_limited_gain, MAX_GAIN_LINEAR)

    return [(l * gain, r * gain) for l, r in frames]


def write_wav(path: Path, frames: List[Tuple[float, float]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    pcm: List[int] = []
    safe_limit = CLIP_THRESHOLD - 1
    for l, r in frames:
        il = max(-safe_limit, min(safe_limit, int(round(l * INT16_MAX))))
        ir = max(-safe_limit, min(safe_limit, int(round(r * INT16_MAX))))
        pcm.append(il)
        pcm.append(ir)

    with wave.open(str(path), "wb") as wav:
        wav.setnchannels(NUM_CHANNELS)
        wav.setsampwidth(SAMPLE_WIDTH)
        wav.setframerate(SAMPLE_RATE)
        wav.writeframes(struct.pack(f"<{len(pcm)}h", *pcm))


def load_license_text(spec: PackSpec, sources_dir: Path, cc0_file: Path) -> str:
    if spec.source_kind == "kbsim":
        lic_path = sources_dir / "kbsim" / "LICENSE.md"
        if not lic_path.is_file():
            raise FileNotFoundError(f"Missing upstream MIT license: {lic_path}")
        body = lic_path.read_text(encoding="utf-8").strip()
        return (
            f"Upstream source: {spec.source_url}\n"
            f"License: MIT\n"
            f"Profile directory: src/assets/audio/{spec.source_subdir}\n"
            f"\n"
            f"{body}\n"
        )

    if spec.source_kind == "neo":
        credits_path = sources_dir / "neo-typewriter-sounds" / "sounds" / spec.source_subdir / "CREDITS.txt"
        if not credits_path.is_file():
            raise FileNotFoundError(f"Missing upstream CREDITS.txt: {credits_path}")
        credits_txt = credits_path.read_text(encoding="utf-8").strip()
        if not cc0_file.is_file():
            raise FileNotFoundError(
                f"Missing CC0 1.0 legal code file at {cc0_file}. "
                "Provide --cc0-license-file pointing to CC0 1.0 legalcode.txt."
            )
        cc0_txt = cc0_file.read_text(encoding="utf-8").strip()
        return (
            f"Upstream adaptation: https://github.com/tomdrops/neo-typewriter-sounds\n"
            f"Original recording: {spec.source_url}\n"
            f"License: CC0 1.0 Universal\n"
            f"\n"
            f"{credits_txt}\n"
            f"\n"
            f"{'=' * 72}\n"
            f"\n"
            f"{cc0_txt}\n"
        )

    raise ValueError(f"Unknown source_kind: {spec.source_kind}")


def resolve_pack_root(spec: PackSpec, sources_dir: Path) -> Path:
    if spec.source_kind == "kbsim":
        return sources_dir / "kbsim" / "src" / "assets" / "audio" / spec.source_subdir
    if spec.source_kind == "neo":
        return sources_dir / "neo-typewriter-sounds" / "sounds" / spec.source_subdir
    raise ValueError(f"Unknown source_kind: {spec.source_kind}")


def process_audio_item(
    item: str | DerivedSpec,
    pack_src_root: Path,
    tmp_dir: Path,
    tag: str,
    phase: str,
    group: str,
    max_duration_ms: float,
    out_path: Path,
) -> None:
    if isinstance(item, DerivedSpec):
        frames = decode_to_stereo_float(pack_src_root / item.source_rel, tmp_dir, tag)
        frames = remove_dc_offset(frames)
        frames = apply_pitch_and_lowpass(frames, item.pitch_ratio, item.lowpass_cutoff_hz)
    else:
        frames = decode_to_stereo_float(pack_src_root / item, tmp_dir, tag)
        frames = remove_dc_offset(frames)

    frames = trim_and_fade(frames, max_duration_ms=max_duration_ms)
    target_rms = TARGET_RMS_DBFS[(phase, group)]
    frames = normalize_frames(frames, target_rms_dbfs=target_rms)
    write_wav(out_path, frames)


def build_pack(spec: PackSpec, sources_dir: Path, output_dir: Path, cc0_file: Path) -> None:
    pack_src_root = resolve_pack_root(spec, sources_dir)
    if not pack_src_root.is_dir():
        raise FileNotFoundError(f"Source pack directory not found: {pack_src_root}")

    pack_dst = output_dir / spec.pack_id
    pack_dst.mkdir(parents=True, exist_ok=True)

    press_map: Dict[str, List[str]] = {g: [] for g in REQUIRED_KEY_GROUPS}
    release_map: Dict[str, List[str]] = {}

    with tempfile.TemporaryDirectory(prefix=f"klickr_{spec.pack_id}_") as td:
        tmp_dir = Path(td)

        # Press alpha variations (up to 5)
        for idx, rel in enumerate(spec.press_alpha[:5], start=1):
            out_rel = f"press/alpha_{idx}.wav"
            process_audio_item(
                rel,
                pack_src_root,
                tmp_dir,
                tag=f"p_alpha_{idx}",
                phase="press",
                group="alpha",
                max_duration_ms=DEFAULT_MAX_PRESS_MS,
                out_path=pack_dst / out_rel,
            )
            press_map["alpha"].append(out_rel)

        # Press special keys
        large_specs: List[Tuple[str, str | DerivedSpec, float]] = [
            ("space", spec.press_space, DEFAULT_MAX_LARGE_PRESS_MS),
            ("enter", spec.press_enter, spec.enter_max_ms),
            ("backspace", spec.press_backspace, DEFAULT_MAX_PRESS_MS),
            ("modifier", spec.press_modifier, DEFAULT_MAX_PRESS_MS),
        ]
        for group, item, max_ms in large_specs:
            out_rel = f"press/{group}.wav"
            process_audio_item(
                item,
                pack_src_root,
                tmp_dir,
                tag=f"p_{group}",
                phase="press",
                group=group,
                max_duration_ms=max_ms,
                out_path=pack_dst / out_rel,
            )
            press_map[group].append(out_rel)

        # Release sounds (if present)
        if spec.release_alpha:
            release_map = {g: [] for g in REQUIRED_KEY_GROUPS}
            for idx, rel in enumerate(spec.release_alpha[:5], start=1):
                out_rel = f"release/alpha_{idx}.wav"
                process_audio_item(
                    rel,
                    pack_src_root,
                    tmp_dir,
                    tag=f"r_alpha_{idx}",
                    phase="release",
                    group="alpha",
                    max_duration_ms=DEFAULT_MAX_RELEASE_MS,
                    out_path=pack_dst / out_rel,
                )
                release_map["alpha"].append(out_rel)

            rel_specials: List[Tuple[str, Optional[str | DerivedSpec]]] = [
                ("space", spec.release_space),
                ("enter", spec.release_enter),
                ("backspace", spec.release_backspace),
                ("modifier", spec.release_modifier),
            ]
            for group, item in rel_specials:
                if item is None:
                    continue
                out_rel = f"release/{group}.wav"
                process_audio_item(
                    item,
                    pack_src_root,
                    tmp_dir,
                    tag=f"r_{group}",
                    phase="release",
                    group=group,
                    max_duration_ms=DEFAULT_MAX_RELEASE_MS,
                    out_path=pack_dst / out_rel,
                )
                release_map[group].append(out_rel)

    sounds_obj: Dict[str, Dict[str, List[str]]] = {"press": press_map}
    if release_map:
        sounds_obj["release"] = release_map

    manifest = {
        "schemaVersion": 2,
        "id": spec.pack_id,
        "name": spec.name,
        "type": spec.switch_type,
        "description": spec.description,
        "author": spec.author,
        "license": spec.license_name,
        "sourceURL": spec.source_url,
        "keyGroups": REQUIRED_KEY_GROUPS,
        "sounds": sounds_obj,
    }
    (pack_dst / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    license_text = load_license_text(spec, sources_dir, cc0_file)
    (pack_dst / "LICENSE").write_text(license_text, encoding="utf-8")


def analyze_wav(wav_path: Path) -> Dict[str, object]:
    with wave.open(str(wav_path), "rb") as w:
        sr = w.getframerate()
        nch = w.getnchannels()
        sw = w.getsampwidth()
        nf = w.getnframes()
        raw = w.readframes(nf)

    ints = struct.unpack(f"<{len(raw) // 2}h", raw)
    peak_int = max((abs(s) for s in ints), default=0)
    peak = peak_int / 32768.0
    rms = math.sqrt(sum(s * s for s in ints) / max(1, len(ints))) / 32768.0
    clipped = sum(1 for s in ints if abs(s) >= CLIP_THRESHOLD)

    lead_thresh = max(peak_int * LEAD_THRESHOLD_RATIO, 3.0)
    onset = 0
    for frame_idx in range(nf):
        l = abs(ints[frame_idx * nch])
        r = abs(ints[frame_idx * nch + (1 if nch > 1 else 0)])
        if max(l, r) >= lead_thresh:
            onset = frame_idx
            break

    lead_ms = (onset / sr) * 1000.0 if sr > 0 else 999.0
    dur_ms = (nf / sr) * 1000.0 if sr > 0 else 0.0
    peak_db = 20.0 * math.log10(peak) if peak > 0 else -120.0
    rms_db = 20.0 * math.log10(rms) if rms > 0 else -120.0
    sha = hashlib.sha256(wav_path.read_bytes()).hexdigest()

    return {
        "sr": sr,
        "nch": nch,
        "sw": sw,
        "dur_ms": dur_ms,
        "lead_ms": lead_ms,
        "peak_db": peak_db,
        "rms_db": rms_db,
        "clipped": clipped,
        "sha": sha,
        "bytes": wav_path.stat().st_size,
    }


def verify_library(output_dir: Path) -> bool:
    if not output_dir.is_dir():
        print(f"FAIL: Output directory does not exist: {output_dir}")
        return False

    pack_dirs = sorted(p for p in output_dir.iterdir() if p.is_dir())
    if not pack_dirs:
        print(f"FAIL: No pack directories found in {output_dir}")
        return False

    total_bytes = 0
    total_files = 0
    failures: List[str] = []
    alpha_press_rms: List[Tuple[str, float]] = []
    alpha_rel_rms: List[Tuple[str, float]] = []

    print(
        f"\n{'PACK':20s} {'TYPE':8s} {'LIC':7s} {'WAVS':>4s} {'SIZE':>7s} "
        f"{'MAX_LEAD':>8s} {'PK_RANGE':>13s} {'ALPHA_RMS':>10s} {'REL_RMS':>9s} "
        f"{'CLIP':>4s} {'DUP':>3s} {'MISS':>4s} {'ORPH':>4s}"
    )
    print("-" * 116)

    for pdir in pack_dirs:
        manifest_path = pdir / "manifest.json"
        license_path = pdir / "LICENSE"
        if not manifest_path.is_file():
            failures.append(f"{pdir.name}: missing manifest.json")
            continue
        if not license_path.is_file() or license_path.stat().st_size < 100:
            failures.append(f"{pdir.name}: missing or too-small LICENSE file")

        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        for key in ("schemaVersion", "id", "name", "type", "description", "author", "license", "sourceURL", "keyGroups", "sounds"):
            if key not in manifest:
                failures.append(f"{pdir.name}: manifest missing key '{key}'")
        if manifest.get("schemaVersion") != 2:
            failures.append(f"{pdir.name}: schemaVersion != 2")
        if manifest.get("id") != pdir.name:
            failures.append(f"{pdir.name}: manifest id '{manifest.get('id')}' != folder name")

        referenced: List[str] = []
        sounds = manifest.get("sounds", {})
        press_alpha_refs = set(sounds.get("press", {}).get("alpha", []))
        rel_alpha_refs = set(sounds.get("release", {}).get("alpha", []))

        for phase in ("press", "release"):
            phase_map = sounds.get(phase, {})
            if not isinstance(phase_map, dict):
                continue
            for _group, paths in phase_map.items():
                for rel in paths:
                    if rel.startswith("/") or ".." in Path(rel).parts:
                        failures.append(f"{pdir.name}: unsafe manifest path '{rel}'")
                    referenced.append(rel)

        actual_wavs = sorted(
            str(p.relative_to(pdir)).replace(os.sep, "/")
            for p in pdir.rglob("*.wav")
        )
        ref_set = set(referenced)
        actual_set = set(actual_wavs)
        missing = sorted(ref_set - actual_set)
        orphans = sorted(actual_set - ref_set)

        if missing:
            failures.append(f"{pdir.name}: missing files {missing}")
        if orphans:
            failures.append(f"{pdir.name}: orphaned WAVs {orphans}")

        # Also check for non-manifest stray files (only manifest.json, LICENSE, and referenced WAVs allowed)
        for item in pdir.rglob("*"):
            if item.is_file():
                rel = str(item.relative_to(pdir)).replace(os.sep, "/")
                if rel not in ("manifest.json", "LICENSE") and rel not in ref_set:
                    failures.append(f"{pdir.name}: unexpected stray file '{rel}'")

        pack_bytes = sum(f.stat().st_size for f in pdir.rglob("*") if f.is_file())
        total_bytes += pack_bytes
        total_files += len(actual_wavs)

        max_lead = 0.0
        min_pk, max_pk = 0.0, -120.0
        p_rms_vals: List[float] = []
        r_rms_vals: List[float] = []
        clipped_total = 0
        hashes: Dict[str, List[str]] = {}

        for rel in sorted(ref_set & actual_set):
            info = analyze_wav(pdir / rel)
            if (info["sr"], info["nch"], info["sw"]) != (SAMPLE_RATE, NUM_CHANNELS, SAMPLE_WIDTH):
                failures.append(f"{pdir.name}/{rel}: bad format {info['sr']}Hz {info['nch']}ch {info['sw']*8}bit")
            dur_ms = float(info["dur_ms"])
            lead_ms = float(info["lead_ms"])
            pk_db = float(info["peak_db"])
            rms_db = float(info["rms_db"])
            if dur_ms < 8.0:
                failures.append(f"{pdir.name}/{rel}: too short ({dur_ms:.1f} ms)")
            if lead_ms >= 1.0:
                failures.append(f"{pdir.name}/{rel}: lead silence {lead_ms:.2f} ms >= 1.0 ms")
            if pk_db > PEAK_CEILING_DBFS + 0.1:
                failures.append(f"{pdir.name}/{rel}: peak {pk_db:.2f} dBFS exceeds ceiling")

            max_lead = max(max_lead, lead_ms)
            min_pk = min(min_pk, pk_db)
            max_pk = max(max_pk, pk_db)
            clipped_total += int(info["clipped"])
            hashes.setdefault(str(info["sha"]), []).append(rel)

            if rel in press_alpha_refs:
                p_rms_vals.append(rms_db)
            if rel in rel_alpha_refs:
                r_rms_vals.append(rms_db)

        dup_count = sum(len(v) - 1 for v in hashes.values() if len(v) > 1)
        if clipped_total > 0:
            failures.append(f"{pdir.name}: {clipped_total} clipped samples")
        if dup_count > 0:
            dups = {k[:8]: v for k, v in hashes.items() if len(v) > 1}
            failures.append(f"{pdir.name}: {dup_count} duplicate WAVs {dups}")

        avg_p_rms = sum(p_rms_vals) / len(p_rms_vals) if p_rms_vals else -120.0
        avg_r_rms = sum(r_rms_vals) / len(r_rms_vals) if r_rms_vals else None
        alpha_press_rms.append((pdir.name, avg_p_rms))
        if avg_r_rms is not None:
            alpha_rel_rms.append((pdir.name, avg_r_rms))

        rel_str = f"{avg_r_rms:6.1f} dB" if avg_r_rms is not None else "    —    "
        print(
            f"{pdir.name:20s} {manifest.get('type','?'):8s} {manifest.get('license','?'):7s} "
            f"{len(actual_wavs):4d} {pack_bytes/1024:6.0f}K "
            f"{max_lead:6.2f}ms {min_pk:5.1f}..{max_pk:4.1f}dB "
            f"{avg_p_rms:7.1f} dB {rel_str} "
            f"{clipped_total:4d} {dup_count:3d} {len(missing):4d} {len(orphans):4d}"
        )

    print("-" * 116)
    p_vals = [v for _, v in alpha_press_rms]
    r_vals = [v for _, v in alpha_rel_rms]
    p_spread = max(p_vals) - min(p_vals)
    r_spread = (max(r_vals) - min(r_vals)) if r_vals else 0.0
    print(
        f"TOTAL: {len(pack_dirs)} packs, {total_files} WAVs, "
        f"{total_bytes / (1024 * 1024):.2f} MB (budget < {MAX_BUNDLE_BYTES / (1024 * 1024):.0f} MB)"
    )
    print(
        f"LOUDNESS SPREAD: press alpha {min(p_vals):.1f}..{max(p_vals):.1f} dBFS (span {p_spread:.1f} dB) | "
        f"release alpha {min(r_vals):.1f}..{max(r_vals):.1f} dBFS (span {r_spread:.1f} dB)"
    )

    if total_bytes >= MAX_BUNDLE_BYTES:
        failures.append(f"Bundle size {total_bytes} exceeds budget {MAX_BUNDLE_BYTES}")

    if failures:
        print("\nVERIFICATION FAILED:")
        for f in failures:
            print(f"  - {f}")
        return False

    print("\nVERIFICATION PASSED: 0 clipped, 0 missing, 0 orphans, 0 duplicates, all lead silence < 1.0 ms.")
    return True


def main() -> int:
    parser = argparse.ArgumentParser(description="Build and verify Klickr SoundPacks (Schema v2).")
    parser.add_argument(
        "--sources-dir",
        type=Path,
        default=Path(tempfile.gettempdir()) / "klickr_sources",
        help="Directory containing cloned upstream repos (kbsim, neo-typewriter-sounds).",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=default_output_dir(),
        help="Destination SoundPacks resource directory.",
    )
    parser.add_argument(
        "--cc0-license-file",
        type=Path,
        default=None,
        help="Path to verbatim CC0 1.0 legalcode.txt (defaults to <sources-dir>/CC0-1.0.txt).",
    )
    parser.add_argument(
        "--verify-only",
        action="store_true",
        help="Skip building and only verify existing SoundPacks output.",
    )
    args = parser.parse_args()

    output_dir: Path = args.output_dir.resolve()
    if not args.verify_only:
        sources_dir: Path = args.sources_dir.resolve()
        cc0_file: Path = (args.cc0_license_file or (sources_dir / "CC0-1.0.txt")).resolve()

        if shutil.which("afconvert") is None:
            print("ERROR: macOS `afconvert` not found in PATH.", file=sys.stderr)
            return 1

        print(f"Building {len(PACK_SPECS)} sound packs from {sources_dir} -> {output_dir}")
        if output_dir.exists():
            shutil.rmtree(output_dir)
        output_dir.mkdir(parents=True, exist_ok=True)

        for spec in PACK_SPECS:
            build_pack(spec, sources_dir=sources_dir, output_dir=output_dir, cc0_file=cc0_file)
            print(f"  ✓ {spec.pack_id} ({spec.name}, {spec.switch_type}, {spec.license_name})")

    ok = verify_library(output_dir)
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
