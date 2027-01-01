// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comprehensive unit, integration, `TestHarness` E2E, accessibility, and
//! env-gated real-canvas visual snapshot tests for `dl-edit`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use dl_kit::sdk::editor::*;
use dl_kit::sdk::prelude::*;

use crate::prefs::{
    load_prefs, save_prefs, EditorFontFamily, EditorPrefs, IndentMode, PreviewMode,
};
use crate::state::*;
use crate::DlEditApp;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("dl_edit_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn isolated_state(dir: &Path) -> EditorSharedState {
    let prefs_path = dir.join("dl-edit.toml");
    let recent_path = dir.join("recent.txt");
    let recovery_dir = dir.join("recovery");
    let doc_state_path = dir.join("docstate.v1");
    let doc_state = crate::doc_state::DocumentStateStore::load(&doc_state_path);
    EditorSharedState {
        prefs_path,
        recent_path,
        recovery_dir,
        doc_state,
        doc_state_path,
        ..EditorSharedState::default()
    }
}

#[test]
fn prefs_persist_atomically_across_all_fields() {
    let dir = temp_dir("prefs");
    let path = dir.join("dl-edit.toml");
    let prefs = EditorPrefs {
        font_family: EditorFontFamily::DlSans,
        font_px: 16.5,
        line_spacing: 1.8,
        word_wrap: false,
        show_line_numbers: false,
        tab_width: 2,
        indent_mode: IndentMode::Tabs,
        default_encoding: TextEncoding::Utf16Le,
        default_line_ending: LineEnding::CrLf,
        syntax_highlighting: false,
        default_preview_mode: PreviewMode::Split,
        autosave_enabled: false,
    };
    save_prefs(&path, &prefs).unwrap();
    let loaded = load_prefs(&path);
    assert_eq!(loaded, prefs);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn buffer_unicode_grapheme_encoding_crlf_undo_redo_and_save_reopen() {
    let dir = temp_dir("roundtrip");
    let md_path = dir.join("sample.rs");
    let content = "pub fn greet() -> &'static str {\r\n    \"नमस्ते مرحبا 你好 🚀\"\r\n}\r\n";
    fs::write(&md_path, content).unwrap();

    let mut st = isolated_state(&dir);
    st.open_path(md_path.clone()).unwrap();
    assert_eq!(st.current().language, SyntaxLanguage::Rust);
    assert_eq!(st.current().buffer.line_ending, LineEnding::CrLf);

    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(1024, 680));
    let wid = h.runtime.ctx.active_window().unwrap();

    // Verify Unicode grapheme cursor stepping and backspace.
    {
        let mut s = h.runtime.app.shared.borrow_mut();
        s.current_mut().move_doc_end(false);
        s.current_mut().insert_text("क\u{093F}");
        let after = s.current().cursor_byte;
        s.current_mut().backspace();
        assert!(s.current().cursor_byte < after);
        assert_eq!(
            s.current().buffer.to_string_raw(),
            "pub fn greet() -> &'static str {\n    \"नमस्ते مرحبا 你好 🚀\"\n}\n"
        );
    }

    // Undo / redo via commands.
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_UNDO)));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_UNDO)));
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_REDO)));

    // UTF-16 LE encode / save / reopen round-trip.
    let u16_path = dir.join("utf16.txt");
    let mut tab = EditorTab::untitled(9, &EditorPrefs::default());
    tab.buffer.encoding = TextEncoding::Utf16Le;
    tab.buffer.line_ending = LineEnding::CrLf;
    tab.insert_text("hello नमस्ते\nworld");
    tab.save_to(&u16_path).unwrap();
    let reopened = EditorTab::from_file(10, u16_path).unwrap();
    assert_eq!(reopened.buffer.encoding, TextEncoding::Utf16Le);
    assert_eq!(reopened.buffer.line_ending, LineEnding::CrLf);
    assert_eq!(reopened.buffer.to_string_raw(), "hello नमस्ते\nworld");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn find_prev_next_replace_single_replace_all_and_case_sensitivity() {
    let dir = temp_dir("find");
    let mut st = isolated_state(&dir);
    st.current_mut().insert_text("Alpha beta alpha ALPHA beta");
    st.find_query = "alpha".into();
    st.replace_query = "omega".into();
    st.find_case_sensitive = false;

    assert!(st.find_next());
    assert_eq!(st.find_match_label, "1/3");
    assert_eq!(st.current().selected_text().as_deref(), Some("Alpha"));

    assert!(st.find_next());
    assert_eq!(st.find_match_label, "2/3");
    assert_eq!(st.current().selected_text().as_deref(), Some("alpha"));

    assert!(st.find_prev());
    assert_eq!(st.find_match_label, "1/3");

    assert!(st.replace_current());
    assert_eq!(
        st.current().buffer.to_string_raw(),
        "omega beta alpha ALPHA beta"
    );

    st.find_case_sensitive = true;
    assert_eq!(st.replace_all(), 1);
    assert_eq!(
        st.current().buffer.to_string_raw(),
        "omega beta omega ALPHA beta"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tabs_save_all_close_others_close_all_and_unsaved_confirm() {
    let dir = temp_dir("tabs");
    let p1 = dir.join("a.txt");
    let p2 = dir.join("b.txt");
    fs::write(&p1, "one").unwrap();
    fs::write(&p2, "two").unwrap();

    let mut st = isolated_state(&dir);
    st.open_path(p1.clone()).unwrap();
    st.open_path(p2.clone()).unwrap();
    assert_eq!(st.tabs.len(), 2);

    st.tabs[0].insert_text("!");
    st.tabs[1].insert_text("?");
    let (saved, untitled) = st.save_all();
    assert_eq!((saved, untitled), (2, 0));
    assert_eq!(fs::read_to_string(&p1).unwrap(), "!one");
    assert_eq!(fs::read_to_string(&p2).unwrap(), "?two");

    st.new_tab();
    st.current_mut().insert_text("dirty draft");
    st.request_close_tab(2);
    assert_eq!(st.confirm_action, Some(ConfirmAction::Tab(2)));
    st.confirm_action = None;

    st.request_close_others(0);
    assert_eq!(st.confirm_action, Some(ConfirmAction::Others(0)));
    st.force_close_others(0);
    assert_eq!(st.tabs.len(), 1);
    assert_eq!(st.tabs[0].path.as_ref(), Some(&p1));

    st.new_tab();
    st.force_close_all();
    assert_eq!(st.tabs.len(), 1);
    assert!(st.tabs[0].path.is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_conflict_reload_overwrite_and_corrupt_recovery_quarantine() {
    let dir = temp_dir("conflict");
    let path = dir.join("doc.md");
    fs::write(&path, "v1").unwrap();

    let mut st = isolated_state(&dir);
    st.open_path(path.clone()).unwrap();
    let old_mtime = st.current().disk_mtime;
    // Rewrite file with guaranteed different content & bumped timestamp where supported.
    std::thread::sleep(std::time::Duration::from_millis(25));
    fs::write(&path, "v2 external").unwrap();
    let _ = old_mtime;
    st.current_mut().external_conflict = true;

    st.current_mut().reload_from_disk().unwrap();
    assert_eq!(st.current().buffer.to_string_raw(), "v2 external");
    assert!(!st.current().external_conflict);

    st.current_mut().insert_text(" local");
    st.current_mut().external_conflict = true;
    st.current_mut().overwrite_to_disk().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), " localv2 external");
    assert!(!st.current().external_conflict);

    // Recovery drafts: valid checksummed draft + corrupt draft quarantined safely.
    write_recovery_snapshot_with_path(
        &st.recovery_dir,
        "good_1",
        Some(&path),
        "saved draft नमस्ते".as_bytes(),
    )
    .unwrap();
    fs::write(
        st.recovery_dir.join("corrupt_1.recovery"),
        b"DLRCV01\n0000000000000000\n0\n\nbroken",
    )
    .unwrap();

    let mut fresh = isolated_state(&dir);
    assert_eq!(fresh.restore_recovery_drafts(), 1);
    assert_eq!(fresh.current().buffer.to_string_raw(), "saved draft नमस्ते");
    assert!(fresh.status.contains("quarantined 1"));
    assert!(fresh
        .recovery_dir
        .join("corrupt_1.recovery.corrupt")
        .exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn shortcuts_dispatch_through_app_runtime_and_dnd_opens_files() {
    let dir = temp_dir("shortcuts");
    let drop_file = dir.join("dropped.py");
    fs::write(&drop_file, "def hi():\n    return 42\n").unwrap();

    let mut h = TestHarness::new(
        DlEditApp::with_state(isolated_state(&dir)),
        Size::new(1024, 680),
    );
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    };

    // Ctrl+N creates a new tab through AppRuntime::dispatch_event (verifies T2.1 fix!).
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_N,
        text: None,
        modifiers: ctrl,
        repeat: false,
    });
    assert_eq!(h.runtime.app.shared.borrow().tabs.len(), 2);

    // Ctrl+F opens find bar; Ctrl+H reveals replace; Esc dismisses both.
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_F,
        text: None,
        modifiers: ctrl,
        repeat: false,
    });
    assert!(h.runtime.app.shared.borrow().show_find);
    assert!(!h.runtime.app.shared.borrow().show_replace);

    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_H,
        text: None,
        modifiers: ctrl,
        repeat: false,
    });
    assert!(h.runtime.app.shared.borrow().show_replace);

    h.send(UiEvent::KeyDown {
        keycode: keycode::ESC,
        text: None,
        modifiers: Modifiers::NONE,
        repeat: false,
    });
    assert!(!h.runtime.app.shared.borrow().show_find);

    // Ctrl+= / Ctrl+- / Ctrl+0 adjust font zoom and persist.
    let base_px = h.runtime.app.shared.borrow().prefs.font_px;
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_EQUAL,
        text: None,
        modifiers: ctrl,
        repeat: false,
    });
    assert_eq!(h.runtime.app.shared.borrow().prefs.font_px, base_px + 1.0);
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_MINUS,
        text: None,
        modifiers: ctrl,
        repeat: false,
    });
    assert_eq!(h.runtime.app.shared.borrow().prefs.font_px, base_px);

    // Ctrl+Shift+N opens another tab.
    h.send(UiEvent::KeyDown {
        keycode: keycode::KEY_N,
        text: None,
        modifiers: ctrl_shift,
        repeat: false,
    });
    assert_eq!(h.runtime.app.shared.borrow().tabs.len(), 3);

    // Drag-and-drop file:// URI opens the dropped Python file.
    let uri = format!("file://{}\r\n", drop_file.to_string_lossy());
    let paths = parse_dropped_paths(&uri);
    assert_eq!(paths, vec![drop_file.clone()]);
    assert_eq!(
        h.runtime.app.shared.borrow_mut().open_dropped_payload(&uri),
        1
    );
    assert_eq!(
        h.runtime.app.shared.borrow().current().language,
        SyntaxLanguage::Python
    );

    // Accessibility tree contains editor, toolbar, tab list, and status roles.
    let wid = h.runtime.ctx.active_window().unwrap();
    let _ = h.render();
    let roles: Vec<A11yRole> = h
        .runtime
        .ctx
        .window(wid)
        .unwrap()
        .tree
        .last_a11y_tree
        .nodes
        .iter()
        .map(|n| n.role)
        .collect();
    assert!(roles.contains(&A11yRole::Toolbar));
    assert!(roles.contains(&A11yRole::TabList));
    assert!(roles.contains(&A11yRole::TextArea));
    assert!(roles.contains(&A11yRole::Status));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn markdown_preview_tables_emphasis_and_render_snapshots() {
    let dir = temp_dir("visual");
    let md_path = dir.join("release-notes.md");
    let rs_path = dir.join("main.rs");
    let md = "# DLDesktop Release Notes\n\n\
              Welcome to **DL-Edit**, featuring *crisp* typography, `PieceTableBuffer`, and [SDK Docs](https://example.org).\n\n\
              - [x] Inline 18-language syntax highlighting\n\
              - [x] Crash-safe checksummed recovery\n\
              - [ ] Hardware touch walkthrough pending\n\n\
              1. Atomic save via temp file and fsync\n\
              2. Live Markdown tables and code blocks\n\n\
              > Clean-room original DLDesign architecture.\n\n\
              | Module | Status | Tests |\n\
              | --- | --- | --- |\n\
              | buffer | Ready | 4 |\n\
              | highlight | Ready | 18 langs |\n\
              | markdown | Ready | Tables |\n\n\
              ```rust\n\
              pub fn render_frame(width: u32) -> bool {\n\
                  let ready = width >= 340; // portrait safe\n\
                  ready\n\
              }\n\
              ```\n";
    let mut rs = String::from("// Sample Rust module for DL-Edit syntax highlighting\npub struct Document {\n    pub title: String,\n    pub lines: usize,\n}\n\nimpl Document {\n    pub fn is_empty(&self) -> bool {\n        self.lines == 0\n    }\n}\n\n");
    for i in 1..=60 {
        rs.push_str(&format!("pub const ITEM_{i:02}: i32 = {i}; // entry {i}\n"));
    }
    fs::write(&md_path, md).unwrap();
    fs::write(&rs_path, &rs).unwrap();

    let blocks = parse_markdown(md);
    assert!(blocks
        .iter()
        .any(|b| matches!(b, MarkdownBlock::Table { .. })));
    assert!(blocks
        .iter()
        .any(|b| matches!(b, MarkdownBlock::TaskItem { checked: true, .. })));

    let mut st = isolated_state(&dir);
    st.open_path(md_path.clone()).unwrap();
    st.open_path(rs_path.clone()).unwrap();
    st.active = 0;
    st.preview_mode = PreviewMode::Split;
    st.status = "Ready".into();

    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(1280, 720));
    let wid = h.runtime.ctx.active_window().unwrap();

    let render_dir = env::var_os("DL_EDIT_RENDER_DIR").map(PathBuf::from);
    let maybe_save = |h: &mut TestHarness<DlEditApp>, name: &str| {
        let _ = h.render();
        if let Some(ref out_dir) = render_dir {
            let w = h.canvas.width();
            let hh = h.canvas.height();
            write_argb_png(&out_dir.join(name), w, hh, h.canvas.as_bytes()).unwrap();
        }
    };

    // 1. Dark Landscape Split Markdown Preview + Multi-tab
    h.runtime.ctx.set_theme(ThemeMode::Dark, AccentColor::Blue);
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-dark-split-landscape.png");
    // Regression guard: ensure toolbar, tab strip, editor, and status never collapse.
    {
        let tree = &h.runtime.ctx.window(wid).unwrap().tree;
        let nodes = &tree.last_a11y_tree.nodes;
        let tb = nodes.iter().find(|n| n.role == A11yRole::Toolbar).unwrap();
        let tl = nodes.iter().find(|n| n.role == A11yRole::TabList).unwrap();
        let ed = nodes.iter().find(|n| n.role == A11yRole::TextArea).unwrap();
        let sb = nodes.iter().find(|n| n.role == A11yRole::Status).unwrap();
        assert!(tb.bounds.height >= 36, "toolbar collapsed: {:?}", tb.bounds);
        assert!(tl.bounds.height >= 32, "tabs collapsed: {:?}", tl.bounds);
        assert!(ed.bounds.height >= 400, "editor collapsed: {:?}", ed.bounds);
        assert!(sb.bounds.height >= 24, "status collapsed: {:?}", sb.bounds);
    }

    // 2. Light Landscape Split Markdown Preview
    h.runtime.ctx.set_theme(ThemeMode::Light, AccentColor::Blue);
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-light-split-landscape.png");

    // 3. Dark Landscape Rust Code + Find & Replace + Selection + Scrollbar
    h.runtime.ctx.set_theme(ThemeMode::Dark, AccentColor::Blue);
    {
        let mut s = h.runtime.app.shared.borrow_mut();
        s.active = 1;
        s.preview_mode = PreviewMode::EditorOnly;
        s.show_find = true;
        s.show_replace = true;
        s.find_query = "ITEM_".into();
        s.replace_query = "ROW_".into();
        s.find_next();
        s.current_mut().scroll_line = 8;
    }
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-dark-rust-find-scroll.png");
    {
        let tree = &h.runtime.ctx.window(wid).unwrap().tree;
        let find_node = tree
            .last_a11y_tree
            .nodes
            .iter()
            .find(|n| n.label == "Find and Replace Controls")
            .unwrap();
        assert!(
            find_node.bounds.height >= 28,
            "find bar collapsed: {:?}",
            find_node.bounds
        );
    }

    // 4. Preferences Overlay (Dark)
    {
        let mut s = h.runtime.app.shared.borrow_mut();
        s.show_find = false;
        s.show_prefs = true;
    }
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-dark-prefs.png");

    // 5. Confirm Unsaved Dialog + Context Menu (Light)
    h.runtime.ctx.set_theme(ThemeMode::Light, AccentColor::Blue);
    {
        let mut s = h.runtime.app.shared.borrow_mut();
        s.show_prefs = false;
        s.confirm_action = Some(ConfirmAction::Tab(1));
    }
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-light-confirm.png");

    // 6. Conflict Banner + Context Menu
    {
        let mut s = h.runtime.app.shared.borrow_mut();
        s.confirm_action = None;
        s.current_mut().external_conflict = true;
        s.context_menu = Some((ContextMenuKind::Editor, Point { x: 260, y: 200 }));
    }
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    maybe_save(&mut h, "dl-edit-light-conflict-menu.png");
    {
        let tree = &h.runtime.ctx.window(wid).unwrap().tree;
        let alert = tree
            .last_a11y_tree
            .nodes
            .iter()
            .find(|n| n.role == A11yRole::Alert)
            .unwrap();
        assert!(
            alert.bounds.height >= 32,
            "conflict banner collapsed: {:?}",
            alert.bounds
        );
    }

    // 7. Portrait (412x860) Dark with Split Preview
    {
        let mut pst = isolated_state(&dir);
        pst.open_path(md_path.clone()).unwrap();
        pst.preview_mode = PreviewMode::Split;
        pst.status = "Portrait".into();
        let mut hp = TestHarness::new(DlEditApp::with_state(pst), Size::new(412, 860));
        hp.runtime.ctx.set_theme(ThemeMode::Dark, AccentColor::Blue);
        hp.runtime.app.sync_ui(&mut hp.runtime.ctx);
        maybe_save(&mut hp, "dl-edit-dark-portrait-split.png");
    }

    // 8. Narrow (360x640) Light with Recent Documents overlay
    {
        let mut nst = isolated_state(&dir);
        nst.open_path(md_path.clone()).unwrap();
        nst.open_path(rs_path.clone()).unwrap();
        nst.show_recent = true;
        nst.status = "Narrow".into();
        let mut hn = TestHarness::new(DlEditApp::with_state(nst), Size::new(360, 640));
        hn.runtime
            .ctx
            .set_theme(ThemeMode::Light, AccentColor::Blue);
        hn.runtime.app.sync_ui(&mut hn.runtime.ctx);
        maybe_save(&mut hn, "dl-edit-light-narrow-recent.png");
    }

    let _ = wid;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_only_whole_word_goto_stdin_and_scroll_state_preservation() {
    let dir = temp_dir("state_preserve");
    let doc_a = dir.join("alpha.md");
    let doc_b = dir.join("beta.rs");
    let mut big_md = String::from("# Big Doc\n\n");
    for i in 1..=200 {
        big_md.push_str(&format!("Line {i:03}: foo foobar Foo bar_foo\n"));
    }
    fs::write(&doc_a, &big_md).unwrap();
    fs::write(&doc_b, "fn main() {\n    let x = 1;\n}\n").unwrap();

    // 1. Whole-word search, read-only guards, stdin, and 1-indexed goto_line_col.
    let mut st = isolated_state(&dir);
    st.open_path_opts(doc_a.clone(), None, false, Some(50), Some(11))
        .unwrap();
    let cbyte = st.current().cursor_byte;
    let (ln, col) = st.current_mut().buffer.byte_to_line_col(cbyte);
    assert_eq!((ln + 1, col + 1), (50, 11));

    st.find_query = "foo".into();
    st.find_case_sensitive = false;
    st.find_whole_word = true;
    st.update_find_stats();
    assert!(
        st.find_match_label.ends_with("/400"),
        "got {}",
        st.find_match_label
    );

    st.current_mut().read_only = true;
    let before = st.current().buffer.to_string_raw();
    st.current_mut().insert_text("SHOULD_NOT_INSERT");
    st.current_mut().backspace();
    assert_eq!(st.replace_all(), 0);
    assert_eq!(st.current().buffer.to_string_raw(), before);
    st.current_mut().read_only = false;

    // 2. Per-tab vertical/horizontal/preview scroll & pane preservation across tab switch,
    //    save, opening another file, close, reopen, and restart.
    {
        let tab = st.current_mut();
        tab.scroll_line = 80;
        tab.scroll_x = 36;
        tab.preview_scroll_y = 140;
        tab.preview_mode = PreviewMode::Split;
        tab.cursor_byte = tab.buffer.line_col_to_byte(85, 5);
        tab.anchor_byte = Some(tab.buffer.line_col_to_byte(85, 2));
    }
    st.preview_mode = PreviewMode::Split;

    // Opening doc_b must NOT disturb doc_a's saved navigation state.
    st.open_path_opts(doc_b.clone(), None, false, None, None)
        .unwrap();
    assert_eq!(st.tabs[0].scroll_line, 80);
    assert_eq!(st.tabs[0].scroll_x, 36);
    assert_eq!(st.tabs[0].preview_scroll_y, 140);
    assert_eq!(st.tabs[0].preview_mode, PreviewMode::Split);

    // Switching back restores doc_a's active preview mode and viewport.
    st.switch_to_tab(0);
    assert_eq!(st.preview_mode, PreviewMode::Split);
    assert_eq!(st.current().scroll_line, 80);
    assert_eq!(st.current().preview_scroll_y, 140);

    // Saving preserves scroll position and persists doc_state.
    assert!(st.save_tab_at(0).unwrap());
    assert_eq!(st.current().scroll_line, 80);
    assert_eq!(st.current().preview_scroll_y, 140);

    // Close and reopen in a brand-new EditorSharedState (simulates app restart!).
    st.force_close_tab(0);
    let mut restarted = isolated_state(&dir);
    restarted.doc_state = crate::doc_state::DocumentStateStore::load(&restarted.doc_state_path);
    restarted
        .open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    assert_eq!(restarted.current().scroll_line, 80);
    assert_eq!(restarted.current().scroll_x, 36);
    assert_eq!(restarted.current().preview_scroll_y, 140);
    assert_eq!(restarted.current().preview_mode, PreviewMode::Split);
    assert!(restarted.current().anchor_byte.is_some());

    // Externally truncated file clamps restored cursor and scroll safely inside bounds.
    fs::write(&doc_a, "short line\n").unwrap();
    let mut restarted_short = isolated_state(&dir);
    restarted_short.doc_state =
        crate::doc_state::DocumentStateStore::load(&restarted_short.doc_state_path);
    restarted_short
        .open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    assert!(restarted_short.current().cursor_byte <= restarted_short.current().buffer.byte_len());
    // "short line\n" has 2 logical lines (0 and trailing empty 1), so max valid scroll_line is 1.
    assert_eq!(restarted_short.current().scroll_line, 1);

    // Stdin loading works cleanly without modifying files.
    let sid = restarted_short.open_stdin(b"log1\nlog2\n", None, true);
    assert!(sid > 0);
    assert!(restarted_short.current().read_only);
    assert_eq!(
        restarted_short.current().buffer.to_string_raw(),
        "log1\nlog2\n"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ime_preedit_preserved_and_touch_scroll_does_not_jump_cursor() {
    let dir = temp_dir("ime_touch");
    let mut st = isolated_state(&dir);
    let mut text = String::new();
    for i in 1..=80 {
        text.push_str(&format!("Line {i}: नमस्ते مرحبا 日本語 🚀\n"));
    }
    st.current_mut().insert_text(&text);
    st.current_mut().cursor_byte = 0;
    st.current_mut().scroll_line = 0;

    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(600, 480));
    let wid = h.runtime.ctx.active_window().unwrap();

    // Preedit survives unrelated UI tick & repaint without being lost or committed.
    h.send(UiEvent::Ime(ImeEvent::Preedit {
        text: "क".into(),
        cursor_start: 0,
        cursor_end: 1,
    }));
    let _ = h.runtime.tick(100.0);
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    assert_eq!(
        h.runtime.app.shared.borrow().current().ime_preedit,
        Some(("क".into(), 0, 1))
    );
    // Commit applies text and clears preedit.
    h.send(UiEvent::Ime(ImeEvent::Commit("की".into())));
    assert!(h
        .runtime
        .app
        .shared
        .borrow()
        .current()
        .ime_preedit
        .is_none());
    assert!(h
        .runtime
        .app
        .shared
        .borrow()
        .current()
        .buffer
        .to_string_raw()
        .starts_with("की"));

    // Touch drag scroll (> 8px vertically) scrolls viewport without moving cursor.
    let cursor_before = h.runtime.app.shared.borrow().current().cursor_byte;
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: Point { x: 200, y: 300 },
    });
    h.send(UiEvent::TouchMotion {
        slot: 0,
        pos: Point { x: 200, y: 180 },
    });
    h.send(UiEvent::TouchUp {
        slot: 0,
        pos: Point { x: 200, y: 180 },
    });
    assert!(h.runtime.app.shared.borrow().current().scroll_line > 0);
    assert_eq!(
        h.runtime.app.shared.borrow().current().cursor_byte,
        cursor_before
    );

    // Check IPC polling & --wait close notification end-to-end inside AppRuntime.
    let sock = dir.join("dl-edit.sock");
    let srv = crate::ipc::IpcServer::bind(sock.clone()).unwrap();
    let fpath = dir.join("ipc_open.txt");
    fs::write(&fpath, "hello ipc\n").unwrap();
    h.runtime.app.ipc_server = Some(srv);

    let req = crate::ipc::OpenRequest {
        files: vec![fpath],
        line: Some(1),
        column: Some(7),
        read_only: true,
        encoding: None,
        wait: true,
        stdin_bytes: None,
    };
    let client = std::thread::spawn(move || crate::ipc::try_forward(&sock, &req));
    for _ in 0..40 {
        let _ = h.runtime.tick(100.0);
        if h.runtime.app.shared.borrow().tabs.len() >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(h.runtime.app.shared.borrow().tabs.len(), 2);
    assert!(h.runtime.app.shared.borrow().current().read_only);

    // Closing the opened tab sends CLOSED to unblock --wait client.
    assert!(h
        .runtime
        .app
        .on_command(&mut h.runtime.ctx, wid, &CommandId::new(CMD_CLOSE_TAB)));
    assert_eq!(client.join().unwrap().unwrap(), Some(()));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scroll_restoration_15_step_regression_and_doc_state_failure_retry() {
    let dir = temp_dir("scroll_15step");
    let doc_a = dir.join("doc_a.md");
    let doc_b = dir.join("doc_b.rs");
    let mut text_a = String::from("# Architecture Notes\n\n");
    for i in 1..=250 {
        text_a.push_str(&format!(
            "Line {i:03}: a fairly long horizontal line of content for testing horizontal and vertical scroll positions cleanly\n"
        ));
    }
    fs::write(&doc_a, &text_a).unwrap();
    fs::write(&doc_b, "fn helper() -> usize {\n    42\n}\n").unwrap();

    let mut st = isolated_state(&dir);

    // Step 1-2: Open A & B, set vertical + horizontal + preview scroll and selection on A.
    st.open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    {
        let t = st.current_mut();
        t.scroll_line = 90;
        t.scroll_x = 120;
        t.preview_scroll_y = 210;
        t.preview_mode = PreviewMode::Split;
        t.cursor_byte = t.buffer.line_col_to_byte(95, 8);
        t.anchor_byte = Some(t.buffer.line_col_to_byte(95, 2));
    }
    st.preview_mode = PreviewMode::Split;
    st.split_ratio = 0.6;
    let saved_cursor_a = st.current().cursor_byte;
    let saved_anchor_a = st.current().anchor_byte;

    // Step 3-4: Open B, switch A -> B -> A, confirm A keeps exact state.
    st.open_path_opts(doc_b.clone(), None, false, None, None)
        .unwrap();
    assert_eq!(st.active, 1);
    st.switch_to_tab(0);
    assert_eq!(st.current().scroll_line, 90);
    assert_eq!(st.current().scroll_x, 120);
    assert_eq!(st.current().preview_scroll_y, 210);
    assert_eq!(st.current().preview_mode, PreviewMode::Split);
    assert_eq!(st.current().cursor_byte, saved_cursor_a);
    assert_eq!(st.current().anchor_byte, saved_anchor_a);

    // Step 5-6: Save A and verify viewport/cursor stay anchored.
    assert!(st.save_tab_at(0).unwrap());
    assert_eq!(st.current().scroll_line, 90);
    assert_eq!(st.current().scroll_x, 120);

    // Step 7-8: Split-view resize updates split_ratio and persists cleanly.
    st.split_ratio = 0.42;
    st.mark_doc_state_dirty();
    assert!(st.flush_doc_state().unwrap());

    // Step 9-10: Close A and reopen A in same session.
    st.force_close_tab(0);
    st.open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    assert_eq!(st.current().scroll_line, 90);
    assert_eq!(st.current().scroll_x, 120);
    assert_eq!(st.current().preview_scroll_y, 210);
    assert_eq!(st.current().preview_mode, PreviewMode::Split);
    assert!((st.split_ratio - 0.42).abs() < 0.01);

    // Step 11: Simulate full restart by loading state from disk into fresh EditorSharedState.
    let mut restarted = isolated_state(&dir);
    restarted.doc_state =
        crate::doc_state::DocumentStateStore::load_checked(&restarted.doc_state_path).unwrap();
    restarted
        .open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    assert_eq!(restarted.current().scroll_line, 90);
    assert_eq!(restarted.current().scroll_x, 120);
    assert_eq!(restarted.current().preview_scroll_y, 210);
    assert_eq!(restarted.current().preview_mode, PreviewMode::Split);

    // Step 12: Switch to Markdown PreviewOnly and back to Split preserving preview scroll.
    restarted.current_mut().preview_mode = PreviewMode::PreviewOnly;
    restarted.preview_mode = PreviewMode::PreviewOnly;
    restarted.current_mut().preview_scroll_y = 333;
    assert!(restarted.flush_doc_state().unwrap());
    restarted.current_mut().preview_mode = PreviewMode::Split;
    restarted.preview_mode = PreviewMode::Split;
    assert_eq!(restarted.current().preview_scroll_y, 333);

    // Step 13: Edits strictly above viewport keep visible top line anchored.
    let saved_scroll_before = restarted.current().scroll_line;
    let top_text_before = restarted
        .current_mut()
        .buffer
        .line_text(saved_scroll_before);
    restarted.current_mut().cursor_byte = 0;
    restarted.current_mut().anchor_byte = None;
    restarted
        .current_mut()
        .insert_text("Added line 1\nAdded line 2\n");
    assert_eq!(restarted.current().scroll_line, saved_scroll_before + 2);
    let top_after_insert = restarted.current().scroll_line;
    assert_eq!(
        restarted.current_mut().buffer.line_text(top_after_insert),
        top_text_before
    );
    // Deleting a newline strictly above viewport shifts scroll_line back up by 1.
    restarted.current_mut().backspace();
    assert_eq!(restarted.current().scroll_line, saved_scroll_before + 1);
    let top_after_bs = restarted.current().scroll_line;
    assert_eq!(
        restarted.current_mut().buffer.line_text(top_after_bs),
        top_text_before
    );

    // Step 14: External modification clamps cursor/selection/scroll cleanly.
    fs::write(&doc_a, "tiny\nfile\n").unwrap();
    let mut ext_state = isolated_state(&dir);
    ext_state.doc_state =
        crate::doc_state::DocumentStateStore::load_checked(&ext_state.doc_state_path).unwrap();
    ext_state
        .open_path_opts(doc_a.clone(), None, false, None, None)
        .unwrap();
    assert!(ext_state.current().cursor_byte <= ext_state.current().buffer.byte_len());
    assert!(ext_state.current().anchor_byte.is_none());
    let ext_scroll = ext_state.current().scroll_line;
    let ext_lines = ext_state.current_mut().buffer.line_count();
    assert!(ext_scroll < ext_lines);

    // Step 15: Persistence failure retains dirty flag, preserves previous valid state,
    //          backs off, and retries cleanly once writable.
    let prev_bytes = fs::read(&ext_state.doc_state_path).unwrap();
    // Point state path at a file inside a non-directory path to trigger deterministic write failure.
    let blocker = dir.join("not_a_dir");
    fs::write(&blocker, b"x").unwrap();
    let orig_state_path = ext_state.doc_state_path.clone();
    ext_state.doc_state_path = blocker.join("state.v1");
    ext_state.mark_doc_state_dirty();
    assert!(ext_state.flush_doc_state().is_err());
    assert!(ext_state.doc_state_dirty);
    assert!(ext_state.last_doc_state_error.is_some());
    assert!(ext_state.doc_state_retry_after_ms >= 5_000.0);
    // Previous valid state file remained completely intact!
    assert_eq!(fs::read(&orig_state_path).unwrap(), prev_bytes);

    // Restore writable state path and confirm retry clears dirty flag & error.
    ext_state.doc_state_path = orig_state_path;
    assert!(ext_state.flush_doc_state().unwrap());
    assert!(!ext_state.doc_state_dirty);
    assert!(ext_state.last_doc_state_error.is_none());
    assert_eq!(ext_state.doc_state_retry_after_ms, 0.0);

    // Verify background tick flush does NOT request a full document redraw on success.
    let mut h = TestHarness::new(DlEditApp::with_state(ext_state), Size::new(640, 480));
    h.runtime.app.shared.borrow_mut().mark_doc_state_dirty();
    h.runtime.app.shared.borrow_mut().doc_state_dirty_ms = 2_100.0;
    assert!(!h.runtime.tick(100.0));
    assert!(!h.runtime.app.shared.borrow().doc_state_dirty);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ime_survives_focus_loss_handle_drag_is_isolated_from_scroll_and_shutdown_unblocks_waiters() {
    let dir = temp_dir("ime_handle_shutdown");
    let mut st = isolated_state(&dir);
    let mut text = String::new();
    for i in 1..=40 {
        text.push_str(&format!("Line {i:02}: alpha beta gamma delta\n"));
    }
    st.current_mut().insert_text(&text);
    st.current_mut().scroll_line = 0;
    st.current_mut().anchor_byte = Some(0);
    st.current_mut().cursor_byte = 10;

    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(640, 480));
    let wid = h.runtime.ctx.active_window().unwrap();
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    h.render();

    // IME preedit survives FocusLost and redraw without clearing or committing.
    h.send(UiEvent::Ime(ImeEvent::Preedit {
        text: "漢".into(),
        cursor_start: 0,
        cursor_end: 1,
    }));
    h.send(UiEvent::FocusLost);
    h.render();
    assert_eq!(
        h.runtime.app.shared.borrow().current().ime_preedit,
        Some(("漢".into(), 0, 1))
    );

    // Dragging the end selection handle updates selection WITHOUT triggering viewport scroll.
    let end_handle = h
        .runtime
        .app
        .shared
        .borrow()
        .selection_handle_end
        .expect("end selection handle computed after render");
    let scroll_before = h.runtime.app.shared.borrow().current().scroll_line;
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: end_handle,
    });
    h.send(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: end_handle.x + 48,
            y: end_handle.y + 40,
        },
    });
    h.send(UiEvent::TouchUp {
        slot: 0,
        pos: Point {
            x: end_handle.x + 48,
            y: end_handle.y + 40,
        },
    });
    assert_eq!(
        h.runtime.app.shared.borrow().current().scroll_line,
        scroll_before
    );
    assert!(h.runtime.app.shared.borrow().current().cursor_byte > 10);

    // Multiple waiting IPC clients are cleanly unblocked on application shutdown.
    let sock = dir.join("dl-edit.sock");
    let srv = crate::ipc::IpcServer::bind(sock.clone()).unwrap();
    let f1 = dir.join("w1.txt");
    let f2 = dir.join("w2.txt");
    fs::write(&f1, "one\n").unwrap();
    fs::write(&f2, "two\n").unwrap();
    h.runtime.app.ipc_server = Some(srv);

    let s1 = sock.clone();
    let c1 = std::thread::spawn(move || {
        crate::ipc::try_forward(
            &s1,
            &crate::ipc::OpenRequest {
                files: vec![f1],
                wait: true,
                ..Default::default()
            },
        )
    });
    let s2 = sock.clone();
    let c2 = std::thread::spawn(move || {
        crate::ipc::try_forward(
            &s2,
            &crate::ipc::OpenRequest {
                files: vec![f2],
                wait: true,
                ..Default::default()
            },
        )
    });
    for _ in 0..50 {
        let _ = h.runtime.tick(100.0);
        if h.runtime
            .app
            .ipc_server
            .as_ref()
            .is_some_and(|srv| srv.waiter_count() == 2)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(h.runtime.app.ipc_server.as_ref().unwrap().waiter_count(), 2);
    assert!(h
        .runtime
        .app
        .on_window_close_requested(&mut h.runtime.ctx, wid));
    assert_eq!(c1.join().unwrap().unwrap(), Some(()));
    assert_eq!(c2.join().unwrap().unwrap(), Some(()));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_stays_responsive_with_slow_ipc_clients_and_delivers_valid_request() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    let dir = temp_dir("ipc_app_responsive");
    let st = isolated_state(&dir);
    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(640, 480));
    let sock = dir.join("dl-edit.sock");
    let limits = crate::ipc::IpcLimits {
        max_idle_time: Duration::from_millis(150),
        max_request_time: Duration::from_millis(400),
        ..crate::ipc::IpcLimits::default()
    };
    h.runtime.app.ipc_server =
        Some(crate::ipc::IpcServer::bind_with_limits(sock.clone(), limits).unwrap());

    // Open 6 stalled clients sending partial headers.
    let mut stalled = Vec::new();
    for _ in 0..6 {
        let mut s = UnixStream::connect(&sock).unwrap();
        s.write_all(b"DLEDIT_IPC_V1\nfile=/tmp/st").unwrap();
        stalled.push(s);
    }

    // Main loop tick remains non-blocking and fast despite 6 incomplete clients.
    let t0 = Instant::now();
    assert!(!h.runtime.tick(16.0));
    assert!(
        t0.elapsed() < Duration::from_millis(50),
        "tick stalled on slow clients: {:?}",
        t0.elapsed()
    );

    // Valid client opens a real document on the very next tick without waiting for stalled peers.
    let valid_doc = dir.join("fast.txt");
    fs::write(&valid_doc, "opened immediately\n").unwrap();
    let mut fast_client = UnixStream::connect(&sock).unwrap();
    fast_client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    fast_client
        .write_all(format!("DLEDIT_IPC_V1\nfile={}\nEND\n", valid_doc.display()).as_bytes())
        .unwrap();

    let t1 = Instant::now();
    assert!(h.runtime.tick(16.0));
    let dt1 = t1.elapsed();
    // Includes `open_path_opts` + atomic recent-docs `fsync` + `sync_ui`, still well below
    // the old blocking `6 × 250ms = 1500ms` stall even under shared debug CI runners.
    assert!(
        dt1 < Duration::from_millis(500),
        "valid-request tick stalled on slow clients: {dt1:?}"
    );
    let mut reply = String::new();
    let _ = fast_client.read_to_string(&mut reply);
    assert!(reply.starts_with("OK "), "got {reply:?}");
    assert_eq!(h.runtime.app.shared.borrow().current().title, "fast.txt");

    // Shutting down with stalled pending clients cleans up immediately without blocking.
    let wid = h.runtime.ctx.active_window().unwrap();
    assert!(h
        .runtime
        .app
        .on_window_close_requested(&mut h.runtime.ctx, wid));
    assert_eq!(
        h.runtime.app.ipc_server.as_ref().unwrap().pending_count(),
        0
    );
    drop(stalled);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(test)]
fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(tag);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
}

fn write_argb_png(path: &Path, width: usize, height: usize, bgra: &[u8]) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(height * (1 + width * 4));
    for y in 0..height {
        raw.push(0);
        let row = &bgra[y * width * 4..(y + 1) * width * 4];
        for px in row.as_chunks::<4>().0 {
            raw.push(px[2]);
            raw.push(px[1]);
            raw.push(px[0]);
            raw.push(px[3]);
        }
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, ch) in chunks.iter().enumerate() {
        let last = if i + 1 == chunks.len() { 1u8 } else { 0u8 };
        let len = ch.len() as u16;
        zlib.push(last);
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, png)
}

#[test]
fn dl_edit_touch_long_press_double_tap_toolbar_momentum_and_cancel() {
    let dir = temp_dir("touch-complete");
    let mut st = isolated_state(&dir);
    let body = (0..60)
        .map(|i| format!("alpha_{i} beta gamma delta"))
        .collect::<Vec<_>>()
        .join("\n");
    st.current_mut().buffer = PieceTableBuffer::new(&body);
    st.current_mut().read_only = false;

    let mut h = TestHarness::new(DlEditApp::with_state(st), Size::new(720, 480));
    h.runtime.app.sync_ui(&mut h.runtime.ctx);
    h.render();

    let er = h.runtime.app.shared.borrow().last_editor_rect;
    let tap_pt = Point {
        x: er.x + 80,
        y: er.y + 18,
    };

    // 1. Long-press via shared GestureArbiter selects word and shows single toolbar.
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: tap_pt,
    });
    let fired = h.runtime.app.shared.borrow_mut().tick_touch(550.0, true);
    assert!(fired, "long-press must fire via shared GestureArbiter");
    {
        let st = h.runtime.app.shared.borrow();
        assert!(st.current().selected_text().is_some());
        assert!(st.touch_interaction.toolbar.visible);
    }
    h.send(UiEvent::TouchUp {
        slot: 0,
        pos: tap_pt,
    });

    // 2. Toolbar Copy writes selection to clipboard and dismisses toolbar.
    let copy_pt = {
        let st = h.runtime.app.shared.borrow();
        let item = st
            .touch_interaction
            .toolbar
            .items
            .iter()
            .find(|i| i.action == dl_kit::sdk::touch::SelectionToolbarAction::Copy)
            .expect("Copy button present");
        assert!(item.enabled);
        Point {
            x: item.rect.x + 8,
            y: item.rect.y + 8,
        }
    };
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: copy_pt,
    });
    assert!(
        !h.runtime
            .app
            .shared
            .borrow()
            .touch_interaction
            .toolbar
            .visible
    );

    // 3. Touch drag-to-scroll scrolls lines and TouchCancel clears active touch state.
    let drag_start = Point {
        x: er.x + 120,
        y: er.y + 200,
    };
    let scroll0 = h.runtime.app.shared.borrow().current().scroll_line;
    h.send(UiEvent::TouchDown {
        slot: 0,
        pos: drag_start,
    });
    let _ = h.runtime.app.shared.borrow_mut().tick_touch(20.0, false);
    h.send(UiEvent::TouchMotion {
        slot: 0,
        pos: Point {
            x: drag_start.x,
            y: drag_start.y - 120,
        },
    });
    let scroll1 = h.runtime.app.shared.borrow().current().scroll_line;
    assert!(scroll1 > scroll0, "touch drag must scroll editor");
    h.send(UiEvent::TouchCancel { slot: 0 });
    assert!(!h
        .runtime
        .app
        .shared
        .borrow()
        .touch_interaction
        .is_scrolling());
    assert!(!h.runtime.app.shared.borrow().dragging_split);
    assert!(h.runtime.app.shared.borrow().dragging_handle.is_none());

    // 4. Read-only tab disables Cut and Paste on the selection toolbar.
    {
        let mut st = h.runtime.app.shared.borrow_mut();
        st.current_mut().read_only = true;
        st.current_mut().anchor_byte = Some(0);
        st.current_mut().cursor_byte = 5;
        let tctx = st.toolbar_context(true);
        let vp = st.last_viewport_rect;
        st.touch_interaction
            .show_toolbar(Rect::new(er.x + 40, er.y + 40, 40, 20), vp, tctx);
        for act in [
            dl_kit::sdk::touch::SelectionToolbarAction::Cut,
            dl_kit::sdk::touch::SelectionToolbarAction::Paste,
        ] {
            assert!(
                !st.touch_interaction
                    .toolbar
                    .items
                    .iter()
                    .find(|i| i.action == act)
                    .unwrap()
                    .enabled,
                "read-only dl-edit must disable {act:?}"
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
