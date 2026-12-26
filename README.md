# Klickr

> **Velocity-sensitive mechanical keyboard acoustics for macOS, Windows, and Linux/Fedora.**  
> Native, open-source utilities sharing 14 studio-recorded switch packs with zero keystroke logging.

---

## Features

- **Real Hardware Impact Sensing (Apple Silicon)**: Reads chassis vibration via the internal MacBook SPU accelerometer (`AppleSPUHIDDevice`, usage page `0xFF00` / usage `0x03`) on a dedicated background thread with a fixed 512-sample O(1) circular buffer and tilt-safe gravity baseline tracking.
- **4-Tier Velocity Engine**: Classifies keystrokes into **Soft**, **Medium**, **Hard**, and **Slam** with calibrated g-force thresholds, sensitivity scaling (`0.4×–2.0×`), **Adaptive Cadence** fallback (EWMA inter-keystroke timing with key-mass weighting), and **Fixed Medium** mode.
- **14 Authentic Studio-Recorded Sound Packs (190 WAVs, 2.74 MiB)**:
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

- **Silent In-Popover Testing (macOS)**: Typing while Klickr's popover is open to audition a selected sound pack routes printable keys silently so macOS never plays an alert beep (`NSBeep()`), while keeping search input, `⌘`/`⌃` shortcuts, `Tab` navigation, focused controls, and `Escape` dismissal working natively.
- **Native Windows Companion (`KlickrWindows/`)**: Lightweight single-binary Rust app (`klickr.exe`, zero WebView2) featuring an `eframe`/`egui` GPU-rendered Windows 11 popover, embedded multi-resolution `.ico` brand icon, left-click tray toggle, right-click quick menu, live typing telemetry, `Import…` custom pack picker, `Excluded Apps` picker, room reverb (`0%–25%`), `WH_KEYBOARD_LL`, `cpal` WASAPI shared-mode audio, a zero-allocation 16-voice stereo mixer, `Ctrl+Shift+M` global mute, and read-only mic auto-mute. Shares `Klickr/Sources/KlickrCore/Resources/SoundPacks/` with zero asset duplication. See [KlickrWindows/README.md](KlickrWindows/README.md) for Windows build instructions and CI packaging (`.github/workflows/windows.yml`).
- **Native Linux / Fedora Companion (`KlickrLinux/`)**: Wayland-native Rust daemon (`klickr`) using read-only `evdev` input monitoring, PipeWire/ALSA audio via `cpal`, shared pure-Rust DSP/pack logic from `KlickrWindows`, `Ctrl+Shift+M` global mute, read-only mic auto-mute, live config reload (`config.json` mtime watch), CLI controls, and optional systemd user service (`klickr --install-service`). See [KlickrLinux/README.md](KlickrLinux/README.md) and `.github/workflows/linux.yml`.

### Mode & Feature Comparison

| Capability | Accelerometer | Adaptive Cadence | Fixed Medium |
| --- | :---: | :---: | :---: |
| Velocity source | MacBook SPU accelerometer | EWMA typing speed + key mass | Constant `Medium` (`0.72×`) |
| Best suited for | Built-in MacBook keyboards | External keyboards / desktop Macs | Uniform acoustic feedback |
| Sensitivity slider | Yes (`0.4×–2.0×`) | Yes (`0.4×–2.0×`) | Disabled |
| g-force threshold calibration | Yes | Dimmed | Dimmed |
| Upstroke release sounds | Yes (when pack provides them) | Yes | Yes |
| Stereo panning & varispeed pitch | Yes | Yes | Yes |

### Platform Feature Parity (macOS vs Windows vs Linux)

