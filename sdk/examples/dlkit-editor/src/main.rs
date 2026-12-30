// SPDX-License-Identifier: MIT OR Apache-2.0
//! Document controller + multiline editor with undo/redo history example.

use dl_kit::sdk::prelude::*;

struct NoteDoc {
    title: String,
    text: String,
    dirty: bool,
}

impl Document for NoteDoc {
    fn doc_type(&self) -> &str {
        "text/plain"
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn is_dirty(&self) -> bool {
        self.dirty
    }
    fn mark_saved(&mut self) {
        self.dirty = false;
    }
    fn serialize(&self) -> Result<Vec<u8>, String> {
        Ok(self.text.as_bytes().to_vec())
    }
    fn deserialize(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.text = String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?;
        Ok(())
    }
}

struct EditorApp;

impl Application for EditorApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        let wid = ctx.create_window(WindowOptions {
            title: "Document Editor".into(),
            ..WindowOptions::default()
        });
        ctx.documents.create(
            Box::new(NoteDoc {
                title: "Untitled.txt".into(),
                text: "fn main() {}\n".into(),
                dirty: true,
            }),
            Some(wid),
        );
        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(10).padding(InsetsPx::all(16)));
            let editor = win.tree.insert(TextAreaComponent::new(
                "fn main() {}\n// Edit with Ctrl+Z / Ctrl+Y",
                true,
            ));
            win.tree.add_child(root, editor);
            win.set_root(root);
        }
    }
}

fn main() {
    let mut h = TestHarness::new(EditorApp, Size::new(640, 420));
    let doc_id = h.runtime.ctx.documents.active().unwrap();
    println!(
        "autosave snapshots: {}",
        h.runtime.ctx.documents.autosave_dirty().len()
    );
    let _ = h
        .runtime
        .ctx
        .documents
        .save_bytes(doc_id, Some("file:///untitled.txt".into()));
    h.render();
}
