// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fast line-level syntax highlighting for plain-text and structured formats.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxLanguage {
    Plain,
    Markdown,
    Json,
    Xml,
    Yaml,
    Toml,
    Ini,
    Log,
}

impl SyntaxLanguage {
    pub fn from_extension(ext: &str) -> Self {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "md" | "markdown" => Self::Markdown,
            "json" | "jsonc" => Self::Json,
            "xml" | "html" | "svg" | "htm" => Self::Xml,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "ini" | "cfg" | "conf" => Self::Ini,
            "log" => Self::Log,
            _ => Self::Plain,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain Text",
            Self::Markdown => "Markdown",
            Self::Json => "JSON",
            Self::Xml => "XML",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Ini => "INI",
            Self::Log => "Log",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxToken {
    Plain,
    Heading,
    Keyword,
    StringLit,
    Number,
    Comment,
    Key,
    Punct,
    ErrorLevel,
    WarnLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub token: SyntaxToken,
}

/// Highlights a single line incrementally with zero cross-file allocations.
pub fn highlight_line(lang: SyntaxLanguage, line: &str) -> Vec<HighlightSpan> {
    if line.is_empty() || lang == SyntaxLanguage::Plain {
        return vec![HighlightSpan {
            start: 0,
            end: line.len(),
            token: SyntaxToken::Plain,
        }];
    }
    let trimmed = line.trim_start();
    match lang {
        SyntaxLanguage::Markdown => {
            if trimmed.starts_with('#') || trimmed.starts_with("```") {
                return vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Heading,
                }];
            }
            if trimmed.starts_with('>') {
                return vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Comment,
                }];
            }
            if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                let lead = line.len() - trimmed.len() + 2;
                return vec![
                    HighlightSpan {
                        start: 0,
                        end: lead,
                        token: SyntaxToken::Keyword,
                    },
                    HighlightSpan {
                        start: lead,
                        end: line.len(),
                        token: SyntaxToken::Plain,
                    },
                ];
            }
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                token: SyntaxToken::Plain,
            }]
        }
        SyntaxLanguage::Toml | SyntaxLanguage::Ini | SyntaxLanguage::Yaml => {
            if trimmed.starts_with('#') || (lang == SyntaxLanguage::Ini && trimmed.starts_with(';'))
            {
                return vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Comment,
                }];
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                return vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Heading,
                }];
            }
            let sep = if lang == SyntaxLanguage::Yaml {
                ':'
            } else {
                '='
            };
            if let Some(pos) = line.find(sep) {
                let val_start = pos + 1;
                let val_trim = line[val_start..].trim_start();
                let val_tok = if val_trim.starts_with('"') || val_trim.starts_with('\'') {
                    SyntaxToken::StringLit
                } else if val_trim == "true" || val_trim == "false" {
                    SyntaxToken::Keyword
                } else if val_trim.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    SyntaxToken::Number
                } else {
                    SyntaxToken::Plain
                };
                return vec![
                    HighlightSpan {
                        start: 0,
                        end: pos,
                        token: SyntaxToken::Key,
                    },
                    HighlightSpan {
                        start: pos,
                        end: val_start,
                        token: SyntaxToken::Punct,
                    },
                    HighlightSpan {
                        start: val_start,
                        end: line.len(),
                        token: val_tok,
                    },
                ];
            }
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                token: SyntaxToken::Plain,
            }]
        }
        SyntaxLanguage::Json => highlight_json_line(line),
        SyntaxLanguage::Xml => {
            if trimmed.starts_with("<!--") {
                vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Comment,
                }]
            } else if trimmed.starts_with('<') {
                vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Keyword,
                }]
            } else {
                vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    token: SyntaxToken::Plain,
                }]
            }
        }
        SyntaxLanguage::Log => {
            let tok = if line.contains("ERROR") || line.contains("FATAL") || line.contains("FAIL") {
                SyntaxToken::ErrorLevel
            } else if line.contains("WARN") {
                SyntaxToken::WarnLevel
            } else if line.contains("INFO") {
                SyntaxToken::Keyword
            } else {
                SyntaxToken::Plain
            };
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                token: tok,
            }]
        }
        SyntaxLanguage::Plain => unreachable!(),
    }
}

fn highlight_json_line(line: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let after = line[i..].trim_start();
            let tok = if after.starts_with(':') {
                SyntaxToken::Key
            } else {
                SyntaxToken::StringLit
            };
            spans.push(HighlightSpan {
                start,
                end: i.min(bytes.len()),
                token: tok,
            });
        } else if bytes[i].is_ascii_digit()
            || (bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                token: SyntaxToken::Number,
            });
        } else {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' && !bytes[i].is_ascii_digit() {
                i += 1;
            }
            let word = line[start..i].trim();
            let tok = if matches!(word, "true" | "false" | "null") {
                SyntaxToken::Keyword
            } else {
                SyntaxToken::Punct
            };
            spans.push(HighlightSpan {
                start,
                end: i,
                token: tok,
            });
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_all_supported_formats() {
        assert_eq!(
            SyntaxLanguage::from_extension("md"),
            SyntaxLanguage::Markdown
        );
        assert_eq!(
            highlight_line(SyntaxLanguage::Markdown, "# Title")[0].token,
            SyntaxToken::Heading
        );
        assert_eq!(
            highlight_line(SyntaxLanguage::Toml, "key = \"val\"")[0].token,
            SyntaxToken::Key
        );
        let json_line = "  \"name\": \"dl\",";
        let jspans = highlight_line(SyntaxLanguage::Json, json_line);
        assert!(jspans
            .iter()
            .any(|s| s.token == SyntaxToken::Key && &json_line[s.start..s.end] == "\"name\""));
        assert_eq!(
            highlight_line(SyntaxLanguage::Log, "[ERROR] failed")[0].token,
            SyntaxToken::ErrorLevel
        );
        assert_eq!(
            highlight_line(SyntaxLanguage::Yaml, "# comment")[0].token,
            SyntaxToken::Comment
        );
    }
}
