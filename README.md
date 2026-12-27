<p align="center"><img src="assets/klickr-icon-512.png" alt="" width="92"></p>

<h1 align="center">Klickr</h1>

<p align="center"><strong>Give your keyboard a sound you love.</strong><br>
14 recorded switch packs for macOS, Windows and Linux. Free and open source.</p>

<p align="center">
  <a href="https://github.com/SanjeevAryanUni/klickr/releases/latest/download/Klickr-macOS-universal.zip"><img alt="Download for macOS" src="https://img.shields.io/badge/%E2%86%93_macOS-Universal-242624?style=for-the-badge"></a>
  <a href="https://github.com/SanjeevAryanUni/klickr/releases/latest/download/Klickr-Windows-x64.zip"><img alt="Download for Windows" src="https://img.shields.io/badge/%E2%86%93_Windows-x64-1769ab?style=for-the-badge"></a>
  <a href="https://github.com/SanjeevAryanUni/klickr/releases/latest/download/klickr-linux-x86_64.tar.gz"><img alt="Download for Linux x64" src="https://img.shields.io/badge/%E2%86%93_Linux-x64-994128?style=for-the-badge"></a>
  <a href="https://github.com/SanjeevAryanUni/klickr/releases/latest/download/klickr-linux-aarch64.tar.gz"><img alt="Download for Linux ARM64" src="https://img.shields.io/badge/%E2%86%93_Linux-ARM64-994128?style=for-the-badge"></a>
</p>

<p align="center"><a href="https://github.com/SanjeevAryanUni/klickr/releases/latest">Latest release, Fedora RPMs and checksums</a> · <a href="https://github.com/SanjeevAryanUni/klickr/raw/refs/heads/main/docs/media/demo.mp3">Hear the 18-second sample</a> · <a href="CHANGELOG.md">What's new</a></p>

Try a soft tap, then type a little harder. On supported Apple Silicon MacBooks, Klickr uses the vibration of the laptop to estimate each impact. On other keyboards, it can follow your typing rhythm or play at a steady level.

