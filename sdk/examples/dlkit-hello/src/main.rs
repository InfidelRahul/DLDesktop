// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal third-party Wayland application example built exclusively on `dl-kit`.

use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, Point, Rect, ThemeMode};
use dl_kit::{draw_button, draw_card, draw_switch, run_app, AppEvent, KitTheme, WaylandApp, WidgetState};
use dl_ui::{BootstrapIcon, Canvas, FontFace};

struct HelloApp {
    enabled: bool,
    btn_rect: Rect,
    scale: i32,
}

impl WaylandApp for HelloApp {
    fn app_id(&self) -> &str {
        "org.example.dlkit-hello"
    }

    fn title(&self) -> &str {
        "DLKit Example"
    }

    fn wants_hidpi(&self) -> bool {
        true
    }

    fn on_scale_changed(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4);
    }

    fn on_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::PointerDown { x, y, .. } | AppEvent::TouchDown { x, y, .. } => {
                if self.btn_rect.contains(Point { x, y }) {
                    self.enabled = !self.enabled;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn render(&mut self, canvas: &mut Canvas) {
        let s = self.scale.max(1);
        let sf = s as f32;
        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            s,
        );
        canvas.clear(theme.tokens.background);
        draw_card(canvas, Rect::new(20, 20, 340, 120), 12.0, &theme);
        canvas.draw_text_ttf(36 * s, 36 * s, "Hello from DLKit", theme.tokens.text_primary, FontFace::SansBold, 16.0 * sf, None);
        self.btn_rect = Rect::new(36, 76, 148, 44);
        draw_button(canvas, self.btn_rect, if self.enabled { "Active" } else { "Toggle" }, Some(BootstrapIcon::Check), self.enabled, WidgetState::default(), &theme);
        draw_switch(canvas, Rect::new(206, 86, 40, 22), self.enabled, &theme);
    }
}

fn main() {
    let mut app = HelloApp { enabled: true, btn_rect: Rect::new(0, 0, 0, 0), scale: 1 };
    if let Err(err) = run_app(&mut app, None) {
        eprintln!("dlkit-hello: {err}");
        std::process::exit(1);
    }
}
