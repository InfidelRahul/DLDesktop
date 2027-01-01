// SPDX-License-Identifier: MIT OR Apache-2.0
//! Versioned **future theme package specification** and security validator.
//!
//! Defines manifest format `v1`, compatibility checks, strict resource limits,
//! path-traversal rejection, symlink rejection, and bounded parsing with zero
//! external dependencies. **No additional theme packages, marketplace, or
//! distribution backend are shipped.**

use core::fmt;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::contract::{ThemeCapabilities, ThemeContractVersion, ThemeId, ThemeValidationError};

/// Current version of the on-disk theme package manifest format.
pub const THEME_PACKAGE_FORMAT_VERSION: u16 = 1;

/// Security and memory limits enforced on external theme packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePackageLimits {
    pub max_manifest_bytes: usize,
    pub max_assets: usize,
    pub max_asset_bytes: u64,
    pub max_total_bytes: u64,
    pub max_image_dim: u32,
}

impl Default for ThemePackageLimits {
    fn default() -> Self {
        Self {
            max_manifest_bytes: 64 * 1024,
            max_assets: 128,
            max_asset_bytes: 8 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
            max_image_dim: 4096,
        }
    }
}

/// Permitted asset categories inside a future theme package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeAssetKind {
    Wallpaper,
    IconOverlay,
    ShaderFragment,
    FontFile,
    SoundCue,
}

impl ThemeAssetKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "wallpaper" => Some(Self::Wallpaper),
            "icon_overlay" | "icon-overlay" => Some(Self::IconOverlay),
            "shader_fragment" | "shader-fragment" => Some(Self::ShaderFragment),
            "font_file" | "font-file" => Some(Self::FontFile),
            "sound_cue" | "sound-cue" => Some(Self::SoundCue),
            _ => None,
        }
    }
}

/// Declared static resource inside a future theme package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeAssetDecl {
    pub logical_name: String,
    pub relative_path: String,
    pub kind: ThemeAssetKind,
    pub size_bytes: u64,
    pub sha256_hex: String,
}

/// Validated manifest metadata for a future theme package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemePackageManifest {
    pub format_version: u16,
    pub id: ThemeId,
    pub name: String,
    pub version: (u16, u16, u16),
    pub contract_version: ThemeContractVersion,
    pub min_dldesktop_version: (u16, u16, u16),
    pub max_dldesktop_version: Option<(u16, u16, u16)>,
    pub license: String,
    pub author: String,
    pub capabilities: ThemeCapabilities,
    pub assets: Vec<ThemeAssetDecl>,
}

/// Validation and parsing errors for future theme packages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemePackageError {
    ManifestTooLarge(usize),
    UnsupportedFormatVersion(u16),
    MalformedManifest(String),
    MissingField(&'static str),
    DuplicateKey(String),
    IncompatibleContract {
        required: ThemeContractVersion,
        runtime: ThemeContractVersion,
    },
    IncompatibleDesktopVersion,
    TooManyAssets(usize),
    AssetTooLarge(String, u64),
    TotalSizeExceeded(u64),
    DuplicateAsset(String),
    InvalidAssetPath(String),
    InvalidSha256(String),
    SymlinkForbidden(String),
    PathEscapesPackageRoot(String),
    Io(String),
    InvalidId(ThemeValidationError),
}

