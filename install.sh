#!/usr/bin/env bash
set -euo pipefail

REPO="SanjeevAryanUni/klickr"
# Release this copy of the installer belongs to. A script downloaded from a
# release tag installs THAT release by default (not whatever is latest when
# it runs). Bump together with the version in Cargo.toml files / CHANGELOG.
EMBEDDED_VERSION="2.3.0"
MODE="install"
RAW_VERSION=""
TMP_DIR=""
LINUX_ROLLBACK_ACTIVE=false
LINUX_SERVICE_WAS_ACTIVE=false
LINUX_DEST_BIN=""
LINUX_BACKUP_BIN=""
LINUX_STAGING_BIN=""
LINUX_DEST_PACKS=""
LINUX_BACKUP_PACKS=""
LINUX_STAGING_PACKS=""

usage() {
    cat <<'EOF'
Klickr installer for macOS (Universal: Apple Silicon & Intel) and Linux (x86_64 & aarch64).

Usage:
  install.sh [--version <tag>|--latest] [--uninstall] [-h|--help]

Options:
  --version <tag>   Install a specific release tag (e.g., v2.2.0 or 2.2.0),
                    or 'latest' for the newest release.
  --latest          Install the newest release instead of this script's
                    embedded version (v2.3.0).
  --uninstall       Remove Klickr from this system (keeps Linux user config).
  -h, --help        Show this help message.

By default this script installs its embedded release (v2.3.0), so a script
fetched from the v2.3.0 tag can never silently install a newer release.
The copy on the main branch behaves the same way; pass --latest there if you
want to track the newest release.

Examples:
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/v2.3.0/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash -s -- --latest
  curl -fsSL https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.sh | bash -s -- --uninstall
EOF
}

