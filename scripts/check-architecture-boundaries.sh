#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Enforces DLDesktop's 12 architecture & SDK-separation rules across crates,
# shell, compositor, applications, and examples.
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
#      Reason: Intentional VT/ANSI/xterm 16/256/truecolor terminal palette math.
#      Scope: Terminal cell grid colors & config parsing (NOT window/tab/menu chrome).
#      Owner: dl-terminal.
#   5. apps/dl-terminal/src/main.rs
#      Reason: Domain terminal pane/workspace rendering over active ResolvedTheme.
#      Scope: TerminalViewComponent::paint_workspace() (uses active painter theme colors).
#      Owner: dl-terminal.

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
        echo "ERROR [rule-1/12]: forbidden dependency '$forbidden' in $manifest ($label)" >&2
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

echo "==> 1/12. Checking acyclic crate dependencies & direction..."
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

echo "==> 2. Checking apps do not import internal dl_design modules..."
if [[ -d "$ROOT/apps" ]]; then
    grep_dir_fail "rule-2" "app imports dl_design internals directly (use dl_kit::sdk::*)" \
        'dl_design::(palette|system|semantic|recipes|materials|typography|geometry|density|motion)' \
        apps
fi

echo "==> 3/10. Checking zero hardcoded ColorRgba::rgb/rgba in shell and app UI..."
grep_dir_fail "rule-3/10" "hardcoded ColorRgba::rgb/rgba outside dl-design/src/palette.rs" \
    'ColorRgba::rgba?\(' \
    crates/dl-kit/src/components/glass.rs \
    crates/dl-shell/src \
    apps/dl-about/src \
    apps/dl-monitor/src \
    apps/dl-edit/src \
    apps/dl-files/src \
    apps/dl-settings/src \
    apps/dl-terminal/src/main.rs
# Allow apps/* beyond the known 6 to be caught automatically.
if [[ -d "$ROOT/apps" ]]; then
    for app_dir in "$ROOT"/apps/*; do
        [[ -d "$app_dir/src" ]] || continue
        base="$(basename "$app_dir")"
        case "$base" in
            dl-about|dl-monitor|dl-edit|dl-files|dl-settings|dl-terminal) continue ;;
            *)
                grep_dir_fail "rule-3" "hardcoded ColorRgba::rgb/rgba in new app apps/$base/src" \
                    'ColorRgba::rgba?\(' "apps/$base/src"
                ;;
        esac
    done
fi

echo "==> 4. Checking zero active DesignTokens usage inside DLDesktop UI/apps/compositor..."
grep_dir_fail "rule-4" "legacy DesignTokens referenced outside deprecated compat shims" \
    '\bDesignTokens\b' \
    crates/dl-kit/src \
    crates/dl-shell/src/scene.rs \
    crates/dl-shell/src/kit_view.rs \
    crates/dl-shell/src/lib.rs \
    crates/dl-compositor/src \
    apps

echo "==> 5. Checking apps & shell do not redefine global TypeScale/SpacingScale/RadiusScale..."
grep_dir_fail "rule-5" "duplicate typography/spacing/radius scale definition outside dl-design" \
    'pub struct (TypeScale|SpacingScale|RadiusScale|DensityMetrics|SemanticColors)\b' \
    crates/dl-shell/src apps

echo "==> 6. Checking zero direct glass gradient/shadow drawing in shell & apps..."
grep_dir_fail "rule-6" "direct fill_rounded_rect_gradient/shadow outside shared SDK/Painter" \
    'fill_rounded_rect_gradient|fill_rounded_rect_shadow' \
    crates/dl-shell/src apps

echo "==> 7. Checking apps & shell do not reimplement generic DLKit components..."
grep_dir_fail "rule-7" "reimplemented generic UI component struct outside dl-kit" \
    'pub struct [A-Za-z0-9_]*(Button|Dialog|Card|Switch|Slider|Checkbox|RadioGroup|Popover|TabBar|Tooltip|ToastHost|TextField)\b' \
    crates/dl-shell/src apps

echo "==> 8. Checking apps do not draw ordinary UI with raw dl_ui::Canvas..."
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

echo "==> 9. Checking apps & shell scene do not invoke global DesignSystem::default().resolve()..."
grep_dir_fail "rule-9" "app/scene resolves global default theme instead of active Environment/ResolvedTheme" \
    'DesignSystem::default\(\)\.resolve\(\)|ThemeResolver::resolve\(' \
    crates/dl-shell/src/scene.rs apps

echo "==> 11. Checking zero legacy KitTheme.tokens field accesses..."
grep_dir_fail "rule-11" "legacy KitTheme .tokens.<field> access (use .resolved.colors.*)" \
    '\.tokens\.(accent|accent_soft|accent_ink|text_primary|text_secondary|text_tertiary|background|surface|card|border_subtle|border_strong|warning|danger|success|error\(\)|disabled\(\)|on_accent|scrim|hover)\b' \
    crates/dl-kit/src crates/dl-shell/src apps sdk/examples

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
