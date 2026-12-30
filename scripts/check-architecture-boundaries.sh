#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Enforces DLDesktop's 12 distinct architecture, SDK, recipe, and platform
# boundary rules (`rule-1` through `rule-12`) across crates, shell, compositor,
# applications, and examples.
#
# Usage: ./scripts/check-architecture-boundaries.sh [--root <path>]
#
# Rule inventory (implemented count == documented count == 12):
#   rule-1:  Acyclic crate & app dependency direction (via `cargo metadata`)
#   rule-2:  Design-system ownership (apps never depend on/import dl-design internals)
#   rule-3:  No app/scene-owned global theme resolution (`DesignSystem::default().resolve()`)
#   rule-4:  No duplicated global palette (`ColorRgba::rgb/rgba` outside dl-design/palette.rs)
#   rule-5:  No duplicated shared scales or `ComponentRecipes` outside dl-design
#   rule-6:  No app/shell-level generic component recreation
#   rule-7:  Per-component canonical `ComponentRecipes` consumption (Rust-aware impl parser)
#   rule-8:  SDK facade usage for ordinary app UI (`dl_kit::sdk::*`)
#   rule-9:  No new legacy immediate-mode UI (`draw_*`, `DesignTokens`, `KitTheme.tokens`)
#   rule-10: No app/shell-owned shared material rendering (`fill_rounded_rect_gradient/shadow`, raw Canvas)
#   rule-11: Platform separation (zero Android SDK/NDK/JNI/AHardwareBuffer leakage in DLDesktop)
#   rule-12: Accessibility ownership (interactive non-container Components implement `fn semantics`)
#
# Narrow documented exceptions:
#   - crates/dl-core/src/{tokens,layout}.rs, dl-design/src/system.rs, dl-shell/src/state.rs:
#     #[deprecated] adapters retained strictly for sibling DroidLinux host compatibility.
#   - apps/dl-terminal/src/{config,emulator,render}.rs:
#     Intentional VT/ANSI/xterm palette math and monospace cell rasterization (`Canvas`/`FontFace`).
#   - apps/dl-monitor/Cargo.toml:
#     Read-only `dl-graphics` dependency solely for `GpuDiagnosticsReport` telemetry.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IS_FIXTURE=0
if [[ "${1:-}" == "--root" && -n "${2:-}" ]]; then
    ROOT="$2"
    IS_FIXTURE=1
fi

PY_CHECK="$(cd "$(dirname "$0")" && pwd)/check_arch_rust.py"
FAIL=0

grep_dir_fail() {
    local rule="$1"
    local msg="$2"
    local pattern="$3"
    shift 3
    local hits=""
    for target in "$@"; do
        local full="$ROOT/$target"
        if [[ -e "$full" ]]; then
            local h
            h="$(grep -rnE --include='*.rs' "$pattern" "$full" || true)"
            if [[ -n "$h" ]]; then
                hits+="$h"$'\n'
            fi
        fi
    done
    if [[ -n "$hits" ]]; then
        echo "ERROR [$rule]: $msg" >&2
        printf "%s" "$hits" >&2
        FAIL=1
    fi
}

echo "==> 1/12 & 2/12. [rule-1, rule-2] Checking dependency graph & design-system ownership..."
if ! python3 "$PY_CHECK" deps "$ROOT"; then
    FAIL=1
fi
if [[ -d "$ROOT/apps" ]]; then
    grep_dir_fail "rule-2" "app imports dl_design internals directly (use dl_kit::sdk::*)" \
        'dl_design::(palette|system|semantic|recipes|materials|typography|geometry|density|motion)' \
        apps
fi

echo "==> 3/12. [rule-3] Checking zero global theme resolution in apps or shell scene..."
grep_dir_fail "rule-3" "app/scene resolves global default theme instead of active Environment/ResolvedTheme" \
    'DesignSystem::default\(\)\.resolve\(\)|ThemeResolver::resolve\(' \
    crates/dl-shell/src/scene.rs apps

echo "==> 4/12. [rule-4] Checking zero duplicated global ColorRgba::rgb/rgba palettes..."
grep_dir_fail "rule-4" "hardcoded ColorRgba::rgb/rgba outside dl-design/src/palette.rs" \
    'ColorRgba::rgba?\(' \
    crates/dl-kit/src/components/glass.rs \
    crates/dl-shell/src \
    apps/dl-about/src \
    apps/dl-monitor/src \
    apps/dl-edit/src \
    apps/dl-files/src \
    apps/dl-settings/src \
    apps/dl-terminal/src/main.rs
