// SPDX-License-Identifier: MIT OR Apache-2.0
//! Compatibility re-exports of canonical `dl-design` tokens, scales, motion
//! specifications, and WCAG contrast helpers. Single authoritative ownership
//! lives in `crates/dl-design/`.

pub use dl_design::{
    adaptive_ink, meets_wcag_aa, relative_luminance, wcag_contrast_ratio, BorderWidthScale,
    ControlHeightScale, ElevationToken, IconSizeScale, MotionCurve, MotionSpec, RadiusScale,
    SpacingScale, TypeScale, ZLayerTokens,
};

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::ColorRgba;

    #[test]
    fn wcag_and_motion_helpers_behave_accurately() {
        let black = ColorRgba::rgb(0, 0, 0);
        let white = ColorRgba::rgb(255, 255, 255);
        assert!(wcag_contrast_ratio(black, white) > 20.9);
        assert!(meets_wcag_aa(black, white, false));
        assert_eq!(
            adaptive_ink(ColorRgba::rgb(240, 242, 246)),
            dl_design::DlPaletteV1::BLACK
        );
        assert_eq!(
            adaptive_ink(ColorRgba::rgb(20, 22, 30)),
            dl_design::DlPaletteV1::WHITE
        );
        assert_eq!(MotionSpec::WINDOW_OPEN.effective_duration_ms(false), 240);
        assert_eq!(MotionSpec::WINDOW_OPEN.effective_duration_ms(true), 40);
        let ts = TypeScale::scaled(14.0);
        assert_eq!(ts.body, 14.0);
        assert!(ts.large_title > ts.title && ts.title > ts.heading && ts.heading > ts.body);
        assert!(ts.small_caption < ts.caption && ts.code <= ts.monospaced);
        const {
            assert!(BorderWidthScale::DEFAULT.focus_ring > BorderWidthScale::DEFAULT.thin);
            assert!(IconSizeScale::DEFAULT.app_launcher > IconSizeScale::DEFAULT.app_dock);
            assert!(ControlHeightScale::DEFAULT.touch_recommended >= 48);
            assert!(
                ZLayerTokens::TOOLTIP > ZLayerTokens::MODAL
                    && ZLayerTokens::MODAL > ZLayerTokens::DOCK
            );
        }
    }
}
