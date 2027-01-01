// SPDX-License-Identifier: MIT OR Apache-2.0
//! Theme registry, authoritative runtime cache, live update propagation,
//! safe fallback to HLG, and future-compatible per-app override contract.

use core::fmt;
use std::sync::Arc;

use dl_core::ColorRgba;

use crate::contract::{
    ThemeContractVersion, ThemeDefinition, ThemeId, ThemeMetadata, ThemeValidationError,
};
use crate::density::DensityMode;
use crate::recipes::ComponentRecipes;
use crate::system::{AppearancePreference, DesignSystem, ResolvedTheme, ThemeResolver};
use crate::themes::HlgTheme;

/// Errors returned during theme registration, discovery, or activation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    InvalidId(String),
    DuplicateId(ThemeId),
    NotFound(ThemeId),
    IncompatibleContract {
        id: ThemeId,
        required: ThemeContractVersion,
        runtime: ThemeContractVersion,
    },
    UnsupportedAppearance {
        id: ThemeId,
        appearance: AppearancePreference,
    },
    Validation(ThemeValidationError),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId(s) => write!(f, "invalid theme ID '{s}'"),
            Self::DuplicateId(id) => write!(f, "theme '{id}' is already registered"),
            Self::NotFound(id) => write!(f, "theme '{id}' is not registered"),
            Self::IncompatibleContract {
                id,
                required,
                runtime,
            } => write!(
                f,
                "theme '{id}' requires contract {required} (runtime supports {runtime})"
            ),
            Self::UnsupportedAppearance { id, appearance } => {
                write!(f, "theme '{id}' does not support appearance {appearance:?}")
            }
            Self::Validation(e) => write!(f, "theme validation failed: {e}"),
        }
    }
}

impl std::error::Error for ThemeError {}

/// Registry managing theme discovery, compatibility checks, and uniqueness.
///
/// [`ThemeRegistry::builtin`] contains **exactly one** built-in theme:
/// Horizon Luminous Glass (`ThemeId::HLG`).
pub struct ThemeRegistry {
    themes: Vec<Arc<dyn ThemeDefinition>>,
    metadata: Vec<ThemeMetadata>,
}

impl ThemeRegistry {
    /// Creates the canonical built-in registry containing **only** [`HlgTheme`].
    pub fn builtin() -> Self {
        let mut reg = Self {
            themes: Vec::with_capacity(1),
            metadata: Vec::with_capacity(1),
        };
        let hlg: Arc<dyn ThemeDefinition> = Arc::new(HlgTheme);
        reg.register(hlg)
            .expect("built-in HLG theme must always satisfy the theme contract");
        reg
    }

    /// Registers a validated theme implementation. Rejects duplicates, invalid IDs,
    /// incompatible contract versions, and failed accessibility/scale checks.
    pub fn register(&mut self, theme: Arc<dyn ThemeDefinition>) -> Result<(), ThemeError> {
        let meta = theme.metadata();
        ThemeId::parse(meta.id.as_str()).map_err(ThemeError::Validation)?;
        if !meta
            .contract_version
            .is_compatible_with(ThemeContractVersion::CURRENT)
        {
            return Err(ThemeError::IncompatibleContract {
                id: meta.id,
                required: meta.contract_version,
                runtime: ThemeContractVersion::CURRENT,
            });
        }
        if self.contains(&meta.id) {
            return Err(ThemeError::DuplicateId(meta.id));
        }
        theme.validate().map_err(ThemeError::Validation)?;
        self.metadata.push(meta);
        self.themes.push(theme);
        Ok(())
    }

    #[inline]
    pub const fn default_id(&self) -> ThemeId {
        ThemeId::HLG
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.themes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.themes.is_empty()
    }

    #[inline]
    pub fn contains(&self, id: &ThemeId) -> bool {
        self.metadata.iter().any(|m| &m.id == id)
    }

    /// Returns metadata for all registered themes with zero allocations.
    #[inline]
    pub fn discover(&self) -> &[ThemeMetadata] {
        &self.metadata
    }

    #[inline]
    pub fn get(&self, id: &ThemeId) -> Option<&Arc<dyn ThemeDefinition>> {
        self.metadata
            .iter()
            .position(|m| &m.id == id)
            .map(|idx| &self.themes[idx])
    }

