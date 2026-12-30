// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal SDK-only example demonstrating the documented `dl_kit::sdk::prelude`
//! boundary with zero direct dependency on `dl-core`, `dl-design`, `dl-graphics`,
//! or `dl-ui`.

use std::cell::RefCell;
use std::rc::Rc;

use dl_kit::sdk::prelude::*;

struct CounterApp {
    count: Rc<RefCell<i32>>,
    label_node: Option<NodeId>,
    window_id: Option<WindowId>,
}

impl CounterApp {
    fn new() -> Self {
        Self {
            count: Rc::new(RefCell::new(0)),
            label_node: None,
            window_id: None,
        }
    }

    fn sync_label(&mut self, ctx: &mut AppContext) {
        let txt = format!("Count: {}", *self.count.borrow());
        if let (Some(wid), Some(nid)) = (self.window_id, self.label_node) {
            if let Some(win) = ctx.window_mut(wid) {
                win.tree
                    .update::<LabelComponent, _>(nid, DirtyFlags::PAINT, |lbl| {
                        lbl.text = txt;
                    });
                win.mark_dirty();
            }
        }
    }
}

impl Application for CounterApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        ctx.commands
            .register_descriptor(CommandDescriptor::new("counter.inc", "Increment"));
        let wid = ctx.create_window(WindowOptions {
            app_id: "org.example.dl-sdk-minimal".into(),
            title: "SDK Minimal".into(),
            initial_size: Size::new(360, 220),
            min_size: Size::new(240, 160),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(12).padding(InsetsPx::all(16)));
            let card = win.tree.insert(GlassCard::new().label("Counter card"));
            let body = win.tree.insert(StackComponent::column(10));
            let title = win
                .tree
                .insert(LabelComponent::heading("DLDesktop SDK", 18.0));
            let label = win.tree.insert(LabelComponent::new("Count: 0"));
            let btn = win.tree.insert(
                ButtonComponent::new("Increment")
                    .icon(IconName::Plus)
                    .variant(ButtonVariant::Primary)
                    .command("counter.inc"),
            );
            win.tree.set_children(body, vec![title, label, btn]);
            win.tree.set_children(card, vec![body]);
            win.tree.set_children(root, vec![card]);
            win.tree.set_root(root);
            self.label_node = Some(label);
        }
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, cmd: &CommandId) -> bool {
        if cmd.as_str() == "counter.inc" {
            *self.count.borrow_mut() += 1;
            self.sync_label(ctx);
            return true;
        }
        false
    }
}

fn main() {
    let mut harness = TestHarness::new(CounterApp::new(), Size::new(360, 220));
    let _ = harness.render();
    let wid = harness.runtime.ctx.active_window().expect("window");
    assert!(harness.runtime.app.on_command(
        &mut harness.runtime.ctx,
        wid,
        &CommandId::new("counter.inc")
    ));
    let dirty = harness.render();
    assert!(!dirty.is_empty());
    println!(
        "dl-sdk-minimal: count={} dirty_rects={}",
        *harness.runtime.app.count.borrow(),
        dirty.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_sdk_app_starts_handles_command_and_renders() {
        let mut h = TestHarness::new(CounterApp::new(), Size::new(360, 220));
        assert!(!h.render().is_empty());
        let wid = h.runtime.ctx.active_window().expect("active window");
        assert!(h
            .runtime
            .app
            .on_command(&mut h.runtime.ctx, wid, &CommandId::new("counter.inc")));
        assert_eq!(*h.runtime.app.count.borrow(), 1);
        let roles = h.runtime.ctx.window(wid).unwrap().tree.a11y_roles();
        assert!(roles.contains(&A11yRole::Button));
    }
}
