//! Pre-baked supersampled 64x64 anti-aliased Bootstrap Icons 1.13.2 (MIT) alpha atlas.
//!
//! Runtime lookup order (cached once per process, zero steady-state allocations):
//!   1. `$DL_ICON_DIR/bootstrap_64.dlia` (when `DL_ICON_DIR` is set)
//!   2. `/usr/share/dl/icons/bootstrap_64.dlia` (installed by the `dl-icons` package)
//!   3. Embedded fallback atlas compiled into `dl-ui`
//!
//! Binary format `"DLIA"` (little-endian):
//!   - header (8 bytes): magic("DLIA"), size(u16), count(u16)
//!   - blob: count * size * size grayscale alpha bytes (1 byte per pixel)

use std::path::Path;
use std::sync::OnceLock;

/// Default shared runtime directory populated by the `dl-icons` package.
pub const SYSTEM_ICON_DIR: &str = "/usr/share/dl/icons";
pub const ICON_ATLAS_FILE: &str = "bootstrap_64.dlia";
const MAX_ICON_ATLAS_BYTES: usize = 2 * 1024 * 1024;
const EXPECTED_ICON_COUNT: usize = 38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum BootstrapIcon {
    Wifi = 0,
    Bluetooth = 1,
    VolumeUp = 2,
    BatteryFull = 3,
    BatteryCharging = 4,
    Bell = 5,
    Sliders = 6,
    GridApps = 7,
    WindowStack = 8,
    Folder = 9,
    Terminal = 10,
    Gear = 11,
    Activity = 12,
    Display = 13,
    Phone = 14,
    MoonStars = 15,
    Sun = 16,
    BrightnessHigh = 17,
    Palette = 18,
    Lock = 19,
    Eye = 20,
    Power = 21,
    Search = 22,
    Close = 23,
    Dash = 24,
    Plus = 25,
    Check = 26,
    ChevronRight = 27,
    ShieldCheck = 28,
    Globe = 29,
    FileText = 30,
    Image = 31,
    Music = 32,
    PlayBtn = 33,
    Cpu = 34,
    Hdd = 35,
    House = 36,
    Layers = 37,
}

static BOOTSTRAP_64: &[u8] = include_bytes!("../assets/icons/bootstrap_64.dlia");
static BOOTSTRAP_OVERRIDE: OnceLock<Option<Vec<u8>>> = OnceLock::new();

fn validate_dlia(bytes: &[u8]) -> bool {
    if bytes.len() < 8 || bytes.len() > MAX_ICON_ATLAS_BYTES || &bytes[0..4] != b"DLIA" {
        return false;
    }
    let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    if size == 0 || size > 256 || count < EXPECTED_ICON_COUNT {
        return false;
    }
    let Some(area) = size.checked_mul(size) else {
        return false;
    };
    let Some(expected_blob) = count.checked_mul(area) else {
        return false;
    };
    let Some(expected_total) = 8usize.checked_add(expected_blob) else {
        return false;
    };
    bytes.len() == expected_total
}

fn load_atlas_file(dir: &Path) -> Option<Vec<u8>> {
    let path = dir.join(ICON_ATLAS_FILE);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() as usize > MAX_ICON_ATLAS_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    validate_dlia(&bytes).then_some(bytes)
}

fn load_runtime_override() -> Option<Vec<u8>> {
    if let Some(dir) = std::env::var_os("DL_ICON_DIR") {
        if !dir.is_empty() {
            if let Some(bytes) = load_atlas_file(Path::new(&dir)) {
                return Some(bytes);
            }
        }
    }
    load_atlas_file(Path::new(SYSTEM_ICON_DIR))
}

pub struct IconAtlas {
    bytes: &'static [u8],
    pub size: usize,
    pub count: usize,
}

impl IconAtlas {
    pub fn bootstrap() -> Self {
        let bytes = BOOTSTRAP_OVERRIDE
            .get_or_init(load_runtime_override)
            .as_deref()
            .unwrap_or(BOOTSTRAP_64);
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        Self { bytes, size, count }
    }

    pub fn icon_bytes(&self, icon: BootstrapIcon) -> Option<&'static [u8]> {
        let idx = icon as usize;
        if idx >= self.count {
            return None;
        }
        let area = self.size.checked_mul(self.size)?;
        let start = 8usize.checked_add(idx.checked_mul(area)?)?;
        let end = start.checked_add(area)?;
        self.bytes.get(start..end)
    }

    #[inline]
    pub fn sample_alpha(&self, data: &[u8], fx: f32, fy: f32) -> f32 {
        let s = self.size;
        if s == 0 || fx < -0.5 || fy < -0.5 || fx > s as f32 - 0.5 || fy > s as f32 - 0.5 {
            return 0.0;
        }
        let sx = fx.clamp(0.0, (s - 1) as f32);
        let sy = fy.clamp(0.0, (s - 1) as f32);
        let x0 = sx.floor() as usize;
        let y0 = sy.floor() as usize;
        let x1 = (x0 + 1).min(s - 1);
        let y1 = (y0 + 1).min(s - 1);
        let tx = sx - x0 as f32;
        let ty = sy - y0 as f32;
        let p00 = data[y0 * s + x0] as f32;
        let p10 = data[y0 * s + x1] as f32;
        let p01 = data[y1 * s + x0] as f32;
        let p11 = data[y1 * s + x1] as f32;
        let top = p00 + (p10 - p00) * tx;
        let bot = p01 + (p11 - p01) * tx;
        (top + (bot - top) * ty) / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_38_bootstrap_icons() {
        assert!(validate_dlia(BOOTSTRAP_64));
        let atlas = IconAtlas::bootstrap();
        assert_eq!(&atlas.bytes[0..4], b"DLIA");
        assert_eq!(atlas.size, 64);
        assert_eq!(atlas.count, EXPECTED_ICON_COUNT);
        for raw in 0usize..EXPECTED_ICON_COUNT {
            // SAFETY: range verified against enum discriminants 0..38 (`#[repr(usize)]`).
            let icon: BootstrapIcon = unsafe { core::mem::transmute(raw) };
            let data = atlas.icon_bytes(icon).expect("icon slice");
            assert_eq!(data.len(), 64 * 64);
            assert!(data.iter().any(|&a| a > 200), "icon {raw} is blank");
        }
    }

    #[test]
    fn validates_runtime_dlia_override() {
        let dir = std::env::temp_dir().join(format!("dl_icon_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let p = dir.join(ICON_ATLAS_FILE);
        std::fs::write(&p, b"NOPE").unwrap();
        assert!(load_atlas_file(&dir).is_none());

        std::fs::write(&p, BOOTSTRAP_64).unwrap();
        assert_eq!(load_atlas_file(&dir).unwrap().len(), BOOTSTRAP_64.len());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