impl fmt::Display for ThemePackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ManifestTooLarge(n) => write!(f, "manifest exceeds byte limit ({n} bytes)"),
            Self::UnsupportedFormatVersion(v) => {
                write!(f, "unsupported theme package format version {v}")
            }
            Self::MalformedManifest(msg) => write!(f, "malformed theme manifest: {msg}"),
            Self::MissingField(k) => write!(f, "missing required manifest field '{k}'"),
            Self::DuplicateKey(k) => write!(f, "duplicate manifest key '{k}'"),
            Self::IncompatibleContract { required, runtime } => {
                write!(f, "contract {required} incompatible with runtime {runtime}")
            }
            Self::IncompatibleDesktopVersion => write!(f, "DLDesktop version out of range"),
            Self::TooManyAssets(n) => write!(f, "too many declared assets ({n})"),
            Self::AssetTooLarge(name, n) => write!(f, "asset '{name}' exceeds limit ({n} bytes)"),
            Self::TotalSizeExceeded(n) => write!(f, "total asset size exceeds limit ({n} bytes)"),
            Self::DuplicateAsset(name) => write!(f, "duplicate asset logical name '{name}'"),
            Self::InvalidAssetPath(p) => write!(f, "unsafe or invalid asset path '{p}'"),
            Self::InvalidSha256(name) => write!(f, "invalid SHA-256 hex digest for '{name}'"),
            Self::SymlinkForbidden(p) => write!(f, "symlinks forbidden in theme package: '{p}'"),
            Self::PathEscapesPackageRoot(p) => write!(f, "asset path escapes package root: '{p}'"),
            Self::Io(msg) => write!(f, "package I/O error: {msg}"),
            Self::InvalidId(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ThemePackageError {}

/// Strictly rejects unsafe relative resource paths (`..`, absolute, drive letters,
/// backslashes, control chars, URL schemes, or empty segments).
pub fn validate_relative_asset_path(rel: &str) -> Result<(), ThemePackageError> {
    if rel.is_empty() || rel.len() > 240 {
        return Err(ThemePackageError::InvalidAssetPath(rel.to_owned()));
    }
    if rel.starts_with('/')
        || rel.ends_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.contains("://")
        || rel.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(ThemePackageError::InvalidAssetPath(rel.to_owned()));
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(ThemePackageError::InvalidAssetPath(rel.to_owned()));
    }
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(ThemePackageError::InvalidAssetPath(rel.to_owned()));
        }
    }
    Ok(())
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_semver(raw: &str) -> Option<(u16, u16, u16)> {
    let mut parts = raw.trim().split('.');
    let major = parts.next()?.parse::<u16>().ok()?;
    let minor = parts.next()?.parse::<u16>().ok()?;
    let patch = parts.next()?.parse::<u16>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Validates a parsed [`ThemePackageManifest`] against runtime compatibility and limits.
pub fn validate_package_manifest(
    manifest: &ThemePackageManifest,
    runtime_contract: ThemeContractVersion,
    dldesktop_version: (u16, u16, u16),
    limits: &ThemePackageLimits,
) -> Result<(), ThemePackageError> {
    if manifest.format_version != THEME_PACKAGE_FORMAT_VERSION {
        return Err(ThemePackageError::UnsupportedFormatVersion(
            manifest.format_version,
        ));
    }
    ThemeId::parse(manifest.id.as_str()).map_err(ThemePackageError::InvalidId)?;
    if manifest.name.trim().is_empty() {
        return Err(ThemePackageError::MissingField("name"));
    }
    if manifest.license.trim().is_empty() {
        return Err(ThemePackageError::MissingField("license"));
    }
    if !manifest
        .contract_version
        .is_compatible_with(runtime_contract)
    {
        return Err(ThemePackageError::IncompatibleContract {
            required: manifest.contract_version,
            runtime: runtime_contract,
        });
    }
    if dldesktop_version < manifest.min_dldesktop_version {
        return Err(ThemePackageError::IncompatibleDesktopVersion);
    }
    if let Some(max_v) = manifest.max_dldesktop_version {
        if dldesktop_version > max_v {
            return Err(ThemePackageError::IncompatibleDesktopVersion);
        }
    }
    if manifest.assets.len() > limits.max_assets {
        return Err(ThemePackageError::TooManyAssets(manifest.assets.len()));
    }
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for asset in &manifest.assets {
        if asset.logical_name.trim().is_empty() {
            return Err(ThemePackageError::MissingField("asset.name"));
        }
        if !names.insert(asset.logical_name.as_str()) {
            return Err(ThemePackageError::DuplicateAsset(
                asset.logical_name.clone(),
            ));
        }
        validate_relative_asset_path(&asset.relative_path)?;
        if asset.size_bytes > limits.max_asset_bytes {
            return Err(ThemePackageError::AssetTooLarge(
                asset.logical_name.clone(),
                asset.size_bytes,
            ));
        }
        total = total.saturating_add(asset.size_bytes);
        if total > limits.max_total_bytes {
            return Err(ThemePackageError::TotalSizeExceeded(total));
        }
        if !is_valid_sha256_hex(&asset.sha256_hex) {
            return Err(ThemePackageError::InvalidSha256(asset.logical_name.clone()));
        }
    }
    Ok(())
}

/// Bounded, dependency-free strict TOML subset parser for `theme.toml` manifests.
pub fn parse_package_manifest_toml(
    raw: &str,
    limits: &ThemePackageLimits,
) -> Result<ThemePackageManifest, ThemePackageError> {
    if raw.len() > limits.max_manifest_bytes {
        return Err(ThemePackageError::ManifestTooLarge(raw.len()));
    }
    let mut seen_keys = BTreeSet::new();
    let mut format_version: Option<u16> = None;
    let mut id: Option<ThemeId> = None;
    let mut name: Option<String> = None;
    let mut version: Option<(u16, u16, u16)> = None;
    let mut contract_version: Option<ThemeContractVersion> = None;
    let mut min_dl = (0u16, 2u16, 0u16);
    let mut max_dl: Option<(u16, u16, u16)> = None;
    let mut license: Option<String> = None;
    let mut author = String::new();
    let mut caps = ThemeCapabilities {
        light_mode: true,
        dark_mode: true,
        adaptive_mode: true,
        independent_blur_opacity: false,
        accent_customization: true,
        high_contrast: true,
        reduced_motion: true,
        reduced_transparency: true,
        satin_material: false,
        smoked_material: false,
    };
    let mut assets: Vec<ThemeAssetDecl> = Vec::new();
    let mut cur_asset: Option<ThemeAssetBuilder> = None;
    let mut section = Section::Root;

    for (lineno, line_raw) in raw.lines().enumerate() {
        let line = line_raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[capabilities]" {
            flush_asset(&mut cur_asset, &mut assets)?;
            section = Section::Capabilities;
            continue;
        }
        if line == "[[assets]]" {
            flush_asset(&mut cur_asset, &mut assets)?;
            cur_asset = Some(ThemeAssetBuilder::default());
            section = Section::Asset;
            continue;
        }
        let Some((k, v_raw)) = line.split_once('=') else {
            return Err(ThemePackageError::MalformedManifest(format!(
                "line {}: expected key = value",
                lineno + 1
            )));
        };
        let key = k.trim();
        let val = v_raw.trim().trim_matches('"');
        match section {
            Section::Root => {
                if !seen_keys.insert(key.to_owned()) {
                    return Err(ThemePackageError::DuplicateKey(key.to_owned()));
                }
                match key {
                    "format_version" => {
                        format_version = Some(val.parse::<u16>().map_err(|_| {
                            ThemePackageError::MalformedManifest("invalid format_version".into())
                        })?);
                    }
                    "id" => id = Some(ThemeId::parse(val).map_err(ThemePackageError::InvalidId)?),
                    "name" => name = Some(val.to_owned()),
                    "version" => {
                        version = Some(parse_semver(val).ok_or_else(|| {
                            ThemePackageError::MalformedManifest("invalid semver version".into())
                        })?);
                    }
                    "contract_version" => {
                        let (maj, min, pat) = parse_semver(val).ok_or_else(|| {
                            ThemePackageError::MalformedManifest("invalid contract_version".into())
                        })?;
                        contract_version = Some(ThemeContractVersion::new(maj, min, pat));
                    }
                    "min_dldesktop_version" => {
                        min_dl = parse_semver(val).ok_or_else(|| {
                            ThemePackageError::MalformedManifest(
                                "invalid min_dldesktop_version".into(),
                            )
                        })?;
                    }
                    "max_dldesktop_version" => {
                        max_dl = Some(parse_semver(val).ok_or_else(|| {
                            ThemePackageError::MalformedManifest(
                                "invalid max_dldesktop_version".into(),
                            )
                        })?);
                    }
                    "license" => license = Some(val.to_owned()),
                    "author" => author = val.to_owned(),
                    _ => {}
                }
            }
            Section::Capabilities => {
                let flag = match val {
                    "true" => true,
                    "false" => false,
                    _ => {
                        return Err(ThemePackageError::MalformedManifest(format!(
                            "line {}: capability '{key}' must be boolean",
                            lineno + 1
                        )));
                    }
                };
                match key {
                    "light_mode" => caps.light_mode = flag,
                    "dark_mode" => caps.dark_mode = flag,
                    "adaptive_mode" => caps.adaptive_mode = flag,
                    "independent_blur_opacity" => caps.independent_blur_opacity = flag,
                    "accent_customization" => caps.accent_customization = flag,
                    "high_contrast" => caps.high_contrast = flag,
                    "reduced_motion" => caps.reduced_motion = flag,
                    "reduced_transparency" => caps.reduced_transparency = flag,
                    "satin_material" => caps.satin_material = flag,
                    "smoked_material" => caps.smoked_material = flag,
                    _ => {}
                }
            }
            Section::Asset => {
                let b = cur_asset.as_mut().ok_or_else(|| {
                    ThemePackageError::MalformedManifest("orphan asset key".into())
                })?;
                match key {
                    "name" => b.logical_name = Some(val.to_owned()),
                    "path" => b.relative_path = Some(val.to_owned()),
                    "kind" => {
                        b.kind = Some(ThemeAssetKind::parse(val).ok_or_else(|| {
                            ThemePackageError::MalformedManifest(format!(
                                "unknown asset kind '{val}'"
                            ))
                        })?);
                    }
                    "size_bytes" => {
                        b.size_bytes = Some(val.parse::<u64>().map_err(|_| {
                            ThemePackageError::MalformedManifest("invalid size_bytes".into())
                        })?);
                    }
                    "sha256" => b.sha256_hex = Some(val.to_owned()),
                    _ => {}
                }
            }
        }
    }
    flush_asset(&mut cur_asset, &mut assets)?;

    Ok(ThemePackageManifest {
        format_version: format_version.ok_or(ThemePackageError::MissingField("format_version"))?,
        id: id.ok_or(ThemePackageError::MissingField("id"))?,
        name: name.ok_or(ThemePackageError::MissingField("name"))?,
        version: version.ok_or(ThemePackageError::MissingField("version"))?,
        contract_version: contract_version
            .ok_or(ThemePackageError::MissingField("contract_version"))?,
        min_dldesktop_version: min_dl,
        max_dldesktop_version: max_dl,
        license: license.ok_or(ThemePackageError::MissingField("license"))?,
        author,
        capabilities: caps,
        assets,
    })
}

