// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared menu bar, toolbar, shortcut, and command palette example.

use dl_kit::sdk::prelude::*;

struct CommandsApp;

impl Application for CommandsApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        ctx.commands.register(
            CommandDescriptor::new(std_commands::view_refresh(), "Refresh")
                .shortcut(Shortcut::ctrl(keycode::KEY_R, "R")),
            |_| println!("command executed: view.refresh"),
        );
        ctx.menu_bar = MenuBarModel::new()
            .add_menu(MenuModel::new("View").push(MenuNode::action(std_commands::view_refresh())));
        let wid = ctx.create_window(WindowOptions {
            title: "Commands Demo".into(),
            ..WindowOptions::default()
        });
        let entries = ctx.menu_bar.menus[0].resolve(&ctx.commands);
        let descriptors = ctx.commands.list();
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(12).padding(InsetsPx::all(16)));
            let bar = win.tree.insert(ToolbarComponent {
                actions: vec![ToolbarAction {
                    command: std_commands::view_refresh(),
                    label: "Refresh".into(),
                    icon: IconName::Refresh,
                }],
            });
            let menu = win.tree.insert(MenuViewComponent {
                entries,
                hovered_index: Some(0),
            });
            let palette = win.tree.insert(CommandPaletteComponent {
                query: "ref".into(),
                commands: descriptors,
                selected: 0,
            });
            for id in [bar, menu, palette] {
                win.tree.add_child(root, id);
            }
            win.set_root(root);
        }
    }
}

fn main() {
    let mut h = TestHarness::new(CommandsApp, Size::new(600, 480));
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_R,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        repeat: false,
    });
    h.render();
}
