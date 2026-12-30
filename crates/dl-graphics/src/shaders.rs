// SPDX-License-Identifier: MIT OR Apache-2.0
//! Original GLES2/GLSL shaders for Horizon Glass materials, SDF rounded rects,
//! exterior drop shadows, and dual-texture backdrop refraction.

pub const HORIZON_VERT_GLES2: &[u8] = b"\
attribute vec2 a_pos;\n\
uniform vec4 u_rect;\n\
uniform vec2 u_viewport;\n\
uniform vec4 u_uv_rect;\n\
varying vec2 v_uv;\n\
varying vec2 v_local;\n\
varying vec2 v_screen;\n\
varying vec2 v_px;\n\
void main() {\n\
    v_local = a_pos;\n\
    v_uv = u_uv_rect.xy + a_pos * u_uv_rect.zw;\n\
    vec2 px = u_rect.xy + a_pos * u_rect.zw;\n\
    v_px = px;\n\
    v_screen = vec2(px.x / u_viewport.x, px.y / u_viewport.y);\n\
    vec2 ndc = vec2(v_screen.x * 2.0 - 1.0, 1.0 - v_screen.y * 2.0);\n\
    gl_Position = vec4(ndc, 0.0, 1.0);\n\
}\n\0";

// u_swizzle:
//   0 = RGBA premul (dl-ui Canvas)
//   1 = BGRA -> RGBA premul (wl_shm Argb8888)
//   2 = BGRX -> RGB1 (wl_shm Xrgb8888)
//   3 = Dual-texture Horizon Luminous Glass backdrop (independent blur + tint + crystal edge + 3-layer lighting)
//   4 = Gaussian blur pass (horizontal/vertical via u_blur_dir)
//   5 = Wallpaper photo (subtle saturation lift)
//   6 = BGRA -> RGBA premul clipped to bottom-rounded window corners
//   7 = BGRX -> RGB1 clipped to bottom-rounded window corners
//   8 = zero-copy RGBA/DMA-BUF clipped to bottom-rounded window corners
//   9 = zero-copy opaque RGB1/DMA-BUF clipped to bottom-rounded window corners
//  10 = GPU SDF rounded HLG crystal glass panel (tint + 3-layer polished crystal edge + corner refraction)
//  11 = GPU SDF soft exterior ambient & luminous shadow (strictly outside inner rounded box)
pub const HORIZON_FRAG_GLES2: &[u8] = b"\
precision mediump float;\n\
varying vec2 v_uv;\n\
varying vec2 v_local;\n\
varying vec2 v_screen;\n\
varying vec2 v_px;\n\
uniform sampler2D u_tex;\n\
uniform sampler2D u_sharp_tex;\n\
uniform int u_swizzle;\n\
uniform vec2 u_rect_size;\n\
uniform float u_radius;\n\
uniform vec2 u_blur_dir;\n\
uniform vec4 u_tint;\n\
uniform vec4 u_adaptive_tint;\n\
uniform vec4 u_sharp_uv;\n\
uniform float u_blur_mix;\n\
uniform float u_top_hl;\n\
uniform vec4 u_lighting;\n\
float sdRoundBox(vec2 p, vec2 b, float r) {\n\
    vec2 q = abs(p) - b + vec2(r);\n\
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;\n\
}\n\
void main() {\n\
    if (u_swizzle == 1) {\n\
        vec4 c = texture2D(u_tex, v_uv);\n\
        gl_FragColor = vec4(c.b, c.g, c.r, c.a);\n\
    } else if (u_swizzle == 2) {\n\
        vec4 c = texture2D(u_tex, v_uv);\n\
        gl_FragColor = vec4(c.b, c.g, c.r, 1.0);\n\
    } else if (u_swizzle == 6 || u_swizzle == 7) {\n\
        float mask = 1.0;\n\
        if (v_local.y > 0.5) {\n\
            vec2 halfSz = u_rect_size * 0.5;\n\
            float r = min(u_radius, min(halfSz.x, halfSz.y));\n\
            vec2 p = (v_local - 0.5) * u_rect_size;\n\
            float d = sdRoundBox(p, halfSz, r);\n\
            mask = clamp(0.5 - d, 0.0, 1.0);\n\
        }\n\
        vec4 c = texture2D(u_tex, v_uv);\n\
        float a = (u_swizzle == 7) ? 1.0 : c.a;\n\
        gl_FragColor = vec4(c.b * mask, c.g * mask, c.r * mask, a * mask);\n\
    } else if (u_swizzle == 3) {\n\
        vec2 halfSz = u_rect_size * 0.5;\n\
        float r = min(u_radius, min(halfSz.x, halfSz.y));\n\
        vec2 p = (v_local - 0.5) * u_rect_size;\n\
        float d = sdRoundBox(p, halfSz, r);\n\
        float cov = clamp(0.5 - d, 0.0, 1.0);\n\
        vec2 sharp_uv = u_sharp_uv.xy + v_screen * u_sharp_uv.zw;\n\
        vec3 sharp = texture2D(u_sharp_tex, sharp_uv).rgb;\n\
        vec3 blurred = texture2D(u_tex, vec2(v_screen.x, 1.0 - v_screen.y)).rgb;\n\
        vec3 bg = mix(sharp, blurred, u_blur_mix);\n\
        float luma = dot(bg, vec3(0.2126, 0.7152, 0.0722));\n\
        vec3 sat = clamp(mix(vec3(luma), bg, mix(1.16, 1.58, u_blur_mix)), 0.0, 1.0);\n\
        sat = clamp((sat - 0.5) * 1.06 + 0.5, 0.0, 1.0);\n\
        vec3 tinted = mix(sat, u_adaptive_tint.rgb, u_adaptive_tint.a);\n\
        tinted = mix(tinted, u_tint.rgb, u_tint.a);\n\
        float perm_a = (u_lighting.x > 0.001) ? u_lighting.x : max(u_top_hl, 0.56);\n\
        float env_a = (u_lighting.y > 0.001) ? u_lighting.y : 0.16;\n\
        float int_a = u_lighting.z;\n\
        float corner_r = (u_lighting.w > 0.001) ? u_lighting.w : 0.34;\n\
        vec2 cvec = max(abs(p) - (halfSz - vec2(r)), vec2(0.0));\n\
        float corner_fac = clamp(length(cvec) / max(r, 1.0), 0.0, 1.0);\n\
        float hairline = clamp(1.0 - abs(d + 0.55) / 0.85, 0.0, 1.0);\n\
        vec3 crystal_rgb = mix(vec3(1.0), u_tint.rgb, 0.0957);\n\
        float env_sheen = (1.0 - clamp((v_local.x * 0.45 + v_local.y * 0.75), 0.0, 1.0)) * env_a;\n\
        float top_edge = (1.0 - smoothstep(0.0, 1.6, v_local.y * u_rect_size.y)) * (perm_a * 0.45);\n\
        float edge_light = hairline * (perm_a + corner_fac * corner_r * 0.45 + int_a * 0.35);\n\
        vec3 out_col = clamp(tinted + crystal_rgb * (env_sheen + top_edge + edge_light + int_a * 0.12), 0.0, 1.0);\n\
        gl_FragColor = vec4(out_col * cov, cov);\n\
    } else if (u_swizzle == 4) {\n\
        vec3 sum = texture2D(u_tex, v_uv).rgb * 0.227027;\n\
        sum += texture2D(u_tex, v_uv + u_blur_dir * 1.384615).rgb * 0.316216;\n\
        sum += texture2D(u_tex, v_uv - u_blur_dir * 1.384615).rgb * 0.316216;\n\
        sum += texture2D(u_tex, v_uv + u_blur_dir * 3.230769).rgb * 0.070270;\n\
        sum += texture2D(u_tex, v_uv - u_blur_dir * 3.230769).rgb * 0.070270;\n\
        gl_FragColor = vec4(sum, 1.0);\n\
    } else if (u_swizzle == 5) {\n\
        vec3 col = texture2D(u_tex, v_uv).rgb;\n\
        float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));\n\
        col = clamp(mix(vec3(luma), col, 1.18), 0.0, 1.0);\n\
        col = clamp((col - 0.5) * 1.07 + 0.5, 0.0, 1.0);\n\
        gl_FragColor = vec4(col, 1.0);\n\
    } else if (u_swizzle == 8 || u_swizzle == 9) {\n\
        float mask = 1.0;\n\
        if (v_local.y > 0.5) {\n\
            vec2 halfSz = u_rect_size * 0.5;\n\
            float r = min(u_radius, min(halfSz.x, halfSz.y));\n\
            vec2 p = (v_local - 0.5) * u_rect_size;\n\
            float d = sdRoundBox(p, halfSz, r);\n\
            mask = clamp(0.5 - d, 0.0, 1.0);\n\
        }\n\
        vec4 c = texture2D(u_tex, v_uv);\n\
        float a = (u_swizzle == 9) ? 1.0 : c.a;\n\
        gl_FragColor = vec4(c.r * mask, c.g * mask, c.b * mask, a * mask);\n\
    } else if (u_swizzle == 10) {\n\
        vec2 halfSz = u_rect_size * 0.5;\n\
        float r = min(u_radius, min(halfSz.x, halfSz.y));\n\
        vec2 p = (v_local - 0.5) * u_rect_size;\n\
        float d = sdRoundBox(p, halfSz, r);\n\
        float cov = clamp(0.5 - d, 0.0, 1.0);\n\
        vec4 col = mix(u_tint, u_adaptive_tint, clamp(v_local.y, 0.0, 1.0));\n\
        vec3 out_rgb = col.rgb * col.a * cov;\n\
        float out_a = col.a * cov;\n\
        vec2 cvec = max(abs(p) - (halfSz - vec2(r)), vec2(0.0));\n\
        float corner_fac = clamp(length(cvec) / max(r, 1.0), 0.0, 1.0);\n\
        float perm_a = (u_lighting.x > 0.001) ? u_lighting.x : u_sharp_uv.a;\n\
        float int_a = u_lighting.z;\n\
        float corner_r = (u_lighting.w > 0.001) ? u_lighting.w : 0.28;\n\
        if (u_blur_mix > 0.5) {\n\
            float ring = clamp(1.0 - abs(d + 0.55) / 0.85, 0.0, 1.0) * clamp(perm_a + corner_fac * corner_r * 0.42 + int_a * 0.35, 0.0, 1.0);\n\
            vec3 edge_c = mix(vec3(1.0), u_sharp_uv.rgb, 0.0957);\n\
            out_rgb = edge_c * ring + out_rgb * (1.0 - ring);\n\
            out_a = ring + out_a * (1.0 - ring);\n\
        }\n\
        if (u_top_hl > 0.001) {\n\
            float rim = (1.0 - smoothstep(0.0, 1.5, v_local.y * u_rect_size.y)) * cov * (u_top_hl + int_a * 0.16);\n\
            out_rgb = vec3(rim) + out_rgb * (1.0 - rim);\n\
            out_a = rim + out_a * (1.0 - rim);\n\
        }\n\
        gl_FragColor = vec4(out_rgb, out_a);\n\
    } else if (u_swizzle == 11) {\n\
        vec2 halfSz = u_rect_size * 0.5;\n\
        float r = min(u_radius, min(halfSz.x, halfSz.y));\n\
        vec2 c_rect = u_sharp_uv.xy + halfSz;\n\
        vec2 c_shad = c_rect + vec2(0.0, u_sharp_uv.w);\n\
        float d_rect = sdRoundBox(v_px - c_rect, halfSz, r);\n\
        if (d_rect <= 0.0) {\n\
            gl_FragColor = vec4(0.0);\n\
        } else {\n\
            float spread = max(u_sharp_uv.z, 0.5);\n\
            float d_shad = sdRoundBox(v_px - c_shad, halfSz, r);\n\
            float t = clamp(1.0 - max(d_shad, 0.0) / spread, 0.0, 1.0);\n\
            float a = t * t * u_tint.a;\n\
            gl_FragColor = vec4(u_tint.rgb * a, a);\n\
        }\n\
    } else {\n\
        gl_FragColor = texture2D(u_tex, v_uv);\n\
    }\n\
}\n\0";

