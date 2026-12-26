# Security Policy

## Threat Model & Privacy Guarantees

Klickr is designed from the ground up as a **100% local, offline desktop utility** with **zero keystroke logging**:

- **No network telemetry or keystroke storage**: Klickr never opens outbound network connections (aside from user-initiated installer downloads), never writes typed characters to disk, and discards transient key-group / velocity classifications immediately after triggering audio.
- **Listen-only input access**:
  - **macOS**: Uses a read-only `CGEventTap` (`listenOnly`) for key-group classification and disables the tap while muted or inside excluded apps. Automatically pauses playback whenever `IsSecureEventInputEnabled()` is active (such as password fields).
  - **Windows**: Uses `WH_KEYBOARD_LL` strictly listen-only (`CallNextHookEx`), ignores injected software keystrokes (`LLKHF_INJECTED`), and resets held-key tracking on `lockapp.exe` (`Win+L`).
  - **Linux**: Opens `/dev/input/event*` strictly read-only without `EVIOCGRAB` (`grab()`), ignoring mouse buttons and media/power keys. Note that membership in the `input` group is required by the Linux kernel to read `/dev/input/event*` without root; see [KlickrLinux/README.md](KlickrLinux/README.md).
- **Read-only microphone activity detection**: Auto-mute checks only whether an input stream is active (`kAudioDevicePropertyDeviceIsRunningSomewhere` on macOS, `ConsentStore\microphone` registry timestamps on Windows, `/proc/asound` and `wpctl status` on Linux). Klickr never requests microphone permission or records audio.
- **Custom sound pack sandboxing**: Pack imports enforce a `50 MiB` total size limit, `200` file cap, `2 MiB` `manifest.json` cap, strict `[A-Za-z0-9][A-Za-z0-9_-]{0,63}` ID validation, no symlinks, and strict relative path containment (blocking `..`, absolute paths, `~`, backslashes, and URL schemes).

## Binary Signing & Supply-Chain Verification

- **Checksum verification**: Both `install.sh` and `install.ps1` verify downloads against `SHA256SUMS.txt` before extracting or replacing installed binaries.
- **Sigstore build provenance**: Tagged GitHub Releases (`v2.2.0`+) attach SLSA/Sigstore build provenance attestations generated via `actions/attest-build-provenance`. You can verify any downloaded release asset with the GitHub CLI:
  ```bash
  gh attestation verify <downloaded-file> --owner SanjeevAryanUni
  ```
- **Unsigned / ad-hoc binary notice**:
  - Prebuilt **macOS** GitHub Release archives are ad-hoc signed (`SIGN_IDENTITY="-"`) unless Apple Developer ID secrets are configured by a maintainer, so macOS Gatekeeper may require removing quarantine (`install.sh` handles this automatically) and upgrades require re-enabling Accessibility & Input Monitoring permissions.
  - Prebuilt **Windows** binaries are currently unsigned; Windows Defender SmartScreen may display a prompt on manual downloads (`More info -> Run anyway`).

## Reporting a Vulnerability

If you discover a security issue (for example: path traversal in custom pack imports, privilege escalation in installers/packaging, or unexpected keystroke data exposure):

1. **Please do not open a public GitHub issue** with exploit details before a fix is available.
2. Use **GitHub Security Advisories** (**Security -> Advisories -> Report a vulnerability** on this repository) for private coordinated disclosure.
3. Include affected platform/version, reproduction steps, and impact assessment. We aim to acknowledge reports within 72 hours and coordinate a patched release promptly.
