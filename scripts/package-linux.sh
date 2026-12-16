#!/usr/bin/env bash
# Package Activity Manager for Linux distributions (.tar.gz, .deb, .rpm).
#
# Usage:
#   ./scripts/package-linux.sh [--target <triple>] [--arch <x86_64|arm64>] [--version <ver>] [--out-dir <dir>] [--skip-build]
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=""
ARCH=""
VERSION=""
OUT_DIR="$ROOT_DIR/dist"
SKIP_BUILD=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            TARGET="$2"
            shift 2
            ;;
        --arch)
            ARCH="$2"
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

if [[ -z "$ARCH" ]]; then
    case "${TARGET:-$(uname -m)}" in
        aarch64*|arm64*) ARCH="arm64" ;;
        *) ARCH="x86_64" ;;
    esac
fi

case "$ARCH" in
    arm64|aarch64)
        ARCH_LABEL="arm64"
        DEB_ARCH="arm64"
        RPM_ARCH="aarch64"
        ;;
    x86_64|amd64)
        ARCH_LABEL="x86_64"
        DEB_ARCH="amd64"
        RPM_ARCH="x86_64"
        ;;
    *)
        echo "Unsupported Linux arch: $ARCH" >&2
        exit 1
        ;;
esac

if [[ -n "$TARGET" ]]; then
    BIN_PATH="$ROOT_DIR/target/$TARGET/release/activity-manager"
else
    BIN_PATH="$ROOT_DIR/target/release/activity-manager"
fi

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

mkdir -p "$OUT_DIR"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

# ------------------------------------------------------------------------------
# 1. Portable .tar.gz (Arch, Manjaro, Gentoo, NixOS, Alpine, any Linux distro)
# ------------------------------------------------------------------------------
TAR_ROOT="Activity-Manager-${VERSION}-linux-${ARCH_LABEL}"
TAR_STAGE="$WORK_DIR/$TAR_ROOT"
mkdir -p "$TAR_STAGE"

install -m 755 "$BIN_PATH" "$TAR_STAGE/activity-manager"
install -m 644 "$ROOT_DIR/assets/icon.png" "$TAR_STAGE/dev.activitymanager.ActivityManager.png"
install -m 644 "$ROOT_DIR/packaging/linux/dev.activitymanager.ActivityManager.desktop" \
    "$TAR_STAGE/dev.activitymanager.ActivityManager.desktop"
install -m 644 "$ROOT_DIR/README.md" "$TAR_STAGE/README.md"
install -m 644 "$ROOT_DIR/LICENSE" "$TAR_STAGE/LICENSE"

cat > "$TAR_STAGE/install.sh" <<'INSTALLER'
#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
install -Dm755 "$DIR/activity-manager" "$PREFIX/bin/activity-manager"
install -Dm644 "$DIR/dev.activitymanager.ActivityManager.png" \
    "$PREFIX/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png"
install -Dm644 "$DIR/dev.activitymanager.ActivityManager.desktop" \
    "$PREFIX/share/applications/dev.activitymanager.ActivityManager.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" || true
fi
echo "Installed Activity Manager into $PREFIX/bin/activity-manager"
INSTALLER
chmod 755 "$TAR_STAGE/install.sh"

tar -C "$WORK_DIR" -czf "$OUT_DIR/${TAR_ROOT}.tar.gz" "$TAR_ROOT"
echo "Built Linux tarball: $OUT_DIR/${TAR_ROOT}.tar.gz"

# ------------------------------------------------------------------------------
# 2. Debian / Ubuntu .deb package
# ------------------------------------------------------------------------------
if command -v dpkg-deb >/dev/null 2>&1; then
    DEB_STAGE="$WORK_DIR/deb"
    mkdir -p \
        "$DEB_STAGE/DEBIAN" \
        "$DEB_STAGE/usr/bin" \
        "$DEB_STAGE/usr/share/applications" \
        "$DEB_STAGE/usr/share/icons/hicolor/512x512/apps" \
        "$DEB_STAGE/usr/share/doc/activity-manager"

    install -m 755 "$BIN_PATH" "$DEB_STAGE/usr/bin/activity-manager"
    install -m 644 "$ROOT_DIR/packaging/linux/dev.activitymanager.ActivityManager.desktop" \
        "$DEB_STAGE/usr/share/applications/dev.activitymanager.ActivityManager.desktop"
    install -m 644 "$ROOT_DIR/assets/icon.png" \
        "$DEB_STAGE/usr/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png"
    install -m 644 "$ROOT_DIR/LICENSE" "$DEB_STAGE/usr/share/doc/activity-manager/copyright"

    INSTALLED_KB="$(du -sk "$DEB_STAGE/usr" | awk '{print $1}')"
    cat > "$DEB_STAGE/DEBIAN/control" <<CONTROL
