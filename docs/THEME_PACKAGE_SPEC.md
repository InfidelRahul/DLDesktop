# DLDesign Future Theme Package Specification (`v1`)

**Format Version:** `THEME_PACKAGE_FORMAT_VERSION = 1`  
**Implementation:** `crates/dl-design/src/package.rs` (zero external dependencies)  
**Distribution Status:** Specification and validator **only**. No third-party theme packages, marketplace, cloud distribution service, or theme editor are shipped. **Horizon Luminous Glass (HLG)** remains the sole built-in theme.

## Purpose

Defines a safe, portable, versioned manifest format so compatible DLDesktop themes can be validated and loaded in the future without changing application code or risking desktop startup failures.

## Manifest Format (`theme.toml`)

```toml
format_version = 1
id = "org.example.theme.name"
name = "Human Readable Name"
version = "0.1.0"
contract_version = "1.0.0"
min_dldesktop_version = "0.2.0"
# max_dldesktop_version = "1.0.0" # optional inclusive upper bound
license = "MIT OR Apache-2.0"
author = "Author Name"

[capabilities]
light_mode = true
dark_mode = true
adaptive_mode = true
independent_blur_opacity = false
accent_customization = true
high_contrast = true
reduced_motion = true
reduced_transparency = true
satin_material = false
smoked_material = false

[[assets]]
name = "backdrop_default"
path = "assets/backdrop.png"
kind = "wallpaper"
size_bytes = 204800
sha256 = "<64-char hex digest>"
```

## Required & Optional Fields

| Field | Required | Rules |
|---|---|---|
| `format_version` | Yes | Must equal `1`. |
| `id` | Yes | Valid `ThemeId`: `3..=64` ASCII bytes, lowercase `[a-z0-9._-]`, alphanumeric start/end, no `..`. |
| `name` | Yes | Non-empty display name. |
| `version` | Yes | Strict `major.minor.patch` semver. |
| `contract_version` | Yes | Strict semver; must satisfy `major == runtime.major && minor <= runtime.minor`. |
| `min_dldesktop_version` | No | Default `0.2.0`; desktop version must be `>= min`. |
| `max_dldesktop_version` | No | Optional inclusive upper bound. |
| `license` | Yes | Non-empty SPDX/license notice. |
| `author` | No | Attribution string. |
| `[[assets]].kind` | Yes | One of `wallpaper`, `icon_overlay`, `shader_fragment`, `font_file`, `sound_cue`. |
| `[[assets]].sha256` | Yes | Exactly 64 ASCII hex characters. |

## Security & Resource Limits (`ThemePackageLimits::default()`)

- Maximum manifest size: `64 KiB` (`65,536` bytes).
- Maximum declared assets: `128`.
- Maximum single asset size: `8 MiB`.
- Maximum total package asset size: `64 MiB`.
- Maximum image dimension: `4096 × 4096`.
- **Path-traversal protection (`validate_relative_asset_path`):** rejects empty paths, paths >240 bytes, leading/trailing `/`, backslashes (`\`), NUL/control bytes, URL schemes (`://`), Windows drive letters (`C:`), and empty/`.`, `..` path segments.
- **On-disk validation (`validate_package_file_on_dir`):** inspects every path segment with `symlink_metadata`, forbids symlinks, canonicalizes both package root and target file to enforce `canon_file.starts_with(canon_root)`, requires a regular file, and verifies actual size `<= decl.size_bytes` and `<= max_asset_bytes`.
- **Duplicate/malformed rejection:** bounded strict parser rejects duplicate root keys, duplicate asset names, unknown asset kinds, non-boolean capability flags, and oversized payloads without panicking or executing code.

## Safe Failure & Fallback Behaviour

Any missing, unreadable, malformed, oversized, symlinked, path-escaping, or incompatible theme package **must never prevent DLDesktop from starting**:
1. Reject the invalid package with a structured `ThemePackageError` or `ThemeError`.
2. Retain the currently active valid theme, or automatically restore `ThemeId::HLG` via `ThemeRuntime::activate_or_fallback`.
3. Record the fallback reason via `ThemeRuntime::last_fallback_reason()`.
