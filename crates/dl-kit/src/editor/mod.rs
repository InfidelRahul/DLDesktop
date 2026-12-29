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
pub use highlight::{highlight_line, HighlightSpan, SyntaxLanguage, SyntaxToken};
pub use markdown::{parse_markdown, MarkdownBlock};
pub use recovery::{
    clear_recovery_snapshot, file_modified_externally, list_recovery_snapshots,
    load_recovery_snapshot, save_file_atomic, write_recovery_snapshot, RecentDocuments,
};
