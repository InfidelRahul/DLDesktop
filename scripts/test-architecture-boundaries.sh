#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Self-tests scripts/check-architecture-boundaries.sh by proving each rule
# rejects synthetic violations in an isolated temporary fixture tree.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CHECKER="$ROOT/scripts/check-architecture-boundaries.sh"
TMP_BASE="${TMPDIR:-$ROOT/target}"
WORK="$(mktemp -d "$TMP_BASE/dl-arch-test.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

expect_fail() {
    local name="$1"
    local rule_tag="$2"
    shift 2
    local case_dir="$WORK/$name"
    mkdir -p "$case_dir/crates/dl-core" "$case_dir/crates/dl-graphics" "$case_dir/crates/dl-design" \
             "$case_dir/crates/dl-kit/src/components" "$case_dir/crates/dl-shell/src" \
             "$case_dir/crates/dl-compositor/src" "$case_dir/apps/dl-sample/src"
    "$@" "$case_dir"
    local out
    if out="$("$CHECKER" --root "$case_dir" 2>&1)"; then
        echo "FAIL: synthetic case '$name' unexpectedly PASSED!" >&2
        exit 1
    fi
    if ! grep -q "$rule_tag" <<<"$out"; then
        echo "FAIL: synthetic case '$name' did not trigger expected $rule_tag:" >&2
        echo "$out" >&2
        exit 1
    fi
    echo "  PASS [$name] -> caught $rule_tag"
}

echo "==> Self-testing architecture boundary enforcement..."

case_dep() {
    printf 'dl-design = { path = "../dl-design" }\n' > "$1/crates/dl-graphics/Cargo.toml"
}
expect_fail "forbidden-dep" "rule-1/12" case_dep

case_app_dep() {
    printf 'dl-shell = { path = "../../crates/dl-shell" }\n' > "$1/apps/dl-sample/Cargo.toml"
}
expect_fail "app-depends-shell" "rule-1/12" case_app_dep

case_palette_import() {
    printf 'use dl_design::palette::NeutralPalette;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-internal-design-import" "rule-2" case_palette_import

case_new_app_rgb() {
    printf 'let _ = ColorRgba::rgb(1, 2, 3);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "new-app-color-literal" "rule-3" case_new_app_rgb

case_shell_rgba() {
    printf 'let _ = ColorRgba::rgba(1, 2, 3, 4);\n' > "$1/crates/dl-shell/src/scene.rs"
}
expect_fail "shell-color-literal" "rule-3/10" case_shell_rgba

case_legacy_tokens() {
    printf 'let _ = DesignTokens::for_mode(ThemeMode::Dark);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-legacy-designtokens" "rule-4" case_legacy_tokens

case_dup_scale() {
    printf 'pub struct TypeScale;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-duplicate-scale" "rule-5" case_dup_scale

case_glass_draw() {
    printf 'canvas.fill_rounded_rect_gradient(r, 4.0, a, b, None, None);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-direct-glass-draw" "rule-6" case_glass_draw

case_dup_component() {
    printf 'pub struct FancyButton;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-duplicate-component" "rule-7" case_dup_component

case_raw_canvas() {
    printf 'fn draw(c: &mut dl_ui::Canvas) {}\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-raw-canvas" "rule-8" case_raw_canvas

case_global_resolve() {
    printf 'let _ = DesignSystem::default().resolve();\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "app-global-theme-resolve" "rule-9" case_global_resolve

case_kit_tokens_field() {
    printf 'let _ = theme.tokens.accent;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "legacy-kittheme-tokens-field" "rule-11" case_kit_tokens_field

echo "==> Running checker on real repository..."
"$CHECKER"
echo "==> Architecture boundary self-tests PASSED (12/12 synthetic violations caught + repo clean)"
