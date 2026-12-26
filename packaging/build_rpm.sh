#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

RAW_VERSION="${VERSION:-2.1.0}"
BIN_PATH="$ROOT_DIR/KlickrLinux/target/release/klickr"
PACKS_DIR="$ROOT_DIR/Klickr/Sources/KlickrCore/Resources/SoundPacks"
OUT_DIR="$ROOT_DIR/dist"
WORK_DIR=""

usage() {
    cat <<'EOF'
Usage: ./packaging/build_rpm.sh [--version <ver>] [--bin <path>] [--out-dir <dir>]

Options:
  --version <ver>   Package version (default: 2.1.0; leading "v" stripped,
                    pre-release "-" converted to "~" in RPM metadata and "."
                    in the emitted asset filename for GitHub Releases parity).
  --bin <path>      Path to compiled Linux x86_64 klickr binary
                    (default: KlickrLinux/target/release/klickr).
  --out-dir <dir>   Output directory for the generated RPM (default: dist).
  -h, --help        Show this help message.
EOF
}

cleanup() {
    if [[ -n "${WORK_DIR:-}" && -d "${WORK_DIR}" ]]; then
        rm -rf "${WORK_DIR}"
    fi
}
trap cleanup EXIT

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)
            [[ $# -ge 2 && -n "${2:-}" ]] || { echo "Error: --version requires a value." >&2; exit 1; }
            RAW_VERSION="$2"
            shift 2
            ;;
        --bin)
            [[ $# -ge 2 && -n "${2:-}" ]] || { echo "Error: --bin requires a path." >&2; exit 1; }
            BIN_PATH="$2"
            shift 2
            ;;
        --out-dir)
            [[ $# -ge 2 && -n "${2:-}" ]] || { echo "Error: --out-dir requires a directory." >&2; exit 1; }
            OUT_DIR="$2"
            shift 2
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

RPM_VERSION="${RAW_VERSION#v}"
RPM_VERSION="$(printf '%s' "$RPM_VERSION" | tr '-' '~')"
if [[ ! "$RPM_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([~.+][A-Za-z0-9.+~]*)?$ ]]; then
    echo "Error: Invalid RPM version '${RPM_VERSION}' derived from '${RAW_VERSION}'." >&2
    exit 1
fi

if ! command -v rpmbuild >/dev/null 2>&1; then
    echo "Error: 'rpmbuild' not found. Install it with: sudo apt-get install rpm (Debian/Ubuntu) or sudo dnf install rpm-build (Fedora)." >&2
    exit 1
fi

for required_file in \
    "$BIN_PATH" \
    "$ROOT_DIR/CREDITS.md" \
    "$ROOT_DIR/LICENSE" \
    "$ROOT_DIR/KlickrLinux/README.md"; do
    if [[ ! -f "$required_file" ]]; then
        echo "Error: Required file not found: $required_file" >&2
        exit 1
    fi
done

if [[ ! -d "$PACKS_DIR" ]]; then
    echo "Error: SoundPacks directory not found: $PACKS_DIR" >&2
    exit 1
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/klickr-rpm.XXXXXX")"
mkdir -p \
    "$WORK_DIR/BUILD" \
    "$WORK_DIR/BUILDROOT" \
    "$WORK_DIR/RPMS" \
    "$WORK_DIR/SOURCES/staging/SoundPacks" \
    "$WORK_DIR/SPECS" \
    "$WORK_DIR/SRPMS"

cp "$BIN_PATH" "$WORK_DIR/SOURCES/staging/klickr"
chmod 0755 "$WORK_DIR/SOURCES/staging/klickr"
cp -a "$PACKS_DIR/." "$WORK_DIR/SOURCES/staging/SoundPacks/"
cp "$ROOT_DIR/CREDITS.md" "$WORK_DIR/SOURCES/staging/CREDITS.md"
cp "$ROOT_DIR/LICENSE" "$WORK_DIR/SOURCES/staging/LICENSE"
cp "$ROOT_DIR/KlickrLinux/README.md" "$WORK_DIR/SOURCES/staging/README.md"

SPEC_FILE="$WORK_DIR/SPECS/klickr.spec"
cat <<EOF > "$SPEC_FILE"
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

Name:           klickr
Version:        ${RPM_VERSION}
Release:        1
Summary:        Velocity-sensitive mechanical keyboard acoustics for Linux
License:        MIT AND CC0-1.0
URL:            https://github.com/SanjeevAryanUni/klickr
Requires:       alsa-lib
BuildArch:      x86_64

%description
Klickr is a lightweight, Wayland-native mechanical keyboard acoustic utility
for Linux (evdev + PipeWire/ALSA) with zero keystroke logging. Includes 14
studio-recorded switch packs whose individual licenses are documented in
CREDITS.md.

%prep
:

%build
:

%install
install -d -m 0755 "%{buildroot}/usr/bin"
install -m 0755 "%{_sourcedir}/staging/klickr" "%{buildroot}/usr/bin/klickr"

install -d -m 0755 "%{buildroot}/usr/share/klickr/SoundPacks"
cp -a "%{_sourcedir}/staging/SoundPacks/." "%{buildroot}/usr/share/klickr/SoundPacks/"
find "%{buildroot}/usr/share/klickr/SoundPacks" -type d -exec chmod 0755 {} +
find "%{buildroot}/usr/share/klickr/SoundPacks" -type f -exec chmod 0644 {} +

install -d -m 0755 "%{buildroot}/usr/share/doc/klickr"
install -m 0644 "%{_sourcedir}/staging/CREDITS.md" "%{buildroot}/usr/share/doc/klickr/CREDITS.md"
install -m 0644 "%{_sourcedir}/staging/LICENSE" "%{buildroot}/usr/share/doc/klickr/LICENSE"
install -m 0644 "%{_sourcedir}/staging/README.md" "%{buildroot}/usr/share/doc/klickr/README.md"

%post
echo "Klickr installed. Next steps:"
echo "  1. Grant read access to keyboard events: sudo usermod -aG input <your-username>"
echo "  2. Log out and back in, then verify: klickr --doctor"
echo "  3. Optional auto-start: klickr --install-service"

%files
%defattr(-,root,root,-)
/usr/bin/klickr
%dir /usr/share/klickr
/usr/share/klickr/SoundPacks
%dir /usr/share/doc/klickr
%doc /usr/share/doc/klickr/CREDITS.md
%doc /usr/share/doc/klickr/LICENSE
%doc /usr/share/doc/klickr/README.md

%changelog
* Sat Dec 26 2026 Klickr Contributors - ${RPM_VERSION}-1
- Package Klickr Linux x86_64 binary and shared Schema v2 sound packs.
EOF

echo "Building klickr-${RPM_VERSION}-1.x86_64.rpm..."
rpmbuild -bb \
    --define "_topdir ${WORK_DIR}" \
    --define "_rpmdir ${WORK_DIR}/RPMS" \
    --target x86_64 \
    "$SPEC_FILE"

BUILT_RPM="${WORK_DIR}/RPMS/x86_64/klickr-${RPM_VERSION}-1.x86_64.rpm"
if [[ ! -f "$BUILT_RPM" ]]; then
    echo "Error: Expected RPM not found at ${BUILT_RPM}." >&2
    exit 1
fi

# GitHub Releases normalizes '~' to '.' in uploaded asset filenames; match that
# normalization at emit time so SHA256SUMS.txt and install.sh agree on pre-releases.
ASSET_VERSION="${RPM_VERSION//\~/.}"
mkdir -p "$OUT_DIR"
DEST_RPM="${OUT_DIR}/klickr-${ASSET_VERSION}-1.x86_64.rpm"
cp "$BUILT_RPM" "$DEST_RPM"
echo "Built RPM: ${DEST_RPM}"
