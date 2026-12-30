// SPDX-License-Identifier: MIT OR Apache-2.0
//! Structured GPU diagnostics report shared across compositor, host probes, and UI monitors.

use crate::backend::GpuBackendKind;
use crate::presenter::ZeroCopyPathClass;
use crate::trace::ExtendedRenderMetrics;

/// Human- and machine-readable snapshot of the active GPU rendering stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuDiagnosticsReport {
    pub active_backend: String,
    pub gpu_device: String,
    pub driver_name: String,
    pub driver_info: String,
    pub vulkan_version: String,
    pub gl_version: String,
    pub hardware_accelerated: bool,
    pub blur_supported: bool,
    pub dmabuf_import: bool,
    pub dmabuf_modifiers: bool,
    pub external_buffer_interop: bool,
    pub explicit_sync: bool,
    pub swap_with_damage: bool,
    pub presentation_time: bool,
    pub presentation_mode: String,
    pub zero_copy_path: String,
    pub refresh_mhz: u32,
    pub format_count: usize,
    pub fallback_reason: Option<String>,
    pub workarounds: Vec<String>,
    pub frames_submitted: u64,
    pub frames_skipped_idle: u64,
    pub missed_frames: u64,
    pub dropped_frames: u64,
    pub zero_copy_imports: u64,
    pub cpu_shm_uploads: u64,
    pub gpu_blits: u64,
    pub cpu_bytes_copied: u64,
    pub context_losses: u64,
    pub last_cpu_frame_us: u64,
    pub estimated_gpu_mem_bytes: u64,
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

impl GpuDiagnosticsReport {
    pub fn minimal_software(reason: impl Into<String>) -> Self {
        Self {
            active_backend: GpuBackendKind::SoftwareCpu.as_str().to_string(),
            gpu_device: "unavailable".to_string(),
            driver_name: "cpu".to_string(),
            vulkan_version: "unavailable".to_string(),
            gl_version: "unavailable".to_string(),
            presentation_mode: "cpu-fallback".to_string(),
            zero_copy_path: ZeroCopyPathClass::CpuCopy.as_str().to_string(),
            fallback_reason: Some(reason.into()),
            ..Default::default()
        }
    }

    pub fn apply_metrics(&mut self, m: &ExtendedRenderMetrics) {
        self.frames_submitted = m.frames_submitted;
        self.frames_skipped_idle = m.frames_skipped_idle;
        self.missed_frames = m.missed_frames;
        self.dropped_frames = m.dropped_frames;
        self.zero_copy_imports = m.zero_copy_imports;
        self.cpu_shm_uploads = m.cpu_shm_uploads;
        self.gpu_blits = m.flow.gpu_blits;
        self.cpu_bytes_copied = m.flow.cpu_bytes_copied;
        self.context_losses = m.context_losses;
        self.last_cpu_frame_us = m.last_cpu_frame_us;
        self.estimated_gpu_mem_bytes = m.estimated_gpu_mem_bytes;
    }

    /// Serializes this diagnostics snapshot to compact JSON with zero external crates.
    pub fn to_json(&self) -> String {
        let fb = match &self.fallback_reason {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        let wa = self
            .workarounds
            .iter()
            .map(|w| format!("\"{}\"", json_escape(w)))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            concat!(
                "{{\"active_backend\":\"{}\",\"gpu_device\":\"{}\",\"driver_name\":\"{}\",",
                "\"driver_info\":\"{}\",\"vulkan_version\":\"{}\",\"gl_version\":\"{}\",",
                "\"hardware_accelerated\":{},\"blur_supported\":{},\"dmabuf_import\":{},",
                "\"dmabuf_modifiers\":{},\"external_buffer_interop\":{},\"explicit_sync\":{},",
                "\"swap_with_damage\":{},\"presentation_time\":{},\"presentation_mode\":\"{}\",",
                "\"zero_copy_path\":\"{}\",\"refresh_mhz\":{},\"format_count\":{},",
                "\"fallback_reason\":{},\"workarounds\":[{}],",
                "\"frames_submitted\":{},\"frames_skipped_idle\":{},\"missed_frames\":{},",
                "\"dropped_frames\":{},\"zero_copy_imports\":{},\"cpu_shm_uploads\":{},",
                "\"gpu_blits\":{},\"cpu_bytes_copied\":{},\"context_losses\":{},",
                "\"last_cpu_frame_us\":{},\"estimated_gpu_mem_bytes\":{}}}"
            ),
            json_escape(&self.active_backend),
            json_escape(&self.gpu_device),
            json_escape(&self.driver_name),
            json_escape(&self.driver_info),
            json_escape(&self.vulkan_version),
            json_escape(&self.gl_version),
            self.hardware_accelerated,
            self.blur_supported,
            self.dmabuf_import,
            self.dmabuf_modifiers,
            self.external_buffer_interop,
            self.explicit_sync,
            self.swap_with_damage,
            self.presentation_time,
            json_escape(&self.presentation_mode),
            json_escape(&self.zero_copy_path),
            self.refresh_mhz,
            self.format_count,
            fb,
            wa,
            self.frames_submitted,
            self.frames_skipped_idle,
            self.missed_frames,
            self.dropped_frames,
            self.zero_copy_imports,
            self.cpu_shm_uploads,
            self.gpu_blits,
            self.cpu_bytes_copied,
            self.context_losses,
            self.last_cpu_frame_us,
            self.estimated_gpu_mem_bytes,
        )
    }