Package: activity-manager
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libfontconfig1, libfreetype6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libvulkan1, libwayland-client0 | libx11-6
Maintainer: Ariq Pradipa Santoso <ariq.pradipa@outlook.com>
Homepage: https://github.com/ariqpradipa/activity-manager
Description: Next-generation native GPU-accelerated Activity Monitor
 Activity Manager is a fast, low-overhead native system monitor built with
 Rust and GPUI supporting Wayland and X11 with real-time CPU, memory, GPU,
 disk, network, per-process TCP throughput, and socket inspection.
CONTROL

    DEB_PATH="$OUT_DIR/activity-manager_${VERSION}_${DEB_ARCH}.deb"
    dpkg-deb --root-owner-group --build "$DEB_STAGE" "$DEB_PATH" >/dev/null
    echo "Built Debian/Ubuntu package: $DEB_PATH"
fi

# ------------------------------------------------------------------------------
# 3. Fedora / RHEL / Rocky / Alma / openSUSE .rpm package
# ------------------------------------------------------------------------------
if command -v rpmbuild >/dev/null 2>&1; then
    RPM_TOP="$WORK_DIR/rpmbuild"
    mkdir -p "$RPM_TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

    cp "$BIN_PATH" "$RPM_TOP/SOURCES/activity-manager"
    cp "$ROOT_DIR/packaging/linux/dev.activitymanager.ActivityManager.desktop" \
        "$RPM_TOP/SOURCES/dev.activitymanager.ActivityManager.desktop"
    cp "$ROOT_DIR/assets/icon.png" "$RPM_TOP/SOURCES/dev.activitymanager.ActivityManager.png"
    cp "$ROOT_DIR/LICENSE" "$RPM_TOP/SOURCES/LICENSE"

    # Strip pre-release hyphen for RPM Version field if present (e.g. 1.0.0-rc.1 -> 1.0.0~rc.1)
    RPM_VERSION="${VERSION//-/\~}"

    cat > "$RPM_TOP/SPECS/activity-manager.spec" <<SPEC
%global debug_package %{nil}

Name:           activity-manager
Version:        ${RPM_VERSION}
Release:        1
Summary:        Next-generation native GPU-accelerated Activity Monitor
License:        GPL-3.0-or-later
URL:            https://github.com/ariqpradipa/activity-manager
AutoReqProv:    no
Requires:       fontconfig, freetype, libxkbcommon, libxkbcommon-x11, libxcb, vulkan-loader

%description
Activity Manager is a fast, low-overhead native system monitor built with
Rust and GPUI supporting Wayland and X11 with real-time CPU, memory, GPU,
disk, network, per-process TCP throughput, and socket inspection.

%install
install -Dm755 %{_sourcedir}/activity-manager %{buildroot}/usr/bin/activity-manager
install -Dm644 %{_sourcedir}/dev.activitymanager.ActivityManager.desktop %{buildroot}/usr/share/applications/dev.activitymanager.ActivityManager.desktop
install -Dm644 %{_sourcedir}/dev.activitymanager.ActivityManager.png %{buildroot}/usr/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png
install -Dm644 %{_sourcedir}/LICENSE %{buildroot}/usr/share/licenses/activity-manager/LICENSE

%files
/usr/bin/activity-manager
/usr/share/applications/dev.activitymanager.ActivityManager.desktop
/usr/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png
/usr/share/licenses/activity-manager/LICENSE
SPEC

    rpmbuild \
        --define "_topdir $RPM_TOP" \
        --target "$RPM_ARCH" \
        -bb "$RPM_TOP/SPECS/activity-manager.spec" >/dev/null

    RPM_BUILT="$(find "$RPM_TOP/RPMS" -name '*.rpm' | head -n 1)"
    if [[ -n "$RPM_BUILT" ]]; then
        RPM_DEST="$OUT_DIR/activity-manager-${VERSION}-1.${RPM_ARCH}.rpm"
        cp "$RPM_BUILT" "$RPM_DEST"
        echo "Built RPM package: $RPM_DEST"
    fi
fi
