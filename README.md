# Klickr

> **Velocity-sensitive mechanical keyboard acoustics for macOS.**  
> A native, open-source menu bar utility built with SwiftUI, CoreAudio, and `AVAudioEngine`.

---

## Features

- **Real Hardware Impact Sensing (Apple Silicon)**: Reads chassis vibration via the internal MacBook SPU accelerometer (`AppleSPUHIDDevice`, usage page `0xFF00` / usage `0x03`) on a dedicated background thread with a fixed 512-sample O(1) circular buffer and tilt-safe gravity baseline tracking.
- **4-Tier Velocity Engine**: Classifies keystrokes into **Soft**, **Medium**, **Hard**, and **Slam** with calibrated g-force thresholds, sensitivity scaling (`0.4×–2.0×`), **Adaptive Cadence** fallback (EWMA inter-keystroke timing with key-mass weighting), and **Fixed Medium** mode.
- **14 Authentic Studio-Recorded Sound Packs (190 WAVs, 2.74 MB)**:
  - **Tactile**: Holy Panda, Cherry MX Brown, Topre
  - **Clicky**: Cherry MX Blue, Kailh Box Navy, SKCM Blue Alps
  - **Linear**: Gateron Black Ink, Gateron Red Ink, Alpaca, NovelKeys Cream, Cherry MX Black, Tealios V2
  - **Vintage**: Buckling Spring, 1960s Typewriter
  - All packs are 44.1 kHz, 2-channel stereo, 16-bit PCM, onset-trimmed (`0.09 ms` max lead silence), peak-capped at `-2.5 dBFS`, with `0` clipped samples. 13 mechanical packs include both press and upstroke release recordings (`1960s Typewriter` omits release because the upstream release tracks are silent). See [CREDITS.md](CREDITS.md) for full provenance and derived-key notes.
- **Low-Latency `AVAudioEngine` DSP Graph**: 16-voice concurrent player pool with per-voice `AVAudioUnitVarispeed` natural pitch variation (`±1.5%`, slightly wider on slams), ergonomic QWERTY stereo panning, round-robin non-repeating takes, two-band Tone EQ (*Thock ↔ Clack* at 220 Hz / 3.8 kHz), subtle room reverb (`0%–25%`), and peak limiting with `-1.7 dB` headroom.
- **Smart Rules & Ergonomics**:
  - Global mute toggle hotkey (`⌘⇧M`) via Carbon `RegisterEventHotKey`.
  - Auto-mute when any microphone/input device is active (read-only CoreAudio listener — never requests mic permission or records audio).
  - Automatic pause inside secure password fields (`IsSecureEventInputEnabled()`).
  - Per-app exclusion list, modifier-key and held-key-repeat toggles, isolated pack previewing, custom pack import/removal, and Launch at Login (`SMAppService`).

### Mode & Feature Comparison

| Capability | Accelerometer | Adaptive Cadence | Fixed Medium |
| --- | :---: | :---: | :---: |
| Velocity source | MacBook SPU accelerometer | EWMA typing speed + key mass | Constant `Medium` (`0.72×`) |
| Best suited for | Built-in MacBook keyboards | External keyboards / desktop Macs | Uniform acoustic feedback |
| Sensitivity slider | Yes (`0.4×–2.0×`) | Yes (`0.4×–2.0×`) | Disabled |
| g-force threshold calibration | Yes | Dimmed | Dimmed |
| Upstroke release sounds | Yes (when pack provides them) | Yes | Yes |
| Stereo panning & varispeed pitch | Yes | Yes | Yes |

---

## Privacy

Klickr is **100% local and offline** with **zero keystroke logging**:

- No characters, text buffers, passwords, or keystroke histories are recorded, written to disk, printed, or transmitted over the network.
- Events are processed in memory solely to select a switch sample and play audio, then discarded immediately.
- Klickr automatically pauses playback and telemetry whenever macOS reports Secure Event Input (`IsSecureEventInputEnabled()`), such as password fields.
- Input-device activity detection for auto-mute only reads the CoreAudio `kAudioDevicePropertyDeviceIsRunningSomewhere` flag; it never requests microphone recording permission or captures audio.

---

## Quick Start

### Install & Run

Build, sign, install to `/Applications/Klickr.app`, and launch:

```bash
./scripts/build_app.sh --install
```

### Permissions

macOS requires **Accessibility** and **Input Monitoring** permissions so Klickr's `CGEventTap` can observe global key down/up and modifier events:

1. Open **System Settings → Privacy & Security → Accessibility** and enable **Klickr**.
2. Open **System Settings → Privacy & Security → Input Monitoring** and enable **Klickr**.
3. Return to Klickr (or click **Refresh** in the status card); the status pill turns green once the event tap attaches.

> Tip: `scripts/build_app.sh` automatically signs `Klickr.app` with your first valid `Apple Development` certificate (by SHA-1 hash) when available so macOS TCC permissions persist across rebuilds. If no certificate is present, it falls back to ad-hoc signing (`-`).

