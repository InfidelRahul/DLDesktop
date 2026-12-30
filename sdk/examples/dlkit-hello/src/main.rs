// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal third-party application built on DLKit's retained runtime & components.

use dl_kit::sdk::prelude::*;

struct HelloApp;

impl Application for HelloApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        let wid = ctx.create_window(WindowOptions {
            app_id: "org.example.dlkit-hello".into(),
            title: "DLKit Hello".into(),
            initial_size: Size::new(420, 260),
            ..WindowOptions::default()
        });
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(14).padding(InsetsPx::all(20)));
            let card = win.tree.insert(SurfaceComponent::card());
            let inner = win.tree.insert(StackComponent::column(12));
            let heading = win
                .tree
                .insert(LabelComponent::heading("Hello from DLKit", 18.0));
            let toggle = win
                .tree
                .insert(SwitchComponent::new("Enable Feature", true));
            let btn = win.tree.insert(
                ButtonComponent::primary("Action")
                    .icon(IconName::Check)
                    .command("demo.action"),
            );
            win.tree.add_child(inner, heading);
            win.tree.add_child(inner, toggle);
            win.tree.add_child(inner, btn);
            win.tree.add_child(card, inner);
            win.tree.add_child(root, card);
            win.set_root(root);
        }
    }
}

fn main() {
    let runtime = AppRuntime::new(
        HelloApp,
        AppConfig {
            app_id: "org.example.dlkit-hello".into(),
            name: "DLKit Hello".into(),
            version: "0.2.0".into(),
            restore_session: false,
        },
        Environment::default(),
        ServiceRegistry::unsupported().with_in_memory_clipboard(),
    );
    if let Err(err) = dl_kit::sdk::app::run_application(runtime, None) {
        eprintln!("dlkit-hello: {err}");
        std::process::exit(1);
    }
}
