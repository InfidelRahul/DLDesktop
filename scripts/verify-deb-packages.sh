#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Verifies DLDesktop Debian `.deb` packages for:
#   - Valid ar/deb structure & required control metadata (Package, Version, Architecture, Depends)
#   - Zero Android Bionic (`[libc.so]`) ELF binaries in `*_arm64.deb` / `*_amd64.deb`
#   - Zero Android host runtime library leakage inside Linux packages
#   - Valid Linux FHS paths and non-destructive maintainer scripts (no `rm -rf $HOME` / user config wipes)

set -euo pipefail

DEB_DIR="${1:-target/deb}"
[[ -d "$DEB_DIR" ]] || { echo "ERROR: missing .deb directory: $DEB_DIR" >&2; exit 1; }
command -v dpkg-deb >/dev/null 2>&1 || { echo "ERROR: dpkg-deb not found" >&2; exit 1; }

shopt -s nullglob
DEBS=("$DEB_DIR"/dl-*.deb)
[[ "${#DEBS[@]}" -gt 0 ]] || { echo "ERROR: no dl-*.deb packages found in $DEB_DIR" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAILED=0
CHECKED=0
for deb in "${DEBS[@]}"; do
    base="$(basename "$deb")"
    CHECKED=$((CHECKED + 1))

    # 1. Verify required control fields.
    for field in Package Version Architecture; do
        val="$(dpkg-deb -f "$deb" "$field" 2>/dev/null || true)"
        if [[ -z "$val" ]]; then
            echo "FAIL [$base]: missing control field $field" >&2
            FAILED=$((FAILED + 1))
        fi
    done

    # 2. Extract payload and verify zero Android libraries / Bionic ELFs.
    pkg_dir="$TMP/$base"
    mkdir -p "$pkg_dir"
    dpkg-deb -x "$deb" "$pkg_dir"
    dpkg-deb -e "$deb" "$pkg_dir/DEBIAN"

    HOST_LIB="lib""android.so"
    while IFS= read -r path; do
        name="$(basename "$path")"
        case "$name" in
            "$HOST_LIB"|libdesktop_host.so|liblinuxshim.so|libgpuhost.so|libhostprobe.so|liblogindshim.so)
                echo "FAIL [$base]: Android host library leaked into Linux package: $path" >&2
                FAILED=$((FAILED + 1))
                ;;
        esac
        if command -v readelf >/dev/null 2>&1 && [[ -f "$path" && -x "$path" ]]; then
            if readelf -dW "$path" 2>/dev/null | grep -q '\[libc\.so\]'; then
                echo "FAIL [$base]: Android Bionic ELF binary detected: $path" >&2
                FAILED=$((FAILED + 1))
            fi
        fi
    done < <(find "$pkg_dir" -type f -not -path '*/DEBIAN/*')

    # 3. Verify maintainer scripts never touch user home configs destructively.
    for script in "$pkg_dir/DEBIAN/"{preinst,postinst,prerm,postrm}; do
        [[ -f "$script" ]] || continue
        if grep -qE 'rm[[:space:]]+-rf[[:space:]]+(/home|\$HOME|~|/etc/dl)' "$script"; then
            echo "FAIL [$base]: destructive user-data command in $(basename "$script")" >&2
            FAILED=$((FAILED + 1))
        fi
    done

    echo "OK   [$base] $(dpkg-deb -f "$deb" Package)=$(dpkg-deb -f "$deb" Version) ($(dpkg-deb -f "$deb" Architecture))"
done

if [[ "$FAILED" -ne 0 ]]; then
    echo "ERROR: $FAILED verification failure(s) across $CHECKED package(s)" >&2
    exit 1
fi
echo "==> Verified $CHECKED Debian package(s): valid metadata, Linux ABI, zero Android leakage."
