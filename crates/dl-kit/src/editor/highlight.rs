// SPDX-License-Identifier: MIT OR Apache-2.0
//! Extensible line-level syntax highlighting supporting 18 languages with
//! inline multi-span tokenization (keywords, types, strings, numbers, comments,
//! keys, punctuation, headings, and log levels).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyntaxLanguage {
    Plain,
    Markdown,
    Rust,
    Toml,
    Json,
    Yaml,
    Xml,
    Html,
    Css,
    JavaScript,
    TypeScript,
    Python,
    Shell,
    Sql,
    C,
    Cpp,
    Ini,
    Log,
}

/// Declarative grammar metadata making language registration extensible.
#[derive(Clone, Copy, Debug)]
pub struct LanguageDefinition {
    pub lang: SyntaxLanguage,
    pub label: &'static str,
    pub extensions: &'static [&'static str],
    pub line_comment: Option<&'static str>,
    pub alt_line_comment: Option<&'static str>,
    pub block_comment: Option<(&'static str, &'static str)>,
    pub keywords: &'static [&'static str],
    pub types: &'static [&'static str],
    pub case_insensitive_keywords: bool,
}

static LANGUAGE_DEFS: &[LanguageDefinition] = &[
    LanguageDefinition {
        lang: SyntaxLanguage::Plain,
        label: "Plain Text",
        extensions: &["txt", "text", "readme"],
        line_comment: None,
        alt_line_comment: None,
        block_comment: None,
        keywords: &[],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Markdown,
        label: "Markdown",
        extensions: &["md", "markdown", "mdown"],
        line_comment: None,
        alt_line_comment: None,
        block_comment: Some(("<!--", "-->")),
        keywords: &[],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Rust,
        label: "Rust",
        extensions: &["rs"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
            "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
            "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while",
        ],
        types: &[
            "bool", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "str", "u8",
            "u16", "u32", "u64", "u128", "usize", "Option", "Result", "String", "Vec", "Box", "Rc",
            "Arc",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Toml,
        label: "TOML",
        extensions: &["toml"],
        line_comment: Some("#"),
        alt_line_comment: None,
        block_comment: None,
        keywords: &["true", "false"],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Json,
        label: "JSON",
        extensions: &["json", "jsonc"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: None,
        keywords: &["true", "false", "null"],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Yaml,
        label: "YAML",
        extensions: &["yaml", "yml"],
        line_comment: Some("#"),
        alt_line_comment: None,
        block_comment: None,
        keywords: &["true", "false", "null", "yes", "no"],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Xml,
        label: "XML",
        extensions: &["xml", "svg", "xhtml", "plist"],
        line_comment: None,
        alt_line_comment: None,
        block_comment: Some(("<!--", "-->")),
        keywords: &[],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Html,
        label: "HTML",
        extensions: &["html", "htm"],
        line_comment: None,
        alt_line_comment: None,
        block_comment: Some(("<!--", "-->")),
        keywords: &[
            "html", "head", "body", "div", "span", "section", "header", "footer", "nav", "main",
            "article", "aside", "button", "input", "form", "label", "script", "style", "link",
            "meta", "title", "table", "thead", "tbody", "tr", "th", "td", "ul", "ol", "li", "a",
            "p", "h1", "h2", "h3", "h4", "h5", "h6", "img", "svg", "canvas",
        ],
        types: &[],
        case_insensitive_keywords: true,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Css,
        label: "CSS",
        extensions: &["css", "scss"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "display",
            "position",
            "color",
            "background",
            "border",
            "margin",
            "padding",
            "width",
            "height",
            "font",
            "flex",
            "grid",
            "gap",
            "opacity",
            "transform",
            "transition",
            "z-index",
            "overflow",
            "align-items",
            "justify-content",
            "important",
            "none",
            "auto",
            "solid",
            "relative",
            "absolute",
            "fixed",
        ],
        types: &[
            "px", "rem", "em", "vh", "vw", "rgb", "rgba", "hsl", "var", "calc",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::JavaScript,
        label: "JavaScript",
        extensions: &["js", "mjs", "cjs", "jsx"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "default",
            "delete",
            "do",
            "else",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "import",
            "in",
            "instanceof",
            "let",
            "new",
            "null",
            "of",
            "return",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
        ],
        types: &[
            "Array", "Object", "Promise", "Map", "Set", "String", "Number", "Boolean",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::TypeScript,
        label: "TypeScript",
        extensions: &["ts", "mts", "cts", "tsx"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "as",
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "declare",
            "default",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "interface",
            "is",
            "keyof",
            "let",
            "namespace",
            "new",
            "null",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "return",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "void",
            "while",
        ],
        types: &[
            "any", "boolean", "never", "number", "object", "string", "symbol", "unknown", "Array",
            "Promise", "Record", "Partial", "Readonly", "Map", "Set",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Python,
        label: "Python",
        extensions: &["py", "pyw", "pyi"],
        line_comment: Some("#"),
        alt_line_comment: None,
        block_comment: None,
        keywords: &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
            "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
            "self", "True", "try", "while", "with", "yield",
        ],
        types: &[
            "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Shell,
        label: "Shell",
        extensions: &["sh", "bash", "zsh", "fish"],
        line_comment: Some("#"),
        alt_line_comment: None,
        block_comment: None,
        keywords: &[
            "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if",
            "in", "local", "readonly", "return", "select", "then", "time", "unset", "until",
            "while", "echo", "exit", "cd", "set", "source", "true", "false",
        ],
        types: &[],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Sql,
        label: "SQL",
        extensions: &["sql"],
        line_comment: Some("--"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "select",
            "from",
            "where",
            "insert",
            "into",
            "values",
            "update",
            "set",
            "delete",
            "create",
            "table",
            "drop",
            "alter",
            "index",
            "join",
            "inner",
            "left",
            "right",
            "outer",
            "on",
            "as",
            "and",
            "or",
            "not",
            "null",
            "is",
            "in",
            "like",
            "order",
            "by",
            "group",
            "having",
            "limit",
            "offset",
            "distinct",
            "primary",
            "key",
            "foreign",
            "references",
            "default",
            "union",
            "all",
            "begin",
            "commit",
            "rollback",
            "true",
            "false",
        ],
        types: &[
            "int",
            "integer",
            "bigint",
            "text",
            "varchar",
            "char",
            "boolean",
            "real",
            "float",
            "double",
            "numeric",
            "blob",
            "date",
            "timestamp",
            "uuid",
            "jsonb",
        ],
        case_insensitive_keywords: true,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::C,
        label: "C",
        extensions: &["c", "h"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "auto", "break", "case", "const", "continue", "default", "do", "else", "enum",
            "extern", "for", "goto", "if", "inline", "register", "restrict", "return", "sizeof",
            "static", "struct", "switch", "typedef", "union", "volatile", "while", "NULL",
        ],
        types: &[
            "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned",
            "size_t", "ssize_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int32_t",
            "int64_t", "bool",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Cpp,
        label: "C++",
        extensions: &["cpp", "cc", "cxx", "hpp", "hh", "hxx"],
        line_comment: Some("//"),
        alt_line_comment: None,
        block_comment: Some(("/*", "*/")),
        keywords: &[
            "alignas",
            "alignof",
            "auto",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "constexpr",
            "continue",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "explicit",
            "extern",
            "false",
            "for",
            "friend",
            "if",
            "inline",
            "namespace",
            "new",
            "noexcept",
            "nullptr",
            "operator",
            "override",
            "private",
            "protected",
            "public",
            "return",
            "sizeof",
            "static",
            "struct",
            "switch",
            "template",
            "this",
            "throw",
            "true",
            "try",
            "typedef",
            "typename",
            "using",
            "virtual",
            "volatile",
            "while",
        ],
        types: &[
            "void",
            "bool",
            "char",
            "short",
            "int",
            "long",
            "float",
            "double",
            "size_t",
            "string",
            "vector",
            "unique_ptr",
            "shared_ptr",
            "optional",
            "variant",
            "map",
        ],
        case_insensitive_keywords: false,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Ini,
        label: "INI",
        extensions: &["ini", "cfg", "conf", "desktop"],
        line_comment: Some("#"),
        alt_line_comment: Some(";"),
        block_comment: None,
        keywords: &["true", "false"],
        types: &[],
        case_insensitive_keywords: true,
    },
    LanguageDefinition {
        lang: SyntaxLanguage::Log,
        label: "Log",
        extensions: &["log"],
        line_comment: None,
        alt_line_comment: None,
        block_comment: None,
        keywords: &[],
        types: &[],
        case_insensitive_keywords: false,
    },
];

pub fn all_languages() -> &'static [LanguageDefinition] {
    LANGUAGE_DEFS
}

pub fn language_definition(lang: SyntaxLanguage) -> &'static LanguageDefinition {
    LANGUAGE_DEFS
        .iter()
        .find(|d| d.lang == lang)
        .unwrap_or(&LANGUAGE_DEFS[0])
}

impl SyntaxLanguage {
    pub const ALL: [Self; 18] = [
        Self::Plain,
        Self::Markdown,
        Self::Rust,
        Self::Toml,
        Self::Json,
        Self::Yaml,
        Self::Xml,
        Self::Html,
        Self::Css,
        Self::JavaScript,
        Self::TypeScript,
        Self::Python,
        Self::Shell,
        Self::Sql,
        Self::C,
        Self::Cpp,
        Self::Ini,
        Self::Log,
    ];

    pub fn from_extension(ext: &str) -> Self {
        let low = ext.trim_start_matches('.').to_ascii_lowercase();
        for def in LANGUAGE_DEFS {
            if def.extensions.contains(&low.as_str()) {
                return def.lang;
            }
        }
        Self::Plain
    }

    /// Resolves a language from either a fenced-code-block name (e.g. `"rust"`,
    /// `"python"`, `"bash"`) or a file extension (e.g. `"rs"`, `"py"`, `"sh"`).
    pub fn from_name_or_ext(name: &str) -> Self {
        let low = name.trim().trim_start_matches('.').to_ascii_lowercase();
        match low.as_str() {
            "rust" => Self::Rust,
            "markdown" | "md" => Self::Markdown,
            "python" | "py" => Self::Python,
            "javascript" | "js" | "jsx" | "node" => Self::JavaScript,
            "typescript" | "ts" | "tsx" => Self::TypeScript,
            "shell" | "sh" | "bash" | "zsh" | "fish" | "console" => Self::Shell,
            "c++" | "cpp" | "cxx" => Self::Cpp,
            "c" => Self::C,
            "sql" | "postgres" | "sqlite" => Self::Sql,
            "html" | "htm" => Self::Html,
            "xml" | "svg" => Self::Xml,
            "css" | "scss" => Self::Css,
            "json" | "jsonc" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "ini" | "cfg" | "conf" => Self::Ini,
            "log" => Self::Log,
            "plain" | "text" | "txt" => Self::Plain,
            other => Self::from_extension(other),
        }
    }

    pub fn from_filename(name: &str) -> Self {
        let low = name.to_ascii_lowercase();
        if low == "makefile" || low == "dockerfile" || low == ".bashrc" || low == ".zshrc" {
            return Self::Shell;
        }
        if let Some((_, ext)) = name.rsplit_once('.') {
            Self::from_extension(ext)
        } else {
            Self::Plain
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        language_definition(self).label
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxToken {
    Plain,
    Heading,
    Keyword,
    TypeName,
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

/// Highlights a single line incrementally, returning contiguous non-overlapping
/// spans covering `0..line.len()` with zero cross-file allocations.
pub fn highlight_line(lang: SyntaxLanguage, line: &str) -> Vec<HighlightSpan> {
    if line.is_empty() || lang == SyntaxLanguage::Plain {
        return vec![HighlightSpan {
            start: 0,
            end: line.len(),
            token: SyntaxToken::Plain,
        }];
    }
    match lang {
        SyntaxLanguage::Markdown => highlight_markdown_line(line),
        SyntaxLanguage::Toml | SyntaxLanguage::Ini | SyntaxLanguage::Yaml => {
            highlight_kv_line(lang, line)
        }
        SyntaxLanguage::Json => highlight_json_line(line),
        SyntaxLanguage::Xml | SyntaxLanguage::Html => highlight_markup_line(lang, line),
        SyntaxLanguage::Log => highlight_log_line(line),
        SyntaxLanguage::Plain => unreachable!(),
        _ => highlight_code_line(language_definition(lang), line),
    }
}

fn highlight_markdown_line(line: &str) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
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
        let lead = indent + 2;
        let mut out = vec![HighlightSpan {
            start: 0,
            end: lead,
            token: SyntaxToken::Keyword,
        }];
        out.extend(highlight_markdown_inline(&line[lead..], lead));
        return out;
    }
    highlight_markdown_inline(line, 0)
}

fn highlight_markdown_inline(slice: &str, base: usize) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let bytes = slice.as_bytes();
    let mut i = 0;
    let mut plain_start = 0;
    let flush = |spans: &mut Vec<HighlightSpan>, ps: usize, pe: usize| {
        if pe > ps {
            spans.push(HighlightSpan {
                start: base + ps,
                end: base + pe,
                token: SyntaxToken::Plain,
            });
        }
    };
    while i < bytes.len() {
        if bytes[i] == b'`' {
            flush(&mut spans, plain_start, i);
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'`' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            spans.push(HighlightSpan {
                start: base + start,
                end: base + i,
                token: SyntaxToken::StringLit,
            });
            plain_start = i;
        } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'*') {
            flush(&mut spans, plain_start, i);
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'*') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            spans.push(HighlightSpan {
                start: base + start,
                end: base + i,
                token: SyntaxToken::Keyword,
            });
            plain_start = i;
        } else if bytes[i] == b'[' {
            if let Some(close_br) = slice[i..].find("](") {
                let url_off = i + close_br + 2;
                if let Some(close_p) = slice[url_off..].find(')') {
                    flush(&mut spans, plain_start, i);
                    spans.push(HighlightSpan {
                        start: base + i,
                        end: base + i + close_br + 1,
                        token: SyntaxToken::Key,
                    });
                    let end = url_off + close_p + 1;
                    spans.push(HighlightSpan {
                        start: base + i + close_br + 1,
                        end: base + end,
                        token: SyntaxToken::Comment,
                    });
                    i = end;
                    plain_start = i;
                    continue;
                }
            }
            i += 1;
        } else {
            let ch_len = slice[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
    }
    flush(&mut spans, plain_start, bytes.len());
    if spans.is_empty() {
        spans.push(HighlightSpan {
            start: base,
            end: base + bytes.len(),
            token: SyntaxToken::Plain,
        });
    }
    spans
}

fn highlight_kv_line(lang: SyntaxLanguage, line: &str) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') || (lang == SyntaxLanguage::Ini && trimmed.starts_with(';')) {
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
        } else if val_trim == "true" || val_trim == "false" || val_trim == "null" {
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

fn highlight_markup_line(lang: SyntaxLanguage, line: &str) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("<!--") {
        return vec![HighlightSpan {
            start: 0,
            end: line.len(),
            token: SyntaxToken::Comment,
        }];
    }
    let def = language_definition(lang);
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i;
            i += 1;
            if i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'!' || bytes[i] == b'?') {
                i += 1;
            }
            let name_start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b':')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: name_start,
                token: SyntaxToken::Punct,
            });
            if i > name_start {
                let tag = &line[name_start..i];
                let tok = if def.keywords.is_empty()
                    || def.keywords.iter().any(|k| k.eq_ignore_ascii_case(tag))
                {
                    SyntaxToken::Keyword
                } else {
                    SyntaxToken::TypeName
                };
                spans.push(HighlightSpan {
                    start: name_start,
                    end: i,
                    token: tok,
                });
            }
            // Scan attributes until '>'.
            while i < bytes.len() && bytes[i] != b'>' {
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    let q = bytes[i];
                    let s = i;
                    i += 1;
                    while i < bytes.len() && bytes[i] != q {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    spans.push(HighlightSpan {
                        start: s,
                        end: i,
                        token: SyntaxToken::StringLit,
                    });
                } else if bytes[i].is_ascii_alphabetic() {
                    let s = i;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || bytes[i] == b'-'
                            || bytes[i] == b':')
                    {
                        i += 1;
                    }
                    spans.push(HighlightSpan {
                        start: s,
                        end: i,
                        token: SyntaxToken::Key,
                    });
                } else {
                    let s = i;
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                    spans.push(HighlightSpan {
                        start: s,
                        end: i,
                        token: SyntaxToken::Punct,
                    });
                }
            }
            if i < bytes.len() && bytes[i] == b'>' {
                spans.push(HighlightSpan {
                    start: i,
                    end: i + 1,
                    token: SyntaxToken::Punct,
                });
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                token: SyntaxToken::Plain,
            });
        }
    }
    spans
}

