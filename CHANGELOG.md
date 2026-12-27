# Changelog

All notable changes to **Klickr** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.4.0] - 2026-12-27

### Getting started
- **Listen first** — Download `Klickr-preview.html` and open it in a browser. Try all 14 packs offline without granting keyboard access.
- **Mac** — Open Klickr from Applications and click **Test** in the menu bar. Enable Input Monitoring to hear typing in other apps. You may need to refresh or reopen after an upgrade.
- **Windows** — Extract the entire ZIP. Keep `SoundPacks` beside `klickr.exe`. Use the tray icon to try a phrase in the new Typing Demo Studio.
- **Linux** — Extract the tarball for your CPU or install the Fedora RPM. Run `klickr --doctor` before enabling the user service.

### What's new
- macOS shows a setup guide on first launch without input access. The listener waits for access, resets pending sounds on sleep and handles rapid presses in order.
- Windows adds pack comparisons, improved tray and window behavior, and clearer audio and pack errors.
- Linux opens input devices read-only for both listening and diagnostics. The service handles disconnected keyboards, multiple devices and shutdown more reliably.
- The macOS and Windows scripts verify downloads and leave the first launch to you. macOS quarantine is preserved. The release workflow supports optional Developer ID notarization and Windows Authenticode signing.

### Privacy and compatibility
- Klickr processes global key presses locally. Sound can reveal typing rhythm. macOS pauses when Secure Input is active. Some password fields do not use it. Windows and Linux do not automatically detect password fields. Mute with **⌘⇧M** on Mac or **Ctrl+Shift+M** on Windows and Linux.
- Check the signing information for your download before opening. A matching checksum alone does not identify the publisher.

## [2.3.0] - 2026-12-26

### Added
- **Audio demo**: `docs/media/demo.mp3` (18 s; Holy Panda soft vs. slam, Cherry MX Blue, Topre, velocity ramp), generated reproducibly from the bundled packs by `scripts/generate_demo_audio.py`, linked from the top of the README.
- **Package-manager manifests** under `packaging/` (Homebrew Cask, winget, AUR `klickr-bin`) with real v2.2.0 checksums; upstream submissions are still pending, so they are installable from a local checkout only for now.
- **CI hardening**: clippy (`-D warnings`) and `cargo fmt --check` for both Rust crates, blocking ShellCheck, a weekly `cargo audit` workflow, and all GitHub Actions pinned by commit SHA.

### Changed
- **Installers are now pinned end to end**: `install.sh` / `install.ps1` default to their embedded release version instead of downloading the latest assets; pass `--latest` / `-Latest` (or `--version latest`) to track the newest release. The macOS installer now aborts before replacing an existing app if `codesign --verify` fails (`KLICKR_ALLOW_UNSIGNED=1` overrides for self-built bundles).
- **README media slimmed down**: banner/screenshots/demo converted to WebP (7.2 MB → ~0.84 MB for images/animation) and the banner's stale version text removed.
- App-code fixes from the post-v2.2.0 audit are in progress separately and will be listed here once verified.

## [2.2.0] - 2026-12-26

### Added
- **macOS Universal Binary (`arm64` + `x86_64`)**: `scripts/build_app.sh` supports `UNIVERSAL=1` and GitHub Releases now ship `Klickr-macOS-universal.zip` for both Apple Silicon and Intel Macs (plus opt-in Developer ID signing, notarization, and `.dmg` packaging when Apple signing secrets are configured).
- **macOS Customizable Global Hotkey**: Added a shortcut recorder (`Record…` + `Reset`) in **Rules** to customize the global mute hotkey (default `⌘⇧M`) with collision error reporting and live dynamic re-registration.
- **macOS Accessibility & UX Polish**: Added VoiceOver announcements for mute toggles, mic auto-mute changes, custom pack imports, and zero-volume alerts, plus a 5-second **Undo** banner when deleting custom sound packs.
- **Linux `aarch64` / ARM64 Releases**: Added `ubuntu-24.04-arm` builds producing `klickr-linux-aarch64.tar.gz` and `klickr-<version>-1.aarch64.rpm`, alongside `x86_64`.
- **Linux RPM Desktop & Service Integration**: RPM packages now bundle `/usr/lib/systemd/user/klickr.service`, `/usr/share/applications/klickr.desktop`, `/usr/share/icons/hicolor/512x512/apps/klickr.png`, and a `%preun` user-service cleanup tip.
- **Linux CLI Controls**: Added `--status`, `--enable`, and `--disable` flags and extended `--doctor` with enabled state and `systemd` user unit diagnostics.
- **Supply-Chain & Community Files**: Added `CHANGELOG.md`, `SECURITY.md`, `CONTRIBUTING.md`, GitHub issue templates, Dependabot configuration, and Sigstore build provenance attestations (`actions/attest-build-provenance@v2`) on tagged releases.

