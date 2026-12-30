#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Enforces DLDesktop's strict acyclic crate ownership rules and reports
# legacy direct visual constants / glass rendering outside shared SDK crates.
#
# Hard failures (must always pass):
#   - Forbidden dependency edges (dl-core, dl-graphics, dl-design, dl-kit, apps/*)
#   - Direct ColorRgba::rgb literals inside migrated reference units
#     (glass.rs and dl-about must have zero; raw swatches stay in dl-design/palette.rs)
# Warnings (tracked for gated Phases 5-7 cleanup):
#   - Remaining ColorRgba::rgb / fill_rounded_rect_gradient / fill_rounded_rect_shadow
#     sites inside dl-shell and unmigrated apps.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FAIL=0

check_no_dep() {
    local manifest="$1"
    local forbidden="$2"
    local label="$3"
    if grep -qE "^${forbidden}[[:space:]]*=" "$ROOT/$manifest"; then
        echo "ERROR: forbidden dependency '$forbidden' in $manifest ($label)" >&2
        FAIL=1
    fi
}

echo "==> 1. Verifying strict acyclic dependency boundaries..."
for f in dl-design dl-kit dl-shell dl-compositor dl-platform-linux; do
    check_no_dep "crates/dl-core/Cargo.toml" "$f" "dl-core must stay platform/UI-independent"
    check_no_dep "crates/dl-graphics/Cargo.toml" "$f" "dl-graphics must never depend on $f"
done
for f in dl-kit dl-shell dl-compositor dl-platform-linux; do
    check_no_dep "crates/dl-design/Cargo.toml" "$f" "dl-design must stay below dl-kit"
done
for f in dl-shell dl-compositor; do
    check_no_dep "crates/dl-kit/Cargo.toml" "$f" "dl-kit must stay below dl-shell/dl-compositor"
done
for app_toml in "$ROOT"/apps/*/Cargo.toml; do
    rel="${app_toml#"$ROOT"/}"
    for f in dl-shell dl-compositor; do
        check_no_dep "$rel" "$f" "apps must not depend on compositor or shell internals"
    done
done

echo "==> 2. Checking migrated units have zero hardcoded ColorRgba::rgb literals..."
for target in crates/dl-kit/src/components/glass.rs crates/dl-shell/src apps/dl-about/src apps/dl-monitor/src apps/dl-edit/src apps/dl-files/src apps/dl-settings/src apps/dl-terminal/src/main.rs; do
    hits="$(grep -rn "ColorRgba::rgb(" "$ROOT/$target" || true)"
    if [[ -n "$hits" ]]; then
        echo "ERROR: hardcoded ColorRgba::rgb in migrated unit $target:" >&2
        echo "$hits" >&2
        FAIL=1
    fi
done

echo "==> 3. Checking zero direct gradient/shadow drawing in shell and migrated apps..."
for target in crates/dl-shell/src apps/dl-about/src apps/dl-monitor/src apps/dl-edit/src apps/dl-files/src apps/dl-settings/src apps/dl-terminal/src/main.rs; do
    hits="$(grep -rn "fill_rounded_rect_gradient\|fill_rounded_rect_shadow" "$ROOT/$target" || true)"
    if [[ -n "$hits" ]]; then
        echo "ERROR: direct glass drawing outside shared SDK in $target:" >&2
        echo "$hits" >&2
        FAIL=1
    fi
done

echo "==> 4. Intentional ANSI/VT color palettes (not UI chrome)..."
for target in apps/dl-terminal/src/config.rs apps/dl-terminal/src/emulator.rs apps/dl-terminal/src/render.rs; do
    c_rgb="$( { grep -rn "ColorRgba::rgb" "$ROOT/$target" 2>/dev/null || true; } | wc -l)"
    printf "  [ansi-palette] %-32s ColorRgba::rgb*=%s\n" "$target" "$c_rgb"
done

if [[ "$FAIL" -ne 0 ]]; then
    echo "==> Architecture boundary check FAILED" >&2
    exit 1
fi
echo "==> Architecture boundary check PASSED"
