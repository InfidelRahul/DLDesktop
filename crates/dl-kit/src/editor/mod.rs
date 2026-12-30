// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable text editing engine shared by `dl-edit` and future developer tools.

pub mod buffer;
pub mod highlight;
pub mod markdown;
pub mod recovery;

pub use buffer::{
    next_grapheme_boundary, next_word_boundary, prev_grapheme_boundary, prev_word_boundary,
    word_range_at, wrap_line, LineEnding, PieceTableBuffer, TextEncoding,
};
pub use highlight::{
    all_languages, highlight_line, language_definition, HighlightSpan, LanguageDefinition,
    SyntaxLanguage, SyntaxToken,
};
pub use markdown::{parse_inline, parse_markdown, InlineSpan, MarkdownBlock};
pub use recovery::{
    clear_recovery_snapshot, file_modified_externally, list_recovery_snapshots,
    list_recovery_snapshots_detailed, load_recovery_snapshot, save_file_atomic,
    write_recovery_snapshot, write_recovery_snapshot_with_path, RecentDocuments, RecoverySnapshot,
};
