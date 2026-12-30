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
        if text.contains("\r\n") {
            Self::CrLf
        } else {
            Self::Lf
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Latin1,
    Utf16Le,
    Utf16Be,
}

impl TextEncoding {
    pub const ALL: [Self; 5] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Latin1,
        Self::Utf16Le,
        Self::Utf16Be,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Latin1 => "ISO-8859-1",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }

    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "utf-8 bom" | "utf8-bom" | "utf8bom" => Self::Utf8Bom,
            "iso-8859-1" | "latin-1" | "latin1" => Self::Latin1,
            "utf-16 le" | "utf-16le" | "utf16le" => Self::Utf16Le,
            "utf-16 be" | "utf-16be" | "utf16be" => Self::Utf16Be,
            _ => Self::Utf8,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Utf8 => Self::Utf8Bom,
            Self::Utf8Bom => Self::Latin1,
            Self::Latin1 => Self::Utf16Le,
            Self::Utf16Le => Self::Utf16Be,
            Self::Utf16Be => Self::Utf8,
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
        if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
            if rest.len() % 2 == 0 {
                let units: Vec<u16> = rest
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                if let Ok(s) = String::from_utf16(&units) {
                    return (s, Self::Utf16Le);
                }
            }
        }
        if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
            if rest.len() % 2 == 0 {
                let units: Vec<u16> = rest
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                if let Ok(s) = String::from_utf16(&units) {
                    return (s, Self::Utf16Be);
                }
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
                        return Err(format!(
                            "character U+{:04X} cannot be encoded as ISO-8859-1",
                            ch as u32
                        ));
                    }
                }
                Ok(out)
            }
            Self::Utf16Le => {
                let mut out = Vec::with_capacity(2 + text.len() * 2);
                out.extend_from_slice(&[0xFF, 0xFE]);
                for u in text.encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
                Ok(out)
            }
            Self::Utf16Be => {
                let mut out = Vec::with_capacity(2 + text.len() * 2);
                out.extend_from_slice(&[0xFE, 0xFF]);
                for u in text.encode_utf16() {
                    out.extend_from_slice(&u.to_be_bytes());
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
            vec![Piece {
                source: SourceBuf::Original,
                start: 0,
                len,
            }]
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

    /// Returns a UTF-8 slice for `start..end` by walking only overlapping pieces
    /// (zero whole-document flattening).
    pub fn slice_byte_range(&self, start: usize, end: usize) -> String {
        let s = start.min(self.cached_len);
        let e = end.min(self.cached_len);
        if s >= e {
            return String::new();
        }
        let mut out = String::with_capacity(e - s);
        let mut cur = 0usize;
        for p in &self.pieces {
            let p_start = cur;
            let p_end = cur + p.len;
            cur = p_end;
            if p_end <= s {
                continue;
            }
            if p_start >= e {
                break;
            }
            let lo = s.saturating_sub(p_start);
            let hi = (e - p_start).min(p.len);
            let ps = self.piece_slice(*p);
            out.push_str(&ps[lo..hi]);
        }
        out
    }

    fn clamp_piece_char_boundary(&self, byte_pos: usize) -> usize {
        let clamped = byte_pos.min(self.cached_len);
        let mut cur = 0usize;
        for p in &self.pieces {
            let p_start = cur;
            let p_end = cur + p.len;
            cur = p_end;
            if clamped >= p_start && clamped < p_end {
                let ps = self.piece_slice(*p);
                let rel = clamp_char_boundary(ps, clamped - p_start);
                return p_start + rel;
            }
        }
        self.cached_len
    }

    pub fn insert(&mut self, byte_pos: usize, text: &str) {
        let sanitized = text.replace("\r\n", "\n").replace('\r', "\n");
        if sanitized.is_empty() {
            return;
        }
        let pos = self.clamp_piece_char_boundary(byte_pos);
        self.push_undo();
        let add_start = self.add.len();
        self.add.push_str(&sanitized);
        let new_piece = Piece {
            source: SourceBuf::Add,
            start: add_start,
            len: sanitized.len(),
        };
        self.splice_pieces(pos, 0, Some(new_piece));
        self.cached_len += sanitized.len();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn delete(&mut self, start_byte: usize, end_byte: usize) {
        let s = self.clamp_piece_char_boundary(start_byte);
        let e = self.clamp_piece_char_boundary(end_byte);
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
        let Some(snap) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(Snapshot {
            pieces: self.pieces.clone(),
        });
        self.pieces = snap.pieces;
        self.cached_len = self.pieces.iter().map(|p| p.len).sum();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_sub(1);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(Snapshot {
            pieces: self.pieces.clone(),
        });
        self.pieces = snap.pieces;
        self.cached_len = self.pieces.iter().map(|p| p.len).sum();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn line_count(&mut self) -> usize {
        self.ensure_lines();
        self.line_starts.len().max(1)
    }

    pub fn line_text(&mut self, line_idx: usize) -> String {
        self.ensure_lines();
        let Some(&start) = self.line_starts.get(line_idx) else {
            return String::new();
        };
        let end = self
            .line_starts
            .get(line_idx + 1)
            .map(|&n| n.saturating_sub(1))
            .unwrap_or(self.cached_len);
        self.slice_byte_range(start, end)
    }

    /// Slices only visible lines (`start_line..end_line`) via piece-range extraction
    /// without flattening the entire document.
    pub fn slice_lines(&mut self, start_line: usize, end_line: usize) -> Vec<(usize, String)> {
        self.ensure_lines();
        let hi = end_line.min(self.line_starts.len());
        let lo = start_line.min(hi);
        let mut out = Vec::with_capacity(hi - lo);
        for i in lo..hi {
            let s = self.line_starts[i];
            let e = self
                .line_starts
                .get(i + 1)
                .map(|&n| n.saturating_sub(1))
                .unwrap_or(self.cached_len);
            out.push((i, self.slice_byte_range(s, e)));
        }
        out
    }

    /// Returns `(start_byte, end_byte)` for a given line without copying text.
    pub fn line_byte_bounds(&mut self, line_idx: usize) -> Option<(usize, usize)> {
        self.ensure_lines();
        let &start = self.line_starts.get(line_idx)?;
        let end = self
            .line_starts
            .get(line_idx + 1)
            .map(|&n| n.saturating_sub(1))
            .unwrap_or(self.cached_len);
        Some((start, end))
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

    /// Unicode-safe search returning exact byte ranges in the **original** UTF-8
    /// document (never indexes the original buffer with lowercased byte offsets!).
    pub fn find_all(&self, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
        self.find_all_opts(needle, case_sensitive, false)
    }

    /// Unicode-safe search with optional `whole_word` boundary matching.
    pub fn find_all_opts(
        &self,
        needle: &str,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Vec<(usize, usize)> {
        if needle.is_empty() {
            return Vec::new();
        }
        let full = self.to_string_raw();
        let mut hits = Vec::new();
        let check_word = |s: usize, e: usize| -> bool {
            if !whole_word {
                return true;
            }
            let before_ok = full[..s]
                .chars()
                .next_back()
                .is_none_or(|c| !is_word_char(c));
            let after_ok = full[e..].chars().next().is_none_or(|c| !is_word_char(c));
            before_ok && after_ok
        };
        if case_sensitive {
            let mut off = 0usize;
            while let Some(idx) = full[off..].find(needle) {
                let start = off + idx;
                let end = start + needle.len();
                if check_word(start, end) {
                    hits.push((start, end));
                }
                off = end.max(start + 1);
                while off < full.len() && !full.is_char_boundary(off) {
                    off += 1;
                }
            }
            return hits;
        }
        // Build folded string alongside exact original UTF-8 byte spans per folded char.
        let pat: String = needle.chars().flat_map(char::to_lowercase).collect();
        if pat.is_empty() {
            return hits;
        }
        let mut folded = String::with_capacity(full.len());
        let mut folded_starts: Vec<usize> = Vec::with_capacity(full.len());
        let mut folded_ends: Vec<usize> = Vec::with_capacity(full.len());
        for (orig_start, ch) in full.char_indices() {
            let orig_end = orig_start + ch.len_utf8();
            for lc in ch.to_lowercase() {
                let mut buf = [0u8; 4];
                let enc = lc.encode_utf8(&mut buf);
                for _ in 0..enc.len() {
                    folded_starts.push(orig_start);
                    folded_ends.push(orig_end);
                }
                folded.push_str(enc);
            }
        }
        let mut off = 0usize;
        while off < folded.len() {
            let Some(idx) = folded[off..].find(&pat) else {
                break;
            };
            let f_start = off + idx;
            let f_end = f_start + pat.len();
            if f_end > 0 && f_end <= folded_ends.len() {
                let orig_s = folded_starts[f_start];
                let orig_e = folded_ends[f_end - 1];
                if orig_e > orig_s
                    && full.is_char_boundary(orig_s)
                    && full.is_char_boundary(orig_e)
                    && check_word(orig_s, orig_e)
                {
                    hits.push((orig_s, orig_e));
                }
            }
            off = f_end.max(f_start + 1);
            while off < folded.len() && !folded.is_char_boundary(off) {
                off += 1;
            }
        }
        hits
    }

    pub fn replace_all(&mut self, needle: &str, replacement: &str, case_sensitive: bool) -> usize {
        self.replace_all_opts(needle, replacement, case_sensitive, false)
    }

    pub fn replace_all_opts(
        &mut self,
        needle: &str,
        replacement: &str,
        case_sensitive: bool,
        whole_word: bool,
    ) -> usize {
        let hits = self.find_all_opts(needle, case_sensitive, whole_word);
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
            vec![Piece {
                source: SourceBuf::Add,
                start: add_start,
                len: out.len(),
            }]
        };
        self.cached_len = out.len();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        count
    }

    /// Finds the next occurrence starting at or after `from_byte` (wrapping around),
    /// returning `(match_range, match_index_1based, total_matches)`.
    pub fn find_next(
        &self,
        needle: &str,
        from_byte: usize,
        case_sensitive: bool,
    ) -> Option<((usize, usize), usize, usize)> {
        self.find_next_opts(needle, from_byte, case_sensitive, false)
    }

    pub fn find_next_opts(
        &self,
        needle: &str,
        from_byte: usize,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Option<((usize, usize), usize, usize)> {
        let hits = self.find_all_opts(needle, case_sensitive, whole_word);
        if hits.is_empty() {
            return None;
        }
        let idx = hits.iter().position(|&(s, _)| s >= from_byte).unwrap_or(0);
        Some((hits[idx], idx + 1, hits.len()))
    }

    /// Finds the previous occurrence strictly before `from_byte` (wrapping around),
    /// returning `(match_range, match_index_1based, total_matches)`.
    pub fn find_prev(
        &self,
        needle: &str,
        from_byte: usize,
        case_sensitive: bool,
    ) -> Option<((usize, usize), usize, usize)> {
        self.find_prev_opts(needle, from_byte, case_sensitive, false)
    }

    pub fn find_prev_opts(
        &self,
        needle: &str,
        from_byte: usize,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Option<((usize, usize), usize, usize)> {
        let hits = self.find_all_opts(needle, case_sensitive, whole_word);
        if hits.is_empty() {
            return None;
        }
        let idx = hits
            .iter()
            .rposition(|&(s, _)| s < from_byte)
            .unwrap_or(hits.len() - 1);
        Some((hits[idx], idx + 1, hits.len()))
    }

    /// Replaces `start..end` with `replacement` as a single atomic undo step,
    /// returning the end byte offset of the inserted replacement.
    pub fn replace_range(&mut self, start: usize, end: usize, replacement: &str) -> usize {
        let s = self.clamp_piece_char_boundary(start);
        let e = self.clamp_piece_char_boundary(end);
        let sanitized = replacement.replace("\r\n", "\n").replace('\r', "\n");
        if s >= e && sanitized.is_empty() {
            return s;
        }
        self.push_undo();
        let insert = if sanitized.is_empty() {
            None
        } else {
            let add_start = self.add.len();
            self.add.push_str(&sanitized);
            Some(Piece {
                source: SourceBuf::Add,
                start: add_start,
                len: sanitized.len(),
            })
        };
        let del_len = e.saturating_sub(s);
        self.splice_pieces(s, del_len, insert);
        self.cached_len = self.cached_len - del_len + sanitized.len();
        self.lines_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        s + sanitized.len()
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
        self.undo_stack.push(Snapshot {
            pieces: self.pieces.clone(),
        });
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
                out.push(Piece {
                    source: p.source,
                    start: p.start,
                    len: pos - p_start,
                });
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
                out.push(Piece {
                    source: p.source,
                    start: p.start + skip,
                    len: p.len - skip,
                });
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
        || (0x064B..=0x065F).contains(&c)
        || c == 0x0670
        || (0x0900..=0x0903).contains(&c)
        || (0x093A..=0x094F).contains(&c)
        || (0x0951..=0x0957).contains(&c)
        || (0x0962..=0x0963).contains(&c)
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
    let Some((_, first)) = iter.next() else {
        return text.len();
    };
    let mut end = start + first.len_utf8();
    let mut prev = first;
    let mut ri_count = usize::from(is_regional_indicator(first));

    for (_, ch) in iter {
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

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Moves backward to the start of the previous word.
pub fn prev_word_boundary(text: &str, byte_pos: usize) -> usize {
    let mut pos = clamp_char_boundary(text, byte_pos);
    while pos > 0 {
        let prev = prev_grapheme_boundary(text, pos);
        let ch = text[prev..pos].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        pos = prev;
    }
    while pos > 0 {
        let prev = prev_grapheme_boundary(text, pos);
        let ch = text[prev..pos].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        pos = prev;
    }
    pos
}

/// Moves forward to the end of the next word.
pub fn next_word_boundary(text: &str, byte_pos: usize) -> usize {
    let mut pos = clamp_char_boundary(text, byte_pos);
    while pos < text.len() {
        let next = next_grapheme_boundary(text, pos);
        let ch = text[pos..next].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        pos = next;
    }
    while pos < text.len() {
        let next = next_grapheme_boundary(text, pos);
        let ch = text[pos..next].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        pos = next;
    }
    pos
}

/// Returns `(start, end)` UTF-8 byte range of the word containing `byte_pos`.
pub fn word_range_at(text: &str, byte_pos: usize) -> (usize, usize) {
    let pos = clamp_char_boundary(text, byte_pos);
    let mut s = pos;
    let mut e = pos;
    while s > 0 {
        let prev = prev_grapheme_boundary(text, s);
        let ch = text[prev..s].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        s = prev;
    }
    while e < text.len() {
        let next = next_grapheme_boundary(text, e);
        let ch = text[e..next].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        e = next;
    }
    (s, e)
}

/// Wraps a single paragraph into visual lines of at most `max_cols` characters,
/// hard-breaking single tokens that exceed `max_cols`.
pub fn wrap_line(line: &str, max_cols: usize) -> Vec<String> {
    if max_cols == 0 || line.chars().count() <= max_cols {
        return vec![line.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut cur_len = 0usize;
    for word in line.split_inclusive(' ') {
        let wlen = word.chars().count();
        if cur_len > 0 && cur_len + wlen > max_cols {
            out.push(current.trim_end().to_owned());
            current.clear();
            cur_len = 0;
        }
        if wlen > max_cols {
            let mut rest = word;
            while !rest.is_empty() {
                let mut take_bytes = 0usize;
                let mut take_chars = 0usize;
                for ch in rest.chars() {
                    if take_chars >= max_cols {
                        break;
                    }
                    take_bytes += ch.len_utf8();
                    take_chars += 1;
                }
                let (head, tail) = rest.split_at(take_bytes);
                if tail.is_empty() {
                    current.push_str(head);
                    cur_len = take_chars;
                } else {
                    out.push(head.to_owned());
                }
                rest = tail;
            }
        } else {
            current.push_str(word);
            cur_len += wlen;
        }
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

    #[test]
    fn unicode_case_insensitive_search_preserves_original_byte_offsets() {
        // 'İ' (U+0130, 2 UTF-8 bytes) lowercases to "i\u{0307}" (3 bytes),
        // 'K' (Kelvin sign, 3 bytes) lowercases to 'k' (1 byte).
        let text = "İSTANBUL Kelvin beta";
        let mut buf = PieceTableBuffer::new(text);
        let hits_kelvin = buf.find_all("kelvin", false);
        assert_eq!(hits_kelvin.len(), 1);
        assert_eq!(&text[hits_kelvin[0].0..hits_kelvin[0].1], "Kelvin");

        let hits_beta = buf.find_all("BETA", false);
        assert_eq!(hits_beta.len(), 1);
        assert_eq!(&text[hits_beta[0].0..hits_beta[0].1], "beta");

        assert_eq!(buf.replace_all("beta", "gamma", false), 1);
        assert_eq!(buf.to_string_raw(), "İSTANBUL Kelvin gamma");

        let w = word_range_at("hello world_2!", 8);
        assert_eq!(&"hello world_2!"[w.0..w.1], "world_2");
        assert_eq!(prev_word_boundary("hello world_2", 13), 6);
        assert_eq!(next_word_boundary("hello world_2", 0), 5);
    }

    #[test]
    fn utf16_find_nav_replace_range_devanagari_arabic_and_hard_wrap() {
        for enc in [TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
            let sample = "Hello नमस्ते 🚀\nLine 2";
            let bytes = enc.encode(sample).unwrap();
            let (decoded, det) = TextEncoding::decode(&bytes);
            assert_eq!(det, enc);
            assert_eq!(decoded, sample);
        }

        let dev = "नमस्ते";
        let g = next_grapheme_boundary(dev, 0);
        assert_eq!(&dev[..g], "न");
        let m_start = dev.find('म').unwrap();
        let gm = next_grapheme_boundary(dev, m_start);
        assert_eq!(&dev[m_start..gm], "म");
        let k = "क\u{093F}x";
        assert_eq!(&k[..next_grapheme_boundary(k, 0)], "क\u{093F}");
        let ar = "م\u{064E}x";
        assert_eq!(&ar[..next_grapheme_boundary(ar, 0)], "م\u{064E}");

        let mut buf = PieceTableBuffer::new("one two one three one");
        assert_eq!(buf.find_next("one", 0, true), Some(((0, 3), 1, 3)));
        assert_eq!(buf.find_next("one", 1, true), Some(((8, 11), 2, 3)));
        assert_eq!(buf.find_next("one", 19, true), Some(((0, 3), 1, 3)));
        assert_eq!(buf.find_prev("one", 8, true), Some(((0, 3), 1, 3)));
        assert_eq!(buf.find_prev("one", 0, true), Some(((18, 21), 3, 3)));

        let end = buf.replace_range(8, 11, "TWO");
        assert_eq!(end, 11);
        assert_eq!(buf.to_string_raw(), "one two TWO three one");
        assert!(buf.undo());
        assert_eq!(buf.to_string_raw(), "one two one three one");

        let long_tok = "abcdefghijklmnopqrstuvwxyz";
        let wrapped = wrap_line(long_tok, 10);
        assert_eq!(wrapped, vec!["abcdefghij", "klmnopqrst", "uvwxyz"]);

        let mut wb = PieceTableBuffer::new("foo foobar bar_foo Foo");
        assert_eq!(wb.find_all_opts("foo", false, false).len(), 4);
        assert_eq!(wb.find_all_opts("foo", false, true).len(), 2);
        assert_eq!(wb.find_all_opts("foo", true, true).len(), 1);
        assert_eq!(wb.replace_all_opts("foo", "baz", false, true), 2);
        assert_eq!(wb.to_string_raw(), "baz foobar bar_foo baz");
    }
}
