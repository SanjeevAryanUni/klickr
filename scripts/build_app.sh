#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PACKAGE_DIR="$ROOT_DIR/Klickr"
BUILD_DIR="$PACKAGE_DIR/.build/release"
APP_DIR="$ROOT_DIR/Klickr.app"
APP_VERSION="${APP_VERSION:-2.2.0}"
APP_BUILD="${APP_BUILD:-4}"
UNIVERSAL="${UNIVERSAL:-0}"
INSTALL=false
LAUNCH=false

usage() {
    cat <<'EOF'
Usage: ./scripts/build_app.sh [--install] [--no-launch]

Options:
  --install     Atomically install Klickr.app to /Applications/Klickr.app,
                clear any quarantine attribute, and launch it.
  --no-launch   When combined with --install, skip launching after install.
  -h, --help    Show this help message.

Environment:
  APP_VERSION   CFBundleShortVersionString (default: 2.2.0).
  APP_BUILD     CFBundleVersion (default: 4).
  UNIVERSAL     Set to 1 to build a Universal Binary (arm64 + x86_64).
  SIGN_IDENTITY Override code-signing identity (hash, name, or "-" for ad-hoc).
                Defaults to the first valid "Apple Development" identity if
                available so macOS TCC permissions persist across rebuilds,
                otherwise falls back to ad-hoc ("-").
EOF
}

LAUNCH_ON_INSTALL=true
while [[ $# -gt 0 ]]; do
    case "$1" in
        --install)
            INSTALL=true
            shift
            ;;
        --no-launch)
            LAUNCH_ON_INSTALL=false
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done
if [[ "$INSTALL" == true && "$LAUNCH_ON_INSTALL" == true ]]; then
    LAUNCH=true
fi

if [[ ! "$APP_VERSION" =~ ^[0-9A-Za-z._-]+$ ]]; then
    echo "Invalid APP_VERSION: $APP_VERSION" >&2
    exit 1
fi
if [[ ! "$APP_BUILD" =~ ^[0-9A-Za-z._-]+$ ]]; then
    echo "Invalid APP_BUILD: $APP_BUILD" >&2
    exit 1
fi

if [[ "$UNIVERSAL" == "1" ]]; then
    echo "Building Klickr v${APP_VERSION} (build ${APP_BUILD}, Release, Universal arm64 + x86_64)..."
    (cd "$PACKAGE_DIR" && swift build -c release --arch arm64 --arch x86_64)
    BUILD_DIR="$(cd "$PACKAGE_DIR" && swift build --show-bin-path -c release --arch arm64 --arch x86_64)"
else
    echo "Building Klickr v${APP_VERSION} (build ${APP_BUILD}, Release)..."
    (cd "$PACKAGE_DIR" && swift build -c release)
    BUILD_DIR="$(cd "$PACKAGE_DIR" && swift build --show-bin-path -c release)"
fi

if [[ ! -x "$BUILD_DIR/Klickr" ]]; then
    echo "Error: Built Klickr executable not found at $BUILD_DIR/Klickr" >&2
    exit 1
fi

ICON_PATH="$PACKAGE_DIR/AppIcon.icns"
if [[ ! -f "$ICON_PATH" && -f "$SCRIPT_DIR/generate_app_icon.swift" ]]; then
    echo "Generating AppIcon.icns..."
    swift "$SCRIPT_DIR/generate_app_icon.swift" "$ICON_PATH"
fi

STAGING_APP="$(mktemp -d "${TMPDIR:-/tmp}/Klickr.app.XXXXXX")"
chmod 755 "$STAGING_APP"
trap 'rm -rf "$STAGING_APP"' EXIT

echo "Assembling Klickr.app bundle..."
mkdir -p "$STAGING_APP/Contents/MacOS" "$STAGING_APP/Contents/Resources"

cp "$BUILD_DIR/Klickr" "$STAGING_APP/Contents/MacOS/Klickr"
chmod +x "$STAGING_APP/Contents/MacOS/Klickr"

if [[ "$UNIVERSAL" == "1" ]]; then
    BIN_ARCHS="$(lipo -archs "$STAGING_APP/Contents/MacOS/Klickr" 2>/dev/null || true)"
    if [[ "$BIN_ARCHS" != *"arm64"* || "$BIN_ARCHS" != *"x86_64"* ]]; then
        echo "Error: Universal binary missing expected architectures (got: ${BIN_ARCHS:-none})" >&2
        exit 1
    fi
    echo "Verified Universal Binary architectures: $BIN_ARCHS"
fi

# Copy SwiftPM resource bundle once without duplicating SoundPacks.
RESOURCE_BUNDLE="$BUILD_DIR/Klickr_KlickrCore.bundle"
if [[ -d "$RESOURCE_BUNDLE" ]]; then
    ditto "$RESOURCE_BUNDLE" "$STAGING_APP/Contents/Resources/Klickr_KlickrCore.bundle"
elif [[ -d "$PACKAGE_DIR/Sources/KlickrCore/Resources/SoundPacks" ]]; then
    ditto "$PACKAGE_DIR/Sources/KlickrCore/Resources/SoundPacks" "$STAGING_APP/Contents/Resources/SoundPacks"
else
    echo "Warning: No SoundPacks resource bundle found." >&2
fi

if [[ -f "$ICON_PATH" ]]; then
    cp "$ICON_PATH" "$STAGING_APP/Contents/Resources/AppIcon.icns"
fi

for doc in CREDITS.md LICENSE; do
    if [[ -f "$ROOT_DIR/$doc" ]]; then
        cp "$ROOT_DIR/$doc" "$STAGING_APP/Contents/Resources/$doc"
    fi
