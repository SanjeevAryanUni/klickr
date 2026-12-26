<p align="center">
  <img src="assets/klickr-icon-512.png" alt="Klickr icon" width="112" height="112" />
</p>

<h1 align="center">Klickr</h1>

<p align="center">
  <strong>Velocity-sensitive mechanical keyboard acoustics for macOS, Windows, and Linux.</strong><br />
  Native, open-source utilities sharing 14 studio-recorded switch packs with zero keystroke logging.
</p>

<p align="center">
  <a href="https://github.com/SanjeevAryanUni/klickr/releases/latest">
    <img src="https://img.shields.io/github/v/release/SanjeevAryanUni/klickr?style=flat-square" alt="Latest Release" />
  </a>
  <a href="https://github.com/SanjeevAryanUni/klickr/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/SanjeevAryanUni/klickr/ci.yml?branch=main&label=CI&style=flat-square" alt="CI Status" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/SanjeevAryanUni/klickr?style=flat-square" alt="MIT License" />
  </a>
  <img src="https://img.shields.io/badge/platforms-macOS%20Universal%20%7C%20Windows%20x64%20%7C%20Linux%20x86__64%20%26%20arm64-2ea44f?style=flat-square" alt="Supported Platforms" />
</p>

<p align="center">
  <img src="docs/media/banner.webp" alt="Klickr banner" width="100%" />
</p>

<p align="center">
  <img src="docs/media/demo.webp" alt="Klickr live demo showing real-time velocity-sensitive keystroke acoustics" width="840" />
</p>

<p align="center">
  <strong>🎧 <a href="docs/media/demo.mp3">Listen to the 18-second audio demo</a></strong>
  — Holy Panda soft vs. slam, Cherry MX Blue, Topre, then a Soft→Slam velocity ramp,
  mixed from the real bundled packs (<code>scripts/generate_demo_audio.py</code>).
</p>

---

## Quick Start

