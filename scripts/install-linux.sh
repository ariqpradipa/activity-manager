#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"

cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"

install -Dm755 "$ROOT_DIR/target/release/activity-manager" "$PREFIX/bin/activity-manager"
install -Dm644 "$ROOT_DIR/assets/icon.png" \
    "$PREFIX/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png"
install -Dm644 "$ROOT_DIR/packaging/linux/dev.activitymanager.ActivityManager.desktop" \
    "$PREFIX/share/applications/dev.activitymanager.ActivityManager.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" || true
fi

echo "Installed Activity Manager to $PREFIX/bin/activity-manager"
