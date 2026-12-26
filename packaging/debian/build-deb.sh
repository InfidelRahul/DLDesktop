#!/usr/bin/env bash
# Builds Debian `.deb` packages for DroidLinux Desktop (`dl`).
#
# Usage:
#   ./packaging/debian/build-deb.sh --deps-only
#       Builds `target/deb/dl-desktop-deps_<ver>_all.deb` (XDG manifests +
#       APT Depends/Recommends; no compiled binaries required).
#
#   ./packaging/debian/build-deb.sh [--bin-dir DIR] [--arch arm64]
#       Builds `target/deb/dl-desktop_<ver>_<arch>.deb` containing full glibc
#       Linux binaries (`dl-session`, `dl-files`, `dl-terminal`, `dl-settings`,
#       `dl-monitor`) plus XDG manifests and dependencies. Refuses Android
#       Bionic binaries (`[libc.so]`).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
ARCH="arm64"
DEPS_ONLY=0
BIN_DIR=""
OUT_DIR="$ROOT/target/deb"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --deps-only) DEPS_ONLY=1; shift ;;
        --arch) ARCH="${2:?missing --arch value}"; shift 2 ;;
        --bin-dir) BIN_DIR="${2:?missing --bin-dir value}"; shift 2 ;;
        --out-dir) OUT_DIR="${2:?missing --out-dir value}"; shift 2 ;;
        -h|--help)
            sed -n '2,12p' "$0"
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

copy_manifests() {
    local pkg_root="$1"
    mkdir -p "$pkg_root/usr/share/wayland-sessions" "$pkg_root/usr/share/applications"
    install -m 0644 "$ROOT/packaging/linux/session/dl.desktop" \
        "$pkg_root/usr/share/wayland-sessions/dl.desktop"
    for f in "$ROOT"/packaging/linux/applications/*.desktop; do
        install -m 0644 "$f" "$pkg_root/usr/share/applications/$(basename "$f")"
    done
}

build_deps_pkg() {
    local pkg_root="$STAGE/dl-desktop-deps"
    mkdir -p "$pkg_root/DEBIAN"
    chmod 0755 "$pkg_root" "$pkg_root/DEBIAN"
    sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/debian/control.deps.in" > "$pkg_root/DEBIAN/control"
    chmod 0644 "$pkg_root/DEBIAN/control"
    copy_manifests "$pkg_root"
    find "$pkg_root" -type d -exec chmod 0755 {} +
    local out_deb="$OUT_DIR/dl-desktop-deps_${VERSION}_all.deb"
    dpkg-deb --root-owner-group --build "$pkg_root" "$out_deb" >/dev/null
    echo "==> Built $out_deb"
    ls -lh "$out_deb"
}

build_full_pkg() {
    local session_bin=""
    local apps_dir=""
    if [[ -n "$BIN_DIR" ]]; then
        session_bin="$BIN_DIR/dl-session"
        apps_dir="$BIN_DIR"
    else
        session_bin="$ROOT/target/linux-deps/dl-session"
        apps_dir="$ROOT/target/release"
    fi
    local required=(
        "$session_bin"
        "$apps_dir/dl-files"
        "$apps_dir/dl-terminal"
        "$apps_dir/dl-settings"
        "$apps_dir/dl-monitor"
    )
    for b in "${required[@]}"; do
        [[ -f "$b" ]] || { echo "ERROR: missing Linux-ABI binary: $b" >&2; exit 1; }
        if command -v readelf >/dev/null 2>&1; then
            if readelf -dW "$b" 2>/dev/null | grep -q '\[libc\.so\]'; then
                echo "ERROR: refusing Android Bionic binary for Debian .deb: $b" >&2
                exit 1
            fi
        fi
    done

    local pkg_root="$STAGE/dl-desktop"
    mkdir -p "$pkg_root/DEBIAN" "$pkg_root/usr/bin"
    chmod 0755 "$pkg_root" "$pkg_root/DEBIAN"
    sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$ARCH/g" \
        "$ROOT/packaging/debian/control.full.in" > "$pkg_root/DEBIAN/control"
    chmod 0644 "$pkg_root/DEBIAN/control"
    copy_manifests "$pkg_root"
    for b in "${required[@]}"; do
        install -m 0755 "$b" "$pkg_root/usr/bin/$(basename "$b")"
    done
    find "$pkg_root" -type d -exec chmod 0755 {} +
    local out_deb="$OUT_DIR/dl-desktop_${VERSION}_${ARCH}.deb"
    dpkg-deb --root-owner-group --build "$pkg_root" "$out_deb" >/dev/null
    echo "==> Built $out_deb"
    ls -lh "$out_deb"
}

build_deps_pkg
if [[ "$DEPS_ONLY" -eq 0 ]]; then
    build_full_pkg
fi
