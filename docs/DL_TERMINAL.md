# DL-Terminal — Native Rust Developer Terminal

`dl-terminal` (`apps/dl-terminal`) is DLDesktop's original first-party native Wayland developer terminal built with **Rust**, **DLKit**, **`portable-pty`**, and an **original DLDesktop VT/ANSI/xterm emulation engine** (zero dependency on third-party terminal emulator crates such as `alacritty_terminal`).

It preserves DLDesktop's floating DLDesign window chrome while rendering a VS Code Dark+ inspired developer workspace inside the window.

Third-party terminal applications (such as Debian's `alacritty` package) are kept separate with their original names and desktop entries.

## Module Architecture

| Module | Responsibility |
|---|---|
| `src/config.rs` | Validated TOML loader & starter writer for `~/.config/dldesktop/terminal/{config.toml,themes/*.toml,profiles/*.toml,keybindings.toml}` |
| `src/pty.rs` | `portable-pty` native PTY wrapper (`TERM=xterm-256color`, `COLORTERM=truecolor`, deduplicated `~/.cargo/bin` PATH, `TIOCSWINSZ`, exit-code tracking, `/proc/<pid>/cwd` fallback, bounded `Drop` teardown) |
| `src/emulator.rs` | Original DLDesktop VT/ANSI/xterm state machine (`10_000`-line scrollback default, chunk-boundary UTF-8 decoder, wide CJK/emoji cells, 16/256/24-bit true color, bold/dim/italic/underline/double-underline/undercurl/strikeout/inverse/hidden, alternate screen, DECSTBM scroll regions, cursor save/restore & shapes, `DSR`/`DA1` replies, bracketed paste, `APP_CURSOR`, `OSC 0/2` title, `OSC 7` CWD, selection extraction, case-insensitive scrollback + viewport search) |
| `src/pane.rs` | Recursive horizontal/vertical split-pane layout tree (`SplitNode::Leaf` / `SplitNode::Split`) with ratio clamping, focus cycling, collapse-on-close, and TOML layout snapshot serialization |
| `src/keys.rs` | Evdev/modifier VT encoder (`APP_CURSOR`, arrows, nav keys, F1–F12, Ctrl/Alt/Shift, bracketed paste) and configurable `ShortcutTable` |
| `src/render.rs` | VS Code Dark+ cell-grid renderer using `dl-ui::Canvas`, `FontAtlas::for_face(FontFace::Mono)` ASCII fast path, crisp pixel-aligned box drawing, and `dl-ui::TextShaper` fallback for Unicode/Nerd Font/Indic/CJK glyphs |
| `src/main.rs` | `DLKit` `Application` runtime (`TerminalRuntimeApp`) composing retained `DLKit` chrome (header toolbar, `TabBarComponent`, `TextFieldComponent` inline search bar, `MenuViewComponent` more-actions overlay, Horizon Glass `IconName` glyphs — zero `BootstrapIcon`/`draw_bootstrap_compat`) around the pure domain split-pane `TerminalWorkspaceComponent` (VT/ANSI cell grid, status bar, touch scroll/focus, clipboard sync, `A11yNode` semantics) |

## Configuration Layout

Files live under `${XDG_CONFIG_HOME:-~/.config}/dldesktop/terminal/` and are created with validated defaults on first launch if missing:

- `config.toml` — `default_profile`, `theme`, `font_family`, `font_size`, `font_weight`, `line_spacing`, `scrollback_lines`, `cursor_style`, `cursor_blink`, `copy_on_select`, `confirm_close_running`, `show_status_bar`, `background_opacity`
- `themes/vscode-dark.toml` — charcoal surface palette (`#1E1E1E` / `#252526` / `#D4D4D4`), cursor, selection, search highlight, accents, and 16-color ANSI palette
- `profiles/zsh.toml` — default Zsh login shell (`/usr/bin/zsh`, `login_shell = true`, `working_directory = "/home/admin"`, `scrollback_lines = 10000`, `env`)
- `keybindings.toml` — configurable shortcuts

## Default Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+T` | New terminal tab |
| `Ctrl+Shift+W` | Close active tab |
| `Ctrl+Shift+5` / `Ctrl+Shift+O` | Split terminal vertically (right) |
| `Ctrl+Shift+E` | Split terminal horizontally (down) |
| `Ctrl+Shift+X` | Close active pane |
| `Ctrl+Shift+]` | Focus next split pane |
| `Ctrl+Shift+F` | Toggle inline scrollback search |
| `Ctrl+Shift+C` | Copy selection |
| `Ctrl+Shift+V` | Paste (bracketed-paste aware) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+Shift+L` | Clear terminal screen & history |
| `Ctrl+Shift+R` | Rename active tab |
| `Ctrl+Shift+=` / `Ctrl+Shift+-` / `Ctrl+Shift+0` | Zoom in / out / reset |

Plain `Ctrl+C`, `Ctrl+D`, `Ctrl+R`, etc. are always passed straight through to Zsh.

## Tests & Compliance

```sh
cargo test -p dl-terminal
cargo clippy -p dl-terminal --all-targets -- -D warnings
cargo fmt -p dl-terminal -- --check
./scripts/compliance-check.sh --sbom
```

Covered by `12` automated unit/integration tests (`config` round-trip/clamping/PATH dedup, `keys` encoding & shortcuts, `pane` split/resize/collapse/serialization, `emulator` true-color/256-color/split-UTF-8/`OSC 7`, alternate-screen/cursor-shape/`DSR` replies, `10_000`-line search/selection, live `portable-pty` shell output + cleanup, and `DLKit` `TestHarness` rendering + command routing).

## Responsive Display & Fractional Scaling

Uses exact fractional `scale_120` via `CellMetrics::compute_120`, `grid_for_rect_120`, `PaneRenderParams.scale_120`, `dl_core::scale_120_rect`, and `UiEvent::WindowScale120Changed` (avoiding integer scale rounding blur at `1.25×`/`1.5×`/`1.75×`). See [DISPLAY_ARCHITECTURE.md](DISPLAY_ARCHITECTURE.md).

## DL Touch Integration Status

- **Implemented & Automated unit-tested / Integration-tested (`TestHarness`, `14/14`):** shared `TextInteractionController` scrollback drag + `ScrollMomentum`, word selection (`TermEngine::select_word_at`), start/end viewport handles, contextual HLG selection toolbar (`Copy`, `Paste`, `Select All`), real two-finger pinch-to-zoom modifying `TerminalConfig::font_size` (`8.0..=36.0`) + grid recalculation + `pty.resize` + atomic `config.toml` persistence (`LoadedSettings::save_config`), safe incoming `text/plain` & shell-quoted `text/uri-list` drops (bounded `64 KiB`), and `TouchCancel` recovery isolated from PTY input.
- **Live Wayland-tested:** Pending.
- **Physical-device-tested:** Pending.
