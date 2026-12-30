// SPDX-License-Identifier: MIT OR Apache-2.0
//! Form example with validation, password field, checkbox, select, and submit button.

use dl_kit::sdk::prelude::*;

struct FormApp;

impl Application for FormApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        let wid = ctx.create_window(WindowOptions {
            title: "Account Form".into(),
            ..WindowOptions::default()
        });
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(12).padding(InsetsPx::all(20)));
            let mut email = TextFieldComponent::new("Email address");
            email.validation = ValidationState::Warning("Enter a valid address".into());
            let email_id = win.tree.insert(email);
            let pw_id = win.tree.insert(TextFieldComponent::password("Password"));
            let role_id = win.tree.insert(SelectComponent::new(
                "Role",
                vec!["User".into(), "Developer".into()],
                0,
            ));
            let terms_id = win.tree.insert(CheckboxComponent::new(
                "Accept terms",
                CheckState::Unchecked,
            ));
            let submit = win
                .tree
                .insert(ButtonComponent::primary("Create Account").command("form.submit"));
            for id in [email_id, pw_id, role_id, terms_id, submit] {
                win.tree.add_child(root, id);
            }
            win.set_root(root);
        }
    }
}

fn main() {
    let mut h = TestHarness::new(FormApp, Size::new(520, 420));
    h.render();
    println!(
        "form a11y nodes: {}",
        h.runtime
            .ctx
            .window(h.runtime.ctx.active_window().unwrap())
            .unwrap()
            .tree
            .last_a11y_tree
            .nodes
            .len()
    );
}