**Listen before installing.** Starting with v2.4.0, download `Klickr-preview.html` from [Releases](https://github.com/SanjeevAryanUni/klickr/releases) and open it in a browser. Tap the on-screen keys to compare the packs. The sampler works offline without keyboard access. The [audio demo](docs/media/demo.mp3) mixes real samples from Holy Panda, Cherry MX Blue and Topre.

<p align="center"><img src="docs/media/demo.webp" alt="Klickr sound packs and typing dynamics" width="840"></p>

## Before you install

The buttons above always point to the latest **published** version. Check the release number if you are browsing a development branch. The setup guide below covers 2.4.0.

Klickr needs keyboard access to play sounds while you use other apps. It processes presses locally without saving or uploading what you type. People nearby can hear your typing rhythm. **Mute before typing secrets.** Only macOS pauses automatically when Secure Input is active, and some password fields leave it off. You can exclude sensitive apps on macOS and Windows. [Read the privacy and signing details](SECURITY.md).

Verify the publisher and review the signing status in the release notes. Some macOS builds use ad-hoc signing and some Windows builds are unsigned. If a system warning leaves you unsure, stop and verify the download.

| Platform | First steps | Mute |
| --- | --- | --- |
| **macOS 13+**, Apple Silicon or Intel | Unzip, drag Klickr to Applications and open it. Click the menu bar icon and **Test**. Enable **Input Monitoring** for Klickr in System Settings → Privacy & Security. Return to the menu bar and click **Refresh**. | ⌘ Shift M |
| **Windows 10/11** x64 | Extract the entire ZIP. Keep `SoundPacks` alongside `klickr.exe`. Open the app, find its tray icon under **^** and try **Test** or **Compare All**. | Ctrl Shift M |
| **Linux** x64 or ARM64 | Extract the tarball and keep the folder together. In that folder, run `./klickr --test`, then `./klickr --doctor`. Run `./klickr` to start. Fedora users can install the matching RPM. | Ctrl Shift M |

**Still silent?** Check your volume, mute state, microphone activity and app exclusions. On Mac, quit and reopen after granting access. If the listener still fails, follow the optional Accessibility step. After an ad-hoc upgrade you may need to renew access. On Linux, check for a readable keyboard before changing permissions. Adding yourself to the input group can give every program on your account broad device access.

[Windows guide](KlickrWindows/README.md) · [Linux permissions and startup](KlickrLinux/README.md) · [Release checklist](docs/RELEASING.md) · [Report an issue](https://github.com/SanjeevAryanUni/klickr/issues/new/choose)

<details>
<summary>Package managers, installer scripts, verification and removal</summary>

The [Homebrew tap](https://github.com/SanjeevAryanUni/homebrew-klickr) can lag behind Releases. Check `brew info --cask SanjeevAryanUni/klickr/klickr` before installing with `brew install --cask SanjeevAryanUni/klickr/klickr`. Check [WinGet submission status](https://github.com/microsoft/winget-pkgs/pull/518024) before using WinGet. The packaging folder contains the last submitted or prepared manifests. The release workflow generates new ones from the actual archives.

For scripted installation, download and inspect `install.sh` or `install.ps1` from the Git tag matching your release. Run the saved script using `bash install.sh` or `.\install.ps1`. Both default to their embedded version and verify SHA-256 before replacing files. Use `--latest` or `-Latest` to request the newest build. The macOS script needs write access to Applications. Use `bash install.sh --uninstall` or `.\install.ps1 -Uninstall` to reverse a scripted install.

Compare the archive with `SHA256SUMS.txt` on the release page using `shasum -a 256` on Mac, `sha256sum` on Linux or `Get-FileHash` on Windows. With GitHub CLI, verify build provenance using `gh attestation verify <archive> --repo SanjeevAryanUni/klickr`.

For manual installs, quit Klickr and remove the extracted app or folder. Disable login or service startup first. Remove package-manager installs with the same manager. Your preferences and custom packs are separate from the app.

</details>

## Inside Klickr

**Mac** · Choose a switch, tune the tone and see the impact meter respond as you type.

<p><img src="docs/media/macos-ui.webp" width="49%" alt="macOS sound pack picker and controls"> <img src="docs/media/sensor-slam.webp" width="49%" alt="Apple Silicon impact meter showing a firm strike"></p>

**Windows** · Play a phrase across all 14 packs, tune the sound or choose apps to silence. These previews render the Windows interface from its UI code with fallback fonts. Appearance varies by system.

<p><img src="docs/media/windows-play.webp" width="32%" alt="Windows Play tab with Typing Demo Studio"> <img src="docs/media/windows-feel.webp" width="32%" alt="Windows Feel tab showing dynamics and stereo controls"> <img src="docs/media/windows-rules.webp" width="32%" alt="Windows Rules tab with auto-mute and exclusions"></p>

**Linux** · Use the CLI to control playback. Try `klickr --list-packs`, `klickr --pack holy-panda` and `klickr --volume 65`. Add a user service with `klickr --install-service` after verifying audio and keyboard access.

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
| Shared 14 Schema v2 packs (`2.74 MiB`) | Yes | Yes (shared assets) | Yes (shared assets) |
| Custom packs (`manifest.json` Schema v2) | Yes (`~/Library/Application Support/Klickr/SoundPacks`) + 5s Undo | Yes (`%APPDATA%\Klickr\SoundPacks`) | Yes (`${XDG_CONFIG_HOME:-~/.config}/klickr/SoundPacks`) |
| Custom pack audio formats | WAV, MP3, M4A, AIFF (`AVAudioFile`) | WAV (8/16/24/32-bit PCM & 32f via `hound`) | WAV (8/16/24/32-bit PCM & 32f via `hound`) |
| Hardware accelerometer impact sensing | Yes (Apple Silicon SPU) | No | No |
| Adaptive Cadence & Fixed Medium modes | Yes | Yes | Yes |
| 16-voice stereo mixer, panning, pitch jitter, limiter | Yes (`AVAudioEngine`) | Yes (pure Rust + `cpal` WASAPI) | Yes (pure Rust + `cpal` PipeWire/ALSA) |
| Tone EQ (*Thock ↔ Clack*) & room reverb (`0%–25%`) | Yes (2-band shelf EQ + reverb) | Yes (1-pole tilt EQ + reverb) | Yes (1-pole tilt EQ + `reverb_mix`) |
| Live typing telemetry meter | Yes | Yes | `--status` snapshot |
| Global mute hotkey | Customizable (default `⌘⇧M`) | `Ctrl+Shift+M` (toggleable) | `Ctrl+Shift+M` |
| Auto-mute when microphone active | Yes (read-only CoreAudio) | Yes (read-only ConsentStore registry) | Yes (read-only `/proc/asound` / `wpctl`) |
| Secure Input pause | When macOS signals Secure Input | No | No |
| Per-app exclusions | Yes (bundle IDs + picker) | Yes (`excluded_exes` + running-apps picker) | No |
| VoiceOver / Accessibility | VoiceOver announcements | AccessKit widget metadata + High Contrast | CLI + terminal desktop entry |
| Launch at Login | Yes (`SMAppService`) | Yes (`Run` + `StartupApproved`) | Yes (`systemd --user`) |

</details>

---

## Building, Testing & Custom Packs

- **macOS (`Klickr/`)**:
  ```bash
  python3 scripts/build_soundpacks.py --verify-only
  (cd Klickr && swift build -c release -Xswiftc -strict-concurrency=complete && swift test)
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
│   ├── homebrew/klickr.rb                # Homebrew cask snapshot
│   ├── winget/                           # WinGet submission snapshot
│   └── aur/                              # AUR package snapshot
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
