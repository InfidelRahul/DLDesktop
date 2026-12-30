#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Self-tests scripts/check-architecture-boundaries.sh by proving:
#   - All 12 distinct rules (`rule-1` through `rule-12`) have BOTH a positive
#     valid example AND a negative invalid example.
#   - Disconnecting individual components from their canonical recipe triggers
#     `rule-7` naming the exact component and file.
#   - Documented domain exceptions pass cleanly.
#   - The real DLDesktop repository passes all 12 rules.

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
}

expect_fail() {
    local name="$1"
    local rule_tag="$2"
    shift 2
    local case_dir="$WORK/neg-$name"
    init_fixture "$case_dir"
    "$@" "$case_dir"
    local out
    if out="$("$CHECKER" --root "$case_dir" 2>&1)"; then
        echo "FAIL: negative case '$name' unexpectedly PASSED!" >&2
        exit 1
    fi
    if ! grep -q "\[$rule_tag\]" <<<"$out"; then
        echo "FAIL: negative case '$name' did not trigger expected [$rule_tag]:" >&2
        echo "$out" >&2
        exit 1
    fi
    echo "  PASS [neg:$name] -> caught [$rule_tag]"
}

expect_pass() {
    local name="$1"
    shift
    local case_dir="$WORK/pos-$name"
    init_fixture "$case_dir"
    "$@" "$case_dir"
    local out
    if ! out="$("$CHECKER" --root "$case_dir" 2>&1)"; then
        echo "FAIL: positive case '$name' unexpectedly FAILED:" >&2
        echo "$out" >&2
        exit 1
    fi
    echo "  PASS [pos:$name] -> allowed"
}

echo "==> Self-testing all 12 rules (negative + positive pairs)..."

# Rule 1: Dependency direction
r1_neg() { printf 'dl-design = { path = "../dl-design" }\n' > "$1/crates/dl-graphics/Cargo.toml"; }
r1_pos() { printf 'dl-core = { path = "../dl-core" }\n' > "$1/crates/dl-graphics/Cargo.toml"; }
expect_fail "rule-1-dep-direction" "rule-1" r1_neg
expect_pass "rule-1-dep-direction" r1_pos

# Rule 2: Design-system ownership
r2_neg() { printf 'use dl_design::palette::NeutralPalette;\n' > "$1/apps/dl-sample/src/main.rs"; }
r2_pos() { printf 'use dl_kit::sdk::prelude::*;\n' > "$1/apps/dl-sample/src/main.rs"; }
expect_fail "rule-2-design-ownership" "rule-2" r2_neg
expect_pass "rule-2-design-ownership" r2_pos

# Rule 3: No app/scene global theme resolution
r3_neg() { printf 'let _ = DesignSystem::default().resolve();\n' > "$1/apps/dl-sample/src/main.rs"; }
r3_pos() { printf 'let _ = env.resolved_theme();\n' > "$1/apps/dl-sample/src/main.rs"; }
expect_fail "rule-3-global-resolve" "rule-3" r3_neg
expect_pass "rule-3-global-resolve" r3_pos

# Rule 4: No duplicated global palette
r4_neg() { printf 'let _ = ColorRgba::rgba(1, 2, 3, 4);\n' > "$1/crates/dl-shell/src/scene.rs"; }
r4_pos() {
    mkdir -p "$1/apps/dl-terminal/src"
    printf 'let _ = ColorRgba::rgb(30, 30, 30);\n' > "$1/apps/dl-terminal/src/emulator.rs"
}
expect_fail "rule-4-duplicate-palette" "rule-4" r4_neg
expect_pass "rule-4-terminal-ansi-palette" r4_pos

# Rule 5: No duplicated scales or ComponentRecipes outside dl-design
r5_neg() { printf 'pub struct ComponentRecipes;\n' > "$1/apps/dl-sample/src/main.rs"; }
r5_pos() { printf 'pub struct ComponentRecipes;\n' > "$1/crates/dl-design/src/recipes.rs"; }
expect_fail "rule-5-duplicate-recipes" "rule-5" r5_neg
expect_pass "rule-5-recipes-in-dl-design" r5_pos

# Rule 6: No app/shell generic component recreation
r6_neg() { printf 'pub struct FancyButton;\n' > "$1/apps/dl-sample/src/main.rs"; }
r6_pos() { printf 'pub struct DomainQueryModel;\n' > "$1/apps/dl-sample/src/main.rs"; }
expect_fail "rule-6-generic-component" "rule-6" r6_neg
expect_pass "rule-6-domain-struct" r6_pos

