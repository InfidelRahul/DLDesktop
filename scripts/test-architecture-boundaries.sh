#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Self-tests scripts/check-architecture-boundaries.sh by proving:
#   - Every distinct rule (rule-1 through rule-12) catches synthetic violations
#   - Documented legitimate domain exceptions (dl-terminal ANSI/Canvas/FontFace,
#     dl-monitor GpuDiagnosticsReport, dl-edit accent_swatch) pass cleanly
#   - The real repository passes all 12 rules

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CHECKER="$ROOT/scripts/check-architecture-boundaries.sh"
TMP_BASE="${TMPDIR:-$ROOT/target}"
mkdir -p "$TMP_BASE"
WORK="$(mktemp -d "$TMP_BASE/dl-arch-test.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

init_fixture() {
    local case_dir="$1"
    mkdir -p "$case_dir/crates/dl-core/src" "$case_dir/crates/dl-graphics/src" \
             "$case_dir/crates/dl-design/src" "$case_dir/crates/dl-kit/src/components" \
             "$case_dir/crates/dl-shell/src" "$case_dir/crates/dl-compositor/src" \
             "$case_dir/apps/dl-sample/src" "$case_dir/sdk/examples"
    # Seed active ComponentRecipes usage so non-rule-11 fixtures isolate their rule.
    printf 'pub fn ok(r: &ResolvedTheme) { let _ = r.recipes.button.min_height_px; }\n' \
        > "$case_dir/crates/dl-kit/src/components/mod.rs"
}

expect_fail() {
    local name="$1"
    local rule_tag="$2"
    shift 2
    local case_dir="$WORK/$name"
    init_fixture "$case_dir"
    "$@" "$case_dir"
    local out
    if out="$("$CHECKER" --root "$case_dir" 2>&1)"; then
        echo "FAIL: synthetic case '$name' unexpectedly PASSED!" >&2
        exit 1
    fi
    if ! grep -q "\[$rule_tag\]" <<<"$out"; then
        echo "FAIL: synthetic case '$name' did not trigger expected [$rule_tag]:" >&2
        echo "$out" >&2
        exit 1
    fi
    echo "  PASS [neg:$name] -> caught [$rule_tag]"
}

expect_pass() {
    local name="$1"
    shift
    local case_dir="$WORK/$name"
    init_fixture "$case_dir"
    "$@" "$case_dir"
    local out
    if ! out="$("$CHECKER" --root "$case_dir" 2>&1)"; then
        echo "FAIL: legitimate-exception case '$name' unexpectedly FAILED:" >&2
        echo "$out" >&2
        exit 1
    fi
    echo "  PASS [pos:$name] -> allowed"
}

echo "==> Self-testing all 12 distinct architecture rules..."

case_r1_crate() {
    printf 'dl-design = { path = "../dl-design" }\n' > "$1/crates/dl-graphics/Cargo.toml"
}
expect_fail "r1-forbidden-dep" "rule-1" case_r1_crate

case_r1_app() {
    printf 'dl-shell = { path = "../../crates/dl-shell" }\n' > "$1/apps/dl-sample/Cargo.toml"
}
expect_fail "r1-app-depends-shell" "rule-1" case_r1_app