    /// Always returns a valid theme, falling back to [`HlgTheme`] if `id` is missing.
    #[inline]
    pub fn get_or_default(&self, id: &ThemeId) -> Arc<dyn ThemeDefinition> {
        self.get(id)
            .or_else(|| self.get(&ThemeId::HLG))
            .cloned()
            .unwrap_or_else(|| Arc::new(HlgTheme))
    }
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

/// Future-compatible scoped per-application override contract.
///
/// Applications may request narrow ergonomic tweaks (e.g., compact density or
/// reduced transparency for a code canvas) without ever owning a separate theme
/// engine or duplicate color palette.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppThemeOverrides {
    pub density: Option<DensityMode>,
    pub blur_enabled: Option<bool>,
    pub text_base_px: Option<f32>,
    pub glass_tint: Option<ColorRgba>,
    pub recipe_override: Option<ComponentRecipes>,
}

impl AppThemeOverrides {
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.density.is_none()
            && self.blur_enabled.is_none()
            && self.text_base_px.is_none()
            && self.glass_tint.is_none()
            && self.recipe_override.is_none()
    }
}

type ThemeListener = Box<dyn FnMut(u64, &ResolvedTheme)>;

/// Authoritative runtime resolving, caching, and broadcasting the active theme.
///
/// Hot rendering paths read [`ThemeRuntime::resolved`] in O(1) without dynamic
/// dispatch, string lookups, or heap allocations.
pub struct ThemeRuntime {
    registry: ThemeRegistry,
    active_id: ThemeId,
    active_theme: Arc<dyn ThemeDefinition>,
    system: DesignSystem,
    cached: ResolvedTheme,
    revision: u64,
    last_fallback_reason: Option<String>,
    listeners: Vec<(usize, ThemeListener)>,
    next_listener_id: usize,
}

impl ThemeRuntime {
    /// Initializes the runtime with the built-in registry (HLG only) and caches
    /// the initial resolved snapshot.
    pub fn new(system: DesignSystem) -> Self {
        let registry = ThemeRegistry::builtin();
        let mut fallback = None;
        let active_theme = match registry.get(&system.theme_id) {
            Some(t) => Arc::clone(t),
            None => {
                fallback = Some(format!(
                    "theme '{}' not found; fell back to '{}'",
                    system.theme_id,
                    ThemeId::HLG
                ));
                registry.get_or_default(&ThemeId::HLG)
            }
        };
        let active_id = active_theme.metadata().id;
        let mut sys = system;
        sys.theme_id = active_id;
        let cached = ThemeResolver::resolve_with_theme(active_theme.as_ref(), sys);
        Self {
            registry,
            active_id,
            active_theme,
            system: sys,
            cached,
            revision: 1,
            last_fallback_reason: fallback,
            listeners: Vec::new(),
            next_listener_id: 1,
        }
    }

    #[inline]
    pub fn registry(&self) -> &ThemeRegistry {
        &self.registry
    }

    #[inline]
    pub fn registry_mut(&mut self) -> &mut ThemeRegistry {
        &mut self.registry
    }

    #[inline]
    pub fn active_id(&self) -> ThemeId {
        self.active_id
    }

    #[inline]
    pub fn active_metadata(&self) -> ThemeMetadata {
        self.active_theme.metadata()
    }

    #[inline]
    pub fn system(&self) -> DesignSystem {
        self.system
    }

    /// O(1) cached reference to the authoritative resolved theme snapshot.
    #[inline]
    pub fn resolved(&self) -> &ResolvedTheme {
        &self.cached
    }

    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    #[inline]
    pub fn last_fallback_reason(&self) -> Option<&str> {
        self.last_fallback_reason.as_deref()
    }