fn highlight_log_line(line: &str) -> Vec<HighlightSpan> {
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
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            let after = line[i.min(bytes.len())..].trim_start();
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
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                token: SyntaxToken::Number,
            });
        } else if bytes[i].is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word = &line[start..i];
            let tok = if matches!(word, "true" | "false" | "null") {
                SyntaxToken::Keyword
            } else {
                SyntaxToken::Plain
            };
            spans.push(HighlightSpan {
                start,
                end: i,
                token: tok,
            });
        } else {
            let start = i;
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
            spans.push(HighlightSpan {
                start,
                end: i,
                token: SyntaxToken::Punct,
            });
        }
    }
    spans
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn highlight_code_line(def: &LanguageDefinition, line: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    // Preprocessor / macro directives in C/C++.
    let trimmed = line.trim_start();
    if matches!(def.lang, SyntaxLanguage::C | SyntaxLanguage::Cpp) && trimmed.starts_with('#') {
        return vec![HighlightSpan {
            start: 0,
            end: line.len(),
            token: SyntaxToken::Key,
        }];
    }

    while i < bytes.len() {
        let rest = &line[i..];
        // Line comment
        if let Some(lc) = def.line_comment {
            if rest.starts_with(lc) {
                spans.push(HighlightSpan {
                    start: i,
                    end: line.len(),
                    token: SyntaxToken::Comment,
                });
                break;
            }
        }
        if let Some(lc) = def.alt_line_comment {
            if rest.starts_with(lc) {
                spans.push(HighlightSpan {
                    start: i,
                    end: line.len(),
                    token: SyntaxToken::Comment,
                });
                break;
            }
        }
        // Block comment (single-line)
        if let Some((open, close)) = def.block_comment {
            if let Some(after_open) = rest.strip_prefix(open) {
                let start = i;
                let end = after_open
                    .find(close)
                    .map(|p| start + open.len() + p + close.len())
                    .unwrap_or(line.len());
                spans.push(HighlightSpan {
                    start,
                    end,
                    token: SyntaxToken::Comment,
                });
                i = end;
                continue;
            }
        }
        // String literal
        if matches!(bytes[i], b'"' | b'\'' | b'`') {
            let quote = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            spans.push(HighlightSpan {
                start,
                end: i.min(bytes.len()),
                token: SyntaxToken::StringLit,
            });
            continue;
        }
        // Number literal
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                token: SyntaxToken::Number,
            });
            continue;
        }
        // Identifier / keyword / type
        if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len()
                && (if def.lang == SyntaxLanguage::Css {
                    is_ident_cont(bytes[i])
                } else {
                    bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_'
                })
            {
                i += 1;
            }
            let word = &line[start..i];
            let is_kw = if def.case_insensitive_keywords {
                def.keywords.iter().any(|k| k.eq_ignore_ascii_case(word))
            } else {
                def.keywords.contains(&word)
            };
            let is_ty = if def.case_insensitive_keywords {
                def.types.iter().any(|t| t.eq_ignore_ascii_case(word))
            } else {
                def.types.contains(&word)
                    || (def.lang == SyntaxLanguage::Rust
                        && word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && word.len() > 1)
            };
            let tok = if is_kw {
                SyntaxToken::Keyword
            } else if is_ty {
                SyntaxToken::TypeName
            } else {
                SyntaxToken::Plain
            };
            spans.push(HighlightSpan {
                start,
                end: i,
                token: tok,
            });
            continue;
        }
        // Whitespace / punctuation
        let start = i;
        let is_ws = bytes[i].is_ascii_whitespace();
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
        spans.push(HighlightSpan {
            start,
            end: i,
            token: if is_ws {
                SyntaxToken::Plain
            } else {
                SyntaxToken::Punct
            },
        });
    }
    coalesce_spans(spans)
}