if [[ -d "$ROOT/apps" ]]; then
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        case "$base" in
            dl-about|dl-monitor|dl-edit|dl-files|dl-settings|dl-terminal) continue ;;
            *)
                grep_dir_fail "rule-4" "hardcoded ColorRgba::rgb/rgba in app apps/$base/src" \
                    'ColorRgba::rgba?\(' "apps/$base/src"
                ;;
        esac
    done
fi

echo "==> 5/12. [rule-5] Checking no duplicated scales or ComponentRecipes outside dl-design..."
grep_dir_fail "rule-5" "duplicate scale or ComponentRecipes definition outside dl-design" \
    'pub struct (TypeScale|SpacingScale|RadiusScale|DensityMetrics|SemanticColors|ComponentRecipes)\b' \
    crates/dl-core/src crates/dl-graphics/src crates/dl-kit/src crates/dl-shell/src apps

echo "==> 6/12. [rule-6] Checking no generic DLKit component recreation in shell & apps..."
grep_dir_fail "rule-6" "reimplemented generic UI component struct outside dl-kit" \
    'pub struct [A-Za-z0-9_]*(Button|Dialog|Card|Switch|Slider|Checkbox|RadioGroup|Popover|TabBar|Tooltip|ToastHost|TextField)\b' \
    crates/dl-shell/src apps

echo "==> 7/12. [rule-7] Checking per-component canonical ComponentRecipes consumption & test_refs..."
if [[ "$IS_FIXTURE" -eq 0 ]]; then
    if ! python3 "$PY_CHECK" recipes "$ROOT" --require-all; then
        FAIL=1
    fi
    if ! python3 "$PY_CHECK" test-refs "$ROOT"; then
        FAIL=1
    fi
else
    if ! python3 "$PY_CHECK" recipes "$ROOT"; then
        FAIL=1
    fi
    if [[ -f "$ROOT/sdk/examples/dl-gallery/baselines.json" ]]; then
        if ! python3 "$PY_CHECK" test-refs "$ROOT"; then
            FAIL=1
        fi
    fi
fi

echo "==> 8/12. [rule-8] Checking apps consume the official dl_kit::sdk facade..."
if [[ -d "$ROOT/apps" ]]; then
    grep_dir_fail "rule-8" "app imports internal dl_kit module or dl_core::tokens / BootstrapIcon (use dl_kit::sdk::*)" \
        '\bdl_core::tokens\b|\bBootstrapIcon\b|\bdl_kit::(components|runtime|layout|icon_system|overlays|data|a11y|controls|surfaces|widgets|settings|feedback|media|navigation|system_ui|window_kit|theme|tokens|declarative|editor|icons|inputs|focus|gestures)\b' \
        apps
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        if [[ "$base" == "dl-terminal" ]]; then
            if [[ -f "$app_dir/src/main.rs" ]] && grep -qE '\bdl_ui::FontFace\b' "$app_dir/src/main.rs"; then
                echo "ERROR [rule-8]: dl_ui::FontFace imported in apps/dl-terminal/src/main.rs (use dl_kit::sdk::FontFace)" >&2
                grep -nE '\bdl_ui::FontFace\b' "$app_dir/src/main.rs" >&2
                FAIL=1
            fi
        else
            grep_dir_fail "rule-8" "app imports dl_ui::FontFace directly (use dl_kit::sdk::FontFace)" \
                '\bdl_ui::FontFace\b' "apps/$base/src"
        fi
    done
fi
PUBLIC_SDK_EXAMPLES=(
    dl-sdk-minimal
    dl-declarative-counter
    dlkit-hello
    dlkit-commands
    dlkit-editor
    dlkit-form
    dlkit-multiwindow
    dlkit-touch
)
for ex in "${PUBLIC_SDK_EXAMPLES[@]}"; do
    ex_src="sdk/examples/$ex/src"
    ex_toml="$ROOT/sdk/examples/$ex/Cargo.toml"
    if [[ -d "$ROOT/$ex_src" ]]; then
        grep_dir_fail "rule-8" "public SDK example $ex imports internal crate/module (use dl_kit::sdk::*)" \
            '\bdl_core::|\bdl_design::|\bdl_ui::|\bdl_graphics::|\bBootstrapIcon\b|\bdl_kit::(run_application|components|runtime|layout|icon_system|overlays|data|a11y|controls|surfaces|widgets|settings|feedback|media|navigation|system_ui|window_kit|theme|tokens|declarative|editor|icons|inputs|focus|gestures)\b' \
            "$ex_src"
    fi
    if [[ -f "$ex_toml" ]] && grep -qE '^(dl-core|dl-design|dl-ui|dl-graphics)\s*=' "$ex_toml"; then
        echo "ERROR [rule-8]: public SDK example $ex depends directly on internal crate (depend only on dl-kit)" >&2
        grep -nE '^(dl-core|dl-design|dl-ui|dl-graphics)\s*=' "$ex_toml" >&2
        FAIL=1
    fi