| Feature | macOS (`Klickr/`) | Windows (`KlickrWindows/`) | Linux / Fedora (`KlickrLinux/`) |
| --- | :---: | :---: | :---: |
| UI surface | SwiftUI menu bar popover | Native `eframe`/`egui` popover + Win32 tray | CLI + systemd user service |
| Shared 14 Schema v2 sound packs (190 WAVs, 2.74 MiB) | Yes | Yes (reused directly) | Yes (reused directly) |
| Custom packs (`manifest.json` Schema v2) | Yes (`~/Library/Application Support/Klickr/SoundPacks`) | Yes (`%APPDATA%\Klickr\SoundPacks`) | Yes (`${XDG_CONFIG_HOME:-~/.config}/klickr/SoundPacks`) |
| Custom pack import UI & limits (`<=50 MB`, `<=200` entries, no symlinks) | Yes (`Import…` + `Reveal`) | Yes (`+ Import…` + remove) | Folder drop (strict loader checks) |
| Custom pack audio formats | WAV, MP3, M4A, AIFF (`AVAudioFile`) | WAV only (8/16/24/32-bit PCM & 32f via `hound`) | WAV only (8/16/24/32-bit PCM & 32f via `hound`) |
| Hardware accelerometer impact sensing | Yes (Apple Silicon SPU) | No (not commonly exposed on Windows) | No |
| Adaptive Cadence & Fixed Medium modes | Yes | Yes | Yes |
| Continuous sliders (Volume, Tone, Sensitivity, Release, Spatial Width) | Yes | Yes | CLI flags / `config.json` |
| 16-voice stereo mixer, panning, pitch jitter, limiter | Yes (`AVAudioEngine`) | Yes (pure Rust + `cpal` WASAPI) | Yes (pure Rust + `cpal` PipeWire/ALSA) |
| Tone EQ (*Thock ↔ Clack*) | 2-band shelf EQ (`220 Hz` / `3.8 kHz`) | 1-pole tilt EQ (`1200 Hz`) | 1-pole tilt EQ (`1200 Hz`) |
| Subtle room reverb (`0%–25%`) | Yes | Yes | Config (`reverb_mix` in `config.json`) |
| Live typing telemetry meter | Yes | Yes | No |
| Global mute hotkey | `⌘⇧M` (toggleable) | `Ctrl+Shift+M` (toggleable) | `Ctrl+Shift+M` |
| Auto-mute when microphone active | Yes (read-only CoreAudio) | Yes (read-only ConsentStore registry) | Yes (read-only `/proc/asound` / `wpctl`) |
| Per-app exclusions | Yes (bundle IDs + picker) | Yes (`excluded_exes` + running-apps picker) | No |
| Sleep/wake resilience & password-field pause | Yes (`didWake` + `IsSecureEventInputEnabled`) | Session/power reset + `LLKHF_INJECTED` ignored | Hot-plug USB `evdev` scanner |
| Launch at Login | Yes (`SMAppService`) | Yes (`Run` + `StartupApproved`) | Yes (`klickr --install-service`) |

---

## Privacy

Klickr is **100% local and offline** with **zero keystroke logging**:

- No characters, text buffers, passwords, or keystroke histories are recorded, written to disk, printed, or transmitted over the network.
- Events are processed in memory solely to select a switch sample and play audio, then discarded immediately.
- Klickr automatically pauses playback and telemetry whenever macOS reports Secure Event Input (`IsSecureEventInputEnabled()`), such as password fields.
- Input-device activity detection for auto-mute only reads the CoreAudio `kAudioDevicePropertyDeviceIsRunningSomewhere` flag; it never requests microphone recording permission or captures audio.

---

## Quick Start