#[cfg(test)]
mod tests {
    use crate::{
        BufferFormat, DamageTracker, ExternalBufferDesc, MaterialClass, MaterialTransition,
        PassKind, RenderGraph, RenderMetrics, RenderPass,
    };
    use dl_core::{MaterialPolicy, PlatformCapabilities, Rect, ThemeMode};

    #[test]
    fn material_classes_and_transitions_resolve_cleanly() {
        let mut caps = PlatformCapabilities::minimal();
        caps.graphics.hardware_acceleration = true;
        caps.graphics.blur_supported = true;
        let policy = MaterialPolicy::resolve(caps, false, false);
        let clear = MaterialClass::Clear.resolve(ThemeMode::Dark, 50, policy);
        let modal = MaterialClass::Modal.resolve(ThemeMode::Dark, 50, policy);
        let solid = MaterialClass::SolidFallback.resolve(ThemeMode::Dark, 50, policy);
        assert!(clear.tint_alpha < modal.tint_alpha);
        assert_eq!(solid.blur_radius_px, 0.0);

        let mut tr = MaterialTransition::new(clear, modal, 200);
        let mid = tr.advance(100);
        assert!(mid.tint_alpha > clear.tint_alpha && mid.tint_alpha < modal.tint_alpha);
        let end = tr.advance(120);
        assert!(tr.is_finished());
        assert!((end.tint_alpha - modal.tint_alpha).abs() < 0.001);
    }

