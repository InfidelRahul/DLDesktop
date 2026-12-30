#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Rust-aware architecture boundary checks for DLDesktop.

Subcommands:
  deps <root>     Rule 1 & 2: Acyclic dependency graph via `cargo metadata`
                  (falls back to Cargo.toml parsing for minimal test fixtures).
  recipes <root>  Rule 7: Per-component canonical ComponentRecipes consumption
                  inside every mapped `impl Component for <Struct>` block, plus
                  no static MaterialRecipe::for_role padding in glass.rs.
                  Add `--require-all` on the full repository.
  test-refs <root> Rule 7: Verify every RECIPE_COMPONENTS test_ref matches an
                  actual Rust `fn <name>(` or dl-gallery baseline key.
  a11y <root>     Rule 12: Every interactive non-container `impl Component` in
                  crates/dl-kit/src/components/*.rs implements non-placeholder
                  `fn semantics` returning `A11yNode`.
  inventory <root> Prints the machine-verifiable Markdown Component->Recipe table.
"""

import json
import pathlib
import re
import subprocess
import sys

# Exact per-component canonical recipe mapping (relative_file, struct_name, recipe_field, test_ref).
RECIPE_COMPONENTS = [
    ("controls.rs", "ButtonComponent", "recipes.button", "all_seven_recipe_and_policy_integration_contracts"),
    ("controls.rs", "SplitButtonComponent", "recipes.button", "component_recipes_drive_density_theme_contrast_and_rendered_output"),
    ("controls.rs", "SwitchComponent", "recipes.toggle", "component_recipes_drive_density_theme_contrast_and_rendered_output"),
    ("controls.rs", "CheckboxComponent", "recipes.toggle", "controls_text_clipboard_virtualized_list_and_command_palette"),
    ("controls.rs", "RadioGroupComponent", "recipes.toggle", "all_seven_recipe_and_policy_integration_contracts"),
    ("controls.rs", "SliderComponent", "recipes.toggle", "component_recipes_drive_density_theme_contrast_and_rendered_output"),
    ("controls.rs", "RangeSliderComponent", "recipes.toggle", "full_dlkit_inventory_renders_and_behaves_cohesively"),
    ("controls.rs", "StepperComponent", "recipes.button", "dl-gallery:inputs-dark-desktop"),
    ("controls.rs", "SegmentedControlComponent", "recipes.tab", "dl-gallery:controls-dark-desktop"),
    ("controls.rs", "SelectComponent", "recipes.picker", "dl-gallery:inputs-dark-desktop"),
    ("controls.rs", "ColorWellComponent", "recipes.picker", "dl-gallery:inputs-dark-desktop"),
    ("controls.rs", "DatePickerComponent", "recipes.picker", "dl-gallery:inputs-dark-desktop"),
    ("controls.rs", "TimePickerComponent", "recipes.picker", "dl-gallery:inputs-dark-desktop"),
    ("elements.rs", "FabComponent", "recipes.button", "dl-gallery:controls-dark-desktop"),
    ("elements.rs", "ToggleButtonComponent", "recipes.button", "dl-gallery:controls-dark-desktop"),
    ("elements.rs", "BadgeComponent", "recipes.chip", "dl-gallery:controls-dark-desktop"),
    ("elements.rs", "ChipComponent", "recipes.chip", "dl-gallery:controls-dark-desktop"),
    ("text.rs", "TextFieldComponent", "recipes.input|search_field", "controls_text_clipboard_virtualized_list_and_command_palette"),
    ("text.rs", "TextAreaComponent", "recipes.input", "dl-gallery:inputs-dark-desktop"),
    ("text.rs", "TokenInputComponent", "recipes.input", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("text.rs", "FontPickerComponent", "recipes.picker|card", "dl-gallery:states-chrome-dark-desktop"),
    ("navigation.rs", "TabBarComponent", "recipes.tab", "all_seven_recipe_and_policy_integration_contracts"),
    ("navigation.rs", "SidebarNavComponent", "recipes.nav_entry", "all_seven_recipe_and_policy_integration_contracts"),
    ("navigation.rs", "BreadcrumbComponent", "recipes.nav_entry", "dl-gallery:states-chrome-dark-desktop"),
    ("navigation.rs", "ToolbarComponent", "recipes.toolbar", "all_seven_recipe_and_policy_integration_contracts"),
    ("navigation.rs", "PaginationComponent", "recipes.button", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("navigation.rs", "NavDrawerComponent", "recipes.sidebar", "dl-gallery:states-chrome-dark-desktop"),
    ("navigation.rs", "HistoryControlsComponent", "recipes.button", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("data.rs", "ListItemComponent", "recipes.list_table", "dl-gallery:data-dark-desktop"),
    ("data.rs", "ListViewComponent", "recipes.list_table", "controls_text_clipboard_virtualized_list_and_command_palette"),
    ("data.rs", "DataTableComponent", "recipes.list_table", "dl-gallery:data-dark-desktop"),
    ("data.rs", "EmptyStateComponent", "recipes.state_view", "dl-gallery:data-dark-desktop"),
    ("data.rs", "LoadingStateComponent", "recipes.state_view", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("data.rs", "ErrorStateComponent", "recipes.state_view", "dl-gallery:data-dark-desktop"),
    ("containers.rs", "InspectorPanelComponent", "recipes.inspector", "dl-gallery:states-chrome-dark-desktop"),
    ("overlays.rs", "MenuViewComponent", "recipes.menu", "dl-gallery:states-chrome-dark-desktop"),
    ("overlays.rs", "DialogComponent", "recipes.dialog", "modal_dialog_traps_keyboard_pointer_and_accessibility_focus"),
    ("overlays.rs", "PopoverComponent", "recipes.popover", "dl-gallery:states-chrome-dark-desktop"),
    ("overlays.rs", "TooltipComponent", "recipes.popover", "dl-gallery:overlays-dialog-dark"),
    ("overlays.rs", "SheetComponent", "recipes.modal", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("overlays.rs", "ToastHostComponent", "recipes.toast", "component_recipes_drive_density_theme_contrast_and_rendered_output"),
    ("overlays.rs", "CommandPaletteComponent", "recipes.dialog", "dl-gallery:overlays-dialog-dark"),
    ("overlays.rs", "BannerComponent", "recipes.banner", "dl-gallery:states-chrome-dark-desktop"),
    ("window_chrome.rs", "TitleBarComponent", "recipes.window_chrome", "dl-gallery:materials-dark-desktop"),
    ("window_chrome.rs", "WorkspaceSelectorComponent", "recipes.tab", "t3_6_specialized_components_handle_input_and_emit_a11y"),
    ("window_chrome.rs", "DockItemComponent", "recipes.dock_item", "dl-gallery:materials-dark-desktop"),
    ("glass.rs", "GlassSurface", "recipes.card..notification", "all_glass_primitives_render_across_modes_and_fallbacks"),
]

# Pure layout containers whose handle_event only adjusts scroll/split geometry.
LAYOUT_CONTAINER_EXEMPTIONS = {
    "ScrollContainerComponent",
    "SplitContainerComponent",
    "ResizableRegionComponent",
}

FORBIDDEN_DEPS = {
    "dl-core": {"dl-graphics", "dl-design", "dl-kit", "dl-shell", "dl-compositor", "dl-platform-linux"},
    "dl-graphics": {"dl-design", "dl-kit", "dl-shell", "dl-compositor", "dl-platform-linux"},
    "dl-design": {"dl-kit", "dl-shell", "dl-compositor", "dl-platform-linux"},
    "dl-kit": {"dl-shell", "dl-compositor"},
    "dl-shell": {"dl-compositor"},
}
APP_FORBIDDEN_DEPS = {"dl-shell", "dl-compositor", "dl-design"}


def strip_comments_and_strings(src: str) -> str:
    """Strips // and /* */ comments and string/char literals while preserving braces."""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            while i < n and src[i] != "\n":
                i += 1
        elif c == "/" and i + 1 < n and src[i + 1] == "*":
            i += 2
            while i + 1 < n and not (src[i] == "*" and src[i + 1] == "/"):
                if src[i] == "\n":
                    out.append("\n")
                i += 1
            i += 2
        elif c == '"':
            out.append('""')
            i += 1
            while i < n and src[i] != '"':
                if src[i] == "\\":
                    i += 2
                else:
                    if src[i] == "\n":
                        out.append("\n")
                    i += 1
            i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def extract_component_impls(path: pathlib.Path) -> dict[str, str]:
    txt = strip_comments_and_strings(path.read_text(encoding="utf-8"))
    impls: dict[str, str] = {}
    for m in re.finditer(r"\bimpl\s+Component\s+for\s+([A-Za-z0-9_]+)\s*\{", txt):
        name = m.group(1)
        pos, depth = m.end(), 1
        while pos < len(txt) and depth > 0:
            if txt[pos] == "{":
                depth += 1
            elif txt[pos] == "}":
                depth -= 1
            pos += 1
        impls[name] = txt[m.end() : pos - 1]
    return impls


def cmd_deps(root: pathlib.Path) -> int:
    fail = 0
    ws_toml = root / "Cargo.toml"
    used_metadata = False
    if ws_toml.exists() and "[workspace]" in ws_toml.read_text(encoding="utf-8"):
        proc = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--manifest-path", str(ws_toml)],
            capture_output=True,
            text=True,
        )
        if proc.returncode == 0:
            used_metadata = True
            meta = json.loads(proc.stdout)
            for pkg in meta.get("packages", []):
                name = pkg["name"]
                manifest_rel = pathlib.Path(pkg["manifest_path"]).resolve().relative_to(root.resolve())
                dep_names = {d["name"] for d in pkg.get("dependencies", []) if d.get("kind") in (None, "build")}
                for bad in sorted(FORBIDDEN_DEPS.get(name, set()) & dep_names):
                    print(f"ERROR [rule-1]: forbidden dependency '{bad}' in {manifest_rel} (package {name})", file=sys.stderr)
                    fail = 1
                if str(manifest_rel).startswith("apps/"):
                    for bad in sorted(APP_FORBIDDEN_DEPS & dep_names):
                        rule = "rule-2" if bad == "dl-design" else "rule-1"
                        print(f"ERROR [{rule}]: forbidden app dependency '{bad}' in {manifest_rel}", file=sys.stderr)
                        fail = 1
    if not used_metadata:
        # Lightweight Cargo.toml fallback for synthetic unit-test fixture trees.
        for pkg, bads in FORBIDDEN_DEPS.items():
            mf = root / "crates" / pkg / "Cargo.toml"
            if not mf.exists():
                continue
            txt = mf.read_text(encoding="utf-8")
            for bad in sorted(bads):
                if re.search(rf"^{re.escape(bad)}\s*=", txt, re.M):
                    print(f"ERROR [rule-1]: forbidden dependency '{bad}' in crates/{pkg}/Cargo.toml", file=sys.stderr)
                    fail = 1
        apps_dir = root / "apps"
        if apps_dir.is_dir():
            for mf in sorted(apps_dir.glob("*/Cargo.toml")):
                rel = mf.relative_to(root)
                txt = mf.read_text(encoding="utf-8")
                for bad in sorted(APP_FORBIDDEN_DEPS):
                    if re.search(rf"^{re.escape(bad)}\s*=", txt, re.M):
                        rule = "rule-2" if bad == "dl-design" else "rule-1"
                        print(f"ERROR [{rule}]: forbidden app dependency '{bad}' in {rel}", file=sys.stderr)
                        fail = 1
    return fail


def cmd_recipes(root: pathlib.Path, require_all: bool) -> int:
    fail = 0
    comp_dir = root / "crates" / "dl-kit" / "src" / "components"
    if not comp_dir.is_dir():
        if require_all:
            print("ERROR [rule-7]: missing crates/dl-kit/src/components directory", file=sys.stderr)
            return 1
        return 0
    glass_path = comp_dir / "glass.rs"
    if glass_path.exists():
        glass_stripped = strip_comments_and_strings(glass_path.read_text(encoding="utf-8"))
        if re.search(
            r"\bpadding(?:_override)?\s*:\s*(?:Some\s*\(\s*)?InsetsPx::all\s*\(\s*MaterialRecipe::for_role\b",
            glass_stripped,
        ):
            print(
                "ERROR [rule-7]: static MaterialRecipe::for_role padding initializer in crates/dl-kit/src/components/glass.rs (resolve dynamically from Environment)",
                file=sys.stderr,
            )
            fail = 1
    parsed_files: dict[str, dict[str, str]] = {}
    for fname, struct_name, expected_token, _test in RECIPE_COMPONENTS:
        fpath = comp_dir / fname
        if not fpath.exists():
            if require_all:
                print(f"ERROR [rule-7]: missing component file crates/dl-kit/src/components/{fname}", file=sys.stderr)
                fail = 1
            continue
        if fname not in parsed_files:
            parsed_files[fname] = extract_component_impls(fpath)
        body = parsed_files[fname].get(struct_name)
        if body is None:
            if require_all:
                print(f"ERROR [rule-7]: missing `impl Component for {struct_name}` in {fname}", file=sys.stderr)
                fail = 1
            continue
        tokens = expected_token.split("|")
        # Require `.recipes` field access matching the mapped recipe family (or active_material_recipe in glass.rs).
        if fname == "glass.rs":
            ok = (
                "active_padding" in body or "recipe_for_role" in body or "active_material_recipe" in body
            ) and "recipe_for_role" in strip_comments_and_strings(fpath.read_text(encoding="utf-8"))
        else:
            ok = any(re.search(rf"\.recipes(?:\(\))?\.{re.escape(t.removeprefix('recipes.'))}\b", body) for t in tokens)
        if not ok:
            print(
                f"ERROR [rule-7]: {struct_name} in crates/dl-kit/src/components/{fname} does not consume canonical recipe '{expected_token}'",
                file=sys.stderr,
            )
            fail = 1
    return fail


def cmd_test_refs(root: pathlib.Path) -> int:
    """Validates every RECIPE_COMPONENTS test_ref exists as a real Rust fn or gallery baseline."""
    fail = 0
    fn_names: set[str] = set()
    for top in ("crates", "apps", "sdk"):
        base = root / top
        if not base.is_dir():
            continue
        for rs in base.rglob("*.rs"):
            if "target" in rs.parts:
                continue
            txt = strip_comments_and_strings(rs.read_text(encoding="utf-8", errors="replace"))
            for m in re.finditer(r"\bfn\s+([A-Za-z0-9_]+)\s*\(", txt):
                fn_names.add(m.group(1))
    baselines: set[str] = set()
    bl_path = root / "sdk" / "examples" / "dl-gallery" / "baselines.json"
    if bl_path.exists():
        try:
            baselines = set(json.loads(bl_path.read_text(encoding="utf-8")).keys())
        except json.JSONDecodeError as exc:
            print(f"ERROR [rule-7]: invalid baselines.json: {exc}", file=sys.stderr)
            return 1
    for fname, struct_name, _recipe, test_ref in RECIPE_COMPONENTS:
        if test_ref.startswith("dl-gallery:"):
            key = test_ref.removeprefix("dl-gallery:")
            if key not in baselines:
                print(
                    f"ERROR [rule-7]: missing gallery baseline '{key}' for {struct_name} ({fname})",
                    file=sys.stderr,
                )
                fail = 1
        elif test_ref not in fn_names:
            print(
                f"ERROR [rule-7]: missing Rust test function '{test_ref}' for {struct_name} ({fname})",
                file=sys.stderr,
            )
            fail = 1
    return fail


def extract_fn_body(impl_body: str, fn_name: str) -> str | None:
    m = re.search(rf"\bfn\s+{re.escape(fn_name)}\s*\(", impl_body)
    if not m:
        return None
    brace = impl_body.find("{", m.end())
    if brace < 0:
        return None
    pos, depth = brace + 1, 1
    while pos < len(impl_body) and depth > 0:
        if impl_body[pos] == "{":
            depth += 1
        elif impl_body[pos] == "}":
            depth -= 1
        pos += 1
    return impl_body[brace + 1 : pos - 1]


def cmd_a11y(root: pathlib.Path) -> int:
    fail = 0
    comp_dir = root / "crates" / "dl-kit" / "src" / "components"
    if not comp_dir.is_dir():
        return 0
    for fpath in sorted(comp_dir.glob("*.rs")):
        for struct_name, body in extract_component_impls(fpath).items():
            if struct_name in LAYOUT_CONTAINER_EXEMPTIONS:
                continue
            has_ev = bool(re.search(r"\bfn\s+handle_event\s*\(", body))
            sem_body = extract_fn_body(body, "semantics")
            if has_ev and sem_body is None:
                print(
                    f"ERROR [rule-12]: interactive component {struct_name} in crates/dl-kit/src/components/{fpath.name} handles events without implementing fn semantics()",
                    file=sys.stderr,
                )
                fail = 1
            elif sem_body is not None and (
                "A11yNode::" not in sem_body
                and not re.search(r"\bself\.[A-Za-z0-9_]+\.semantics\(", sem_body)
            ):
                print(
                    f"ERROR [rule-12]: component {struct_name} in crates/dl-kit/src/components/{fpath.name} has placeholder fn semantics() without returning A11yNode",
                    file=sys.stderr,
                )
                fail = 1
    return fail


def cmd_inventory() -> int:
    print("# DLKit Component-to-Recipe Machine-Verifiable Inventory")
    print("")
    print("Generated and enforced by `scripts/check_arch_rust.py` (`rule-7`).")
    print("")
    print(f"Total verified mappings: **{len(RECIPE_COMPONENTS)}**")
    print("")
    print("| Component | Module | Canonical Recipe | Verification Test / Gallery Baseline |")
    print("|---|---|---|---|")
    for fname, struct_name, recipe, test_ref in RECIPE_COMPONENTS:
        print(f"| `{struct_name}` | `crates/dl-kit/src/components/{fname}` | `{recipe}` | `{test_ref}` |")
    return 0


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    sub = sys.argv[1]
    if sub == "inventory":
        return cmd_inventory()
    if len(sys.argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    root = pathlib.Path(sys.argv[2])
    if sub == "deps":
        return cmd_deps(root)
    if sub == "recipes":
        return cmd_recipes(root, "--require-all" in sys.argv[3:])
    if sub == "test-refs":
        return cmd_test_refs(root)
    if sub == "a11y":
        return cmd_a11y(root)
    print(f"Unknown subcommand: {sub}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