resolve_xdg_dir() {
    local env_val="${1:-}"
    local fallback="$2"
    if [[ -n "$env_val" && "$env_val" == /* ]]; then
        printf '%s' "$env_val"
    else
        printf '%s' "$fallback"
    fi
}

rollback_linux_install() {
    if [[ "$LINUX_ROLLBACK_ACTIVE" != true ]]; then
        return 0
    fi
    echo "Error encountered during Linux install; restoring previous Klickr files..." >&2
    if [[ -n "$LINUX_BACKUP_BIN" && ( -e "$LINUX_BACKUP_BIN" || -L "$LINUX_BACKUP_BIN" ) && -n "$LINUX_DEST_BIN" ]]; then
        mv -f "$LINUX_BACKUP_BIN" "$LINUX_DEST_BIN" 2>/dev/null || true
    elif [[ "${LINUX_CREATED_NEW_BIN:-false}" == true && -n "$LINUX_DEST_BIN" ]]; then
        rm -f "$LINUX_DEST_BIN" 2>/dev/null || true
    fi
    if [[ -n "$LINUX_BACKUP_PACKS" && ( -e "$LINUX_BACKUP_PACKS" || -L "$LINUX_BACKUP_PACKS" ) && -n "$LINUX_DEST_PACKS" ]]; then
        rm -rf "$LINUX_DEST_PACKS" 2>/dev/null || true
        mv -f "$LINUX_BACKUP_PACKS" "$LINUX_DEST_PACKS" 2>/dev/null || true
    elif [[ "${LINUX_CREATED_NEW_PACKS:-false}" == true && -n "$LINUX_DEST_PACKS" ]]; then
        rm -rf "$LINUX_DEST_PACKS" 2>/dev/null || true
    fi
    if [[ -n "$LINUX_STAGING_BIN" ]]; then
        rm -f "$LINUX_STAGING_BIN" 2>/dev/null || true
    fi
    if [[ -n "$LINUX_STAGING_PACKS" ]]; then
        rm -rf "$LINUX_STAGING_PACKS" 2>/dev/null || true
    fi
    if [[ "$LINUX_SERVICE_WAS_ACTIVE" == true ]] && command -v systemctl >/dev/null 2>&1; then
        systemctl --user start klickr.service >/dev/null 2>&1 || true
    fi
    LINUX_ROLLBACK_ACTIVE=false
}

cleanup() {
    rollback_linux_install
    if [[ -n "${TMP_DIR:-}" && -d "${TMP_DIR}" ]]; then
        rm -rf "${TMP_DIR}"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

while [[ $# -gt 0 ]]; do
    case "$1" in
        --uninstall)
            MODE="uninstall"
            shift
            ;;
        --latest)
            RAW_VERSION="latest"
            shift
            ;;
        --version)
            if [[ $# -lt 2 || -z "${2:-}" ]]; then
                echo "Error: --version requires a value (e.g., v2.2.0)." >&2
                exit 1
            fi
            RAW_VERSION="$2"
            shift 2
            ;;
        --version=*)
            RAW_VERSION="${1#--version=}"
            if [[ -z "$RAW_VERSION" ]]; then
                echo "Error: --version requires a value (e.g., v2.2.0)." >&2
                exit 1
            fi
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

validate_version() {
    local v="$1"
    if [[ ! "$v" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+([-.][A-Za-z0-9.]+)?$ ]]; then
        echo "Error: Invalid version tag '$v'. Expected format like v2.2.0 or 2.2.0-rc.1." >&2
        exit 1
    fi
}

VERSION_TAG=""
VERSION_NUM=""
if [[ "$RAW_VERSION" == "latest" ]]; then
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
    # Default: the release this script shipped with (see EMBEDDED_VERSION).
    RAW_VERSION="${RAW_VERSION:-$EMBEDDED_VERSION}"
    validate_version "$RAW_VERSION"
    VERSION_NUM="${RAW_VERSION#v}"
    VERSION_TAG="v${VERSION_NUM}"
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION_TAG}"
fi

fetch_file() {
    local url="$1"
    local dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 --retry-delay 1 -o "$dest" "$url"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url"
    else
        echo "Error: Neither curl nor wget is installed." >&2
        exit 1
    fi
}

compute_sha256() {
    local file="$1"
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}' | tr 'A-F' 'a-f'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}' | tr 'A-F' 'a-f'
    else
        echo "Error: Neither shasum nor sha256sum is available for SHA-256 verification." >&2
        exit 1
    fi
}

has_checksum_entry() {
    local sums_file="$1"
    local target_name="$2"
    awk -v name="$target_name" '
        NF >= 2 {
            file = $2
            sub(/^\*/, "", file)
            sub(/^\.\//, "", file)
            if (file == name) {
                found = 1
                exit
            }
        }
        END { exit(found ? 0 : 1) }
    ' "$sums_file"
}

verify_checksum() {
    local sums_file="$1"
    local target_name="$2"
    local target_path="$3"

    local expected
    expected="$(awk -v name="$target_name" '
        NF >= 2 {
            file = $2
            sub(/^\*/, "", file)
            sub(/^\.\//, "", file)
            if (file == name) {
                print $1
                exit
            }
        }
    ' "$sums_file" | tr 'A-F' 'a-f')"

    if [[ -z "$expected" ]]; then
        echo "Error: No SHA-256 checksum entry found for '${target_name}' in SHA256SUMS.txt." >&2
        exit 1
    fi
    if [[ ! "$expected" =~ ^[0-9a-f]{64}$ ]]; then
        echo "Error: Invalid SHA-256 digest format for '${target_name}'." >&2
        exit 1
    fi

    local actual
    actual="$(compute_sha256 "$target_path")"
    if [[ "$actual" != "$expected" ]]; then
        echo "Error: SHA-256 checksum mismatch for '${target_name}'!" >&2
        echo "  Expected: $expected" >&2
        echo "  Actual:   $actual" >&2
        echo "Aborting installation." >&2
        exit 1
    fi
    echo "Verified SHA-256 checksum for ${target_name}."
}

stop_macos_app() {
    if pgrep -x Klickr >/dev/null 2>&1; then
        echo "Stopping running Klickr instance..."
        if command -v osascript >/dev/null 2>&1; then
            osascript -e 'tell application "Klickr" to quit' >/dev/null 2>&1 || true
        fi
        for _ in 1 2 3 4 5; do
            pgrep -x Klickr >/dev/null 2>&1 || return 0
            sleep 0.2
        done
        pkill -x Klickr >/dev/null 2>&1 || true
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            pgrep -x Klickr >/dev/null 2>&1 || return 0
            sleep 0.2
        done
    fi
}

uninstall_macos() {
    local dest_app="/Applications/Klickr.app"
    stop_macos_app
    if [[ -d "$dest_app" ]]; then
        if [[ ! -w "/Applications" ]]; then
            echo "Error: No write permission to /Applications. Run:" >&2
            echo "  sudo rm -rf \"${dest_app}\"" >&2
            exit 1
        fi
        rm -rf "$dest_app"
        echo "Removed ${dest_app}."
    else
        echo "Klickr is not installed at ${dest_app}."
    fi
    echo "Done. User preferences and custom sound packs under ~/Library/Application Support/Klickr were left intact."
}

install_macos() {
    local arch
    arch="$(uname -m)"
    case "$arch" in
        arm64|x86_64) ;;
        *)
            echo "Warning: Detected unsupported macOS architecture '${arch}'." >&2
            echo "Build from source instead:" >&2
            echo "  git clone https://github.com/${REPO}.git && cd klickr && ./scripts/build_app.sh --install" >&2
            exit 1
            ;;
    esac

    if ! command -v ditto >/dev/null 2>&1; then
        echo "Error: 'ditto' is required on macOS." >&2
        exit 1
    fi
    if [[ ! -w "/Applications" ]]; then
        echo "Error: No write permission to /Applications." >&2
        exit 1
    fi

    local dest_app="/Applications/Klickr.app"
    TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/klickr-install.XXXXXX")"

    echo "Fetching release manifest (${VERSION_TAG:-latest})..."
    fetch_file "${BASE_URL}/SHA256SUMS.txt" "${TMP_DIR}/SHA256SUMS.txt"

    local asset=""
    if has_checksum_entry "${TMP_DIR}/SHA256SUMS.txt" "Klickr-macOS-universal.zip"; then
        asset="Klickr-macOS-universal.zip"
    elif has_checksum_entry "${TMP_DIR}/SHA256SUMS.txt" "Klickr-macOS-arm64.zip"; then
        if [[ "$arch" != "arm64" ]]; then
            echo "Warning: Release ${VERSION_TAG:-latest} only ships Apple Silicon (arm64) prebuilt binaries." >&2
            echo "Install v2.2.0 or later for Universal (Intel + Apple Silicon) binaries, or build from source:" >&2
            echo "  git clone https://github.com/${REPO}.git && cd klickr && ./scripts/build_app.sh --install" >&2
            exit 1
        fi
        asset="Klickr-macOS-arm64.zip"
    else
        echo "Error: No macOS release archive found in SHA256SUMS.txt for ${VERSION_TAG:-latest}." >&2
        exit 1
    fi

    echo "Downloading ${asset} (${VERSION_TAG:-latest})..."
    fetch_file "${BASE_URL}/${asset}" "${TMP_DIR}/${asset}"

    verify_checksum "${TMP_DIR}/SHA256SUMS.txt" "$asset" "${TMP_DIR}/${asset}"

    echo "Extracting ${asset}..."
    mkdir -p "${TMP_DIR}/extract"
    ditto -x -k "${TMP_DIR}/${asset}" "${TMP_DIR}/extract"

    local extracted_app="${TMP_DIR}/extract/Klickr.app"
    if [[ ! -d "$extracted_app" ]]; then
        echo "Error: Extracted archive does not contain Klickr.app." >&2
        exit 1
    fi

    stop_macos_app

    local staging_app="/Applications/.Klickr.app.staging.$$"
    local backup_app="/Applications/.Klickr.app.old.$$"
    rm -rf "$staging_app"
    ditto "$extracted_app" "$staging_app"

    # Verify the code signature BEFORE replacing any existing installation.
    # A checksum proves the download matches SHA256SUMS.txt; codesign proves
    # the bundle itself is intact and consistently signed (ad-hoc included).
    if command -v codesign >/dev/null 2>&1; then
        if ! codesign --verify --deep --strict "$staging_app" >/dev/null 2>&1; then
            if [[ "${KLICKR_ALLOW_UNSIGNED:-}" == "1" ]]; then
                echo "Warning: codesign verification failed; continuing because KLICKR_ALLOW_UNSIGNED=1." >&2
            else
                rm -rf "$staging_app"
                echo "Error: Code signature verification failed for the downloaded Klickr.app." >&2
                echo "Refusing to install. Your existing installation (if any) was left untouched." >&2
                echo "If you built this bundle yourself and trust it, re-run with KLICKR_ALLOW_UNSIGNED=1." >&2
                exit 1
            fi
        fi
    fi

    if [[ -d "$dest_app" ]]; then
        rm -rf "$backup_app"
        mv "$dest_app" "$backup_app"
        if mv "$staging_app" "$dest_app"; then
            rm -rf "$backup_app"
        else
            mv "$backup_app" "$dest_app"
            rm -rf "$staging_app"
            echo "Error: Failed to replace ${dest_app}; previous installation restored." >&2
            exit 1
        fi
    else
        mv "$staging_app" "$dest_app"
    fi

    xattr -dr com.apple.quarantine "$dest_app" 2>/dev/null || true

    echo "Installed Klickr to ${dest_app}."
    open -a "$dest_app" || echo "Note: Could not auto-launch; open ${dest_app} manually."

    cat <<'EOF'

Next steps (first-time setup & upgrade note):
  1. Open System Settings -> Privacy & Security -> Accessibility and enable Klickr.
  2. Open System Settings -> Privacy & Security -> Input Monitoring and enable Klickr.
  3. Note: Ad-hoc signed GitHub Release builds replace the code signature on
     upgrade, which requires re-enabling (or removing & re-adding) Klickr in
     Accessibility & Input Monitoring, then choosing Quit & Reopen.
  4. Toggle mute anytime with Cmd+Shift+M (or configure a custom hotkey in Rules).
EOF
}

