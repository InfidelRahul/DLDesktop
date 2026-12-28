# Asset Provenance Registry

Every non-code asset bundled with `DLDesktop` must be listed here with verified provenance and license.

| Asset Path | Origin / Author | Version | License | Notes |
|---|---|---|---|---|
| `crates/dl-ui/assets/fonts/sans_24.dlfa` | `fonts-inter` (`https://github.com/rsms/inter`), baked via `scripts/bake-fonts.sh` | Inter 4.1+ds-1 | SIL OFL-1.1 / Apache-2.0 | Pre-baked raster atlas (`Inter-Regular.otf`) |
| `crates/dl-ui/assets/fonts/sans_bold_24.dlfa` | `fonts-inter` (`https://github.com/rsms/inter`), baked via `scripts/bake-fonts.sh` | Inter 4.1+ds-1 | SIL OFL-1.1 / Apache-2.0 | Pre-baked raster atlas (`Inter-SemiBold.otf`) |
| `crates/dl-ui/assets/fonts/clock_56.dlfa` | `fonts-inter` (`https://github.com/rsms/inter`), baked via `scripts/bake-fonts.sh` | Inter 4.1+ds-1 | SIL OFL-1.1 / Apache-2.0 | Pre-baked raster atlas (`InterDisplay-SemiBold.otf`) |
| `crates/dl-ui/assets/fonts/mono_20.dlfa` | `fonts-jetbrains-mono` (`https://github.com/JetBrains/JetBrainsMono`), baked via `scripts/bake-fonts.sh` | 2.304+ds-5 | Apache-2.0 | Pre-baked monospace atlas (`JetBrainsMono-Regular.ttf`) |
| `crates/dl-ui/assets/icons/bootstrap_64.dlia` | Bootstrap Icons (`https://github.com/twbs/icons`), baked via `scripts/bake-icons.py` | 1.13.2 | MIT | License text retained in `BOOTSTRAP_ICONS_LICENSE.txt` |
| `crates/dl-graphics/src/shaders.rs` | DLDesktop Contributors | 0.2.0 | MIT OR Apache-2.0 | Original GLES2/GLSL material & SDF shaders |
| `crates/dl-ui/src/canvas.rs` (`draw_wallpaper_variant`) | DLDesktop Contributors | 0.2.0 | MIT OR Apache-2.0 | Original procedural gradient wallpapers |
| `assets/wallpapers/coastal_dark.jpg` | **LEGAL REVIEW PENDING** (generated locally during prototype phase) | 0.1 | Original / Verify before public release | Confirm image-generator terms & replace with verified CC0/original photography or procedural art before public release |
| `assets/wallpapers/coastal_light.jpg` | **LEGAL REVIEW PENDING** (generated locally during prototype phase) | 0.1 | Original / Verify before public release | Confirm image-generator terms & replace with verified CC0/original photography or procedural art before public release |

## Release Gate Note

No asset marked `LEGAL REVIEW PENDING` may ship in a public release without sign-off or replacement with an asset having documented CC0/MIT/original provenance.