fn coalesce_spans(raw: Vec<HighlightSpan>) -> Vec<HighlightSpan> {
    let mut out: Vec<HighlightSpan> = Vec::with_capacity(raw.len());
    for sp in raw {
        if sp.end <= sp.start {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.token == sp.token && last.end == sp.start {
                last.end = sp.end;
                continue;
            }
        }
        out.push(sp);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_at_least_18_languages_and_inline_spans() {
        assert_eq!(SyntaxLanguage::ALL.len(), 18);
        assert_eq!(all_languages().len(), 18);

        let exts = [
            ("txt", SyntaxLanguage::Plain),
            ("md", SyntaxLanguage::Markdown),
            ("rs", SyntaxLanguage::Rust),
            ("toml", SyntaxLanguage::Toml),
            ("json", SyntaxLanguage::Json),
            ("yaml", SyntaxLanguage::Yaml),
            ("xml", SyntaxLanguage::Xml),
            ("html", SyntaxLanguage::Html),
            ("css", SyntaxLanguage::Css),
            ("js", SyntaxLanguage::JavaScript),
            ("ts", SyntaxLanguage::TypeScript),
            ("py", SyntaxLanguage::Python),
            ("sh", SyntaxLanguage::Shell),
            ("sql", SyntaxLanguage::Sql),
            ("c", SyntaxLanguage::C),
            ("cpp", SyntaxLanguage::Cpp),
            ("ini", SyntaxLanguage::Ini),
            ("log", SyntaxLanguage::Log),
        ];
        for (ext, expected) in exts {
            assert_eq!(SyntaxLanguage::from_extension(ext), expected, "ext={ext}");
        }

        let rs_line = "pub fn answer() -> i32 { 42 } // ok";
        let rs = highlight_line(SyntaxLanguage::Rust, rs_line);
        assert!(rs
            .iter()
            .any(|s| s.token == SyntaxToken::Keyword && &rs_line[s.start..s.end] == "pub"));
        assert!(rs
            .iter()
            .any(|s| s.token == SyntaxToken::TypeName && &rs_line[s.start..s.end] == "i32"));
        assert!(rs
            .iter()
            .any(|s| s.token == SyntaxToken::Number && &rs_line[s.start..s.end] == "42"));
        assert!(rs
            .iter()
            .any(|s| s.token == SyntaxToken::Comment && rs_line[s.start..s.end].starts_with("//")));

        let sql_line = "SELECT id FROM users WHERE active = true;";
        let sql = highlight_line(SyntaxLanguage::Sql, sql_line);
        assert!(sql
            .iter()
            .any(|s| s.token == SyntaxToken::Keyword && &sql_line[s.start..s.end] == "SELECT"));

        let html_line = "<div class=\"card\">hi</div>";
        let html = highlight_line(SyntaxLanguage::Html, html_line);
        assert!(html
            .iter()
            .any(|s| s.token == SyntaxToken::Keyword && &html_line[s.start..s.end] == "div"));
        assert!(
            html.iter()
                .any(|s| s.token == SyntaxToken::StringLit
                    && &html_line[s.start..s.end] == "\"card\"")
        );

        let py_line = "def greet(name: str): return \"hi\"";
        let py = highlight_line(SyntaxLanguage::Python, py_line);
        assert!(py
            .iter()
            .any(|s| s.token == SyntaxToken::Keyword && &py_line[s.start..s.end] == "def"));
        assert!(py
            .iter()
            .any(|s| s.token == SyntaxToken::TypeName && &py_line[s.start..s.end] == "str"));
        assert!(py
            .iter()
            .any(|s| s.token == SyntaxToken::StringLit && &py_line[s.start..s.end] == "\"hi\""));

        let json_line = "  \"name\": \"dl\",";
        let jspans = highlight_line(SyntaxLanguage::Json, json_line);
        assert!(jspans
            .iter()
            .any(|s| s.token == SyntaxToken::Key && &json_line[s.start..s.end] == "\"name\""));
        assert_eq!(
            highlight_line(SyntaxLanguage::Log, "[ERROR] failed")[0].token,
            SyntaxToken::ErrorLevel
        );
    }
}
