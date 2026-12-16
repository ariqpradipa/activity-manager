#!/usr/bin/env bash
# Build & package Activity Manager.app (and optional drag-and-drop .dmg) for macOS.
#
# Usage:
#   ./scripts/bundle-app.sh [--target <triple>] [--version <ver>] [--out-dir <dir>] [--dmg] [--skip-build]
#
# Optional signing / notarization env vars:
#   SIGN_IDENTITY     Developer ID Application signing identity
#   NOTARIZE_PROFILE  Keychain profile configured via `xcrun notarytool store-credentials`
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="Activity Manager"

TARGET=""
VERSION=""
OUT_DIR=""
BUILD_DMG=0
SKIP_BUILD=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            TARGET="$2"
            shift 2
            ;;
        --version)
            VERSION="${2#v}"
            shift 2
            ;;
        --out-dir)
            OUT_DIR="$2"
            shift 2
            ;;
        --dmg)
            BUILD_DMG=1
            shift
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

if [[ -z "$VERSION" ]]; then
    VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
fi

if [[ -n "$TARGET" ]]; then
    BIN_PATH="$ROOT_DIR/target/$TARGET/release/activity-manager"
    DEFAULT_OUT="$ROOT_DIR/target/$TARGET/release"
    case "$TARGET" in
        aarch64-apple-darwin) ARCH_LABEL="arm64" ;;
        x86_64-apple-darwin) ARCH_LABEL="x86_64" ;;
        *) ARCH_LABEL="$TARGET" ;;
    esac
else
    BIN_PATH="$ROOT_DIR/target/release/activity-manager"
    DEFAULT_OUT="$ROOT_DIR/target/release"
    HOST_ARCH="$(uname -m)"
    if [[ "$HOST_ARCH" == "arm64" ]]; then
        ARCH_LABEL="arm64"
    else
        ARCH_LABEL="$HOST_ARCH"
    fi
fi

OUT_DIR="${OUT_DIR:-$DEFAULT_OUT}"
mkdir -p "$OUT_DIR"

if [[ "$SKIP_BUILD" -eq 0 ]]; then
    if [[ -n "$TARGET" ]]; then
        cargo build --release --locked --target "$TARGET" --manifest-path "$ROOT_DIR/Cargo.toml"
    else
        cargo build --release --locked --manifest-path "$ROOT_DIR/Cargo.toml"
    fi
fi

if [[ ! -f "$BIN_PATH" ]]; then
    echo "Expected binary not found: $BIN_PATH" >&2
    exit 1
fi

BUNDLE_DIR="$OUT_DIR/${APP_NAME}.app"
CONTENTS_DIR="$BUNDLE_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

rm -rf "$BUNDLE_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$BIN_PATH" "$MACOS_DIR/$APP_NAME"
chmod +x "$MACOS_DIR/$APP_NAME"

if [[ -f "$ROOT_DIR/assets/ActivityManager.icns" ]]; then
    cp "$ROOT_DIR/assets/ActivityManager.icns" "$RESOURCES_DIR/AppIcon.icns"
fi

cat > "$CONTENTS_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Activity Manager</string>
    <key>CFBundleExecutable</key>
    <string>Activity Manager</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>dev.activitymanager.ActivityManager</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Activity Manager</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
PLIST

if [[ -n "${SIGN_IDENTITY:-}" ]]; then
    echo "Signing with Developer ID + Hardened Runtime: $SIGN_IDENTITY"
    codesign --force --deep --options runtime --timestamp --sign "$SIGN_IDENTITY" "$BUNDLE_DIR"
    codesign --verify --deep --strict "$BUNDLE_DIR"
else
    codesign --force --deep --sign - "$BUNDLE_DIR" >/dev/null 2>&1 || true
fi

echo "Built native macOS bundle: $BUNDLE_DIR"

if [[ "$BUILD_DMG" -eq 1 ]]; then
    DMG_NAME="Activity-Manager-${VERSION}-macos-${ARCH_LABEL}.dmg"
    DMG_PATH="$OUT_DIR/$DMG_NAME"
    STAGING_DIR="$(mktemp -d)"
    trap 'rm -rf "$STAGING_DIR"' EXIT

    cp -R "$BUNDLE_DIR" "$STAGING_DIR/"
    ln -s /Applications "$STAGING_DIR/Applications"

    rm -f "$DMG_PATH"
    hdiutil create \
        -volname "$APP_NAME" \
        -srcfolder "$STAGING_DIR" \
        -ov \
        -format UDZO \
        "$DMG_PATH" >/dev/null

    if [[ -n "${SIGN_IDENTITY:-}" ]]; then
        codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG_PATH"
        if [[ -n "${NOTARIZE_PROFILE:-}" ]]; then
            NOTARY_ARGS=(--keychain-profile "$NOTARIZE_PROFILE" --wait)
            if [[ -n "${NOTARIZE_KEYCHAIN:-}" ]]; then
                NOTARY_ARGS+=(--keychain "$NOTARIZE_KEYCHAIN")
            fi
            xcrun notarytool submit "$DMG_PATH" "${NOTARY_ARGS[@]}"
            xcrun stapler staple "$DMG_PATH"
        fi
    fi

    echo "Built macOS DMG: $DMG_PATH"
fi
