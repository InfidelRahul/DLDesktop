// SPDX-License-Identifier: MIT OR Apache-2.0
//! Multi-window DLKit application demonstrating independent window scenes.

use dl_core::Size;
use dl_kit::components::*;
use dl_kit::layout::InsetsPx;
use dl_kit::runtime::*;

struct MultiWindowApp;

impl Application for MultiWindowApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        for (title, key) in [("Workspace", "main"), ("Inspector", "inspector")] {
            let wid = ctx.create_window(WindowOptions {
                title: title.into(),
                restore_key: Some(key.into()),
                initial_size: Size::new(480, 320),
                ..WindowOptions::default()
            });
            if let Some(win) = ctx.window_mut(wid) {
                let root = win.tree.insert(StackComponent::column(12).padding(InsetsPx::all(18)));
                let label = win.tree.insert(LabelComponent::heading(title, 18.0));
                win.tree.add_child(root, label);
                win.set_root(root);
            }
        }
    }
}

fn main() {
    let mut h = TestHarness::new(MultiWindowApp, Size::new(480, 320));
    println!("open windows: {:?}", h.runtime.ctx.window_ids());
    h.render();
}
