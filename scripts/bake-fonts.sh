#!/usr/bin/env bash
# Re-bakes the four shared DLFA bitmap glyph atlases from system-installed
# Inter (fonts-inter) and JetBrains Mono (fonts-jetbrains-mono).
#
# Usage:
#   ./scripts/bake-fonts.sh [INTER_DIR] [JBMONO_DIR]
#
# Defaults look under /usr/share/fonts/{opentype/inter,truetype/jetbrains-mono}.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
INTER_DIR="${1:-/usr/share/fonts/opentype/inter}"
JBMONO_DIR="${2:-/usr/share/fonts/truetype/jetbrains-mono}"
OUT_DIR="$ROOT/crates/dl-ui/assets/fonts"

CC_BIN="${CC:-cc}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FT_CFLAGS=""
FT_LIBS="-lfreetype"
if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists freetype2; then
    FT_CFLAGS="$(pkg-config --cflags freetype2)"
    FT_LIBS="$(pkg-config --libs freetype2)"
elif [[ -n "${PREFIX:-}" && -d "$PREFIX/include/freetype2" ]]; then
    FT_CFLAGS="-I$PREFIX/include/freetype2"
    FT_LIBS="-L$PREFIX/lib -lfreetype"
fi

# shellcheck disable=SC2086
"$CC_BIN" -O2 -Wall -Wextra $FT_CFLAGS "$ROOT/scripts/bake-fonts.c" $FT_LIBS -o "$TMP/bake-fonts"

mkdir -p "$OUT_DIR"
"$TMP/bake-fonts" "$INTER_DIR/Inter-Regular.otf"         48 "$OUT_DIR/sans_24.dlfa"
"$TMP/bake-fonts" "$INTER_DIR/Inter-SemiBold.otf"        48 "$OUT_DIR/sans_bold_24.dlfa"
"$TMP/bake-fonts" "$JBMONO_DIR/JetBrainsMono-Regular.ttf" 40 "$OUT_DIR/mono_20.dlfa"
"$TMP/bake-fonts" "$INTER_DIR/InterDisplay-SemiBold.otf" 88 "$OUT_DIR/clock_56.dlfa"
