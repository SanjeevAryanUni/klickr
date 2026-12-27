# Contributing to Klickr

Contributions, bug reports, and cleanly licensed sound packs are warmly welcome!

## Development Setup

### macOS (`Klickr/`)
- **Requirements**: macOS 13.0+, Swift 5.9+ toolchain.
- **Build & test**:
  ```bash
  python3 scripts/build_soundpacks.py --verify-only
  (cd Klickr && swift build -c release -Xswiftc -strict-concurrency=complete && swift test)
  ```
- **Bundle locally**:
  ```bash
  ./scripts/build_app.sh --install          # host arch
  UNIVERSAL=1 ./scripts/build_app.sh        # arm64 + x86_64 universal bundle
  ```

### Windows (`KlickrWindows/`)
- **Requirements**: Windows 10/11 (x64), stable Rust toolchain (MSVC).
- **Build & test**:
  ```powershell
  $env:RUSTFLAGS = "-D warnings"
  cargo test --manifest-path KlickrWindows/Cargo.toml
  cargo build --release --manifest-path KlickrWindows/Cargo.toml
  ```

### Linux (`KlickrLinux/`)
- **Requirements**: Rust stable, `alsa-lib-devel` / `libasound2-dev`, `pkg-config` (and `rpm` / `rpm-build` for `.rpm` packaging).
- **Build & test**:
  ```bash
  RUSTFLAGS="-D warnings" cargo test --manifest-path KlickrLinux/Cargo.toml
  RUSTFLAGS="-D warnings" cargo build --release --manifest-path KlickrLinux/Cargo.toml
  ./packaging/build_rpm.sh --arch "$(uname -m)"
  ```

## Working with main

Open a pull request from a branch or fork into `main`. GitHub runs the macOS (`build-and-test`), Windows (`build-windows`) and Linux (`build-linux`) checks on every pull request. Wait for all three to pass before merging. A second reviewer is optional.

If a change affects the audio samples, manifests or licenses, regenerate the offline sampler with `python3 scripts/build_preview.py` and commit the updated `docs/packs.js`. Try the generated `dist/Klickr-preview.html` locally.

## Pull Request Checklist

1. Keep changes focused and maintain **zero keystroke logging** (never log, store, or transmit typed characters or window text).
2. Keep CI green with zero warnings (`-strict-concurrency=complete` on Swift, `RUSTFLAGS="-D warnings"` on Rust, `bash -n` on shell scripts).
3. Run `python3 scripts/build_soundpacks.py --verify-only` if touching any sound pack assets.
4. Update [CHANGELOG.md](CHANGELOG.md) or platform READMEs when adding user-visible features or CLI flags.

## Contributing Sound Packs

All bundled sound packs must satisfy our strict audio and licensing standards:

1. **Clean, verifiable open license**: Only **MIT**, **CC0-1.0**, **CC BY 4.0**, or similarly permissive licenses with an explicit upstream author, URL, and verbatim `LICENSE` file. Unlicensed profiles or GPL-only/proprietary scrapes cannot be bundled.
2. **Schema v2 `manifest.json`**: Include `schemaVersion: 2`, unique lowercase `id` (`[A-Za-z0-9][A-Za-z0-9_-]{0,63}`), `name`, `type` (`Tactile`, `Clicky`, `Linear`, or `Vintage`), `author`, `license`, `sourceURL`, `keyGroups`, and `sounds.press` (plus `sounds.release` when genuine upstroke recordings exist — omit `release` rather than duplicating press audio).
3. **Audio quality**: Stereo 44,100 Hz 16-bit PCM WAV, zero clipped samples, onset-trimmed, and normalized cleanly. Use `scripts/build_soundpacks.py --verify-only` to validate all bundled packs.
4. **Provenance**: Document every pack and any derived modifier/stabilizer samples honestly in [CREDITS.md](CREDITS.md).
