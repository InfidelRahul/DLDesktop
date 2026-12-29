// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-destructive Markdown block parser for live editor/preview split mode.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    ListItem(String),
    BlockQuote(String),
    CodeBlock { lang: String, code: String },
    Rule,
}

pub fn parse_markdown(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines = Vec::new();

    for raw in source.lines() {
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
            continue;
        }
        if in_code {
            code_lines.push(raw.to_owned());
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "---" || trimmed == "***" {
            blocks.push(MarkdownBlock::Rule);
            continue;
        }
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count().min(6) as u8;
            let text = trimmed[level as usize..].trim().to_owned();
            blocks.push(MarkdownBlock::Heading { level, text });
            continue;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(MarkdownBlock::ListItem(item.to_owned()));
            continue;
        }
        if let Some(q) = trimmed.strip_prefix("> ") {
            blocks.push(MarkdownBlock::BlockQuote(q.to_owned()));
            continue;
        }
        blocks.push(MarkdownBlock::Paragraph(trimmed.to_owned()));
    }
    if in_code && !code_lines.is_empty() {
        blocks.push(MarkdownBlock::CodeBlock {
            lang: code_lang,
            code: code_lines.join("\n"),
        });
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_quotes_rules_and_code_fences() {
        let md = "# Title\n- item\n> quote\n---\n```rust\nfn main() {}\n```\nHello";
        let blocks = parse_markdown(md);
        assert!(matches!(&blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "Title"));
        assert!(matches!(&blocks[1], MarkdownBlock::ListItem(t) if t == "item"));
        assert!(matches!(&blocks[2], MarkdownBlock::BlockQuote(t) if t == "quote"));
        assert!(matches!(blocks[3], MarkdownBlock::Rule));
        assert!(
            matches!(&blocks[4], MarkdownBlock::CodeBlock { lang, code } if lang == "rust" && code.contains("fn main"))
        );
        assert!(matches!(&blocks[5], MarkdownBlock::Paragraph(t) if t == "Hello"));
    }
}