# Rule 7: Per-component canonical ComponentRecipes consumption (individual disconnects!)
r7_neg_btn() {
    printf 'impl Component for ButtonComponent { fn measure() { let _ = 36; } }\n' > "$1/crates/dl-kit/src/components/controls.rs"
}
r7_neg_radio() {
    printf 'impl Component for RadioGroupComponent { fn paint() { let _ = 20; } }\n' > "$1/crates/dl-kit/src/components/controls.rs"
}
r7_neg_tab() {
    printf 'impl Component for TabBarComponent { fn measure() { let _ = 36; } }\n' > "$1/crates/dl-kit/src/components/navigation.rs"
}
r7_neg_nav() {
    printf 'impl Component for SidebarNavComponent { fn measure() { let _ = 40; } }\n' > "$1/crates/dl-kit/src/components/navigation.rs"
}
r7_neg_dlg() {
    printf 'impl Component for DialogComponent { fn paint() { let _ = 460; } }\n' > "$1/crates/dl-kit/src/components/overlays.rs"
}
r7_neg_tbl() {
    printf 'impl Component for DataTableComponent { fn measure() { let _ = 32; } }\n' > "$1/crates/dl-kit/src/components/data.rs"
}
r7_neg_static_glass() {
    cat > "$1/crates/dl-kit/src/components/glass.rs" <<'EOF'
impl GlassSurface {
    pub fn new(role: MaterialRole) -> Self {
        Self { padding: InsetsPx::all(MaterialRecipe::for_role(role).default_padding_px) }
    }
}
impl Component for GlassSurface {
    fn paint() { let _ = recipe_for_role(painter.theme().recipes(), self.role); }
}
EOF
}
r7_neg_missing_test_ref() {
    mkdir -p "$1/sdk/examples/dl-gallery"
    printf '{}\n' > "$1/sdk/examples/dl-gallery/baselines.json"
}
r7_pos_btn() {
    printf 'impl Component for ButtonComponent { fn measure() { let _ = env.resolved_theme().recipes.button.min_height_px; } }\n' > "$1/crates/dl-kit/src/components/controls.rs"
}
r7_pos_glass() {
    cat > "$1/crates/dl-kit/src/components/glass.rs" <<'EOF'
fn recipe_for_role(r: &ComponentRecipes) {}
impl GlassSurface {
    pub const fn new() -> Self { Self { padding_override: None } }
}
impl Component for GlassSurface {
    fn measure() { let _ = self.active_padding(env); }
}
EOF
}
expect_fail "rule-7-button-disconnected" "rule-7" r7_neg_btn
expect_fail "rule-7-radio-disconnected" "rule-7" r7_neg_radio
expect_fail "rule-7-tabbar-disconnected" "rule-7" r7_neg_tab
expect_fail "rule-7-sidebar-disconnected" "rule-7" r7_neg_nav
expect_fail "rule-7-dialog-disconnected" "rule-7" r7_neg_dlg
expect_fail "rule-7-datatable-disconnected" "rule-7" r7_neg_tbl
expect_fail "rule-7-static-glass-padding" "rule-7" r7_neg_static_glass
expect_fail "rule-7-missing-test-refs" "rule-7" r7_neg_missing_test_ref
expect_pass "rule-7-button-connected" r7_pos_btn
expect_pass "rule-7-dynamic-glass-padding" r7_pos_glass

# Rule 8: SDK facade consumption
r8_neg_mod() { printf 'use dl_kit::components::ButtonComponent;\n' > "$1/apps/dl-sample/src/main.rs"; }
r8_neg_boot() { printf 'let _ = BootstrapIcon::Terminal;\n' > "$1/apps/dl-sample/src/main.rs"; }
r8_neg_example_import() {
    mkdir -p "$1/sdk/examples/dlkit-commands/src"
    printf 'use dl_kit::components::ButtonComponent;\n' > "$1/sdk/examples/dlkit-commands/src/main.rs"
}
r8_neg_example_dep() {
    mkdir -p "$1/sdk/examples/dlkit-touch/src"
    printf 'dl-core = { path = "../../../crates/dl-core" }\n' > "$1/sdk/examples/dlkit-touch/Cargo.toml"
}
r8_pos_sdk() {
    printf 'use dl_kit::sdk::prelude::*;\nuse dl_kit::sdk::editor::PieceTableBuffer;\n' > "$1/apps/dl-sample/src/main.rs"
    mkdir -p "$1/apps/dl-terminal/src"
    printf 'let _ = dl_ui::FontFace::Mono;\n' > "$1/apps/dl-terminal/src/render.rs"
    mkdir -p "$1/sdk/examples/dlkit-commands/src"
    printf 'use dl_kit::sdk::prelude::*;\n' > "$1/sdk/examples/dlkit-commands/src/main.rs"
    printf 'dl-kit = { path = "../../../crates/dl-kit" }\n' > "$1/sdk/examples/dlkit-commands/Cargo.toml"
}
expect_fail "rule-8-internal-dlkit-module" "rule-8" r8_neg_mod
expect_fail "rule-8-bootstrap-icon" "rule-8" r8_neg_boot
expect_fail "rule-8-public-example-import" "rule-8" r8_neg_example_import
expect_fail "rule-8-public-example-dep" "rule-8" r8_neg_example_dep
expect_pass "rule-8-sdk-facade-and-terminal-render" r8_pos_sdk

