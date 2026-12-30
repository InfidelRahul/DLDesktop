// SPDX-License-Identifier: MIT OR Apache-2.0
//! Custom `Component` implementation with measurement, painting, event handling, and semantics.

use std::any::Any;

use dl_core::{Rect, Size};
use dl_kit::a11y::{A11yNode, A11yRole};
use dl_kit::layout::InsetsPx;
use dl_kit::runtime::*;
use dl_ui::FontFace;

struct CounterTile {
    count: u32,
}

impl Component for CounterTile {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn focus_policy(&self) -> FocusPolicy { FocusPolicy::PointerAndKeyboard }

    fn measure(&mut self, constraints: LayoutConstraints, _: &[MeasureResult], env: &Environment) -> MeasureResult {
        let sz = constraints.clamp(220, env.min_hit_target().max(72));
        MeasureResult::new(sz.width, sz.height)
    }

    fn paint(&self, painter: &mut Painter<'_>, bounds: Rect, state: NodeInteraction, _: &Environment) {
        let theme = *painter.theme();
        let bg = if state.pressed { theme.resolved().colors.accent.primary } else { theme.control_bg() };
        painter.fill_rounded_rect(bounds, 14.0, bg, Some(theme.divider()));
        painter.draw_text_centered(bounds, &format!("Count: {}", self.count), theme.resolved().colors.text.primary, FontFace::SansBold, 16.0);
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if matches!(event, UiEvent::PointerUp { .. } | UiEvent::TouchUp { .. }) {
            self.count += 1;
            ctx.dirty.insert(DirtyFlags::PAINT | DirtyFlags::SEMANTICS);
            ctx.announce(format!("Count is {}", self.count), false);
            return EventOutcome::StopPropagation;
        }
        EventOutcome::Ignored
    }

    fn semantics(&self, id: NodeId, bounds: Rect, _: NodeInteraction) -> Option<A11yNode> {
        let mut n = A11yNode::new(id.raw(), A11yRole::Button, "Increment counter", bounds);
        n.value_text = Some(self.count.to_string());
        Some(n)
    }
}

struct CustomApp;

impl Application for CustomApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        let wid = ctx.create_window(WindowOptions { title: "Custom Component".into(), ..WindowOptions::default() });
        if let Some(win) = ctx.window_mut(wid) {
            let root = win.tree.insert(dl_kit::components::StackComponent::column(12).padding(InsetsPx::all(20)));
            let tile = win.tree.insert(CounterTile { count: 0 });
            win.tree.add_child(root, tile);
            win.set_root(root);
        }
    }
}

fn main() {
    let mut h = TestHarness::new(CustomApp, Size::new(320, 200));
    h.send(UiEvent::PointerUp { pos: dl_core::Point { x: 40, y: 40 }, button: PointerButton::Primary, kind: PointerKind::Mouse, modifiers: Modifiers::NONE });
    h.render();
}
