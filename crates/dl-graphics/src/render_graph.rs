// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declarative render graph ordering backdrop blur, glass layers, surfaces, and chrome.

use dl_core::{Rect, WindowId};

use crate::materials::MaterialClass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    Wallpaper,
    BackdropBlur {
        downscale: u8,
    },
    GlassSurface {
        class: MaterialClass,
    },
    ClientSurface {
        window_id: WindowId,
        zero_copy: bool,
    },
    Shadow,
    ChromeOverlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderPass {
    pub kind: PassKind,
    pub bounds: Rect,
}

/// Ordered render plan built per dirty frame to eliminate redundant full-screen blur passes.
#[derive(Clone, Debug, Default)]
pub struct RenderGraph {
    passes: Vec<RenderPass>,
    has_glass: bool,
}

impl RenderGraph {
    pub fn clear(&mut self) {
        self.passes.clear();
        self.has_glass = false;
    }

    pub fn push(&mut self, pass: RenderPass) {
        if matches!(pass.kind, PassKind::GlassSurface { class } if class != MaterialClass::SolidFallback)
        {
            self.has_glass = true;
        }
        self.passes.push(pass);
    }

    /// Inserts a single shared half-res `BackdropBlur` pass right after the wallpaper
    /// if and only if at least one translucent glass pass exists in this frame.
    pub fn finalize(&mut self, viewport: Rect) {
        if !self.has_glass {
            return;
        }
        if self
            .passes
            .iter()
            .any(|p| matches!(p.kind, PassKind::BackdropBlur { .. }))
        {
            return;
        }
        let insert_idx = self
            .passes
            .iter()
            .position(|p| matches!(p.kind, PassKind::Wallpaper))
            .map(|i| i + 1)
            .unwrap_or(0);
        self.passes.insert(
            insert_idx,
            RenderPass {
                kind: PassKind::BackdropBlur { downscale: 2 },
                bounds: viewport,
            },
        );
    }

    pub fn passes(&self) -> &[RenderPass] {
        &self.passes
    }

    pub fn needs_backdrop_blur(&self) -> bool {
        self.has_glass
    }
}