    #[test]
    fn render_graph_inserts_blur_only_when_glass_present() {
        let vp = Rect::new(0, 0, 1280, 720);
        let mut g_solid = RenderGraph::default();
        g_solid.push(RenderPass {
            kind: PassKind::Wallpaper,
            bounds: vp,
        });
        g_solid.push(RenderPass {
            kind: PassKind::ChromeOverlay,
            bounds: Rect::new(0, 0, 1280, 32),
        });
        g_solid.finalize(vp);
        assert!(!g_solid.needs_backdrop_blur());
        assert_eq!(g_solid.passes().len(), 2);

        let mut g_glass = RenderGraph::default();
        g_glass.push(RenderPass {
            kind: PassKind::Wallpaper,
            bounds: vp,
        });
        g_glass.push(RenderPass {
            kind: PassKind::GlassSurface {
                class: MaterialClass::Frosted,
            },
            bounds: Rect::new(100, 640, 400, 60),
        });
        g_glass.finalize(vp);
        assert!(g_glass.needs_backdrop_blur());
        assert!(matches!(
            g_glass.passes()[1].kind,
            PassKind::BackdropBlur { downscale: 2 }
        ));
    }

    #[test]
    fn damage_tracker_merges_and_clips_regions() {
        let mut dt = DamageTracker::new(Rect::new(0, 0, 800, 600));
        assert_eq!(dt.take_damage().len(), 1);
        assert!(!dt.is_dirty());
        dt.add_rect(Rect::new(-20, 10, 100, 100));
        dt.add_rect(Rect::new(50, 20, 100, 100));
        let dmg = dt.take_damage();
        assert_eq!(dmg.len(), 1);
        assert_eq!(dmg[0].rect, Rect::new(0, 10, 150, 110));
    }

    #[test]
    fn metrics_and_buffer_validation_are_accurate() {
        let mut m = RenderMetrics::default();
        m.record_zero_copy_import();
        m.record_shm_upload();
        assert!((m.zero_copy_ratio() - 0.5).abs() < 0.001);
        assert!(ExternalBufferDesc {
            width: 100,
            height: 100,
            stride_bytes: 400,
            format: BufferFormat::Rgba8888,
            modifier: None,
            planes: 1
        }
        .validate()
        .is_ok());
        assert!(ExternalBufferDesc {
            width: 100,
            height: 100,
            stride_bytes: 100,
            format: BufferFormat::Rgba8888,
            modifier: None,
            planes: 1
        }
        .validate()
        .is_err());
    }
}