### Changed
- **macOS Audio & Velocity Pipeline**: Dispatched `SoundEngine.playVoice` off the `CGEventTap` callback thread onto a dedicated `.userInteractive` serial queue, normalized the SPU accelerometer gravity filter by actual `dt`, tightened velocity lookback, excluded modifier/repeat strokes from EWMA cadence, added bounded stalled-sensor recovery, and disabled the `CGEventTap` while muted/auto-muted while keeping the global hotkey active.
- **Windows Audio & Tray Polish**: Added zero-COM 2-second default output device change detection, `lockapp.exe` key-tracker reset, premultiplied tray icon alpha for Windows 11 Light taskbars, `WH_KEYBOARD_LL` fast-path atomic state checks, and zero-warning (`RUSTFLAGS="-D warnings"`) Rust CI enforcement.
- **Linux Audio & Input Accuracy**: Fixed `evdev` release events from polluting EWMA cadence, batched multichannel rendering (`channels > 8`) with partial-frame guards, gated CWD dev pack paths behind debug builds, and standardized `WantedBy=default.target` on the systemd user unit.
- **Installer & Docs**: Updated `install.sh` to auto-select `Klickr-macOS-universal.zip` (with `Klickr-macOS-arm64.zip` fallback for older tags) and `klickr-linux-aarch64.tar.gz` on ARM64 Linux, and fixed misleading install output.

## [2.1.0] - 2026-12-26

### Added
- **Native Windows Companion UI (`KlickrWindows`)**: Replaced the headless Windows tray prototype with a native `eframe`/`egui` GPU-rendered popover (`Dark Obsidian`, `Light`, and Windows High Contrast themes), multi-resolution `.ico` tray/window icon, live typing telemetry, `+ Import…` custom pack picker, `Excluded Apps` running-app picker, and `0%–25%` room reverb.
- **Fedora / Linux Packaging (`packaging/build_rpm.sh`)**: Added automated `.rpm` builds alongside tarballs in GitHub Releases, plus `XDG_CONFIG_HOME` / `XDG_DATA_HOME` support in `install.sh` and atomic Linux rollback on failed updates.

### Changed
- Hardened config loading with `.bak` backup on corrupt JSON, safe `tanh` output ceiling (`0.98`), and `Ctrl+Shift+M` live hotkey toggle on Windows.

## [2.0.0] - 2026-12-25

### Added
- **macOS Menu Bar App (`Klickr`)**: Apple Silicon SPU accelerometer impact sensing, 4-tier velocity engine (`Soft`, `Medium`, `Hard`, `Slam`), Adaptive Cadence & Fixed Medium modes, 16-voice `AVAudioEngine` DSP graph (varispeed pitch jitter, QWERTY stereo panning, 2-band Tone EQ, room reverb, limiter), silent in-popover key auditioning, mic auto-mute, per-app exclusions, `⌘⇧M` global mute, and custom Schema v2 sound pack import.
- **14 Studio-Recorded Sound Packs (190 WAVs, 2.74 MiB)**: Sourced from MIT (`tplai/kbsim`) and CC0 1.0 (`Spring_Tide` / Freesound #259498) recordings with full provenance in `CREDITS.md`.
- **Native Windows (`KlickrWindows`) & Wayland-Native Linux (`KlickrLinux`) Companions**: Shared pure-Rust DSP and pack engine with `WH_KEYBOARD_LL` + WASAPI on Windows and read-only `evdev` + PipeWire/ALSA + systemd user unit on Linux.
- **Cross-Platform Installers & CI**: Added `install.sh`, `install.ps1`, `SHA256SUMS.txt` verification, and automated GitHub Actions workflows across macOS, Windows, and Linux.
