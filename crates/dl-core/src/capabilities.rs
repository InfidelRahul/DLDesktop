//! Host capability registry.
//!
//! Shared desktop code queries capabilities rather than platform identity
//! (Android vs. Linux vs. distro), so unsupported features degrade gracefully.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphicsCapabilities {
    pub hardware_acceleration: bool,
    pub dmabuf_import: bool,
    pub explicit_sync: bool,
    pub blur_supported: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayCapabilities {
    pub rotation: bool,
    pub multiple_outputs: bool,
    pub refresh_rate_control: bool,
    pub safe_area_insets: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCapabilities {
    pub touch: bool,
    pub pointer: bool,
    pub keyboard: bool,
    pub stylus: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemCapabilities {
    pub audio: bool,
    pub networking: bool,
    pub battery: bool,
    pub notifications: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntegrationCapabilities {
    pub clipboard: bool,
    pub ime: bool,
    pub file_portal: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub graphics: GraphicsCapabilities,
    pub display: DisplayCapabilities,
    pub input: InputCapabilities,
    pub system: SystemCapabilities,
    pub integration: IntegrationCapabilities,
}

impl PlatformCapabilities {
    /// Conservative baseline for a software-rendered single-output host.
    pub const fn minimal() -> Self {
        Self {
            graphics: GraphicsCapabilities {
                hardware_acceleration: false,
                dmabuf_import: false,
                explicit_sync: false,
                blur_supported: false,
            },
            display: DisplayCapabilities {
                rotation: false,
                multiple_outputs: false,
                refresh_rate_control: false,
                safe_area_insets: false,
            },
            input: InputCapabilities {
                touch: false,
                pointer: true,
                keyboard: true,
                stylus: false,
            },
            system: SystemCapabilities {
                audio: false,
                networking: false,
                battery: false,
                notifications: false,
            },
            integration: IntegrationCapabilities {
                clipboard: false,
                ime: false,
                file_portal: false,
            },
        }
    }

    pub fn supports_translucent_blur(&self) -> bool {
        self.graphics.hardware_acceleration && self.graphics.blur_supported
    }
}