Prebuilt releases ship with `SHA256SUMS.txt` verification and SLSA/Sigstore build provenance attestations (`v2.2.0`+) on [GitHub Releases](https://github.com/SanjeevAryanUni/klickr/releases/latest). Every one-line installer below verifies the SHA-256 checksum before installing and requires no admin/`sudo` prompt. **Installers are version-pinned end to end:** a script fetched from the `v2.3.0` tag installs the `v2.3.0` assets (its embedded version), never whatever release happens to be latest when you run it. Pass `--latest` / `-Latest` to explicitly track the newest release instead.

### One-Line Install (Pinned `v2.3.0`)

- **macOS (Universal — Apple Silicon & Intel)** — installs `/Applications/Klickr.app`, clears quarantine, and launches:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/v2.3.0/install.sh | bash
  ```
- **Windows 10 / 11 (x64, PowerShell)** — installs to `%LOCALAPPDATA%\Klickr`, adds a Start Menu shortcut, and launches:
  ```powershell
  irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/v2.3.0/install.ps1 | iex
  ```
- **Linux / Fedora (`x86_64` & `aarch64`, Wayland-native)** — installs `~/.local/bin/klickr` and `~/.local/share/klickr/SoundPacks`:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/v2.3.0/install.sh | bash
  ```

<details>
<summary>Optional: install from <code>main</code>, install Fedora RPM (<code>x86_64</code> / <code>aarch64</code>), pin a tag, or uninstall</summary>

- **Install the latest release** (the `main`-branch script otherwise installs its embedded version, same as the pinned commands above):
  ```bash
  # macOS / Linux
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash -s -- --latest
  ```
  ```powershell
  # Windows (PowerShell)
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1))) -Latest
  ```
- **Fedora RPM (`x86_64` or `aarch64`):** download `klickr-2.3.0-1.x86_64.rpm` or `klickr-2.3.0-1.aarch64.rpm` from [GitHub Releases](https://github.com/SanjeevAryanUni/klickr/releases/latest) and run:
  ```bash
  sudo dnf install ./klickr-2.3.0-1.$(uname -m).rpm
  ```
  The RPM installs `/usr/bin/klickr`, `/usr/lib/systemd/user/klickr.service`, `/usr/share/applications/klickr.desktop`, `/usr/share/icons/hicolor/512x512/apps/klickr.png`, and the 14 shared sound packs under `/usr/share/klickr/SoundPacks`.
- **Pin a version** (`--version v2.3.0` / `-Version v2.3.0`) or **uninstall**:
  ```bash
  # macOS / Linux
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash -s -- --uninstall
  ```
  ```powershell
  # Windows (PowerShell)
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1))) -Uninstall
  ```
- **Verify Sigstore build provenance** (optional, via `gh` CLI):
  ```bash
  gh attestation verify <downloaded-archive-or-rpm> --repo SanjeevAryanUni/klickr
  ```

</details>

### Package Managers (manifests ready, submissions pending)

Homebrew, winget, and AUR manifests live in [`packaging/`](packaging/) with
real `v2.2.0` checksums, but they have **not yet been accepted upstream** —
`brew install --cask klickr` / `winget install SanjeevAryanUni.Klickr` /
`yay -S klickr-bin` will not resolve until those submissions land. You can
test the local manifests today:

```bash
brew install --cask ./packaging/homebrew/klickr.rb          # macOS
winget install --manifest packaging/winget                  # Windows
cd packaging/aur && makepkg -si                             # Arch Linux
```

---

## Visual Tour & What's New in `v2.2.0`

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/media/macos-ui.webp" alt="Klickr macOS menu bar popover UI" width="100%" />
      <p align="center"><em>macOS menu bar popover with live telemetry, Tone EQ, custom pack picker, and 5-second delete undo.</em></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/media/sensor-slam.webp" alt="Klickr hardware SPU accelerometer slam velocity classification" width="100%" />
      <p align="center"><em>Real-time Apple Silicon SPU accelerometer impact sensing (Soft / Medium / Hard / Slam).</em></p>
    </td>
  </tr>
</table>

### Highlights

- **Real Hardware Impact Sensing (Apple Silicon)**: Reads chassis vibration via the internal MacBook SPU accelerometer (`AppleSPUHIDDevice`, `0xFF00` / `0x03`) with a `dt`-normalized gravity baseline filter, 512-sample O(1) circular buffer, bounded stalled-sensor recovery, and **Adaptive Cadence** / **Fixed Medium** fallbacks.
- **Universal macOS + Customizable Global Hotkey**: Ships as `Klickr-macOS-universal.zip` (`arm64` + `x86_64`), adds a **Rules → Record…** shortcut recorder (default `⌘⇧M`) with collision checks, VoiceOver announcements, off-thread `SoundEngine` dispatch, and a 5-second **Undo** banner when removing custom packs.
- **14 Authentic Studio-Recorded Sound Packs (`190` WAVs, `2.74 MiB`)**:
  - **Tactile**: Holy Panda, Cherry MX Brown, Topre
  - **Clicky**: Cherry MX Blue, Kailh Box Navy, SKCM Blue Alps
  - **Linear**: Gateron Black Ink, Gateron Red Ink, Alpaca, NovelKeys Cream, Cherry MX Black, Tealios V2
  - **Vintage**: Buckling Spring, 1960s Typewriter
  - All packs are 44.1 kHz, 2-channel stereo, 16-bit PCM, peak-capped at `-2.5 dBFS`, with `0` clipped samples. See [CREDITS.md](CREDITS.md) for provenance and [CHANGELOG.md](CHANGELOG.md) for release notes.
- **Native Windows Companion (`KlickrWindows/`)**: Single-binary Rust app (`klickr.exe`, zero WebView2) with `eframe`/`egui` GPU popover, premultiplied tray icon alpha, automatic 2s default output device switching, `lockapp.exe` tracker reset, `WH_KEYBOARD_LL` fast-path atomic state checks, `cpal` WASAPI audio, and `Ctrl+Shift+M` global mute. See [KlickrWindows/README.md](KlickrWindows/README.md).
- **Native Linux / Fedora Companion (`KlickrLinux/`)**: Wayland-native Rust daemon (`x86_64` & `aarch64`) using read-only `evdev` + PipeWire/ALSA, `--status` / `--enable` / `--disable` / `--doctor` CLI controls, and `.rpm` packaging with `.desktop` entry, 512px icon, and `systemd` user unit. See [KlickrLinux/README.md](KlickrLinux/README.md).

---

## How Klickr Compares

| Capability | Klickr | Mechvibes | Klack |
| --- | :---: | :---: | :---: |
| Price & License | **Free & Open Source (MIT)** | Free & Open Source | Paid ($4.99+) |
| Platforms | **macOS (Universal), Windows (x64), Linux (`x86_64` & `aarch64`)** | macOS, Windows, Linux (Electron) | macOS only |
| Runtime Footprint | **Native Swift / Rust (~2–6 MB binary, no Electron/WebView2)** | Electron / Chromium | Native Swift |
| Hardware SPU Accelerometer Velocity | **Yes (Apple Silicon MacBooks)** | No | No |
| Adaptive Cadence Velocity | **Yes (EWMA + key mass)** | No | Partial |
| Automatic Mic-Active Mute | **Yes (all 3 OSes, read-only)** | No | No |
| Per-App Exclusions & Password-Field Pause | **Yes** | Limited | Yes |
| Verified Clean-License Studio Packs | **14 packs (MIT & CC0-1.0, documented in `CREDITS.md`)** | Mixed community packs | Proprietary |

---

## Privacy & Security

Klickr is **100% local and offline** with **zero keystroke logging** (see [SECURITY.md](SECURITY.md) for the full threat model):

- No characters, text buffers, passwords, or keystroke histories are recorded, written to disk, printed, or transmitted over the network.
- macOS disables the `CGEventTap` (`listenOnly`) while muted/excluded and pauses automatically whenever `IsSecureEventInputEnabled()` is active.
- Microphone auto-mute uses read-only OS flags only (`kAudioDevicePropertyDeviceIsRunningSomewhere` on macOS, `ConsentStore\microphone` registry timestamps on Windows, `/proc/asound` & `wpctl status` on Linux) — it never requests mic permission or records audio.

---

## First-Time Setup

### macOS Permissions

1. Open **System Settings → Privacy & Security → Accessibility** and enable **Klickr**.
2. Open **System Settings → Privacy & Security → Input Monitoring** and enable **Klickr**.
3. Return to Klickr (or click **Refresh** in the status card); the status pill turns green once the event tap attaches.

> **Ad-hoc Upgrade Note (GitHub Releases):** Prebuilt macOS zips from GitHub Releases are ad-hoc signed (`SIGN_IDENTITY="-"`) unless Developer ID secrets are configured. Whenever an ad-hoc build replaces `/Applications/Klickr.app`, macOS invalidates existing TCC grants—re-enable (or remove and re-add) **Klickr** in **Accessibility** and **Input Monitoring**, then click **Quit & Reopen Klickr**.

### Windows Notes (SmartScreen & Tray Overflow)

- **SmartScreen**: Prebuilt Windows binaries are unsigned. On manual downloads, click **More info → Run anyway** (or use `install.ps1`, which verifies `SHA256SUMS.txt` automatically).
- **Windows 11 Tray Overflow**: Check the taskbar **`^`** overflow menu and drag Klickr onto the taskbar; left-click opens the popover, right-click opens quick controls, and `Ctrl+Shift+M` toggles mute.

### Fedora / Linux Permissions & Auto-Start

```bash
sudo usermod -aG input "$USER"   # log out and back in once
klickr --doctor                  # verify packs, PipeWire/ALSA audio, evdev, and systemd unit
klickr --status                  # inspect active config, pack, and unit state
klickr --install-service         # or: systemctl --user enable --now klickr.service (RPM)
```

---

## Detailed Feature & Platform Matrix

<details>
<summary>Expand velocity mode comparison and full macOS vs Windows vs Linux parity table</summary>

### Velocity Modes

| Capability | Accelerometer | Adaptive Cadence | Fixed Medium |
| --- | :---: | :---: | :---: |
| Velocity source | MacBook SPU accelerometer | EWMA typing speed + key mass | Constant `Medium` (`0.72×`) |
| Best suited for | Built-in MacBook keyboards | External keyboards / desktop Macs | Uniform acoustic feedback |
| Sensitivity slider | Yes (`0.4×–2.0×`) | Yes (`0.4×–2.0×`) | Disabled |
| g-force threshold calibration | Yes | Dimmed | Dimmed |
| Upstroke release sounds | Yes (when pack provides them) | Yes | Yes |
| Stereo panning & varispeed pitch | Yes | Yes | Yes |

### Platform Feature Parity

| Feature | macOS (`Klickr/`) | Windows (`KlickrWindows/`) | Linux (`KlickrLinux/`) |
| --- | :---: | :---: | :---: |
| Architectures | Universal (`arm64` + `x86_64`) | `x64` | `x86_64` & `aarch64` |
| UI surface | SwiftUI menu bar popover | Native `eframe`/`egui` popover + Win32 tray | CLI + `klickr.desktop` + `systemd` user unit |
| Shared 14 Schema v2 packs (`2.74 MiB`) | Yes | Yes (reused directly) | Yes (reused directly) |
| Custom packs (`manifest.json` Schema v2) | Yes (`~/Library/Application Support/Klickr/SoundPacks`) + 5s Undo | Yes (`%APPDATA%\Klickr\SoundPacks`) | Yes (`${XDG_CONFIG_HOME:-~/.config}/klickr/SoundPacks`) |
| Custom pack audio formats | WAV, MP3, M4A, AIFF (`AVAudioFile`) | WAV (8/16/24/32-bit PCM & 32f via `hound`) | WAV (8/16/24/32-bit PCM & 32f via `hound`) |
| Hardware accelerometer impact sensing | Yes (Apple Silicon SPU) | No | No |
| Adaptive Cadence & Fixed Medium modes | Yes | Yes | Yes |
| 16-voice stereo mixer, panning, pitch jitter, limiter | Yes (`AVAudioEngine`) | Yes (pure Rust + `cpal` WASAPI) | Yes (pure Rust + `cpal` PipeWire/ALSA) |
| Tone EQ (*Thock ↔ Clack*) & room reverb (`0%–25%`) | Yes (2-band shelf EQ + reverb) | Yes (1-pole tilt EQ + reverb) | Yes (1-pole tilt EQ + `reverb_mix`) |
| Live typing telemetry meter | Yes | Yes | `--status` snapshot |
| Global mute hotkey | Customizable (default `⌘⇧M`) | `Ctrl+Shift+M` (toggleable) | `Ctrl+Shift+M` |
| Auto-mute when microphone active | Yes (read-only CoreAudio) | Yes (read-only ConsentStore registry) | Yes (read-only `/proc/asound` / `wpctl`) |
| Per-app exclusions | Yes (bundle IDs + picker) | Yes (`excluded_exes` + running-apps picker) | No |
| VoiceOver / Accessibility | VoiceOver announcements | AccessKit widget metadata + High Contrast | CLI + terminal desktop entry |
| Launch at Login | Yes (`SMAppService`) | Yes (`Run` + `StartupApproved`) | Yes (`systemd --user`) |

</details>

---

## Building, Testing & Custom Packs

- **macOS (`Klickr/`)**:
  ```bash
  python3 scripts/build_soundpacks.py --verify-only
  cd Klickr && swift build -c release -Xswiftc -strict-concurrency=complete && swift test
  ./scripts/build_app.sh --install          # host arch (auto-selects Apple Development cert if present)
  UNIVERSAL=1 ./scripts/build_app.sh        # universal arm64 + x86_64 bundle
  ```
- **Windows (`KlickrWindows/`)**:
  ```powershell
  $env:RUSTFLAGS = "-D warnings"
  cargo test --manifest-path KlickrWindows/Cargo.toml
  cargo build --release --manifest-path KlickrWindows/Cargo.toml
  ```
- **Linux (`KlickrLinux/`)**:
  ```bash
  RUSTFLAGS="-D warnings" cargo test --manifest-path KlickrLinux/Cargo.toml
  RUSTFLAGS="-D warnings" cargo build --release --manifest-path KlickrLinux/Cargo.toml
  ./packaging/build_rpm.sh --arch "$(uname -m)"
  ```

<details>
<summary>Custom Sound Pack Schema v2 specification & repository structure</summary>

### Custom Sound Pack Schema v2

Import custom folders from **Play → Import…** on macOS or Windows, or drop validated folders into `${XDG_CONFIG_HOME:-~/.config}/klickr/SoundPacks/<id>` on Linux:

- Total folder size `<= 50 MiB`, maximum `200` files, no symbolic links.
- Valid `manifest.json` (`<= 2 MiB`) with unique ID matching `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`.
- All audio paths must be relative, stay strictly inside the pack folder (no `..`, leading `/`, `~`, backslashes, or URL schemes), and decode cleanly as non-empty audio.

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

### Project Structure

```text
klickr/
├── LICENSE                               # MIT License (source code)
├── CHANGELOG.md                          # Versioned release history
├── CONTRIBUTING.md                       # Dev setup & sound pack guidelines
├── CREDITS.md                            # Sound pack attributions & licenses
├── SECURITY.md                           # Threat model & vulnerability disclosure
├── README.md
├── assets/
│   └── klickr-icon-512.png               # 512×512 PNG brand icon (used in docs & Linux RPM)
├── docs/media/                           # README demo (WebP + MP3), banner, and UI screenshots
├── Klickr/                               # Native macOS app (Swift / SwiftUI / AVAudioEngine)
├── KlickrWindows/                        # Native Windows companion (Rust / eframe / WASAPI)
├── KlickrLinux/                          # Native Linux daemon (Rust / evdev / PipeWire-ALSA)
├── packaging/
│   ├── build_rpm.sh                      # Builds x86_64 & aarch64 Fedora RPMs (.desktop + systemd + icon)
│   ├── homebrew/klickr.rb                # Homebrew Cask (submission pending)
│   ├── winget/                           # winget manifests (submission pending)
│   └── aur/                              # AUR PKGBUILD (submission pending)
├── install.sh                            # One-line macOS & Linux installer (--version, --uninstall)
├── install.ps1                           # One-line Windows installer (-Version, -Uninstall)
├── .github/
│   ├── dependabot.yml                    # Cargo & GitHub Actions update checks
│   ├── ISSUE_TEMPLATE/                   # Bug report & sound pack request forms
│   └── workflows/                        # ci.yml, windows.yml, linux.yml, release.yml
└── scripts/
    ├── build_app.sh                      # macOS release build, universal binary, signing, --install
    ├── build_soundpacks.py               # Audio normalization & Schema v2 QA pipeline
    ├── generate_demo_audio.py            # Regenerates docs/media/demo.mp3 from bundled packs
    └── generate_app_icon.swift           # CoreGraphics macOS icon generator
```

</details>

---

## Licensing & Credits

- **Source code, scripts, and documentation**: [MIT License](LICENSE).
- **Bundled sound packs**: Governed by each pack's own verbatim `LICENSE` file inside `Klickr/Sources/KlickrCore/Resources/SoundPacks/<id>/` and documented in full in [CREDITS.md](CREDITS.md).
- **Contributing**: See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).
