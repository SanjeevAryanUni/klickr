# Releasing Klickr

Push a `release/*` branch to rehearse native tests, builds, packaging and checksums. Branch builds skip signing credentials, attestations and publication. The **Release** workflow exposes the combined archives in `klickr-release-assets` and the verified package recipes in `klickr-manifests`. The preview links download the latest published desktop builds.

## Before a tag

- Update both Cargo packages and lockfiles, both installers, the macOS version and build number, the RPM default and the changelog. Regenerate the sampler with `python3 scripts/build_preview.py` whenever samples change. Open `dist/Klickr-preview.html` offline and try the typewriter and a pack with release sounds. The `docs` folder also works as a static website.
- Review the branch run. On clean systems, try a fresh install and an upgrade from the previous stable release, then test playback, mute, wake, output switching, microphone auto-mute, login startup and removal. Check that settings and custom packs survive upgrades. Use dummy text in sensitive fields.
- On Mac, test **Test** before granting access. Allow Input Monitoring and refresh, then verify the Secure Input indicator in an app that enables it. Test with and without an accelerometer. On Windows, extract the full ZIP and try the tray, exclusions and **Compare All**. On Linux, run `--doctor` with and without read access and verify keyboard hot-plug and service shutdown.
- Ask five new testers to try the published instructions without coaching. Record OS, time to first sound, confusing prompts and failures. Keep sensitive details out of public reports.

## Signing and publication

Use repository secrets for signing. Apple signing uses `APPLE_CERTIFICATE_P12` (base64), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_NOTARY_KEY` (PEM or base64), `APPLE_NOTARY_KEY_ID`, `APPLE_NOTARY_ISSUER_ID` and optionally `APPLE_SIGNING_IDENTITY`. Windows signing accepts a supported Authenticode certificate via `WINDOWS_CERTIFICATE_PFX` (base64) and `WINDOWS_CERTIFICATE_PASSWORD`. Never commit certificates or keys. A hardware-backed certificate needs its provider's signing service instead.

Open a pull request into `main` and wait for all three platform checks. After merging, tag the resulting commit on `main` and push only the approved version tag. **A v-prefixed tag publishes automatically.** Use a suffix such as `-rc.1` for a public prerelease. Check signing status in the published notes, download the files, verify the checksums and GitHub attestations and repeat the first-launch test.

For stable releases, use the **tag run's** `klickr-manifests` artifact. A branch rehearsal can produce different bytes. Alternatively run `python3 scripts/release_manifests.py 2.4.0 path/to/verified-assets dist/manifests`. Compare the new manifests, submit the tap, WinGet and AUR updates separately, and refresh the repository snapshots through a follow-up pull request after publication.
