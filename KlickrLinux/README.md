# Klickr for Linux (Fedora / Ubuntu / Wayland)

Lightweight, native Linux daemon for **Klickr** — velocity-sensitive mechanical keyboard acoustics written in pure Rust (`evdev`, `cpal`, `ctrlc`) with **zero GUI bloat**, **Wayland-native input**, and **zero keystroke logging**.

Reuses the pure-Rust core library (`KlickrWindows/src/{config,dsp,keygroup,pack,velocity}.rs`) and the shared Schema v2 sound packs from `../Klickr/Sources/KlickrCore/Resources/SoundPacks/` with zero duplication.

---

## Privacy & Security

Klickr for Linux is **100% local and offline**:

- Opens `/dev/input/event*` strictly **read-only** via `File` and `Device::from_fd` and **never calls `grab()`** — every keystroke passes straight through to your Wayland compositor or X11 session untouched.
- **Sensitive fields** — Linux cannot identify password fields or exclude specific apps. Mute with `Ctrl+Shift+M` before entering private information.
- **Zero keystroke logging**: no characters, text buffers, passwords, key names, or typing histories are recorded, printed, written to disk, or transmitted anywhere.
- Mouse buttons (`BTN_LEFT`, etc.), media keys, and power buttons are ignored.
- Microphone auto-mute is **read-only**: checks `/proc/asound/card*/pcm*c/sub*/status` (`state: RUNNING`) and PipeWire `wpctl status` active capture streams without ever opening a recording device.

---

## Building & Testing

### System Dependencies

**Fedora:**
```bash
sudo dnf install rust cargo alsa-lib-devel pkgconfig
```

**Ubuntu / Debian:**
```bash
sudo apt install rustc cargo libasound2-dev pkg-config
```

### Build & Run Tests

```bash
# Run cross-platform pure-Rust unit tests (works on Linux, macOS, and Windows)
cargo test --manifest-path KlickrLinux/Cargo.toml

# Build optimized native binary (~2 MB, zero GUI dependencies) for x86_64 or aarch64
RUSTFLAGS="-D warnings" cargo build --release --manifest-path KlickrLinux/Cargo.toml
```

The built binary is written to `KlickrLinux/target/release/klickr`. Release builds are provided for both `x86_64` and `aarch64` (`arm64`), including RPM packages (`.x86_64.rpm` / `.aarch64.rpm`) that install `/usr/bin/klickr`, `/usr/share/klickr/SoundPacks`, `/usr/lib/systemd/user/klickr.service`, `/usr/share/applications/klickr.desktop`, and `/usr/share/icons/hicolor/512x512/apps/klickr.png`.

---

## Keyboard access on Wayland and X11

Run `klickr --test` to preview audio and `klickr --doctor` to check for a readable keyboard. If a keyboard is detected, no group change is needed. Otherwise, ask your administrator for read permission on your keyboard device. Klickr retries automatically.

<details>
<summary>Optional system-wide input group access</summary>

Membership in the `input` group can give **all programs running as your user** broad access to input devices. If you understand and accept that scope, run `sudo usermod -aG input "$USER"`, log out and back in, and rerun `klickr --doctor`. To revoke group membership later, run `sudo gpasswd -d "$USER" input` and log out of all sessions.

</details>

---

## Usage & CLI Examples

Run in the foreground (press `Ctrl+Shift+M` to toggle mute, `Ctrl+C` to quit):

```bash
klickr
```

Configure settings (persisted atomically to `${XDG_CONFIG_HOME:-~/.config}/klickr/config.json` and live-reloaded by a running daemon within ~1s):

```bash
klickr --status             # show enabled/disabled state, active pack, DSP settings, systemd, audio/mic
klickr --enable             # enable keystroke sounds (persisted & live-reloaded within ~1s)
klickr --disable            # mute/disable keystroke sounds (persisted & live-reloaded within ~1s)
klickr --list-packs
klickr --pack holy-panda
klickr --volume 75
klickr --tone thock         # thock | neutral | clack
klickr --mode cadence       # cadence | fixed
klickr --mic-mute on        # on | off
klickr --release on         # on | off
klickr --spatial on         # on | off
klickr --pitch on           # on | off
klickr --test               # play one preview keystroke via PipeWire/ALSA
klickr --doctor             # check enabled state, systemd unit, packs, audio output, evdev access, mic monitor
```

Flags can also be combined (for example: `klickr --pack cherry-mx-blue --volume 60 --test`).

---

## Auto-Start with systemd (User Service)

Install, enable, and start `~/.config/systemd/user/klickr.service` (ordered after `pipewire.service`, `pipewire-pulse.service`, and `sound.target`, using `WantedBy=default.target` so both desktop sessions and headless SSH/TTY sessions work):

```bash
# Install and start using the current binary path
./KlickrLinux/target/release/klickr --install-service

# Or enable the system-installed unit when installed via RPM (/usr/lib/systemd/user/klickr.service)
systemctl --user enable --now klickr.service

# Check status or logs
klickr --status
systemctl --user status klickr.service
journalctl --user -u klickr.service -f

# Stop, disable, and remove the user unit file
./KlickrLinux/target/release/klickr --uninstall-service
```

---

## Sound Pack Lookup Order

Built-in Schema v2 packs are searched in order:

1. `<exe_dir>/SoundPacks`
2. `<exe_dir>/../share/klickr/SoundPacks`
3. `/usr/share/klickr/SoundPacks`
4. `$XDG_DATA_HOME/klickr/SoundPacks` (and `~/.local/share/klickr/SoundPacks` fallback even when `XDG_DATA_HOME` is customized)
5. Development repo paths (`../Klickr/Sources/KlickrCore/Resources/SoundPacks`, etc., gated behind `cfg!(debug_assertions)` for CWD-relative paths)

Custom packs are merged from `~/.config/klickr/SoundPacks` (validated with the same strict Schema v2 and symlink-safety checks as macOS and Windows).