    /// Validates and activates `id`, keeping the current valid theme untouched on error.
    pub fn activate(&mut self, id: &ThemeId) -> Result<u64, ThemeError> {
        let Some(theme) = self.registry.get(id).cloned() else {
            return Err(ThemeError::NotFound(*id));
        };
        let meta = theme.metadata();
        if !meta
            .contract_version
            .is_compatible_with(ThemeContractVersion::CURRENT)
        {
            return Err(ThemeError::IncompatibleContract {
                id: *id,
                required: meta.contract_version,
                runtime: ThemeContractVersion::CURRENT,
            });
        }
        if !meta
            .capabilities
            .supports_appearance(self.system.appearance)
        {
            return Err(ThemeError::UnsupportedAppearance {
                id: *id,
                appearance: self.system.appearance,
            });
        }
        theme.validate().map_err(ThemeError::Validation)?;
        if self.active_id == *id {
            self.last_fallback_reason = None;
            return Ok(self.revision);
        }
        self.active_id = *id;
        self.active_theme = theme;
        self.system.theme_id = *id;
        self.last_fallback_reason = None;
        self.rebuild_and_notify();
        Ok(self.revision)
    }

    /// Activates a persisted or external theme ID string; automatically restores
    /// [`ThemeId::HLG`] with an explanatory reason if invalid, missing, or incompatible.
    pub fn activate_or_fallback(&mut self, requested_id: &str) -> (u64, Option<String>) {
        match ThemeId::parse(requested_id) {
            Ok(id) => match self.activate(&id) {
                Ok(rev) => (rev, None),
                Err(err) => {
                    let reason = format!("{err}; fell back to '{}'", ThemeId::HLG);
                    let _ = self.activate(&ThemeId::HLG);
                    self.last_fallback_reason = Some(reason.clone());
                    (self.revision, Some(reason))
                }
            },
            Err(err) => {
                let reason = format!(
                    "invalid persisted theme ID '{requested_id}': {err}; fell back to '{}'",
                    ThemeId::HLG
                );
                let _ = self.activate(&ThemeId::HLG);
                self.last_fallback_reason = Some(reason.clone());
                (self.revision, Some(reason))
            }
        }
    }

    /// Updates runtime configuration (appearance, blur, opacity, accent, density,
    /// scale, accessibility). No-ops without bumping `revision` if unchanged.
    pub fn update_system(&mut self, mut system: DesignSystem) -> u64 {
        if system.theme_id != self.active_id {
            let requested = system.theme_id;
            if self.activate(&requested).is_err() {
                let reason = format!(
                    "theme '{requested}' unavailable; keeping '{}'",
                    self.active_id
                );
                self.last_fallback_reason = Some(reason);
                system.theme_id = self.active_id;
            }
        }
        if system == self.system {
            return self.revision;
        }
        self.system = system;
        self.rebuild_and_notify();
        self.revision
    }

    /// Resolves a scoped copy with future-compatible per-app overrides applied
    /// without mutating the desktop-wide active theme.
    pub fn resolve_with_app_overrides(&self, overrides: &AppThemeOverrides) -> ResolvedTheme {
        if overrides.is_empty() {
            return self.cached;
        }
        let mut sys = self.system;
        if let Some(d) = overrides.density {
            sys.density = d;
        }
        if let Some(b) = overrides.blur_enabled {
            sys.blur_enabled = b;
        }
        if let Some(px) = overrides.text_base_px {
            sys.text_base_px = px.clamp(11.0, 20.0);
        }
        if overrides.glass_tint.is_some() {
            sys.glass_tint = overrides.glass_tint;
        }
        let mut out = ThemeResolver::resolve_with_theme(self.active_theme.as_ref(), sys);
        if let Some(r) = overrides.recipe_override {
            out.recipes = r;
        }
        out
    }

    /// Subscribes a live listener notified whenever the resolved theme changes.
    pub fn subscribe(&mut self, listener: impl FnMut(u64, &ResolvedTheme) + 'static) -> usize {
        let id = self.next_listener_id;
        self.next_listener_id += 1;
        self.listeners.push((id, Box::new(listener)));
        id
    }

    pub fn unsubscribe(&mut self, token: usize) -> bool {
        if let Some(pos) = self.listeners.iter().position(|(id, _)| *id == token) {
            let _ = self.listeners.remove(pos);
            true
        } else {
            false
        }
    }

    fn rebuild_and_notify(&mut self) {
        self.cached = ThemeResolver::resolve_with_theme(self.active_theme.as_ref(), self.system);
        self.revision = self.revision.wrapping_add(1).max(1);
        for (_, cb) in &mut self.listeners {
            cb(self.revision, &self.cached);
        }
    }
}

impl Default for ThemeRuntime {
    fn default() -> Self {
        Self::new(DesignSystem::default())
    }
}
