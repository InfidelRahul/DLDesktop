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
| `assets/wallpapers/horizon_dusk.jpg` | Original AI-generated alpine twilight fjord (`1344×756`, SHA-256 `a03275d1c7b4b72569eb0f456ba259110e1ce73f249b0b9d660625e9d79dff71`) | 0.2.0 | Original / Verify generator terms before public release | Replaces prototype bridge wallpaper; zero trademark motifs |
| `assets/wallpapers/horizon_day.jpg` | Original AI-generated alpine glacial lake (`1344×756`, SHA-256 `250fb5b3e162b0bd294fe2bb2daaaed0022741b34ac61f1a4b9e051d0bd67f00`) | 0.2.0 | Original / Verify generator terms before public release | Replaces prototype bridge wallpaper; zero trademark motifs |
| `assets/wallpapers/prism_dark.jpg` | Original AI-generated optical glass ribbons (`1344×756`, SHA-256 `a881dfdfed622ca9406b393ae548d4a25b252769bb2af4030894e90b3ff07123`) | 0.2.0 | Original / Verify generator terms before public release | Horizon Glass dark abstract variant |
| `assets/wallpapers/prism_light.jpg` | Original AI-generated frosted quartz planes (`1344×756`, SHA-256 `6793577e8540fbc3f463f3aa0bfaf8ed14e9801ff6484110d2ea1eefcb4fbddf`) | 0.2.0 | Original / Verify generator terms before public release | Horizon Glass light abstract variant |

## Release Gate Note

No asset marked `LEGAL REVIEW PENDING` may ship in a public release without sign-off or replacement with an asset having documented CC0/MIT/original provenance.