uninstall_linux() {
    local config_base
    local data_base
    config_base="$(resolve_xdg_dir "${XDG_CONFIG_HOME:-}" "${HOME}/.config")"
    data_base="$(resolve_xdg_dir "${XDG_DATA_HOME:-}" "${HOME}/.local/share")"

    local bin_path="${HOME}/.local/bin/klickr"
    local data_dir="${data_base}/klickr"
    local packs_dir="${data_dir}/SoundPacks"
    local unit_path="${config_base}/systemd/user/klickr.service"

    if command -v systemctl >/dev/null 2>&1 && [[ -f "$unit_path" ]]; then
        echo "Stopping and disabling klickr.service..."
        systemctl --user disable --now klickr.service >/dev/null 2>&1 || true
        rm -f "$unit_path"
        systemctl --user daemon-reload >/dev/null 2>&1 || true
        echo "Removed ${unit_path}."
    fi

    if [[ -f "$bin_path" || -L "$bin_path" ]]; then
        rm -f "$bin_path"
        echo "Removed ${bin_path}."
    else
        echo "No binary found at ${bin_path}."
    fi

    if [[ -d "$packs_dir" ]]; then
        rm -rf "$packs_dir"
        echo "Removed ${packs_dir}."
    fi
    rmdir "$data_dir" >/dev/null 2>&1 || true

    echo "Done. User configuration under ${config_base}/klickr was left intact."
    echo "If you installed the RPM package, remove it with: sudo dnf remove klickr"
}

