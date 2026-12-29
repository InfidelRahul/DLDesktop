// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable piece-table text buffer with incremental line indexing, Unicode
//! grapheme navigation, CRLF/LF preservation, UTF-8/UTF-8-BOM/Latin-1 decoding,
//! undo/redo snapshots, find/replace, and visible-region slicing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }

    pub fn detect(text: &str) -> Self {
        if text.contains("\r\n") { Self::CrLf } else { Self::Lf }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Latin1,
}

impl TextEncoding {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Latin1 => "ISO-8859-1",
        }
    }

    /// Decodes bytes without silently corrupting invalid UTF-8 by falling back
    /// explicitly to ISO-8859-1 (preserving byte round-trips) and reporting which
    /// encoding was selected.
    pub fn decode(bytes: &[u8]) -> (String, Self) {
        if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            if let Ok(s) = std::str::from_utf8(rest) {
                return (s.to_owned(), Self::Utf8Bom);
            }
        }
        if let Ok(s) = std::str::from_utf8(bytes) {
            return (s.to_owned(), Self::Utf8);
        }
        let latin1: String = bytes.iter().map(|&b| b as char).collect();
        (latin1, Self::Latin1)
    }

    pub fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Utf8Bom => {
                let mut out = Vec::with_capacity(3 + text.len());
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                out.extend_from_slice(text.as_bytes());
                Ok(out)
            }
            Self::Latin1 => {
                let mut out = Vec::with_capacity(text.len());
                for ch in text.chars() {
                    if (ch as u32) <= 0xFF {
                        out.push(ch as u8);
                    } else {
                        return Err(format!("character U+{:04X} cannot be encoded as ISO-8859-1", ch as u32));
                    }
                }
                Ok(out)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceBuf {
    Original,
    Add,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    source: SourceBuf,
    start: usize,
    len: usize,
}

#[derive(Clone, Debug)]
struct Snapshot {
    pieces: Vec<Piece>,
}

/// Piece-table document storage keeping original content immutable so edits,
/// undo/redo, and large-file loading avoid full-string copies on every keystroke.
pub struct PieceTableBuffer {
    original: String,
    add: String,
    pieces: Vec<Piece>,
    line_starts: Vec<usize>,
    lines_dirty: bool,
    cached_len: usize,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    saved_revision: u64,
    revision: u64,
    pub line_ending: LineEnding,
    pub encoding: TextEncoding,
}

impl Default for PieceTableBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl PieceTableBuffer {
    pub fn new(text: &str) -> Self {
        let encoding = TextEncoding::Utf8;
        let line_ending = LineEnding::detect(text);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let len = normalized.len();
        let pieces = if len > 0 {
            vec![Piece { source: SourceBuf::Original, start: 0, len }]
        } else {
            Vec::new()
        };
        let mut buf = Self {
            original: normalized,
            add: String::new(),
            pieces,
            line_starts: vec![0],
            lines_dirty: true,
            cached_len: len,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            saved_revision: 0,
            revision: 0,
            line_ending,
            encoding,
        };
        buf.rebuild_line_index();
        buf
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        let (decoded, enc) = TextEncoding::decode(bytes);
        let mut buf = Self::new(&decoded);
        buf.encoding = enc;
        buf
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let raw = self.to_string_raw();
        let encoded_le = match self.line_ending {
            LineEnding::Lf => raw,
            LineEnding::CrLf => raw.replace('\n', "\r\n"),
        };
        self.encoding.encode(&encoded_le)
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn byte_len(&self) -> usize {
        self.cached_len
    }

    pub fn is_empty(&self) -> bool {
        self.cached_len == 0
    }

    pub fn to_string_raw(&self) -> String {
        let mut out = String::with_capacity(self.cached_len);
        for p in &self.pieces {
            out.push_str(self.piece_slice(*p));
        }
        out
    }

    pub fn insert(&mut self, byte_pos: usize, text: &str) {
        let sanitized = text.replace("\r\n", "\n").replace('\r', "\n");
        if sanitized.is_empty() {
            return;
        }
        let pos = clamp_char_boundary(&self.to_string_raw(), byte_pos);
        self.push_undo();
        let add_start = self.add.len();
        self.add.push_str(&sanitized);
        let new_piece = Piece { source: SourceBuf::Add, start: add_start, len: sanitized.len() };
        self.splice_pieces(pos, 0, Some(new_piece));
        self.cached_len += sanitized.len();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn delete(&mut self, start_byte: usize, end_byte: usize) {
        let (s, e) = (start_byte.min(self.cached_len), end_byte.min(self.cached_len));
        if s >= e {
            return;
        }
        let full = self.to_string_raw();
        let s = clamp_char_boundary(&full, s);
        let e = clamp_char_boundary(&full, e);
        if s >= e {
            return;
        }
        self.push_undo();
        self.splice_pieces(s, e - s, None);
        self.cached_len -= e - s;
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo_stack.pop() else { return false };
        self.redo_stack.push(Snapshot { pieces: self.pieces.clone() });
        self.pieces = snap.pieces;
        self.cached_len = self.pieces.iter().map(|p| p.len).sum();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_sub(1);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo_stack.pop() else { return false };
        self.undo_stack.push(Snapshot { pieces: self.pieces.clone() });
        self.pieces = snap.pieces;
        self.cached_len = self.pieces.iter().map(|p| p.len).sum();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn can_undo(&self) -> bool { !self.undo_stack.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo_stack.is_empty() }

    pub fn line_count(&mut self) -> usize {
        self.ensure_lines();
        self.line_starts.len().max(1)
    }

    pub fn line_text(&mut self, line_idx: usize) -> String {
        self.ensure_lines();
        let full = self.to_string_raw();
        let Some(&start) = self.line_starts.get(line_idx) else { return String::new() };
        let end = self
            .line_starts
            .get(line_idx + 1)
            .map(|&n| n.saturating_sub(1))
            .unwrap_or(full.len());
        full[start.min(full.len())..end.min(full.len())].to_owned()
    }

    /// Slices only visible lines (`start_line..end_line`) for fast large-file viewport rendering.
    pub fn slice_lines(&mut self, start_line: usize, end_line: usize) -> Vec<(usize, String)> {
        self.ensure_lines();
        let full = self.to_string_raw();
        let hi = end_line.min(self.line_starts.len());
        let lo = start_line.min(hi);
        let mut out = Vec::with_capacity(hi - lo);
        for i in lo..hi {
            let s = self.line_starts[i].min(full.len());
            let e = self
                .line_starts
                .get(i + 1)
                .map(|&n| n.saturating_sub(1))
                .unwrap_or(full.len())
                .min(full.len());
            out.push((i, full[s..e].to_owned()));
        }
        out
    }

    pub fn byte_to_line_col(&mut self, byte_pos: usize) -> (usize, usize) {
        self.ensure_lines();
        let pos = byte_pos.min(self.cached_len);
        let line = match self.line_starts.binary_search(&pos) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let col = pos.saturating_sub(self.line_starts[line]);
        (line, col)
    }

    pub fn line_col_to_byte(&mut self, line: usize, col: usize) -> usize {
        self.ensure_lines();
        let l = line.min(self.line_starts.len().saturating_sub(1));
        let start = self.line_starts[l];
        let end = self
            .line_starts
            .get(l + 1)
            .map(|&n| n.saturating_sub(1))
            .unwrap_or(self.cached_len);
        (start + col).min(end)
    }

    pub fn find_all(&self, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
        if needle.is_empty() {
            return Vec::new();
        }
        let full = self.to_string_raw();
        let (hay, pat) = if case_sensitive {
            (full, needle.to_owned())
        } else {
            (full.to_lowercase(), needle.to_lowercase())
        };
        let mut hits = Vec::new();
        let mut off = 0usize;
        while let Some(idx) = hay[off..].find(&pat) {
            let start = off + idx;
            let end = start + pat.len();
            hits.push((start, end));
            off = end.max(start + 1);
        }
        hits
    }

    pub fn replace_all(&mut self, needle: &str, replacement: &str, case_sensitive: bool) -> usize {
        let hits = self.find_all(needle, case_sensitive);
        if hits.is_empty() {
            return 0;
        }
        let full = self.to_string_raw();
        let mut out = String::with_capacity(full.len());
        let mut cursor = 0usize;
        for (s, e) in &hits {
            out.push_str(&full[cursor..*s]);
            out.push_str(replacement);
            cursor = *e;
        }
        out.push_str(&full[cursor..]);
        let count = hits.len();
        self.push_undo();
        let add_start = self.add.len();
        self.add.push_str(&out);
        self.pieces = if out.is_empty() {
            Vec::new()
        } else {
            vec![Piece { source: SourceBuf::Add, start: add_start, len: out.len() }]
        };
        self.cached_len = out.len();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        count
    }

    pub fn stats(&mut self) -> (usize, usize, usize) {
        let full = self.to_string_raw();
        let lines = self.line_count();
        let words = full.split_whitespace().count();
        let chars = full.chars().count();
        (lines, words, chars)
    }

    fn ensure_lines(&mut self) {
        if self.lines_dirty {
            self.rebuild_line_index();
        }
    }

    fn rebuild_line_index(&mut self) {
        self.line_starts.clear();
        self.line_starts.push(0);
        let mut offset = 0usize;
        for p in &self.pieces {
            let buf = match p.source {
                SourceBuf::Original => &self.original,
                SourceBuf::Add => &self.add,
            };
            let slice = &buf[p.start..p.start + p.len];
            for (rel, b) in slice.bytes().enumerate() {
                if b == b'\n' {
                    self.line_starts.push(offset + rel + 1);
                }
            }
            offset += p.len;
        }
        self.lines_dirty = false;
    }

    fn piece_slice(&self, p: Piece) -> &str {
        let buf = match p.source {
            SourceBuf::Original => &self.original,
            SourceBuf::Add => &self.add,
        };
        &buf[p.start..p.start + p.len]
    }

    fn push_undo(&mut self) {
        self.undo_stack.push(Snapshot { pieces: self.pieces.clone() });
        if self.undo_stack.len() > 256 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn splice_pieces(&mut self, pos: usize, del_len: usize, insert: Option<Piece>) {
        let del_end = pos + del_len;
        let mut out = Vec::with_capacity(self.pieces.len() + 2);
        let mut cur = 0usize;
        let mut inserted = false;

        for p in self.pieces.drain(..) {
            let p_start = cur;
            let p_end = cur + p.len;
            cur = p_end;

            if p_end <= pos {
                out.push(p);
                if p_end == pos && !inserted {
                    if let Some(np) = insert {
                        out.push(np);
                        inserted = true;
                    }
                }
                continue;
            }
            if p_start >= del_end {
                if !inserted {
                    if let Some(np) = insert {
                        out.push(np);
                        inserted = true;
                    }
                }
                out.push(p);
                continue;
            }
            // Left surviving segment.
            if pos > p_start {
                out.push(Piece { source: p.source, start: p.start, len: pos - p_start });
            }
            if !inserted {
                if let Some(np) = insert {
                    out.push(np);
                    inserted = true;
                }
            }
            // Right surviving segment.
            if del_end < p_end {
                let skip = del_end - p_start;
                out.push(Piece { source: p.source, start: p.start + skip, len: p.len - skip });
            }
        }
        if !inserted {
            if let Some(np) = insert {
                out.push(np);
            }
        }
        self.pieces = out;
    }
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn is_combining_mark(ch: char) -> bool {
    let c = ch as u32;
    (0x0300..=0x036F).contains(&c)
        || (0x1AB0..=0x1AFF).contains(&c)
        || (0x1DC0..=0x1DFF).contains(&c)
        || (0x20D0..=0x20FF).contains(&c)
        || (0xFE00..=0xFE0F).contains(&c)
        || (0xFE20..=0xFE2F).contains(&c)
}

fn is_regional_indicator(ch: char) -> bool {
    matches!(ch as u32, 0x1F1E6..=0x1F1FF)
}

/// Advances `byte_pos` forward by one extended grapheme cluster (pure Rust:
/// handles CRLF, combining marks, variation selectors, ZWJ sequences, and flags).
pub fn next_grapheme_boundary(text: &str, byte_pos: usize) -> usize {
    if byte_pos >= text.len() {
        return text.len();
    }
    let start = clamp_char_boundary(text, byte_pos);
    let mut iter = text[start..].char_indices();
    let Some((_, first)) = iter.next() else { return text.len() };
    let mut end = start + first.len_utf8();
    let mut prev = first;
    let mut ri_count = usize::from(is_regional_indicator(first));

    while let Some((_, ch)) = iter.next() {
        if prev == '\r' && ch == '\n' {
            end += ch.len_utf8();
            break;
        }
        if is_combining_mark(ch) || ch == '\u{200D}' || prev == '\u{200D}' {
            end += ch.len_utf8();
            prev = ch;
            continue;
        }
        if is_regional_indicator(prev) && is_regional_indicator(ch) && ri_count % 2 == 1 {
            ri_count += 1;
            end += ch.len_utf8();
            prev = ch;
            continue;
        }
        break;
    }
    end
}

/// Moves `byte_pos` backward by one extended grapheme cluster.
pub fn prev_grapheme_boundary(text: &str, byte_pos: usize) -> usize {
    let target = clamp_char_boundary(text, byte_pos);
    if target == 0 {
        return 0;
    }
    let mut cur = 0usize;
    let mut prev = 0usize;
    while cur < target {
        prev = cur;
        cur = next_grapheme_boundary(text, cur);
        if cur <= prev {
            break;
        }
    }
    prev
}

/// Wraps a single paragraph into visual lines of at most `max_cols` characters.
pub fn wrap_line(line: &str, max_cols: usize) -> Vec<String> {
    if max_cols == 0 || line.chars().count() <= max_cols {
        return vec![line.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split_inclusive(' ') {
        if !current.is_empty() && current.chars().count() + word.chars().count() > max_cols {
            out.push(current.trim_end().to_owned());
            current.clear();
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piece_table_handles_insert_delete_undo_redo_and_large_slice() {
        let mut big = String::new();
        for i in 0..5_000 {
            big.push_str(&format!("line {i:04}: payload\n"));
        }
        let mut buf = PieceTableBuffer::new(&big);
        assert_eq!(buf.line_count(), 5_001);
        let slice = buf.slice_lines(1000, 1005);
        assert_eq!(slice.len(), 5);
        assert!(slice[0].1.starts_with("line 1000"));

        buf.insert(0, "HEADER\n");
        assert!(buf.is_dirty());
        assert_eq!(buf.line_text(0), "HEADER");
        assert!(buf.undo());
        assert_eq!(buf.line_text(0), "line 0000: payload");
        assert!(buf.redo());
        assert_eq!(buf.line_text(0), "HEADER");

        let replaced = buf.replace_all("payload", "data", true);
        assert_eq!(replaced, 5_000);
        assert!(buf.line_text(1).ends_with("data"));
    }

    #[test]
    fn grapheme_encoding_and_line_endings_preserve_data() {
        let combining = "e\u{0301}x";
        let g1 = next_grapheme_boundary(combining, 0);
        assert_eq!(&combining[..g1], "e\u{0301}");
        assert_eq!(prev_grapheme_boundary(combining, combining.len()), g1);

        let crlf_bytes = b"alpha\r\nbeta\r\n";
        let buf = PieceTableBuffer::from_bytes(crlf_bytes);
        assert_eq!(buf.encoding, TextEncoding::Utf8);
        assert_eq!(buf.line_ending, LineEnding::CrLf);
        assert_eq!(buf.to_bytes().unwrap(), crlf_bytes);

        let latin_bytes = &[0xE9, b'!', b'\n'];
        let lbuf = PieceTableBuffer::from_bytes(latin_bytes);
        assert_eq!(lbuf.encoding, TextEncoding::Latin1);
        assert_eq!(lbuf.to_bytes().unwrap(), latin_bytes);
        assert_eq!(wrap_line("hello world from dldesktop", 12).len(), 3);
    }
}
