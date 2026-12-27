//! Pre-baked supersampled 64x64 anti-aliased Bootstrap Icons 1.11.3 (MIT) alpha atlas.
//!
//! Zero runtime SVG/Cairo dependency; baked reproducibly via `scripts/bake-icons.py`.
//! Binary format `"DLIA"` (little-endian):
//!   - header (8 bytes): magic("DLIA"), size(u16), count(u16)
//!   - blob: count * size * size grayscale alpha bytes (1 byte per pixel)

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

pub struct IconAtlas {
    bytes: &'static [u8],
    pub size: usize,
    pub count: usize,
}

impl IconAtlas {
    pub fn bootstrap() -> Self {
        let size = u16::from_le_bytes([BOOTSTRAP_64[4], BOOTSTRAP_64[5]]) as usize;
        let count = u16::from_le_bytes([BOOTSTRAP_64[6], BOOTSTRAP_64[7]]) as usize;
        Self {
            bytes: BOOTSTRAP_64,
            size,
            count,
        }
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
        let atlas = IconAtlas::bootstrap();
        assert_eq!(&atlas.bytes[0..4], b"DLIA");
        assert_eq!(atlas.size, 64);
        assert_eq!(atlas.count, 38);
        for raw in 0usize..38 {
            // SAFETY: range verified against enum discriminants 0..38 (`#[repr(usize)]`).
            let icon: BootstrapIcon = unsafe { core::mem::transmute(raw) };
            let data = atlas.icon_bytes(icon).expect("icon slice");
            assert_eq!(data.len(), 64 * 64);
            assert!(data.iter().any(|&a| a > 200), "icon {raw} is blank");
        }
    }
}