done

cat <<PLIST > "$STAGING_APP/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>com.klickr.app</string>
    <key>CFBundleName</key>
    <string>Klickr</string>
    <key>CFBundleDisplayName</key>
    <string>Klickr</string>
    <key>CFBundleExecutable</key>
    <string>Klickr</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${APP_BUILD}</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 Klickr Contributors. MIT License; third-party audio pack attributions in CREDITS.md.</string>
</dict>
</plist>
PLIST

# Resolve signing identity dynamically (no hardcoded emails or cert hashes).
# Prefer the first non-revoked "Apple Development" cert so TCC grants persist.
SIGN_LABEL=""
USE_HARDENED_RUNTIME=false
RESOLVED_IDENTITY="-"
if [[ -n "${SIGN_IDENTITY:-}" ]]; then
    RESOLVED_IDENTITY="$SIGN_IDENTITY"
    SIGN_LABEL="$SIGN_IDENTITY"
    if [[ "$SIGN_IDENTITY" == *"Developer ID"* ]]; then
        USE_HARDENED_RUNTIME=true
    fi
    echo "Code-signing Klickr.app ($SIGN_LABEL)..."
    SIGN_ARGS=(--force --deep --sign "$RESOLVED_IDENTITY")
    if [[ "$USE_HARDENED_RUNTIME" == true ]]; then
        SIGN_ARGS+=(--options runtime --timestamp)
    fi
    if ! codesign "${SIGN_ARGS[@]}" "$STAGING_APP"; then
        echo "Error: Code signing failed for identity '$RESOLVED_IDENTITY'." >&2
        exit 1
    fi
else
    DEV_LINES="$(security find-identity -v -p codesigning 2>/dev/null | grep '"Apple Development:' || true)"
    SIGNED_OK=false
    while IFS= read -r dev_line; do
        [[ -z "$dev_line" ]] && continue
        # Use the 40-char SHA-1 hash to avoid ambiguity if multiple certs share a CN.
        cand_hash="$(echo "$dev_line" | awk '{print $2}')"
        cand_label="$(echo "$dev_line" | sed -E 's/.*"([^"]+)".*/\1/')"
        echo "Trying code-signing identity: $cand_label ($cand_hash)..."
        if codesign --force --deep --sign "$cand_hash" "$STAGING_APP" 2>/dev/null; then
            spctl_out="$(spctl --assess --type exec -vv "$STAGING_APP" 2>&1 || true)"
            if [[ "$spctl_out" =~ (CERT_REVOKED|CERT_EXPIRED|CERT_NOT_YET_VALID|UNTRUSTED) ]]; then
                echo "Skipping unusable certificate ($cand_hash): $spctl_out"
                continue
            fi
            RESOLVED_IDENTITY="$cand_hash"
            SIGN_LABEL="$cand_label ($cand_hash)"
            SIGNED_OK=true
            break
        fi
    done <<< "$DEV_LINES"

    if [[ "$SIGNED_OK" != true ]]; then
        SIGN_LABEL="ad-hoc"
        echo "Code-signing Klickr.app ($SIGN_LABEL)..."
        if ! codesign --force --deep --sign - "$STAGING_APP"; then
            echo "Error: Ad-hoc code signing failed." >&2
            exit 1
        fi
    fi
fi

echo "Signed Klickr.app with: $SIGN_LABEL"
if ! codesign --verify --deep --strict "$STAGING_APP"; then
    echo "Error: Code signature verification failed for staged bundle." >&2
    exit 1
fi

rm -rf "$APP_DIR"
ditto "$STAGING_APP" "$APP_DIR"
if ! codesign --verify --deep --strict "$APP_DIR"; then
    echo "Error: Code signature verification failed for $APP_DIR." >&2
    exit 1
fi

echo "Built and verified: $APP_DIR"

if [[ "$INSTALL" == true ]]; then
    DEST_APP="/Applications/Klickr.app"
    DEST_TMP="/Applications/.Klickr.app.staging.$$"
    echo "Installing to $DEST_APP..."

    # Stage and verify the replacement bundle BEFORE stopping the running app.
    rm -rf "$DEST_TMP"
    ditto "$APP_DIR" "$DEST_TMP"
    xattr -dr com.apple.quarantine "$DEST_TMP" 2>/dev/null || true
    if ! codesign --verify --deep --strict "$DEST_TMP"; then
        rm -rf "$DEST_TMP"
        exit 1
    fi

    # Stop any running Klickr instance before swapping the verified bundle.
    if pgrep -x Klickr >/dev/null 2>&1; then
        pkill -x Klickr || true
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            pgrep -x Klickr >/dev/null 2>&1 || break
            sleep 0.2
        done
    fi

    if [[ -d "$DEST_APP" ]]; then
        DEST_OLD="/Applications/.Klickr.app.old.$$"
        mv "$DEST_APP" "$DEST_OLD"
        if mv "$DEST_TMP" "$DEST_APP"; then
            rm -rf "$DEST_OLD"
        else
            mv "$DEST_OLD" "$DEST_APP"
            rm -rf "$DEST_TMP"
            exit 1
        fi
    else
        mv "$DEST_TMP" "$DEST_APP"
    fi

    codesign --verify --deep --strict "$DEST_APP"
    echo "Installed and verified: $DEST_APP"

    if [[ "$LAUNCH" == true ]]; then
        echo "Launching $DEST_APP..."
        open -a "$DEST_APP"
    fi
fi
