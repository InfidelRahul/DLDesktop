#!/usr/bin/env bash
# Builds modular Debian `.deb` packages for DroidLinux Desktop (`dl`).
#
# Usage:
#   ./packaging/debian/build-deb.sh --deps-only [--icons-svg-dir DIR]
#       Builds binary-independent runtime packages:
#         - target/deb/dl-fonts_<ver>_all.deb
#         - target/deb/dl-icons_<icons_ver>_all.deb
#         - target/deb/dl-desktop-deps_<ver>_all.deb
#
#   ./packaging/debian/build-deb.sh [--bin-dir DIR] [--icons-svg-dir DIR] [--arch arm64] [--with-compositor]
#       Builds the modular package suite (refuses Android Bionic `[libc.so]` binaries):
#         - target/deb/dl-fonts_<ver>_all.deb
#         - target/deb/dl-icons_<icons_ver>_all.deb
#         - target/deb/dl-session_<ver>_<arch>.deb
#         - target/deb/dl-compositor_<ver>_<arch>.deb   (when --with-compositor or binary exists)
#         - target/deb/dl-files_<ver>_<arch>.deb
#         - target/deb/dl-terminal_<ver>_<arch>.deb
#         - target/deb/dl-settings_<ver>_<arch>.deb
#         - target/deb/dl-monitor_<ver>_<arch>.deb
#         - target/deb/dl-about_<ver>_<arch>.deb
#         - target/deb/dl-edit_<ver>_<arch>.deb
#         - target/deb/dl-desktop_<ver>_all.deb   (metapackage; hard Depends on all apps/session/assets)

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
ICONS_VERSION="$(tr -d '[:space:]' < "$ROOT/crates/dl-ui/assets/icons/VERSION")"
ARCH="arm64"
DEPS_ONLY=0
WITH_COMPOSITOR=0
BIN_DIR=""
ICONS_SVG_DIR=""
OUT_DIR="$ROOT/target/deb"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --deps-only) DEPS_ONLY=1; shift ;;
        --with-compositor) WITH_COMPOSITOR=1; shift ;;
        --arch) ARCH="${2:?missing --arch value}"; shift 2 ;;
        --bin-dir) BIN_DIR="${2:?missing --bin-dir value}"; shift 2 ;;
        --icons-svg-dir) ICONS_SVG_DIR="${2:?missing --icons-svg-dir value}"; shift 2 ;;
        --out-dir) OUT_DIR="${2:?missing --out-dir value}"; shift 2 ;;
        -h|--help)
            sed -n '2,20p' "$0"
            exit 0
            ;;
        *) echo "ERROR: unknown argument: $1" >&2; exit 2 ;;
    esac
done

command -v dpkg-deb >/dev/null 2>&1 || { echo "ERROR: dpkg-deb not found" >&2; exit 1; }
[[ -n "$VERSION" ]] || { echo "ERROR: could not read workspace version from Cargo.toml" >&2; exit 1; }

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$OUT_DIR"

verify_linux_elf() {
    local bin="$1"
    [[ -f "$bin" ]] || { echo "ERROR: missing Linux-ABI binary: $bin" >&2; exit 1; }
    if command -v readelf >/dev/null 2>&1; then
        if readelf -dW "$bin" 2>/dev/null | grep -q '\[libc\.so\]'; then
            echo "ERROR: refusing Android Bionic binary for Debian .deb: $bin" >&2
            exit 1
        fi
    fi
}

pack_deb() {
    local pkg_root="$1"
    local out_deb="$2"
    find "$pkg_root" -type d -exec chmod 0755 {} +
    chmod 0644 "$pkg_root/DEBIAN/control"
    dpkg-deb --root-owner-group --build "$pkg_root" "$out_deb" >/dev/null
    echo "==> Built $out_deb"
    ls -lh "$out_deb"
}

build_fonts_pkg() {
    local pkg_root="$STAGE/dl-fonts"
    mkdir -p \
        "$pkg_root/DEBIAN" \
        "$pkg_root/usr/share/dl/fonts" \
        "$pkg_root/usr/share/fontconfig/conf.avail" \
        "$pkg_root/etc/fonts/conf.d"
    sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/debian/control.fonts.in" > "$pkg_root/DEBIAN/control"
    for f in sans_24.dlfa sans_bold_24.dlfa mono_20.dlfa clock_56.dlfa NOTICE.txt; do
        install -m 0644 "$ROOT/crates/dl-ui/assets/fonts/$f" "$pkg_root/usr/share/dl/fonts/$f"
    done
    install -m 0644 "$ROOT/packaging/linux/fontconfig/60-dl-fonts.conf" \
        "$pkg_root/usr/share/fontconfig/conf.avail/60-dl-fonts.conf"
    ln -sf /usr/share/fontconfig/conf.avail/60-dl-fonts.conf \
        "$pkg_root/etc/fonts/conf.d/60-dl-fonts.conf"
    pack_deb "$pkg_root" "$OUT_DIR/dl-fonts_${VERSION}_all.deb"
}

