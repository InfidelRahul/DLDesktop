#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Enforces DLDesktop's 12 distinct architecture & SDK-separation rules
# (`rule-1` through `rule-12`) across crates, shell, compositor, applications,
# and examples.
#
# Usage: ./scripts/check-architecture-boundaries.sh [--root <path>]
#
# Narrow, explicit exceptions (exact file + reason + scope + owner):
#   1. crates/dl-core/src/tokens.rs, crates/dl-core/src/layout.rs
#      Reason: #[deprecated] compatibility APIs for sibling consumer DroidLinux.
#      Scope: DesignTokens definition and recommended_titlebar_height wrapper.
#      Owner: dl-core (remove once DroidLinux migrates off DesignTokens).
#   2. crates/dl-design/src/system.rs
#      Reason: #[deprecated] ResolvedTheme::legacy_tokens() adapter for DroidLinux.
#      Scope: legacy_tokens() method only.
#      Owner: dl-design.
#   3. crates/dl-shell/src/state.rs
#      Reason: #[deprecated] ShellState::tokens() adapter for DroidLinux.
#      Scope: tokens() method only.
#      Owner: dl-shell.
#   4. apps/dl-terminal/src/{config.rs,emulator.rs,render.rs}
#      Reason: Intentional VT/ANSI/xterm 16/256/truecolor terminal palette math
#              and monospace glyph cell rasterization.
#      Scope: Terminal cell grid colors, config parsing, and VT Canvas/FontFace
#             rendering (NOT window/tab/search/menu chrome).
#      Owner: dl-terminal.
#   5. apps/dl-terminal/src/main.rs
#      Reason: Domain terminal pane/workspace rendering over active ResolvedTheme.
#      Scope: TerminalWorkspaceComponent::paint_workspace() (chrome uses DLKit).
#      Owner: dl-terminal.
#   6. apps/dl-monitor/Cargo.toml + src/
#      Reason: Reads structured GPU capability telemetry (`GpuDiagnosticsReport`).
#      Scope: Read-only diagnostics query (not rendering effects).
#      Owner: dl-monitor.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [[ "${1:-}" == "--root" && -n "${2:-}" ]]; then
    ROOT="$2"
fi

FAIL=0

check_no_dep() {
    local manifest="$1"
    local forbidden="$2"
    local label="$3"
    local path="$ROOT/$manifest"
    if [[ -f "$path" ]] && grep -qE "^${forbidden}[[:space:]]*=" "$path"; then
        echo "ERROR [rule-1]: forbidden dependency '$forbidden' in $manifest ($label)" >&2
        FAIL=1
    fi
}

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

echo "==> 1/12. [rule-1] Checking acyclic crate dependencies & direction..."
for f in dl-graphics dl-design dl-kit dl-shell dl-compositor dl-platform-linux; do
    check_no_dep "crates/dl-core/Cargo.toml" "$f" "dl-core must stay foundational"
done
for f in dl-design dl-kit dl-shell dl-compositor dl-platform-linux; do
    check_no_dep "crates/dl-graphics/Cargo.toml" "$f" "dl-graphics must stay below dl-design"
done
for f in dl-kit dl-shell dl-compositor dl-platform-linux; do
    check_no_dep "crates/dl-design/Cargo.toml" "$f" "dl-design must stay below dl-kit"
done
for f in dl-shell dl-compositor; do
    check_no_dep "crates/dl-kit/Cargo.toml" "$f" "dl-kit must stay below dl-shell/dl-compositor"
