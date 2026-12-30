// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-destructive Markdown block and inline parser for live editor/preview
//! split mode (headings, paragraphs, ordered/unordered/task lists, blockquotes,
//! fenced code blocks, tables, horizontal rules, emphasis, code, and links).

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link { label: String, url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    ListItem(String),
    OrderedListItem {
        index: usize,
        text: String,
    },
    TaskItem {
        checked: bool,
        text: String,
    },
    BlockQuote(String),
    CodeBlock {
        lang: String,
        code: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

fn split_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_owned())
        .collect()
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') && !t.contains('-') {
        return false;
    }
    let cells = split_table_row(t);
    !cells.is_empty()
        && cells.iter().all(|c| {
            !c.is_empty()
                && c.chars()
                    .all(|ch| ch == '-' || ch == ':' || ch.is_whitespace())
                && c.contains('-')
        })
}

fn parse_ordered_item(trimmed: &str) -> Option<(usize, String)> {
    let dot = trimmed.find(". ")?;
    let num_str = &trimmed[..dot];
    if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let idx = num_str.parse::<usize>().ok()?;
    Some((idx, trimmed[dot + 2..].to_owned()))
}

pub fn parse_markdown(source: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines = Vec::new();

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(MarkdownBlock::CodeBlock {
                    lang: std::mem::take(&mut code_lang),
                    code: code_lines.join("\n"),
                });
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
                code_lang = rest.trim().to_owned();
            }
            i += 1;
            continue;
        }
        if in_code {
            code_lines.push(raw.to_owned());
            i += 1;
            continue;
        }
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(MarkdownBlock::Rule);
            i += 1;
            continue;
        }
        // GFM-style table: header row followed by separator row.
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_row(trimmed);
            let mut rows = Vec::new();
            i += 2;
            while i < lines.len() {
                let r = lines[i].trim();
                if r.is_empty() || !r.contains('|') {
                    break;
                }
                rows.push(split_table_row(r));
                i += 1;
            }
            blocks.push(MarkdownBlock::Table { headers, rows });
            continue;
        }
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count().min(6) as u8;
            if trimmed.len() == level as usize
                || trimmed.as_bytes().get(level as usize) == Some(&b' ')
            {
                let text = trimmed[level as usize..].trim().to_owned();
                blocks.push(MarkdownBlock::Heading { level, text });
                i += 1;
                continue;
            }
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
        {
            blocks.push(MarkdownBlock::TaskItem {
                checked: true,
                text: rest.to_owned(),
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [ ] ")
            .or_else(|| trimmed.strip_prefix("* [ ] "))
        {
            blocks.push(MarkdownBlock::TaskItem {
                checked: false,
                text: rest.to_owned(),
            });
            i += 1;
            continue;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(MarkdownBlock::ListItem(item.to_owned()));
            i += 1;
            continue;
        }
        if let Some((index, text)) = parse_ordered_item(trimmed) {
            blocks.push(MarkdownBlock::OrderedListItem { index, text });
            i += 1;
            continue;
        }
        if let Some(q) = trimmed.strip_prefix("> ") {
            blocks.push(MarkdownBlock::BlockQuote(q.to_owned()));
            i += 1;
            continue;
        }
        blocks.push(MarkdownBlock::Paragraph(trimmed.to_owned()));
        i += 1;
    }
    if in_code && !code_lines.is_empty() {
        blocks.push(MarkdownBlock::CodeBlock {
            lang: code_lang,
            code: code_lines.join("\n"),
        });
    }
    blocks
}

/// Parses inline Markdown spans (`**bold**`, `*italic*`, `` `code` ``, `[label](url)`).
pub fn parse_inline(text: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut Vec<InlineSpan>| {
        if !plain.is_empty() {
            out.push(InlineSpan::Text(std::mem::take(plain)));
        }
    };
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                if end > 0 {
                    flush(&mut plain, &mut out);
                    out.push(InlineSpan::Bold(after[..end].to_owned()));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                flush(&mut plain, &mut out);
                out.push(InlineSpan::Code(after[..end].to_owned()));
                i += 1 + end + 1;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('*') {
            if !after.starts_with('*') && !after.starts_with(' ') {
                if let Some(end) = after.find('*') {
                    if end > 0 {
                        flush(&mut plain, &mut out);
                        out.push(InlineSpan::Italic(after[..end].to_owned()));
                        i += 1 + end + 1;
                        continue;
                    }
                }
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(br) = after.find("](") {
                let url_rest = &after[br + 2..];
                if let Some(rp) = url_rest.find(')') {
                    flush(&mut plain, &mut out);
                    out.push(InlineSpan::Link {
                        label: after[..br].to_owned(),
                        url: url_rest[..rp].to_owned(),
                    });
                    i += 1 + br + 2 + rp + 1;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut plain, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_tasks_tables_quotes_rules_code_and_inline() {
        let md = "# Title\n- item\n- [x] done\n- [ ] todo\n1. first\n> quote\n---\n| Col A | Col B |\n| --- | --- |\n| 1 | 2 |\n```rust\nfn main() {}\n```\nHello";
        let blocks = parse_markdown(md);
        assert!(matches!(&blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "Title"));
        assert!(matches!(&blocks[1], MarkdownBlock::ListItem(t) if t == "item"));
        assert!(
            matches!(&blocks[2], MarkdownBlock::TaskItem { checked: true, text } if text == "done")
        );
        assert!(
            matches!(&blocks[3], MarkdownBlock::TaskItem { checked: false, text } if text == "todo")
        );
        assert!(
            matches!(&blocks[4], MarkdownBlock::OrderedListItem { index: 1, text } if text == "first")
        );
        assert!(matches!(&blocks[5], MarkdownBlock::BlockQuote(t) if t == "quote"));
        assert!(matches!(blocks[6], MarkdownBlock::Rule));
        assert!(matches!(
            &blocks[7],
            MarkdownBlock::Table { headers, rows }
                if headers == &["Col A", "Col B"] && rows.len() == 1 && rows[0] == ["1", "2"]
        ));
        assert!(
            matches!(&blocks[8], MarkdownBlock::CodeBlock { lang, code } if lang == "rust" && code.contains("fn main"))
        );
        assert!(matches!(&blocks[9], MarkdownBlock::Paragraph(t) if t == "Hello"));

        let inline = parse_inline("a **bold** *em* `code` [DL](https://example.org)");
        assert_eq!(
            inline,
            vec![
                InlineSpan::Text("a ".into()),
                InlineSpan::Bold("bold".into()),
                InlineSpan::Text(" ".into()),
                InlineSpan::Italic("em".into()),
                InlineSpan::Text(" ".into()),
                InlineSpan::Code("code".into()),
                InlineSpan::Text(" ".into()),
                InlineSpan::Link {
                    label: "DL".into(),
                    url: "https://example.org".into()
                },
            ]
        );
    }
}