---

## Building, Testing & Signing

- **Requirements**: macOS 13.0+ (Swift 5.9+ toolchain; tested on Swift 6.4.4 / arm64).
- **Run XCTest suite**:
  ```bash
  cd Klickr && swift test
  ```
- **Build app bundle only** (outputs `./Klickr.app`):
  ```bash
  ./scripts/build_app.sh
  ```
- **Build & install without launching**:
  ```bash
  ./scripts/build_app.sh --install --no-launch
  ```
- **Custom signing identity**:
  ```bash
  SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" ./scripts/build_app.sh --install
  ```
  Hardened runtime (`--options runtime`) is enabled automatically when `SIGN_IDENTITY` contains `Developer ID`.
- **Regenerate app icon**:
  ```bash
  swift scripts/generate_app_icon.swift Klickr/AppIcon.icns
  ```
- **Verify or rebuild sound packs**:
  ```bash
  python3 scripts/build_soundpacks.py --verify-only
  python3 scripts/build_soundpacks.py --sources-dir /path/to/sources
  ```

---

## Custom Sound Pack Schema v2

Import custom folders from **Play → Import…** (installed under `~/Library/Application Support/Klickr/SoundPacks/<id>`).

### Validation Rules

- Total folder size `<= 50 MB`, maximum `200` files, no symbolic links.
- Valid `manifest.json` (`<= 2 MB`) with unique ID matching `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`.
- All audio paths must be relative, stay strictly inside the pack folder (no `..`, leading `/`, `~`, backslashes, or URL schemes), and decode cleanly as non-empty audio via `AVAudioFile`.

### Example `manifest.json`

```json
{
  "schemaVersion": 2,
  "id": "my-custom-switch",
  "name": "My Custom Switch",
  "type": "Tactile",
  "description": "Custom recorded tactile switch pack.",
  "author": "Your Name",
  "license": "CC0-1.0",
  "sourceURL": "https://example.com/my-custom-switch",
  "keyGroups": ["alpha", "modifier", "space", "enter", "backspace"],
  "sounds": {
    "press": {
      "alpha": ["press/alpha_1.wav", "press/alpha_2.wav"],
      "space": ["press/space.wav"],
      "enter": ["press/enter.wav"],
      "backspace": ["press/backspace.wav"],
      "modifier": ["press/modifier.wav"]
    },
    "release": {
      "alpha": ["release/alpha_1.wav"],
      "space": ["release/space.wav"],
      "enter": ["release/enter.wav"],
      "backspace": ["release/backspace.wav"],
      "modifier": ["release/modifier.wav"]
    }
  }
}
```

`release` is optional; omit it or use `[]` when no release recordings exist (Klickr will stay silent on key release rather than faking a downstroke). Navigation keys (`Tab`, `Esc`, arrows, `Home`/`End`/`Page Up`/`Page Down`) fall back from `"navigation"` → `"modifier"` → `"alpha"`.

---

## Project Structure

```text
haptyk/
├── LICENSE                               # MIT License (source code)
├── CREDITS.md                            # Sound pack attributions & licenses
├── README.md
├── Klickr/
│   ├── Package.swift                     # SwiftPM manifest (KlickrCore, Klickr, KlickrTests)
│   ├── AppIcon.icns                      # Generated macOS app icon
│   ├── Sources/
│   │   ├── KlickrApp/main.swift          # Menu bar app entry point
│   │   └── KlickrCore/
│   │       ├── App/AppDelegate.swift     # Lifecycle, status item, context menu, hotkey
│   │       ├── Core/                     # AccelerometerReader, VelocityClassifier,
│   │       │                             # KeystrokeMonitor, SoundEngine,
│   │       │                             # AudioActivityMonitor, GlobalHotkey
│   │       ├── Models/                   # AppSettings, KeyGroup, VelocityTier,
│   │       │                             # SoundPack, PackLibrary
│   │       ├── UI/                       # PopoverView, LiveTelemetryView, SoundPackPicker,
│   │       │                             # FeelSettingsView, RulesSettingsView,
│   │       │                             # MenuBarIconRenderer
│   │       └── Resources/SoundPacks/     # 14 Schema v2 packs + per-pack LICENSE files
│   └── Tests/KlickrTests/                # XCTest suites (KeyGroup, Velocity, State, Assets, Engine)
└── scripts/
    ├── build_app.sh                      # Release build, signing, and --install script
    ├── build_soundpacks.py               # Audio normalization & Schema v2 QA pipeline
    └── generate_app_icon.swift           # CoreGraphics macOS icon generator
```

---

## Licensing & Credits

- **Source code, scripts, and documentation**: [MIT License](LICENSE).
- **Bundled sound packs**: Governed by each pack's own verbatim `LICENSE` file inside `Klickr/Sources/KlickrCore/Resources/SoundPacks/<id>/` and documented in full in [CREDITS.md](CREDITS.md).