    /// Lightweight flat-field JSON parser used by monitors/diagnostics UI without adding `serde_json`.
    pub fn from_json_fields(text: &str) -> Self {
        Self {
            active_backend: extract_json_str(text, "active_backend").unwrap_or_default(),
            gpu_device: extract_json_str(text, "gpu_device").unwrap_or_default(),
            driver_name: extract_json_str(text, "driver_name").unwrap_or_default(),
            driver_info: extract_json_str(text, "driver_info").unwrap_or_default(),
            vulkan_version: extract_json_str(text, "vulkan_version").unwrap_or_default(),
            gl_version: extract_json_str(text, "gl_version").unwrap_or_default(),
            hardware_accelerated: extract_json_bool(text, "hardware_accelerated").unwrap_or(false),
            blur_supported: extract_json_bool(text, "blur_supported").unwrap_or(false),
            dmabuf_import: extract_json_bool(text, "dmabuf_import").unwrap_or(false),
            dmabuf_modifiers: extract_json_bool(text, "dmabuf_modifiers").unwrap_or(false),
            external_buffer_interop: extract_json_bool(text, "external_buffer_interop")
                .unwrap_or(false),
            explicit_sync: extract_json_bool(text, "explicit_sync").unwrap_or(false),
            swap_with_damage: extract_json_bool(text, "swap_with_damage").unwrap_or(false),
            presentation_time: extract_json_bool(text, "presentation_time").unwrap_or(false),
            presentation_mode: extract_json_str(text, "presentation_mode").unwrap_or_default(),
            zero_copy_path: extract_json_str(text, "zero_copy_path").unwrap_or_default(),
            refresh_mhz: extract_json_u64(text, "refresh_mhz").unwrap_or(0) as u32,
            format_count: extract_json_u64(text, "format_count").unwrap_or(0) as usize,
            fallback_reason: extract_json_str(text, "fallback_reason"),
            frames_submitted: extract_json_u64(text, "frames_submitted").unwrap_or(0),
            frames_skipped_idle: extract_json_u64(text, "frames_skipped_idle").unwrap_or(0),
            missed_frames: extract_json_u64(text, "missed_frames").unwrap_or(0),
            dropped_frames: extract_json_u64(text, "dropped_frames").unwrap_or(0),
            zero_copy_imports: extract_json_u64(text, "zero_copy_imports").unwrap_or(0),
            cpu_shm_uploads: extract_json_u64(text, "cpu_shm_uploads").unwrap_or(0),
            gpu_blits: extract_json_u64(text, "gpu_blits").unwrap_or(0),
            cpu_bytes_copied: extract_json_u64(text, "cpu_bytes_copied").unwrap_or(0),
            context_losses: extract_json_u64(text, "context_losses").unwrap_or(0),
            last_cpu_frame_us: extract_json_u64(text, "last_cpu_frame_us").unwrap_or(0),
            estimated_gpu_mem_bytes: extract_json_u64(text, "estimated_gpu_mem_bytes").unwrap_or(0),
            ..Default::default()
        }
    }
}

fn find_key_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let pos = text.find(&needle)?;
    Some(text[pos + needle.len()..].trim_start())
}

fn extract_json_str(text: &str, key: &str) -> Option<String> {
    let rest = find_key_value(text, key)?;
    if rest.starts_with("null") {
        return None;
    }
    let inner = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn extract_json_bool(text: &str, key: &str) -> Option<bool> {
    let rest = find_key_value(text, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn extract_json_u64(text: &str, key: &str) -> Option<u64> {
    let rest = find_key_value(text, key)?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_escapes_strings_and_preserves_metrics() {
        let mut r = GpuDiagnosticsReport {
            active_backend: "host-direct-gpu".into(),
            gpu_device: "Adreno \"830\"".into(),
            driver_name: "Qualcomm".into(),
            vulkan_version: "1.3.284".into(),
            gl_version: "OpenGL ES 3.2".into(),
            hardware_accelerated: true,
            blur_supported: true,
            external_buffer_interop: true,
            explicit_sync: true,
            swap_with_damage: true,
            presentation_time: true,
            presentation_mode: "egl-swap-damage".into(),
            zero_copy_path: "cpu-copy".into(),
            refresh_mhz: 120_000,
            fallback_reason: Some("Venus rejected: missing dma_buf".into()),
            workarounds: vec!["disable-buffer-age".into()],
            ..Default::default()
        };
        let mut m = ExtendedRenderMetrics::default();
        m.record_submitted_frame(3200, 900, 8333);
        m.cpu_shm_uploads = 4;
        r.apply_metrics(&m);

        let j = r.to_json();
        let parsed = GpuDiagnosticsReport::from_json_fields(&j);
        assert_eq!(parsed.active_backend, "host-direct-gpu");
        assert_eq!(parsed.gpu_device, "Adreno \"830\"");
        assert!(parsed.hardware_accelerated);
        assert!(parsed.swap_with_damage);
        assert_eq!(parsed.refresh_mhz, 120_000);
        assert_eq!(parsed.frames_submitted, 1);
        assert_eq!(parsed.cpu_shm_uploads, 4);
        assert_eq!(
            parsed.fallback_reason.as_deref(),
            Some("Venus rejected: missing dma_buf")
        );
    }
}