done

echo "==> 9/12. [rule-9] Checking zero new legacy immediate-mode UI / DesignTokens / KitTheme.tokens..."
grep_dir_fail "rule-9" "legacy DesignTokens referenced outside deprecated compat shims" \
    '\bDesignTokens\b' \
    crates/dl-kit/src \
    crates/dl-shell/src/scene.rs \
    crates/dl-shell/src/kit_view.rs \
    crates/dl-shell/src/lib.rs \
    crates/dl-compositor/src \
    apps
grep_dir_fail "rule-9" "legacy KitTheme .tokens.<field> access" \
    '\.tokens\.(accent|accent_soft|accent_ink|text_primary|text_secondary|text_tertiary|background|surface|card|border_subtle|border_strong|warning|danger|success|error\(\)|disabled\(\)|on_accent|scrim|hover)\b' \
    crates/dl-kit/src crates/dl-shell/src apps sdk/examples
LEGACY_DRAW_RE='\b(draw_bootstrap_compat|draw_card|draw_button|draw_switch|draw_slider|draw_badge|draw_list_row|draw_checkbox|draw_radio|draw_tabs|draw_popover|draw_dialog|draw_button_variant|draw_icon_button|draw_split_button|draw_segmented_control|draw_checkbox_tristate|draw_switch_row|draw_range_slider|draw_select|draw_panel|draw_inset_surface|draw_section_header|draw_group_box|draw_accordion_header|draw_empty_state|draw_skeleton_placeholder|draw_menu|draw_tooltip|draw_typed_dialog|draw_sheet|draw_sidebar_nav|draw_breadcrumb|draw_pagination|draw_bottom_nav|draw_workspace_pills|draw_data_table|draw_progress_bar|draw_alert_banner|draw_inline_message|draw_color_swatch|draw_avatar|draw_waveform|draw_media_controls|draw_settings_row|draw_battery_meter|draw_storage_bar|draw_window_pill_controls|draw_dock_capsule|draw_snap_preview|draw_titlebar|draw_osd_overlay|draw_lock_banner)\b'
grep_dir_fail "rule-9" "deprecated immediate-mode draw_* widget or draw_bootstrap_compat called outside dl-kit" \
    "$LEGACY_DRAW_RE" \
    crates/dl-shell/src crates/dl-compositor/src apps sdk/examples

echo "==> 10/12. [rule-10] Checking no app/shell-owned shared material rendering or raw Canvas..."
grep_dir_fail "rule-10" "direct fill_rounded_rect_gradient/shadow outside shared SDK/Painter" \
    'fill_rounded_rect_gradient|fill_rounded_rect_shadow' \
    crates/dl-shell/src apps
if [[ -d "$ROOT/apps" ]]; then
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        if [[ "$base" == "dl-terminal" ]]; then
            continue
        fi
        grep_dir_fail "rule-10" "direct dl_ui::Canvas usage in non-exempt app apps/$base/src" \
            '\bdl_ui::Canvas\b' "apps/$base/src"
    done
fi

echo "==> 11/12. [rule-11] Checking strict Linux/Android platform separation in DLDesktop..."
grep_dir_fail "rule-11" "Android host/NDK/AHardwareBuffer API leaked into DLDesktop crate or app" \
    'AHardwareBuffer|ANativeWindow|EGLImageKHR|eglPresentationTimeANDROID|jni::JNIEnv|libandroid\.so' \
    crates apps

echo "==> 12/12. [rule-12] Checking interactive Component accessibility ownership..."
if ! python3 "$PY_CHECK" a11y "$ROOT"; then
    FAIL=1
fi

echo "==> Documented narrow exceptions active:"
echo "  [compat-deprecated] crates/dl-core/src/{tokens,layout}.rs, dl-design/src/system.rs, dl-shell/src/state.rs (DroidLinux)"
for target in apps/dl-terminal/src/config.rs apps/dl-terminal/src/emulator.rs apps/dl-terminal/src/render.rs; do
    if [[ -f "$ROOT/$target" ]]; then
        c_rgb="$( { grep -rn "ColorRgba::rgb" "$ROOT/$target" 2>/dev/null || true; } | wc -l)"
        printf "  [ansi-palette]      %-34s ColorRgba::rgb*=%s\n" "$target" "$c_rgb"
    fi
done

if [[ "$FAIL" -ne 0 ]]; then
    echo "==> Architecture boundary check FAILED" >&2
    exit 1
fi
echo "==> Architecture boundary check PASSED (12/12 rules)"
