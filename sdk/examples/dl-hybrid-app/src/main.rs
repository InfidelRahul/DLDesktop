// SPDX-License-Identifier: MIT OR Apache-2.0
//! Hybrid application example combining declarative `dl_kit::declarative::View`
//! composition with a custom imperative `dl_kit::runtime::Component`.

use std::any::Any;

use dl_core::{ColorRgba, Rect, Size};
use dl_kit::declarative::{card, heading, text, v_stack, EnvironmentValues, HybridView, View, ViewContext, ViewHost};
use dl_kit::runtime::{
    Component, ComponentTree, Environment, LayoutConstraints, MeasureResult, NodeInteraction,
    Painter, State, UiNode,
};

struct CustomSpectrumBar {
    level: f32,
}

impl Component for CustomSpectrumBar {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn measure(&mut self, c: LayoutConstraints, _: &[MeasureResult], _: &Environment) -> MeasureResult {
        MeasureResult::new(c.max_w.min(320), 28)
    }
    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, _: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        painter.fill_rounded_rect(bounds, 8.0, theme.control_bg(), Some(theme.divider()));
        let fill_w = (bounds.width as f32 * self.level.clamp(0.0, 1.0)) as u32;
        painter.fill_rounded_rect(
            Rect::new(bounds.x, bounds.y, fill_w, bounds.height),
            8.0,
            ColorRgba::rgb(10, 132, 255),
            None,
        );
    }
}

struct HybridDashboard {
    level: State<f32>,
}

impl View for HybridDashboard {
    fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
        let lvl = self.level.get();
        card(vec![v_stack(
            8,
            vec![
                heading("Hybrid DLDesktop View", 18.0).key("h"),
                text(format!("Signal level: {}%", (lvl * 100.0).round() as u32)).key("lbl"),
                HybridView(move || CustomSpectrumBar { level: lvl }).build(_ctx).key("meter"),
            ],
        )])
        .key("card")
    }
}

fn main() {
    let mut tree = ComponentTree::new(Environment::default());
    let mut host = ViewHost::new(HybridDashboard { level: State::new(0.65) }, EnvironmentValues::default());
    host.mount(&mut tree).expect("mount hybrid dashboard");
    tree.layout(Size::new(480, 240));
    println!("dl-hybrid-app: nodes={} a11y={}", tree.node_count(), tree.last_a11y_tree.nodes.len());
}
