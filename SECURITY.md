# Security Policy

## Threat Model & Privacy Guarantees

Klickr is designed from the ground up as a **100% local, offline desktop utility** with **zero keystroke logging**:

- **No network telemetry or keystroke storage**: Klickr never opens outbound network connections (aside from user-initiated installer downloads), never writes typed characters to disk, and never stores a history of global input. Held-key state and the most recent sound classification are kept in memory for playback and the live meter. Text entered explicitly into the Windows demo stays in memory.
- **Listen-only input access**:
  - **macOS**: Uses a read-only `CGEventTap` (`listenOnly`) for key-group classification and disables the tap while muted or inside excluded apps. Automatically pauses playback whenever `IsSecureEventInputEnabled()` is active. Some password fields do not request Secure Input.
  - **Windows**: Uses `WH_KEYBOARD_LL` strictly listen-only (`CallNextHookEx`), ignores injected software keystrokes (`LLKHF_INJECTED`), and resets held-key tracking on `lockapp.exe` (`Win+L`).
  - **Linux**: Opens `/dev/input/event*` strictly read-only without `EVIOCGRAB` (`grab()`), ignoring mouse buttons and media/power keys. The listener and diagnostic scan pass read-only descriptors to `Device::from_fd` starting in v2.4.0. Earlier releases used a library that tried read/write before falling back to read-only. Group membership can grant broad access to other programs too. For alternatives, see [KlickrLinux/README.md](KlickrLinux/README.md).
- **Sensitive fields** — Windows and Linux do not detect password fields. Use mute before entering secrets. Per-app exclusions are available on Windows and macOS. Sounds can reveal timing and key categories to people nearby.
- **Read-only microphone activity detection**: Auto-mute checks only whether an input stream is active (`kAudioDevicePropertyDeviceIsRunningSomewhere` on macOS, `ConsentStore\microphone` registry timestamps on Windows, `/proc/asound` and `wpctl status` on Linux). Klickr never requests microphone permission or records audio.
- **Custom sound pack sandboxing**: Pack imports enforce a `50 MiB` total size limit, `200` file cap, `2 MiB` `manifest.json` cap, strict `[A-Za-z0-9][A-Za-z0-9_-]{0,63}` ID validation, no symlinks, and strict relative path containment (blocking `..`, absolute paths, `~`, backslashes, and URL schemes).

## Binary Signing & Supply-Chain Verification

- **Checksum verification**: Both `install.sh` and `install.ps1` verify downloads against `SHA256SUMS.txt` before extracting or replacing installed binaries.
- **Sigstore build provenance**: Tagged GitHub Releases (`v2.2.0`+) attach SLSA/Sigstore build provenance attestations generated via `actions/attest-build-provenance`. You can verify any downloaded release asset with the GitHub CLI:
  ```bash
  gh attestation verify <downloaded-file> --owner SanjeevAryanUni
  ```
- **Publisher identity** — The tag workflow supports Apple Developer ID signing and notarization and Windows Authenticode signing when credentials are configured. Otherwise the Mac build is ad-hoc signed and the Windows build is unsigned. Review the specific release notes and system prompts. If you cannot verify a download, leave it closed. The installers do not remove quarantine or launch the downloaded app automatically.
- **Updates** — macOS may ask you to renew Input Monitoring access after an ad-hoc update. Use the menu bar setup card and only grant access needed for the listener.

## Reporting a Vulnerability

If you discover a security issue (for example: path traversal in custom pack imports, privilege escalation in installers/packaging, or unexpected keystroke data exposure):

1. **Please do not open a public GitHub issue** with exploit details before a fix is available.
2. Use **GitHub Security Advisories** (**Security -> Advisories -> Report a vulnerability** on this repository) for private coordinated disclosure.
3. Include affected platform/version, reproduction steps, and impact assessment. We aim to acknowledge reports within 72 hours and coordinate a patched release promptly.