case_r2() {
    printf 'use dl_design::palette::NeutralPalette;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r2-app-internal-design-import" "rule-2" case_r2

case_r3() {
    printf 'let _ = ColorRgba::rgba(1, 2, 3, 4);\n' > "$1/crates/dl-shell/src/scene.rs"
}
expect_fail "r3-shell-color-literal" "rule-3" case_r3

case_r3_new_app() {
    printf 'let _ = ColorRgba::rgb(1, 2, 3);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r3-new-app-color-literal" "rule-3" case_r3_new_app

case_r4() {
    printf 'let _ = DesignTokens::for_mode(ThemeMode::Dark);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r4-app-legacy-designtokens" "rule-4" case_r4

case_r5() {
    printf 'pub struct TypeScale;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r5-app-duplicate-scale" "rule-5" case_r5

case_r6() {
    printf 'canvas.fill_rounded_rect_gradient(r, 4.0, a, b, None, None);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r6-app-direct-glass-draw" "rule-6" case_r6

case_r7() {
    printf 'pub struct FancyButton;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r7-app-duplicate-component" "rule-7" case_r7

case_r8() {
    printf 'fn draw(c: &mut dl_ui::Canvas) {}\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r8-app-raw-canvas" "rule-8" case_r8

case_r9() {
    printf 'let _ = DesignSystem::default().resolve();\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r9-app-global-theme-resolve" "rule-9" case_r9

case_r10_tokens() {
    printf 'let _ = theme.tokens.accent;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r10-legacy-kittheme-tokens-field" "rule-10" case_r10_tokens

case_r10_bootstrap() {
    printf 'let _ = BootstrapIcon::Terminal;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r10-bootstrap-icon-in-app" "rule-10" case_r10_bootstrap

case_r10_fontface() {
    printf 'let _ = dl_ui::FontFace::Sans;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r10-raw-dl-ui-fontface" "rule-10" case_r10_fontface

case_r11_disconnected() {
    printf 'pub fn ignored() {}\n' > "$1/crates/dl-kit/src/components/mod.rs"
}
expect_fail "r11-recipes-disconnected" "rule-11" case_r11_disconnected

case_r11_duplicate() {
    printf 'pub struct ComponentRecipes;\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r11-duplicate-recipes-struct" "rule-11" case_r11_duplicate

case_r12_draw_widget() {
    printf 'draw_button(&mut c, r, "Hi", false, &t);\n' > "$1/apps/dl-sample/src/main.rs"
}
expect_fail "r12-legacy-draw-button" "rule-12" case_r12_draw_widget

case_r12_bootstrap_compat() {
    printf 'draw_bootstrap_compat(&mut c, r, BootstrapIcon::Terminal, fg);\n' > "$1/crates/dl-shell/src/scene.rs"
}
expect_fail "r12-draw-bootstrap-compat" "rule-12" case_r12_bootstrap_compat

echo "==> Verifying legitimate domain exceptions remain allowed..."

pos_terminal_domain() {
    mkdir -p "$1/apps/dl-terminal/src"
    printf 'let _ = ColorRgba::rgb(30, 30, 30);\n' > "$1/apps/dl-terminal/src/emulator.rs"
    printf 'use dl_ui::{Canvas, FontFace};\nlet _ = dl_ui::FontFace::Mono;\n' > "$1/apps/dl-terminal/src/render.rs"
    printf 'fn paint(c: &mut dl_ui::Canvas) {}\n' > "$1/apps/dl-terminal/src/main.rs"
}
expect_pass "terminal-ansi-and-canvas" pos_terminal_domain

pos_monitor_gpu_diag() {
    mkdir -p "$1/apps/dl-monitor/src"
    printf 'dl-graphics = { path = "../../crates/dl-graphics" }\n' > "$1/apps/dl-monitor/Cargo.toml"
    printf 'use dl_graphics::GpuDiagnosticsReport;\n' > "$1/apps/dl-monitor/src/main.rs"
}
expect_pass "monitor-gpu-diagnostics" pos_monitor_gpu_diag

pos_edit_syntax_swatch() {
    mkdir -p "$1/apps/dl-edit/src"
    printf 'use dl_kit::sdk::{accent_swatch, AccentColor, FontFace};\n' > "$1/apps/dl-edit/src/main.rs"
}
expect_pass "edit-syntax-accent-swatch" pos_edit_syntax_swatch

echo "==> Running checker on real repository..."
"$CHECKER"
echo "==> Architecture boundary self-tests PASSED (18 negative + 3 positive domain exceptions + repo clean)"