Prebuilt releases (with `SHA256SUMS.txt` verification) are available on [GitHub Releases](https://github.com/SanjeevAryanUni/klickr/releases/latest). Every one-line installer below verifies the SHA-256 checksum before installing and requires no admin/`sudo` prompt.

### One-Line Install

- **macOS (Apple Silicon)** — installs `/Applications/Klickr.app`, clears quarantine, and launches:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash
  ```
- **Windows 10 / 11 (x64, PowerShell)** — installs to `%LOCALAPPDATA%\Klickr`, adds a Start Menu shortcut, and launches:
  ```powershell
  irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1 | iex
  ```
- **Fedora / Linux (x86_64, Wayland-native)** — installs `~/.local/bin/klickr` and `~/.local/share/klickr/SoundPacks`:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash
  ```
  - **Optional Fedora RPM**: download `klickr-<version>-1.x86_64.rpm` from [GitHub Releases](https://github.com/SanjeevAryanUni/klickr/releases/latest) and run `sudo dnf install ./klickr-<version>-1.x86_64.rpm`.
  - **Pin a version** (`--version v2.1.0` / `-Version v2.1.0`) or **uninstall**:
    ```bash
    # macOS / Linux
    curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash -s -- --uninstall
    ```
    ```powershell
    # Windows (PowerShell)
    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1))) -Uninstall
    ```

### First-Time Setup

#### macOS Permissions

macOS requires **Accessibility** and **Input Monitoring** permissions so Klickr's `CGEventTap` can observe global key down/up and modifier events:

1. Open **System Settings → Privacy & Security → Accessibility** and enable **Klickr**.
2. Open **System Settings → Privacy & Security → Input Monitoring** and enable **Klickr**.
3. Return to Klickr (or click **Refresh** in the status card); the status pill turns green once the event tap attaches.

> **Ad-hoc Upgrade Note (GitHub Releases):** Prebuilt macOS zips from GitHub Releases are ad-hoc signed (`SIGN_IDENTITY="-"`). Whenever you upgrade via `install.sh` or replace `/Applications/Klickr.app`, macOS invalidates existing TCC grants—re-enable (or remove and re-add) **Klickr** in **Accessibility** and **Input Monitoring**, then click **Quit & Reopen Klickr**.

#### Windows Notes (SmartScreen & Tray Overflow)

- **SmartScreen**: Prebuilt Windows binaries are unsigned. If you download `Klickr-Windows-x64.zip` manually in a browser and Windows Defender SmartScreen prompts on first launch, click **More info → Run anyway** (or use `install.ps1`, which verifies `SHA256SUMS.txt` automatically).
- **Windows 11 Tray Overflow**: Windows 11 places newly added tray icons inside the taskbar **`^`** overflow menu. Drag Klickr onto the taskbar to keep it pinned; left-click the icon to open the popover, right-click for quick controls, or press `Ctrl+Shift+M` to mute/resume anytime.

#### Fedora / Linux Permissions & Auto-Start

1. Grant read-only access to `/dev/input/event*` (no `sudo` needed when running Klickr), then log out and back in:
   ```bash
   sudo usermod -aG input "$USER"
   ```
2. Verify audio, sound packs, and input permissions, then optionally enable the systemd user service:
   ```bash
   klickr --doctor
   klickr --install-service
   ```

### Build & Run from Source (macOS)

```bash
./scripts/build_app.sh --install
```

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

Import custom folders from **Play → Import…** on macOS (`~/Library/Application Support/Klickr/SoundPacks/<id>`) or Windows (`%APPDATA%\Klickr\SoundPacks\<id>`), or drop validated folders into `${XDG_CONFIG_HOME:-~/.config}/klickr/SoundPacks/<id>` on Linux.

### Validation Rules

- Total folder size `<= 50 MB`, maximum `200` files, no symbolic links.
- Valid `manifest.json` (`<= 2 MB`) with unique ID matching `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`.
- All audio paths must be relative, stay strictly inside the pack folder (no `..`, leading `/`, `~`, backslashes, or URL schemes), and decode cleanly as non-empty audio (**WAV, MP3, M4A, or AIFF** on macOS via `AVAudioFile`; **WAV only**—8/16/24/32-bit PCM or 32-bit float—on Windows and Linux via `hound`).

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
├── KlickrWindows/                        # Native Windows companion (Rust, eframe/egui, no WebView2)
│   ├── Cargo.toml                        # Dependencies & size-optimized release profile
│   ├── build.rs                          # Embeds klickr.ico & PerMonitorV2 DPI manifest
│   ├── assets/                           # Multi-size klickr.ico & 64×64 RGBA brand icon
│   ├── README.md                         # Windows setup, config schema & parity notes
│   └── src/                              # Cross-platform DSP/pack core + egui UI + Win32 tray/hook/WASAPI
├── KlickrLinux/                          # Wayland-native Linux/Fedora companion (Rust)
│   ├── Cargo.toml                        # Reuses KlickrWindows core + evdev + cpal
│   ├── README.md                         # Fedora/Linux setup, CLI & systemd guide
│   └── src/                              # evdev input, PipeWire/ALSA audio, mic monitor, CLI
├── packaging/
│   └── build_rpm.sh                      # Builds klickr-<version>-1.x86_64.rpm
├── install.sh                            # One-line macOS & Linux installer (--version, --uninstall)
├── install.ps1                           # One-line Windows installer (-Version, -Uninstall)
├── .github/workflows/
│   ├── ci.yml                            # macOS build, sound pack QA & XCTest
│   ├── windows.yml                       # windows-latest CI build, test & zip artifact
│   ├── linux.yml                         # ubuntu-24.04 CI build & test
│   └── release.yml                       # Tag-triggered cross-platform release + SHA256SUMS.txt
└── scripts/
    ├── build_app.sh                      # Release build, signing, and --install script
    ├── build_soundpacks.py               # Audio normalization & Schema v2 QA pipeline
    └── generate_app_icon.swift           # CoreGraphics macOS icon generator
```

---

## Licensing & Credits

- **Source code, scripts, and documentation**: [MIT License](LICENSE).
- **Bundled sound packs**: Governed by each pack's own verbatim `LICENSE` file inside `Klickr/Sources/KlickrCore/Resources/SoundPacks/<id>/` and documented in full in [CREDITS.md](CREDITS.md).