install_linux() {
    local arch
    local rpm_arch
    arch="$(uname -m)"
    case "$arch" in
        x86_64)
            rpm_arch="x86_64"
            ;;
        aarch64|arm64)
            rpm_arch="aarch64"
            ;;
        *)
            echo "Warning: Detected architecture '${arch}'. Prebuilt Linux releases target x86_64 and aarch64." >&2
            echo "Build from source instead:" >&2
            echo "  git clone https://github.com/${REPO}.git && cd klickr && cargo build --release --manifest-path KlickrLinux/Cargo.toml" >&2
            exit 1
            ;;
    esac

    if [[ -z "${HOME:-}" ]]; then
        echo "Error: HOME environment variable is not set." >&2
        exit 1
    fi

    local asset="klickr-linux-${rpm_arch}.tar.gz"
    TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/klickr-install.XXXXXX")"

    echo "Downloading ${asset} (${VERSION_TAG:-latest})..."
    fetch_file "${BASE_URL}/SHA256SUMS.txt" "${TMP_DIR}/SHA256SUMS.txt"
    fetch_file "${BASE_URL}/${asset}" "${TMP_DIR}/${asset}"

    verify_checksum "${TMP_DIR}/SHA256SUMS.txt" "$asset" "${TMP_DIR}/${asset}"

    echo "Extracting ${asset}..."
    mkdir -p "${TMP_DIR}/extract"
    tar -xzf "${TMP_DIR}/${asset}" -C "${TMP_DIR}/extract"

    local src_bin=""
    local src_packs=""
    if [[ -f "${TMP_DIR}/extract/klickr" && -d "${TMP_DIR}/extract/SoundPacks" ]]; then
        src_bin="${TMP_DIR}/extract/klickr"
        src_packs="${TMP_DIR}/extract/SoundPacks"
    else
        local found_bin
        found_bin="$(find "${TMP_DIR}/extract" -maxdepth 2 -type f -name klickr | head -n 1 || true)"
        if [[ -n "$found_bin" ]]; then
            local found_dir
            found_dir="$(dirname "$found_bin")"
            if [[ -d "${found_dir}/SoundPacks" ]]; then
                src_bin="$found_bin"
                src_packs="${found_dir}/SoundPacks"
            fi
        fi
    fi

    if [[ -z "$src_bin" || -z "$src_packs" ]]; then
        echo "Error: Extracted archive is missing 'klickr' binary or 'SoundPacks/' directory." >&2
        exit 1
    fi

    LINUX_ROLLBACK_ACTIVE=true
    LINUX_CREATED_NEW_BIN=false
    LINUX_CREATED_NEW_PACKS=false

    if command -v systemctl >/dev/null 2>&1; then
        if systemctl --user is-active --quiet klickr.service 2>/dev/null; then
            LINUX_SERVICE_WAS_ACTIVE=true
            echo "Stopping active klickr.service before updating..."
            systemctl --user stop klickr.service >/dev/null 2>&1 || true
        fi
    fi

    local data_base
    data_base="$(resolve_xdg_dir "${XDG_DATA_HOME:-}" "${HOME}/.local/share")"
    local bin_dir="${HOME}/.local/bin"
    local data_dir="${data_base}/klickr"
    local dest_bin="${bin_dir}/klickr"
    local dest_packs="${data_dir}/SoundPacks"
    local staging_bin="${bin_dir}/.klickr.new.$$"
    local backup_bin="${bin_dir}/.klickr.old.$$"
    local staging_packs="${data_dir}/.SoundPacks.new.$$"
    local backup_packs="${data_dir}/.SoundPacks.old.$$"

    mkdir -p "$bin_dir" "$data_dir"

    LINUX_DEST_BIN="$dest_bin"
    LINUX_BACKUP_BIN="$backup_bin"
    LINUX_STAGING_BIN="$staging_bin"
    LINUX_DEST_PACKS="$dest_packs"
    LINUX_BACKUP_PACKS="$backup_packs"
    LINUX_STAGING_PACKS="$staging_packs"

    cp "$src_bin" "$staging_bin"
    chmod 0755 "$staging_bin"

    rm -rf "$staging_packs"
    cp -a "$src_packs" "$staging_packs"

    if [[ -e "$dest_bin" || -L "$dest_bin" ]]; then
        rm -f "$backup_bin"
        mv "$dest_bin" "$backup_bin"
    else
        LINUX_CREATED_NEW_BIN=true
    fi
    mv "$staging_bin" "$dest_bin"

    if [[ -e "$dest_packs" || -L "$dest_packs" ]]; then
        rm -rf "$backup_packs"
        mv "$dest_packs" "$backup_packs"
    else
        LINUX_CREATED_NEW_PACKS=true
    fi
    mv "$staging_packs" "$dest_packs"

    LINUX_ROLLBACK_ACTIVE=false
    rm -f "$backup_bin"
    rm -rf "$backup_packs"

    echo "Installed user binary to ${dest_bin}."
    echo "Installed sound packs to ${dest_packs}."

    if [[ "$LINUX_SERVICE_WAS_ACTIVE" == true ]]; then
        if systemctl --user start klickr.service; then
            echo "Restarted klickr.service."
        else
            echo "Warning: Failed to restart klickr.service. Inspect logs with: journalctl --user -u klickr.service -n 30" >&2
        fi
    fi

    echo ""
    case ":${PATH:-}:" in
        *":${bin_dir}:"*) ;;
        *)
            echo "Note: ${bin_dir} is not currently on your PATH. Add this to ~/.bashrc or ~/.zshrc:"
            echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
            echo ""
            ;;
    esac

    local has_readable_evdev=false
    local dev
    for dev in /dev/input/event*; do
        if [[ -e "$dev" && -r "$dev" ]]; then
            has_readable_evdev=true
            break
        fi
    done

    if [[ "$has_readable_evdev" != true ]]; then
        echo "Action required: No readable /dev/input/event* devices found."
        echo "Add your user to the 'input' group (then log out and back in):"
        echo "  sudo usermod -aG input \"\$USER\""
        echo ""
    fi

    echo "Next steps:"
    echo "  klickr --doctor            # Check audio, sound packs, and input permissions"
    echo "  klickr --status            # Show active config, pack, and service status"
    echo "  klickr --test              # Play a preview key click"
    echo "  klickr --install-service   # Enable auto-start via systemd user service"

    if command -v dnf >/dev/null 2>&1 || [[ -f /etc/fedora-release ]]; then
        local rpm_name
        rpm_name="$(awk -v arch="$rpm_arch" '
            NF >= 2 {
                file = $2
                sub(/^\*/, "", file)
                sub(/^\.\//, "", file)
                if (file ~ ("^klickr-[0-9]+\\.[0-9]+\\.[0-9]+([.~-][0-9A-Za-z.]+)?-1\\." arch "\\.rpm$")) {
                    print file
                    exit
                }
            }
        ' "${TMP_DIR}/SHA256SUMS.txt" || true)"
        if [[ -n "$rpm_name" ]]; then
            echo ""
            echo "Prefer a system-wide Fedora RPM instead? Run:"
            echo "  curl -fsSLO ${BASE_URL}/${rpm_name} && sudo dnf install ./${rpm_name}"
        fi
    fi
}

OS="$(uname -s)"
case "$OS" in
    Darwin)
        if [[ "$MODE" == "uninstall" ]]; then
            uninstall_macos
        else
            install_macos
        fi
        ;;
    Linux)
        if [[ "$MODE" == "uninstall" ]]; then
            uninstall_linux
        else
            install_linux
        fi
        ;;
    *)
        echo "Error: Unsupported OS '${OS}'. For Windows, use install.ps1." >&2
        exit 1
        ;;
esac
