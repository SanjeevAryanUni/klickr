# Klickr for Windows

Lightweight, native Windows 10/11 system-tray app for **Klickr** — velocity-sensitive mechanical keyboard acoustics written in pure Rust (`eframe`/`egui`, `windows-sys`, `cpal`, `hound`) with **zero WebView2 bloat** and **zero keystroke logging**.

Reuses the shared Schema v2 sound packs directly from `../Klickr/Sources/KlickrCore/Resources/SoundPacks/` with zero audio duplication in git.

---

## Feature Parity vs. macOS

| Feature | macOS (`Klickr/`) | Windows (`KlickrWindows/`) | Notes |
| --- | :---: | :---: | --- |
| 14 studio sound packs (Schema v2) | Yes | Yes | Loaded from `SoundPacks/` next to `klickr.exe` (or dev path) |
| Custom pack import & removal (`manifest.json` v2) | Yes | Yes | **`+ Import…`** picker in the popover (validated, symlink-free, 50 MB / 200 entry caps) |
| Missing `release` stays silent | Yes | Yes | Never fakes a press sound on key-up (`1960s Typewriter`) |
| 16-voice stereo mixer + round-robin | Yes (`AVAudioEngine`) | Yes (pure Rust DSP) | Zero allocations in audio callback; zero-CPU idle bypass when silent |
| Pitch variation & QWERTY stereo pan | Yes | Yes | ±1.5% varispeed; ergonomic `-0.35…0.35` stereo pan map |
| Tone EQ (*Thock ↔ Clack*) & room reverb | Yes | Yes | 1-pole tilt EQ + `0%–25%` stereo room reverb + soft `tanh` limiter (`-1.7 dB` headroom) |
| Hardware chassis accelerometer | Yes (Apple Silicon SPU) | No | Windows laptops rarely expose an ~800 Hz chassis accelerometer |
| Adaptive Cadence velocity (4 tiers) | Yes | Yes (default) | EWMA inter-keystroke timing + key-mass weighting (press-only so key-up never skews cadence) |
| Fixed Medium velocity mode | Yes | Yes | Uniform `Medium` (`0.72×`) feedback |
| Global mute hotkey | `⌘⇧M` | `Ctrl+Shift+M` | Native `RegisterHotKey` with live toggle & conflict detection |
| Auto-mute when mic is active | Yes (CoreAudio) | Yes (read-only registry) | Polls `ConsentStore\microphone` + `\NonPackaged` — displays active app name, zero mic prompts |
| Per-app exclusions | Yes (bundle IDs) | Yes (GUI picker + `.exe`) | **`+ Add App`** running-apps dropdown + **`Browse .exe…`** picker |
| Isolated pack preview | Yes | Yes | **`▶`** preview button plays without switching the active pack or cutting off voices |
| Launch at Login | Yes (`SMAppService`) | Yes (`HKCU\...\Run` + `StartupApproved`) | Honors Task Manager startup disable/enable state honestly |
| Auto-recovery on headset change | Yes | Yes | Rebuilds WASAPI stream automatically on disconnect/error |
| Native popover UI | SwiftUI popover | `eframe`/`egui` popover | Dark Obsidian, Light, and Windows High Contrast themes; embedded `.ico` icon |

---

## Native Popover UI

Click the Klickr tray icon (left-click) to open the native `396×640` Windows 11 popover — no WebView2, no Chromium runtime, no taskbar clutter:

- **First launch**: opens automatically once with a subtle tray tip. Launching `klickr.exe` again while it is already running brings the existing popover to the front.
- **Top chrome**: Klickr icon, `v2.4.0` badge, **`Test`** button (press + 90 ms release), master enable pill switch, and honest status banner (`Active`, `Muted`, `Auto-muted · Mic`, `Paused · <exe>`, or audio/hook/hotkey/save errors with full hover tooltips).
- **`Play` tab**: live telemetry (key group, `DOWN`/`UP`, 4-bar animated velocity meter, active voice count), continuous **Volume** + quick-mute icon, **`Thock ↔ Clack`** tone slider, **Upstroke Release** toggle & volume, **Typing Demo Studio** (preview a phrase or compare all packs), and **Sound Pack Picker** with live search, category chips (`All`, `Clicky`, `Tactile`, `Linear`, `Vintage`, `Custom`), **`+ Import…`**, **`▶`** preview, and custom-pack removal.
- **`Feel` tab**: **Adaptive Cadence** vs **Fixed Medium** velocity mode, **Sensitivity**, **Spatial Stereo Keyboard** + width, **Natural Pitch Variation**, **Room Reverb** (`0%–25%`), **Play Modifier Keys**, and **Play Held-Key Repeat**.
- **`Rules` tab**: **Auto-Mute When Mic Active**, live **Global Mute Hotkey (`Ctrl+Shift+M`)** toggle, **Excluded Apps** picker (`+ Add App` from running apps or `Browse .exe…`), **Launch at Login**, **Zero Keystroke Logging** badge, in-app **Licenses & Credits…** modal, **Open Config**, **Open Packs**, and **Quit Klickr**.
- **Tray shortcuts**: Left-click toggles the popover · Double-click or Middle-click toggles Mute · Right-click opens the quick Win32 context menu.

> **Windows 11 Tray Tip**: Windows 11 hides new tray icons inside the **`^`** overflow chevron beside the clock by default. Click **`^`** and drag the Klickr icon onto the taskbar for one-click access.

> **First run** — Extract the entire ZIP and keep the `SoundPacks` folder next to `klickr.exe`. Check the downloaded file's publisher and the SHA-256 on GitHub. Windows may warn about unsigned or unfamiliar builds. If in doubt, stop and verify the release.

---

## Privacy

Klickr for Windows is **100% local and offline** with **zero keystroke logging**:

- The `WH_KEYBOARD_LL` hook is strictly listen-only (always calls `CallNextHookEx`) and ignores software-injected keystrokes (`LLKHF_INJECTED`).
- Global typing is never logged or uploaded. Demo text you enter into the player stays in memory. Windows password fields can still make sounds. Add sensitive apps under **Rules** or mute with **Ctrl+Shift+M**.
- Microphone activity detection is read-only against `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone` (and `\NonPackaged`) checking `LastUsedTimeStart > 0 && LastUsedTimeStop == 0`; it never requests microphone recording permission or captures audio.

---

## Building & Testing

### Requirements
- Windows 10 / 11 (x64)
- Rust stable toolchain (MSVC)

### Commands

```powershell
# Run cross-platform unit tests (works on Windows, macOS, and Linux)
cargo test --manifest-path KlickrWindows/Cargo.toml

# Build optimized native GUI executable (no console window, embedded icon & DPI manifest)
cargo build --release --manifest-path KlickrWindows/Cargo.toml
```

The built binary is written to `KlickrWindows/target/release/klickr.exe`.

### Runtime Asset Lookup
Klickr looks for built-in sound packs in order:
1. `<exe_dir>\SoundPacks`
2. `<exe_dir>\..\Resources\SoundPacks`
3. `<exe_dir>\..\Klickr\Sources\KlickrCore\Resources\SoundPacks`
4. `..\Klickr\Sources\KlickrCore\Resources\SoundPacks` (dev default)
5. `Klickr\Sources\KlickrCore\Resources\SoundPacks` (repo root dev default)

Custom packs are stored in `%APPDATA%\Klickr\SoundPacks`.

---

## Configuration (`%APPDATA%\Klickr\config.json`)

Settings are saved atomically via sibling temp file + rename. If `config.json` is ever corrupted, Klickr backs it up to `config.json.bak` before restoring defaults. Open it from **Rules → Open Config** or the tray menu. Example:

```json
{
  "is_enabled": true,
  "volume": 0.8,
  "selected_pack_id": "holy-panda",
  "velocity_mode": "cadence",
  "sensitivity": 1.0,
  "tone_balance": 0.0,
  "release_enabled": true,
  "release_volume": 0.55,
  "spatial_audio": true,
  "spatial_width": 0.6,
  "pitch_variation": true,
  "reverb_mix": 0.0,
  "play_modifier_keys": true,
  "play_key_repeat": false,
  "auto_mute_on_mic": true,
  "hotkey_enabled": true,
  "has_shown_welcome": true,
  "excluded_exes": ["discord.exe", "obs64.exe"]
}
```

- `excluded_exes` matching is case-insensitive and accepts names with or without `.exe`.
- Out-of-range or non-finite numeric values are safely clamped on load and save (`reverb_mix` in `0.0..=0.25`).