build_icons_pkg() {
    local pkg_root="$STAGE/dl-icons"
    mkdir -p \
        "$pkg_root/DEBIAN" \
        "$pkg_root/usr/share/dl/icons" \
        "$pkg_root/usr/share/dl/icons/horizon-glass" \
        "$pkg_root/usr/share/icons/bootstrap" \
        "$pkg_root/usr/share/icons/horizon-glass/scalable/glyphs" \
        "$pkg_root/usr/share/icons/horizon-glass/scalable/applications"
    sed "s|@ICONS_VERSION@|$ICONS_VERSION|g" "$ROOT/packaging/debian/control.icons.in" > "$pkg_root/DEBIAN/control"
    for f in bootstrap_64.dlia VERSION BOOTSTRAP_ICONS_LICENSE.txt; do
        install -m 0644 "$ROOT/crates/dl-ui/assets/icons/$f" "$pkg_root/usr/share/dl/icons/$f"
    done
    install -m 0644 "$ROOT/packaging/linux/icons/bootstrap-index.theme" \
        "$pkg_root/usr/share/icons/bootstrap/index.theme"
    # Install complete original Horizon Glass icon library (glyphs, apps, variants, metadata).
    install -m 0644 "$ROOT/packaging/linux/icons/horizon-glass-index.theme" \
        "$pkg_root/usr/share/icons/horizon-glass/index.theme"
    cp -a "$ROOT/assets/icons/glyphs/." "$pkg_root/usr/share/icons/horizon-glass/scalable/glyphs/"
    cp -a "$ROOT/assets/icons/applications/." "$pkg_root/usr/share/icons/horizon-glass/scalable/applications/"
    cp -a "$ROOT/assets/icons/variants" "$pkg_root/usr/share/dl/icons/horizon-glass/"
    cp -a "$ROOT/assets/icons/metadata" "$pkg_root/usr/share/dl/icons/horizon-glass/"
    cp -a "$ROOT/assets/icons/documentation" "$pkg_root/usr/share/dl/icons/horizon-glass/"
    find "$pkg_root/usr/share/icons/horizon-glass" "$pkg_root/usr/share/dl/icons/horizon-glass" -type f -exec chmod 0644 {} +
    echo "==> Bundled Horizon Glass icon library (532 glyphs x5 + 40 app icons x3) in dl-icons"
    if [[ -n "$ICONS_SVG_DIR" ]]; then
        [[ -d "$ICONS_SVG_DIR" ]] || { echo "ERROR: missing --icons-svg-dir: $ICONS_SVG_DIR" >&2; exit 1; }
        mkdir -p "$pkg_root/usr/share/icons/bootstrap/scalable/actions"
        local count=0
        for svg in "$ICONS_SVG_DIR"/*.svg; do
            [[ -f "$svg" ]] || continue
            install -m 0644 "$svg" "$pkg_root/usr/share/icons/bootstrap/scalable/actions/$(basename "$svg")"
            count=$((count + 1))
        done
        echo "==> Bundled $count Bootstrap Icons $ICONS_VERSION SVGs in dl-icons"
    fi
    pack_deb "$pkg_root" "$OUT_DIR/dl-icons_${ICONS_VERSION}_all.deb"
}

build_deps_pkg() {
    local pkg_root="$STAGE/dl-desktop-deps"
    mkdir -p "$pkg_root/DEBIAN" "$pkg_root/usr/share/wayland-sessions" "$pkg_root/usr/share/applications"
    sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/debian/control.deps.in" > "$pkg_root/DEBIAN/control"
    install -m 0644 "$ROOT/packaging/linux/session/dl.desktop" \
        "$pkg_root/usr/share/wayland-sessions/dl.desktop"
    for f in "$ROOT"/packaging/linux/applications/*.desktop; do
        install -m 0644 "$f" "$pkg_root/usr/share/applications/$(basename "$f")"
    done
    pack_deb "$pkg_root" "$OUT_DIR/dl-desktop-deps_${VERSION}_all.deb"
}

build_session_pkg() {
    local session_bin="$1"
    verify_linux_elf "$session_bin"
    local pkg_root="$STAGE/dl-session"
    mkdir -p "$pkg_root/DEBIAN" "$pkg_root/usr/bin" "$pkg_root/usr/share/wayland-sessions"
    sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$ARCH/g" \
        "$ROOT/packaging/debian/control.session.in" > "$pkg_root/DEBIAN/control"
    install -m 0755 "$session_bin" "$pkg_root/usr/bin/dl-session"
    install -m 0644 "$ROOT/packaging/linux/session/dl.desktop" \
        "$pkg_root/usr/share/wayland-sessions/dl.desktop"
    pack_deb "$pkg_root" "$OUT_DIR/dl-session_${VERSION}_${ARCH}.deb"
}

build_app_pkg() {
    local pkg="$1"
    local bin="$2"
    local desktop_file="$3"
    local summary="$4"
    local desc="$5"
    verify_linux_elf "$bin"
    local pkg_root="$STAGE/$pkg"
    mkdir -p "$pkg_root/DEBIAN" "$pkg_root/usr/bin" "$pkg_root/usr/share/applications"
    sed -e "s|@PKG@|$pkg|g" \
        -e "s|@VERSION@|$VERSION|g" \
        -e "s|@ARCH@|$ARCH|g" \
        -e "s|@SUMMARY@|$summary|g" \
        -e "s|@DESC@|$desc|g" \
        "$ROOT/packaging/debian/control.app.in" > "$pkg_root/DEBIAN/control"
    install -m 0755 "$bin" "$pkg_root/usr/bin/$pkg"
    install -m 0644 "$ROOT/packaging/linux/applications/$desktop_file" \
        "$pkg_root/usr/share/applications/$desktop_file"
    if [[ "$pkg" == "dl-files" ]]; then
        printf 'Recommends: udisks2, policykit-1, 7zip | p7zip-full, bzip2, xz-utils, zstd\n' >> "$pkg_root/DEBIAN/control"
        printf 'Suggests: unrar-free, libarchive-tools, genisoimage, poppler-utils, ffmpeg\n' >> "$pkg_root/DEBIAN/control"
    fi
    if [[ "$pkg" == "dl-edit" || "$pkg" == "dl-files" ]]; then
        cat > "$pkg_root/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
EOF
        cat > "$pkg_root/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
EOF
        chmod 0755 "$pkg_root/DEBIAN/postinst" "$pkg_root/DEBIAN/postrm"
    fi
    pack_deb "$pkg_root" "$OUT_DIR/${pkg}_${VERSION}_${ARCH}.deb"
}

build_compositor_pkg() {
    local comp_bin="$1"
    verify_linux_elf "$comp_bin"
    local pkg_root="$STAGE/dl-compositor"
    mkdir -p "$pkg_root/DEBIAN" "$pkg_root/usr/bin" "$pkg_root/usr/share/wayland-sessions"
    sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$ARCH/g" \
        "$ROOT/packaging/debian/control.compositor.in" > "$pkg_root/DEBIAN/control"
    install -m 0755 "$comp_bin" "$pkg_root/usr/bin/dl-compositor"
    install -m 0755 "$ROOT/packaging/linux/session/dl-tty-session" "$pkg_root/usr/bin/dl-tty-session"
    install -m 0644 "$ROOT/packaging/linux/session/dl-standalone.desktop" \
        "$pkg_root/usr/share/wayland-sessions/dl-standalone.desktop"
    pack_deb "$pkg_root" "$OUT_DIR/dl-compositor_${VERSION}_${ARCH}.deb"
}

build_meta_pkg() {
    local pkg_root="$STAGE/dl-desktop"
    mkdir -p "$pkg_root/DEBIAN"
    sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/debian/control.meta.in" > "$pkg_root/DEBIAN/control"
    pack_deb "$pkg_root" "$OUT_DIR/dl-desktop_${VERSION}_all.deb"
}

build_fonts_pkg
build_icons_pkg
if [[ "$DEPS_ONLY" -eq 1 ]]; then
    build_deps_pkg
    exit 0
fi

if [[ -n "$BIN_DIR" ]]; then
    SESSION_BIN="$BIN_DIR/dl-session"
    APPS_DIR="$BIN_DIR"
else
    SESSION_BIN="$ROOT/target/linux-deps/dl-session"
    APPS_DIR="$ROOT/target/release"
fi

build_session_pkg "$SESSION_BIN"
if [[ "$WITH_COMPOSITOR" -eq 1 ]]; then
    build_compositor_pkg "$APPS_DIR/dl-compositor"
elif [[ -f "$APPS_DIR/dl-compositor" ]]; then
    build_compositor_pkg "$APPS_DIR/dl-compositor"
fi
build_app_pkg dl-files "$APPS_DIR/dl-files" org.dl.files.desktop \
    "DroidLinux Desktop (dl) file manager" \
    "Standalone Wayland-native Linux filesystem manager for DroidLinux Desktop."
build_app_pkg dl-terminal "$APPS_DIR/dl-terminal" org.dl.terminal.desktop \
    "DroidLinux Desktop (dl) terminal emulator" \
    "Standalone Wayland-native PTY terminal emulator for DroidLinux Desktop."
build_app_pkg dl-settings "$APPS_DIR/dl-settings" org.dl.settings.desktop \
    "DroidLinux Desktop (dl) settings application" \
    "Standalone Wayland-native appearance and system preferences client for dl."
build_app_pkg dl-monitor "$APPS_DIR/dl-monitor" org.dl.monitor.desktop \
    "DLDesktop (dl) system monitor" \
    "Standalone Wayland-native /proc CPU, memory, and process monitor for dl."
build_app_pkg dl-about "$APPS_DIR/dl-about" org.dl.about.desktop \
    "DLDesktop (dl) about and licensing dialog" \
    "Standalone Wayland-native system info and license summary built on DLKit."
build_app_pkg dl-edit "$APPS_DIR/dl-edit" org.dl.edit.desktop \
    "DLDesktop (dl) plain-text and Markdown editor" \
    "Standalone Wayland-native tabbed text and Markdown editor built on DLKit."
build_meta_pkg
