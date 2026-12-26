#!/usr/bin/env bash
# Builds a Linux-ABI `dl-session` binary for execution inside `linuxshim`
# (never stage the Android Bionic binary as a guest executable).
#
# Usage:
#   ./scripts/build-dl-session-linux.sh          # static aarch64-unknown-linux-musl (default, distro-agnostic)
#   ./scripts/build-dl-session-linux.sh --gnu    # dynamic aarch64-unknown-linux-gnu
#
# Output:
#   target/linux-deps/dl-session

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="aarch64-unknown-linux-musl"
if [[ "${1:-}" == "--gnu" ]]; then
    TARGET="aarch64-unknown-linux-gnu"
elif [[ -n "${1:-}" ]]; then
    echo "Usage: $0 [--gnu]" >&2
    exit 2
fi

if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx "$TARGET"; then
        echo "ERROR: Rust target '$TARGET' is not installed." >&2
        echo "Run: rustup target add $TARGET" >&2
        exit 1
    fi
else
    SYSROOT="$(rustc --print sysroot)"
    if [[ ! -d "$SYSROOT/lib/rustlib/$TARGET" ]]; then
        echo "ERROR: Rust std for '$TARGET' is missing under $SYSROOT/lib/rustlib/." >&2
        echo "Build from a Linux/CI host with rustup target '$TARGET' installed (Termux ships Android targets only)." >&2
        exit 1
    fi
fi

EXTRA_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
if [[ "$TARGET" == "aarch64-unknown-linux-musl" ]]; then
    EXTRA_RUSTFLAGS="$EXTRA_RUSTFLAGS -C target-feature=+crt-static"
    if [[ -z "${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER:-}" ]]; then
        if command -v aarch64-linux-musl-gcc >/dev/null 2>&1; then
            export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="aarch64-linux-musl-gcc"
        elif command -v musl-gcc >/dev/null 2>&1; then
            export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="musl-gcc"
        elif command -v ld.lld >/dev/null 2>&1; then
            export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="rust-lld"
        fi
    fi
fi

echo "==> Building dl-session for $TARGET"
RUSTFLAGS="$EXTRA_RUSTFLAGS" cargo build --release \
    --manifest-path "$ROOT/Cargo.toml" \
    -p dl-session \
    --target "$TARGET"

OUT_DIR="$ROOT/target/linux-deps"
mkdir -p "$OUT_DIR"
cp "$ROOT/target/$TARGET/release/dl-session" "$OUT_DIR/dl-session"
chmod 0755 "$OUT_DIR/dl-session"
echo "==> Staged $OUT_DIR/dl-session"
ls -lh "$OUT_DIR/dl-session"
if command -v readelf >/dev/null 2>&1; then
    readelf -hW "$OUT_DIR/dl-session" | grep -E 'OS/ABI|Machine|Type' || true
    readelf -dW "$OUT_DIR/dl-session" | grep NEEDED || echo "  (static binary — no NEEDED shared libs)"
fi