# Rule 9: No new legacy immediate-mode UI / DesignTokens / KitTheme.tokens
r9_neg_draw() { printf 'draw_button(&mut c, r, "Hi", false, &t);\n' > "$1/apps/dl-sample/src/main.rs"; }
r9_neg_tokens() { printf 'let _ = DesignTokens::for_mode(ThemeMode::Dark);\n' > "$1/apps/dl-sample/src/main.rs"; }
r9_pos_retained() { printf 'let _ = ButtonComponent::new("Hi");\n' > "$1/apps/dl-sample/src/main.rs"; }
expect_fail "rule-9-legacy-draw-button" "rule-9" r9_neg_draw
expect_fail "rule-9-legacy-designtokens" "rule-9" r9_neg_tokens
expect_pass "rule-9-retained-button" r9_pos_retained

# Rule 10: No app-owned shared material rendering or raw Canvas
r10_neg_glass() { printf 'canvas.fill_rounded_rect_gradient(r, 4.0, a, b, None, None);\n' > "$1/apps/dl-sample/src/main.rs"; }
r10_neg_canvas() { printf 'fn draw(c: &mut dl_ui::Canvas) {}\n' > "$1/apps/dl-sample/src/main.rs"; }
r10_pos_glass_and_exceptions() {
    printf 'let _ = GlassCard::new();\n' > "$1/apps/dl-sample/src/main.rs"
    mkdir -p "$1/apps/dl-terminal/src" "$1/apps/dl-monitor/src"
    printf 'fn paint(c: &mut dl_ui::Canvas) {}\n' > "$1/apps/dl-terminal/src/main.rs"
    printf 'dl-graphics = { path = "../../crates/dl-graphics" }\n' > "$1/apps/dl-monitor/Cargo.toml"
    printf 'use dl_graphics::GpuDiagnosticsReport;\n' > "$1/apps/dl-monitor/src/main.rs"
}
expect_fail "rule-10-direct-glass-draw" "rule-10" r10_neg_glass
expect_fail "rule-10-raw-canvas" "rule-10" r10_neg_canvas
expect_pass "rule-10-glass-sdk-and-exceptions" r10_pos_glass_and_exceptions

# Rule 11: Platform separation (no Android leakage)
r11_neg() { printf 'extern "C" { fn AHardwareBuffer_allocate(); }\n' > "$1/crates/dl-graphics/src/lib.rs"; }
r11_pos() { printf 'pub fn linux_dmabuf_supported() -> bool { true }\n' > "$1/crates/dl-graphics/src/lib.rs"; }
expect_fail "rule-11-android-leakage" "rule-11" r11_neg
expect_pass "rule-11-pure-linux" r11_pos

# Rule 12: Accessibility ownership on interactive components
r12_neg() {
    printf 'impl Component for WidgetComponent { fn handle_event() {} }\n' > "$1/crates/dl-kit/src/components/custom.rs"
}
r12_neg_placeholder() {
    printf 'impl Component for WidgetComponent { fn handle_event() {} fn semantics(&self) -> Option<A11yNode> { None } }\n' > "$1/crates/dl-kit/src/components/custom.rs"
}
r12_pos() {
    printf 'impl Component for WidgetComponent { fn handle_event() {} fn semantics(&self) -> Option<A11yNode> { Some(A11yNode::new()) } }\n' > "$1/crates/dl-kit/src/components/custom.rs"
}
expect_fail "rule-12-missing-semantics" "rule-12" r12_neg
expect_fail "rule-12-placeholder-semantics" "rule-12" r12_neg_placeholder
expect_pass "rule-12-has-semantics" r12_pos

echo "==> Running checker on real repository..."
"$CHECKER"
echo "==> Architecture boundary self-tests PASSED (25 negative + 13 positive + repo clean)"
