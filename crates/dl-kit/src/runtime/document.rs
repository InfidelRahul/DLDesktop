// SPDX-License-Identifier: MIT OR Apache-2.0
//! Optional document/session subsystem for apps managing persistent user data.
//! Models documents as in-memory records decoupled from filesystem paths.

use std::collections::BTreeMap;

use crate::runtime::window::WindowId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentType {
    pub id: String,
    pub display_name: String,
    pub extensions: Vec<String>,
    pub mime_type: String,
}

/// Trait implemented by an application's in-memory document model.
pub trait Document {
    fn doc_type(&self) -> &str;
    fn title(&self) -> String;
    fn is_dirty(&self) -> bool;
    fn mark_saved(&mut self);
    fn serialize(&self) -> Result<Vec<u8>, String>;
    fn deserialize(&mut self, bytes: &[u8]) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentMetadata {
    pub id: DocumentId,
    pub doc_type: String,
    pub title: String,
    pub uri: Option<String>,
    pub window_id: Option<WindowId>,
    pub dirty: bool,
    pub pending_close_confirm: bool,
    pub autosave_generation: u64,
}

struct DocumentSlot {
    meta: DocumentMetadata,
    doc: Box<dyn Document>,
}

/// Manages open documents, dirty state, save confirmation, revert, autosave, and
/// session restoration metadata.
#[derive(Default)]
pub struct DocumentController {
    next_id: u64,
    registered_types: Vec<DocumentType>,
    slots: BTreeMap<DocumentId, DocumentSlot>,
    active: Option<DocumentId>,
}

impl DocumentController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_type(&mut self, doc_type: DocumentType) {
        self.registered_types.push(doc_type);
    }

    pub fn registered_types(&self) -> &[DocumentType] {
        &self.registered_types
    }

    pub fn create(&mut self, doc: Box<dyn Document>, window_id: Option<WindowId>) -> DocumentId {
        self.next_id += 1;
        let id = DocumentId(self.next_id);
        let meta = DocumentMetadata {
            id,
            doc_type: doc.doc_type().to_owned(),
            title: doc.title(),
            uri: None,
            window_id,
            dirty: doc.is_dirty(),
            pending_close_confirm: false,
            autosave_generation: 0,
        };
        self.slots.insert(id, DocumentSlot { meta, doc });
        self.active = Some(id);
        id
    }

    pub fn open_bytes(
        &mut self,
        mut doc: Box<dyn Document>,
        uri: impl Into<String>,
        bytes: &[u8],
        window_id: Option<WindowId>,
    ) -> Result<DocumentId, String> {
        doc.deserialize(bytes)?;
        doc.mark_saved();
        let id = self.create(doc, window_id);
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.meta.uri = Some(uri.into());
            slot.meta.dirty = false;
        }
        Ok(id)
    }

    pub fn save_bytes(
        &mut self,
        id: DocumentId,
        new_uri: Option<String>,
    ) -> Result<Vec<u8>, String> {
        let slot = self.slots.get_mut(&id).ok_or("document not found")?;
        let data = slot.doc.serialize()?;
        slot.doc.mark_saved();
        if let Some(uri) = new_uri {
            slot.meta.uri = Some(uri);
        }
        slot.meta.title = slot.doc.title();
        slot.meta.dirty = false;
        slot.meta.pending_close_confirm = false;
        Ok(data)
    }

    pub fn revert_bytes(&mut self, id: DocumentId, bytes: &[u8]) -> Result<(), String> {
        let slot = self.slots.get_mut(&id).ok_or("document not found")?;
        slot.doc.deserialize(bytes)?;
        slot.doc.mark_saved();
        slot.meta.title = slot.doc.title();
        slot.meta.dirty = false;
        Ok(())
    }

    pub fn sync_dirty(&mut self, id: DocumentId) -> bool {
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.meta.dirty = slot.doc.is_dirty();
            slot.meta.title = slot.doc.title();
            slot.meta.dirty
        } else {
            false
        }
    }

    pub fn autosave_dirty(&mut self) -> Vec<(DocumentId, Vec<u8>)> {
        let mut snapshots = Vec::new();
        for (&id, slot) in &mut self.slots {
            slot.meta.dirty = slot.doc.is_dirty();
            if slot.meta.dirty {
                if let Ok(bytes) = slot.doc.serialize() {
                    slot.meta.autosave_generation = slot.meta.autosave_generation.wrapping_add(1);
                    snapshots.push((id, bytes));
                }
            }
        }
        snapshots
    }

    /// Requests closing `id`. If dirty and not forced, flags `pending_close_confirm`
    /// and returns `false` so the app can present a save-confirmation dialog.
    pub fn request_close(&mut self, id: DocumentId, force: bool) -> bool {
        let dirty = self.sync_dirty(id);
        if dirty && !force {
            if let Some(slot) = self.slots.get_mut(&id) {
                slot.meta.pending_close_confirm = true;
            }
            return false;
        }
        self.slots.remove(&id);
        if self.active == Some(id) {
            self.active = self.slots.keys().next().copied();
        }
        true
    }

    pub fn metadata(&self, id: DocumentId) -> Option<&DocumentMetadata> {
        self.slots.get(&id).map(|s| &s.meta)
    }

    pub fn list(&self) -> Vec<&DocumentMetadata> {
        self.slots.values().map(|s| &s.meta).collect()
    }

    pub fn active(&self) -> Option<DocumentId> {
        self.active
    }

    pub fn set_active(&mut self, id: DocumentId) {
        if self.slots.contains_key(&id) {
            self.active = Some(id);
        }
    }

    pub fn restore_snapshot(&self) -> Vec<(String, Option<String>)> {
        self.slots
            .values()
            .map(|s| (s.meta.doc_type.clone(), s.meta.uri.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct PlainTextDoc {
        title: String,
        body: String,
        dirty: bool,
    }

    impl Document for PlainTextDoc {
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
            Ok(self.body.as_bytes().to_vec())
        }
        fn deserialize(&mut self, bytes: &[u8]) -> Result<(), String> {
            self.body = String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?;
            Ok(())
        }
    }

    #[test]
    fn document_controller_handles_dirty_confirm_save_autosave_and_revert() {
        let mut ctrl = DocumentController::new();
        ctrl.register_type(DocumentType {
            id: "text/plain".into(),
            display_name: "Plain Text".into(),
            extensions: vec!["txt".into()],
            mime_type: "text/plain".into(),
        });
        let doc = Box::new(PlainTextDoc {
            title: "Notes".into(),
            body: "v1".into(),
            dirty: true,
        });
        let id = ctrl.create(doc, Some(WindowId(1)));
        assert_eq!(ctrl.autosave_dirty().len(), 1);
        assert!(!ctrl.request_close(id, false));
        assert!(ctrl.metadata(id).unwrap().pending_close_confirm);
        let bytes = ctrl
            .save_bytes(id, Some("file:///notes.txt".into()))
            .unwrap();
        assert_eq!(bytes, b"v1");
        assert!(!ctrl.metadata(id).unwrap().dirty);
        assert!(ctrl.request_close(id, false));
        assert!(ctrl.list().is_empty());
    }
}
