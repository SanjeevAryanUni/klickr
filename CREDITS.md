# Sound Pack Credits & Licenses

All sound packs shipped with Klickr are built from real, open-license keyboard and typewriter recordings—no synthetic sine-wave generators and no unlicensed/proprietary profiles. Every pack directory inside `Klickr/Sources/KlickrCore/Resources/SoundPacks/<id>/` contains its verbatim `LICENSE` file and a Schema v2 `manifest.json` recording its exact author, license, and upstream URL.

The [six-second README comparison](docs/media/compare.mp3) plays the same pattern using 1960s Typewriter (Spring_Tide, CC0), Cherry MX Blue and Holy Panda (Thomas Lai, MIT). The clips use the bundled recordings with adjusted levels and stereo placement. The keyboard illustrations show the three packs in playback order.

To rebuild and verify the entire library from upstream sources:

```bash
python3 scripts/build_soundpacks.py --sources-dir /path/to/sources
python3 scripts/build_soundpacks.py --verify-only
```

---

## Included Sound Packs (14 total) — 2.74 MiB (2.87 MB decimal, 190 WAV files)

Audio format across all files: **44,100 Hz, 2-channel stereo, 16-bit little-endian PCM WAV**, DC-removed, onset-trimmed (`0.09 ms` max lead silence), tail-trimmed with adaptive cosine fade-outs (up to `8 ms`), peak ceiling **`-2.5 dBFS`**, RMS-balanced (`press` alpha `-27.1` to `-25.5 dBFS`, `release` alpha `-30.5 dBFS`), and **0 clipped samples**.

### Mechanical & Electrostatic Switches — MIT License

