# Klickr for Windows

Lightweight, native Windows system-tray companion for **Klickr** — mechanical keyboard acoustics written in pure Rust (`windows-sys`, `cpal`, `hound`) with **no WebView2 bloat** and **zero keystroke logging**.

Reuses the shared Schema v2 sound packs directly from `../Klickr/Sources/KlickrCore/Resources/SoundPacks/` with zero audio duplication in git.

---

## Feature Parity vs. macOS

| Feature | macOS (`Klickr/`) | Windows (`KlickrWindows/`) | Notes |
| --- | :---: | :---: | --- |
| 14 studio sound packs (Schema v2) | Yes | Yes | Loaded from `SoundPacks/` next to `klickr.exe` (or dev path) |
| Custom packs (`manifest.json` v2) | Yes | Yes | Drop folders into `%APPDATA%\Klickr\SoundPacks` |
| Missing `release` stays silent | Yes | Yes | Never fakes a press sound on key-up (`1960s Typewriter`) |
| 16-voice stereo mixer + round-robin | Yes (`AVAudioEngine`) | Yes (pure Rust DSP) | Zero allocations in audio callback; linear resampling to WASAPI rate |
| Pitch variation & QWERTY stereo pan | Yes | Yes | ±1.5% / ±2.0% varispeed; ergonomic `-0.35…0.35` pan map |
| Tone EQ (*Thock ↔ Clack*) & limiter | Yes | Yes | 1-pole tilt EQ + soft `tanh` limiter with `-1.7 dB` headroom |
| Hardware chassis accelerometer | Yes (Apple Silicon SPU) | No | Windows laptops rarely expose an ~800 Hz chassis accelerometer |
| Adaptive Cadence velocity (4 tiers) | Yes | Yes (default) | EWMA inter-keystroke timing + key-mass weighting |
| Fixed Medium velocity mode | Yes | Yes | Uniform `Medium` (`0.72×`) feedback |
| Global mute hotkey | `⌘⇧M` | `Ctrl+Shift+M` | Native `RegisterHotKey` |
| Auto-mute when mic is active | Yes (CoreAudio) | Yes (read-only registry) | Polls `ConsentStore\microphone` — no mic permission prompt |
| Per-app exclusions | Yes (bundle IDs) | Yes (`excluded_exes`) | Configured in `%APPDATA%\Klickr\config.json` |
| Isolated pack preview | Yes | Yes | Selecting a pack plays a preview without disturbing active voices |
| Launch at Login | Yes (`SMAppService`) | Yes (`HKCU\...\Run`) | Toggle right from the tray menu |
| Auto-recovery on headset change | Yes | Yes | Rebuilds WASAPI stream automatically on disconnect/error |

---

## Privacy

Klickr for Windows is **100% local and offline** with **zero keystroke logging**:

- The `WH_KEYBOARD_LL` hook is strictly listen-only (always calls `CallNextHookEx`) and ignores software-injected keystrokes (`LLKHF_INJECTED`).
- No characters, text buffers, passwords, or keystroke histories are recorded, written to disk, or transmitted anywhere.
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

# Build optimized native GUI executable (<2 MB, no console window)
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

Custom packs are scanned from `%APPDATA%\Klickr\SoundPacks`.

---

## Configuration (`%APPDATA%\Klickr\config.json`)

Settings are saved atomically via sibling temp file + rename. Open it directly from the tray menu (**Open Config File**). Example:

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
  "play_modifier_keys": true,
  "play_key_repeat": false,
  "auto_mute_on_mic": true,
  "hotkey_enabled": true,
  "excluded_exes": ["discord.exe", "obs64.exe"]
}
```

- `excluded_exes` matching is case-insensitive and accepts names with or without `.exe`.
- Out-of-range or non-finite numeric values are safely clamped on load and save.

---

## Tray Controls

Right-click the Klickr tray icon (or double-click to toggle mute):

- **Status header** (`Active`, `Muted`, `Paused (Mic Active)`, `Paused (Excluded App)`)
- **Mute / Resume** (`Ctrl+Shift+M`)
- **Sound Pack** submenu (all 14 built-in packs + any custom packs, with checkmarks and instant preview)
- **Volume** (`0%`, `25%`, `50%`, `75%`, `100%`)
- **Tone** (`Thock (Warm)`, `Neutral`, `Clack (Crisp)`)
- **Velocity Mode** (`Adaptive Cadence`, `Fixed Medium`)
- **Toggles**: Upstroke Release Sounds, Spatial Stereo Panning, Natural Pitch Variation, Play Modifier Keys, Play Held-Key Repeat, Auto-Mute on Mic Active, Launch at Login
- **Test Sound**, **Open Custom Packs Folder**, **Open Config File**, **Quit**