/// Validates a concrete declared asset on disk: rejects symlinks, verifies the
/// canonical path stays strictly inside `package_root`, and enforces size bounds.
pub fn validate_package_file_on_dir(
    package_root: &Path,
    decl: &ThemeAssetDecl,
    limits: &ThemePackageLimits,
) -> Result<(), ThemePackageError> {
    validate_relative_asset_path(&decl.relative_path)?;
    if decl.size_bytes > limits.max_asset_bytes {
        return Err(ThemePackageError::AssetTooLarge(
            decl.logical_name.clone(),
            decl.size_bytes,
        ));
    }
    let canon_root = fs::canonicalize(package_root)
        .map_err(|e| ThemePackageError::Io(format!("root canonicalize: {e}")))?;
    let mut cur = package_root.to_path_buf();
    for seg in decl.relative_path.split('/') {
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur)
            .map_err(|e| ThemePackageError::Io(format!("stat '{}': {e}", decl.relative_path)))?;
        if meta.file_type().is_symlink() {
            return Err(ThemePackageError::SymlinkForbidden(
                decl.relative_path.clone(),
            ));
        }
    }
    let canon_file = fs::canonicalize(&cur)
        .map_err(|e| ThemePackageError::Io(format!("file canonicalize: {e}")))?;
    if !canon_file.starts_with(&canon_root) {
        return Err(ThemePackageError::PathEscapesPackageRoot(
            decl.relative_path.clone(),
        ));
    }
    let meta =
        fs::metadata(&canon_file).map_err(|e| ThemePackageError::Io(format!("metadata: {e}")))?;
    if !meta.is_file() {
        return Err(ThemePackageError::InvalidAssetPath(
            decl.relative_path.clone(),
        ));
    }
    if meta.len() > limits.max_asset_bytes || meta.len() > decl.size_bytes {
        return Err(ThemePackageError::AssetTooLarge(
            decl.logical_name.clone(),
            meta.len(),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Root,
    Capabilities,
    Asset,
}

#[derive(Default)]
struct ThemeAssetBuilder {
    logical_name: Option<String>,
    relative_path: Option<String>,
    kind: Option<ThemeAssetKind>,
    size_bytes: Option<u64>,
    sha256_hex: Option<String>,
}

fn flush_asset(
    cur: &mut Option<ThemeAssetBuilder>,
    out: &mut Vec<ThemeAssetDecl>,
) -> Result<(), ThemePackageError> {
    let Some(b) = cur.take() else {
        return Ok(());
    };
    out.push(ThemeAssetDecl {
        logical_name: b
            .logical_name
            .ok_or(ThemePackageError::MissingField("asset.name"))?,
        relative_path: b
            .relative_path
            .ok_or(ThemePackageError::MissingField("asset.path"))?,
        kind: b
            .kind
            .ok_or(ThemePackageError::MissingField("asset.kind"))?,
        size_bytes: b
            .size_bytes
            .ok_or(ThemePackageError::MissingField("asset.size_bytes"))?,
        sha256_hex: b
            .sha256_hex
            .ok_or(ThemePackageError::MissingField("asset.sha256"))?,
    });
    Ok(())
}