Source repository: [`tplai/kbsim`](https://github.com/tplai/kbsim)  
Copyright © Thomas Lai — Licensed under the **MIT License** (verbatim copy saved as `LICENSE` in each pack directory).

| Pack ID | Display Name | Type | Upstream Folder | Press / Release Audio |
| --- | --- | --- | --- | --- |
| `holy-panda` | Holy Panda | Tactile | `src/assets/audio/holypanda` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `cherry-mx-brown` | Cherry MX Brown | Tactile | `src/assets/audio/mxbrown` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `topre` | Topre | Tactile | `src/assets/audio/topre` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `cherry-mx-blue` | Cherry MX Blue | Clicky | `src/assets/audio/mxblue` | 5 alpha + derived space/enter/backspace/modifier (press & release) |
| `kailh-box-navy` | Kailh Box Navy | Clicky | `src/assets/audio/boxnavy` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `skcm-blue-alps` | SKCM Blue Alps | Clicky | `src/assets/audio/bluealps` | 5 alpha + space + enter + backspace + derived modifier (press); 2 alpha (`GENERIC` + `GENERIC_long`) + space + enter + backspace + derived modifier (release) |
| `gateron-black-ink` | Gateron Black Ink | Linear | `src/assets/audio/blackink` | 4 unique alpha + space + enter + backspace + derived modifier (press & release) |
| `gateron-red-ink` | Gateron Red Ink | Linear | `src/assets/audio/redink` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `alpaca` | Alpaca | Linear | `src/assets/audio/alpaca` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `nk-cream` | NovelKeys Cream | Linear | `src/assets/audio/cream` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `cherry-mx-black` | Cherry MX Black | Linear | `src/assets/audio/mxblack` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `turquoise-tealios` | Tealios V2 | Linear | `src/assets/audio/turquoise` | 5 alpha + space + enter + backspace + derived modifier (press & release) |
| `buckling-spring` | Buckling Spring | Vintage | `src/assets/audio/buckling` | 5 alpha + space + enter + backspace + derived modifier (press & release) |

**Caveats & derived-key disclosures for `tplai/kbsim` packs:**
- `modifier` (`press/modifier.wav`, `release/modifier.wav`): `tplai/kbsim` does not ship separate modifier key recordings. Each pack derives a subtle acoustically distinct modifier sample from `GENERIC_R1` (press) and `GENERIC` (release) via Catmull-Rom resampling (`0.95×` / `0.96×` pitch) and a gentle one-pole low-pass filter (`6000 Hz` / `5600 Hz`) so stabilized keys have natural weight with zero duplicate files.
- `cherry-mx-blue`: Upstream `mxblue` includes `GENERIC_R0..R4` (press) and `GENERIC` (release) without dedicated `SPACE`, `ENTER`, or `BACKSPACE` recordings. Those three groups are derived from `GENERIC_R2`/`R3`/`R4` (press) and `GENERIC` (release) using subtle pitch-down resampling (`0.84×`, `0.90×`, `0.94×`) and gentle low-pass filtering (`4200 Hz`, `5200 Hz`, `6400 Hz` press; `3800 Hz`, `4800 Hz`, `5800 Hz` release).
- `gateron-black-ink`: Upstream `press/GENERIC_R2.mp3` and `press/GENERIC_R3.mp3` are byte-for-byte identical, so `GENERIC_R3.mp3` is excluded to keep 4 strictly unique alpha press variations.

### Vintage Typewriter — CC0 1.0 Universal

| Pack ID | Display Name | Type | Original Recording | License |
| --- | --- | --- | --- | --- |
| `typewriter` | 1960s Typewriter | Vintage | [`OLD_Typewriter_ALL.wav` by Spring_Tide (Freesound #259498)](https://freesound.org/s/259498/), adapted via [`tomdrops/neo-typewriter-sounds`](https://github.com/tomdrops/neo-typewriter-sounds) (`sounds/1960s-mechanical-typewriter`) | **CC0 1.0 Universal** (verbatim legal code + upstream `CREDITS.txt` saved as `LICENSE`) |

**Caveats for `typewriter`:**
- Upstream `down_1.wav` and `down_2.wav` are byte-for-byte identical to `backspace_down_0.wav` and `backspace_down_1.wav`; `press/alpha_1..4.wav` uses the four unique strikes (`down_0`, `down_3`, `down_4`, `down_5`) and `press/backspace.wav` uses `backspace_down_0.wav`.
- `press/enter.wav` uses `return_down_0.wav`, trimmed naturally at `380 ms` with an `8 ms` cosine fade-out.
- Upstream `up_*.wav` and `return_up_0.wav` contain 20 ms of digital silence (`-120 dBFS`), so release sounds are omitted honestly from `manifest.json`.

---

## Rejected & Omitted Upstream Profiles

The following upstream profiles were inspected during curation and intentionally **not** included:

### Rejected for licensing or provenance
- **`nathan-fiscaletti/keyboardsounds`** (repository license: **GPLv3**):
  - `ios` — no per-profile license; attributed to `Apple Inc. (Sampled)` (proprietary).
  - `banana-split`, `apex-pro-tkl-v2`, `logitech-g915-tkl-brown`, `g502x-wireless` — no per-profile license files (repo is GPLv3; `g502x-wireless` is also a mouse profile).
  - `mx-speed-silver`, `nk-cream`, `telios-v2`, `typewriter`, `opera-gx` — no per-profile license files (attributed generically to `Mechvibes Community`). Note: `nk-cream` and `turquoise-tealios` were sourced cleanly from MIT `tplai/kbsim`, and `typewriter` from CC0 1.0 `Spring_Tide` (Freesound #259498) instead.
- **Legacy synthetic generator (`scripts/generate_sound_packs.py`, deleted)** — removed in favor of 100% real studio/hardware recordings.

### Cleanly licensed alternatives omitted for curation / quality
- **`hainguyents13/mechvibes`** (`soundpacks/LICENSE`: **CC BY 4.0**, Copyright © Hai Nguyen — *"Keyboard sounds from Mechvibes (https://mechvibes.com)"*):
  - `cherrymx-blue-pbt` and `cherrymx-blue-abs` showed hard clipping (`0.0 dBFS`, 7–13 clipped samples) on raw slices.
  - Remaining packs (`cherrymx-black-abs/pbt`, `cherrymx-brown-abs/pbt`, `cherrymx-red-abs`, `eg-crystal-purple`, `eg-oreo`, `eg-oreo-classic`, `topre-purple-hybrid-pbt`) are properly licensed under CC BY 4.0 but were omitted in favor of the unclipped, cohesive, multi-take MIT `tplai/kbsim` recordings.
- **`tomdrops/neo-typewriter-sounds`** (`sounds/`):
  - `ibm-selectric-ii` (**CC0 1.0**, secretmojo Freesound #224012), `olivetti-lettera-22` (**CC0 1.0**, keithpeter Freesound #123344), and `daisy-wheel-typewriter` (**CC BY 4.0**, FreqMan Freesound #32269) are cleanly licensed but omitted to keep the bundled library focused at 14 distinct packs and under 3 MB.
