// SPDX-License-Identifier: MIT OR Apache-2.0
//! Touch-first responsive DLKit example with >=48px targets, accordion, slider, and tabs.

use dl_kit::sdk::prelude::*;

struct TouchApp;

impl Application for TouchApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        let wid = ctx.create_window(WindowOptions {
            title: "Touch Demo".into(),
            initial_size: Size::new(412, 800),
            ..WindowOptions::default()
        });
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(12).padding(InsetsPx::all(16)));
            let tabs = win.tree.insert(TabBarComponent::new(
                vec!["Overview".into(), "Audio".into()],
                0,
            ));
            let slider = win.tree.insert(SliderComponent::new("Brightness", 0.72));
            let acc = win.tree.insert(AccordionComponent::new("Advanced", true));
            let detail = win.tree.insert(LabelComponent::muted(
                "Touch targets adapt automatically to >=48px",
            ));
            win.tree.add_child(acc, detail);
            for id in [tabs, slider, acc] {
                win.tree.add_child(root, id);
            }
            win.set_root(root);
        }
    }
}

fn main() {
    let mut h = TestHarness::new(TouchApp, Size::new(412, 800));
    h.render();
    let wid = h.runtime.ctx.active_window().unwrap();
    println!(
        "responsive class: {:?}",
        h.runtime
            .ctx
            .window(wid)
            .unwrap()
            .tree
            .environment()
            .responsive
    );
}