done
check_no_dep "crates/dl-shell/Cargo.toml" "dl-compositor" "dl-shell must stay below dl-compositor"
if [[ -d "$ROOT/apps" ]]; then
    for app_toml in "$ROOT"/apps/*/Cargo.toml; do
        [[ -f "$app_toml" ]] || continue
        rel="${app_toml#"$ROOT"/}"
        for f in dl-shell dl-compositor dl-design; do
            check_no_dep "$rel" "$f" "apps consume dl-kit::sdk, not $f directly"
        done
    done
fi

echo "==> 2/12. [rule-2] Checking apps do not import internal dl_design modules..."
if [[ -d "$ROOT/apps" ]]; then
    grep_dir_fail "rule-2" "app imports dl_design internals directly (use dl_kit::sdk::*)" \
        'dl_design::(palette|system|semantic|recipes|materials|typography|geometry|density|motion)' \
        apps
fi

echo "==> 3/12. [rule-3] Checking zero hardcoded ColorRgba::rgb/rgba in shell and app UI..."
grep_dir_fail "rule-3" "hardcoded ColorRgba::rgb/rgba outside dl-design/src/palette.rs" \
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
                grep_dir_fail "rule-3" "hardcoded ColorRgba::rgb/rgba in app apps/$base/src" \
                    'ColorRgba::rgba?\(' "apps/$base/src"
                ;;
        esac
    done
fi

echo "==> 4/12. [rule-4] Checking zero active DesignTokens usage inside DLDesktop UI/apps/compositor..."
grep_dir_fail "rule-4" "legacy DesignTokens referenced outside deprecated compat shims" \
    '\bDesignTokens\b' \
    crates/dl-kit/src \
    crates/dl-shell/src/scene.rs \
    crates/dl-shell/src/kit_view.rs \
    crates/dl-shell/src/lib.rs \
    crates/dl-compositor/src \
    apps

echo "==> 5/12. [rule-5] Checking apps & shell do not redefine global TypeScale/SpacingScale/RadiusScale..."
grep_dir_fail "rule-5" "duplicate typography/spacing/radius scale definition outside dl-design" \
    'pub struct (TypeScale|SpacingScale|RadiusScale|DensityMetrics|SemanticColors)\b' \
    crates/dl-shell/src apps

echo "==> 6/12. [rule-6] Checking zero direct glass gradient/shadow drawing in shell & apps..."
grep_dir_fail "rule-6" "direct fill_rounded_rect_gradient/shadow outside shared SDK/Painter" \
    'fill_rounded_rect_gradient|fill_rounded_rect_shadow' \
    crates/dl-shell/src apps

echo "==> 7/12. [rule-7] Checking apps & shell do not reimplement generic DLKit components..."
grep_dir_fail "rule-7" "reimplemented generic UI component struct outside dl-kit" \
    'pub struct [A-Za-z0-9_]*(Button|Dialog|Card|Switch|Slider|Checkbox|RadioGroup|Popover|TabBar|Tooltip|ToastHost|TextField)\b' \
    crates/dl-shell/src apps

echo "==> 8/12. [rule-8] Checking apps do not draw ordinary UI with raw dl_ui::Canvas..."
if [[ -d "$ROOT/apps" ]]; then
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        # Explicit domain exception: dl-terminal renders VT/ANSI cell grids.
        if [[ "$base" == "dl-terminal" ]]; then
            continue
        fi
        grep_dir_fail "rule-8" "direct dl_ui::Canvas usage in non-exempt app apps/$base/src" \
            '\bdl_ui::Canvas\b' "apps/$base/src"
    done
fi

echo "==> 9/12. [rule-9] Checking apps & shell scene do not invoke global DesignSystem::default().resolve()..."
grep_dir_fail "rule-9" "app/scene resolves global default theme instead of active Environment/ResolvedTheme" \
    'DesignSystem::default\(\)\.resolve\(\)|ThemeResolver::resolve\(' \
    crates/dl-shell/src/scene.rs apps

echo "==> 10/12. [rule-10] Checking apps consume dl_kit::sdk facade rather than internal core/ui/tokens APIs..."
grep_dir_fail "rule-10" "legacy KitTheme .tokens.<field> or internal dl_core::tokens / dl_ui icon/font imports in apps" \
    '\.tokens\.(accent|accent_soft|accent_ink|text_primary|text_secondary|text_tertiary|background|surface|card|border_subtle|border_strong|warning|danger|success|error\(\)|disabled\(\)|on_accent|scrim|hover)\b' \
    crates/dl-kit/src crates/dl-shell/src apps sdk/examples
if [[ -d "$ROOT/apps" ]]; then
    grep_dir_fail "rule-10" "app imports dl_core::tokens or dl_ui::BootstrapIcon directly (use dl_kit::sdk::*)" \
        '\bdl_core::tokens\b|\bBootstrapIcon\b' \
        apps
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        if [[ "$base" == "dl-terminal" ]]; then
            # Domain exception: render.rs rasterizes VT monospace cells via dl_ui::FontFace.
            if [[ -f "$app_dir/src/main.rs" ]] && grep -qE '\bdl_ui::FontFace\b' "$app_dir/src/main.rs"; then
                echo "ERROR [rule-10]: dl_ui::FontFace imported in apps/dl-terminal/src/main.rs (use dl_kit::sdk::FontFace)" >&2
                grep -nE '\bdl_ui::FontFace\b' "$app_dir/src/main.rs" >&2
                FAIL=1
            fi
        else
            grep_dir_fail "rule-10" "app imports dl_ui::FontFace directly (use dl_kit::sdk::FontFace)" \
                '\bdl_ui::FontFace\b' "apps/$base/src"
        fi
    done
fi

echo "==> 11/12. [rule-11] Checking ComponentRecipes canonical ownership & active DLKit consumption..."
grep_dir_fail "rule-11" "duplicate ComponentRecipes struct definition outside dl-design" \
    'pub struct ComponentRecipes\b' \
    crates/dl-core/src crates/dl-graphics/src crates/dl-kit/src crates/dl-shell/src apps
if [[ -d "$ROOT/crates/dl-kit/src/components" ]]; then
    if ! grep -rqE --include='*.rs' '\.recipes(\.|\(\))' "$ROOT/crates/dl-kit/src/components"; then
        echo "ERROR [rule-11]: crates/dl-kit/src/components must actively consume ComponentRecipes (.recipes)" >&2
        FAIL=1
    fi
fi

echo "==> 12/12. [rule-12] Checking deprecated immediate-mode draw_* widgets and draw_bootstrap_compat stay unused..."
LEGACY_DRAW_RE='\b(draw_bootstrap_compat|draw_card|draw_button|draw_switch|draw_slider|draw_badge|draw_list_row|draw_checkbox|draw_radio|draw_tabs|draw_popover|draw_dialog|draw_button_variant|draw_icon_button|draw_split_button|draw_segmented_control|draw_checkbox_tristate|draw_switch_row|draw_range_slider|draw_select|draw_panel|draw_inset_surface|draw_section_header|draw_group_box|draw_accordion_header|draw_empty_state|draw_skeleton_placeholder|draw_menu|draw_tooltip|draw_typed_dialog|draw_sheet|draw_sidebar_nav|draw_breadcrumb|draw_pagination|draw_bottom_nav|draw_workspace_pills|draw_data_table|draw_progress_bar|draw_alert_banner|draw_inline_message|draw_color_swatch|draw_avatar|draw_waveform|draw_media_controls|draw_settings_row|draw_battery_meter|draw_storage_bar|draw_window_pill_controls|draw_dock_capsule|draw_snap_preview|draw_titlebar|draw_osd_overlay|draw_lock_banner)\b'
grep_dir_fail "rule-12" "deprecated immediate-mode draw_* widget or draw_bootstrap_compat called outside dl-kit" \
    "$LEGACY_DRAW_RE" \
    crates/dl-shell/src crates/dl-compositor/src apps sdk/examples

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
