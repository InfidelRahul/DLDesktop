// SPDX-License-Identifier: MIT OR Apache-2.0
//! Terminal CLI argument parsing and validation for `dl-edit`.
//!
//! Indexing convention: `--line` (`-l`) and `--column` (`-c`) are **1-indexed**
//! (`--line 1 --column 1` positions the cursor at the start of the document).

use std::env;
use std::path::{Path, PathBuf};

use dl_kit::sdk::editor::TextEncoding;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WindowPolicy {
    #[default]
    Auto,
    NewWindow,
    ReuseWindow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliAction {
    Help,
    Version,
    Open(LaunchOptions),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub files: Vec<PathBuf>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub read_only: bool,
    pub encoding: Option<TextEncoding>,
    pub stdin: bool,
    pub wait: bool,
    pub window_policy: WindowPolicy,
}

pub fn usage_text() -> &'static str {
    "\
DL-Edit — First-party DLDesktop text and code editor

USAGE:
    dl-edit [OPTIONS] [FILE...]
    command | dl-edit -

OPTIONS:
    -l, --line <N>        Move cursor to 1-indexed line N
    -c, --column <N>      Move cursor to 1-indexed column N
        --readonly        Open documents in read-only mode
        --encoding <ENC>  Force encoding (utf-8, utf-8-bom, iso-8859-1, utf-16le, utf-16be)
        --new-window      Always launch a separate window/instance
        --reuse-window    Forward request to an existing running instance
    -w, --wait            Wait until opened document(s) are closed before exiting
        --stdin, -        Read document content from standard input
    -h, --help            Print this help message and exit
    -V, --version         Print version information and exit
    --                    Treat remaining arguments as file paths

EXAMPLES:
    dl-edit README.md
    dl-edit --line 120 --column 8 src/main.rs
    dl-edit --readonly /etc/hosts
    cat application.log | dl-edit -
    sudo dl-edit /etc/example.conf
    EDITOR=\"dl-edit --wait\" sudoedit /etc/example.conf
"
}

fn parse_positive_usize(flag: &str, raw: &str) -> Result<usize, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "invalid value {raw:?} for {flag}: expected positive integer"
        ));
    }
    let val = raw
        .parse::<usize>()
        .map_err(|_| format!("value {raw:?} out of range for {flag}"))?;
    if val == 0 {
        return Err(format!("{flag} is 1-indexed and must be >= 1"));
    }
    Ok(val)
}

fn parse_encoding(raw: &str) -> Result<TextEncoding, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Ok(TextEncoding::Utf8),
        "utf-8-bom" | "utf8-bom" | "utf8bom" => Ok(TextEncoding::Utf8Bom),
        "iso-8859-1" | "iso8859-1" | "latin-1" | "latin1" => Ok(TextEncoding::Latin1),
        "utf-16le" | "utf-16-le" | "utf16le" | "utf-16" | "utf16" => Ok(TextEncoding::Utf16Le),
        "utf-16be" | "utf-16-be" | "utf16be" => Ok(TextEncoding::Utf16Be),
        other => Err(format!(
            "unsupported encoding {other:?} (expected: utf-8, utf-8-bom, iso-8859-1, utf-16le, utf-16be)"
        )),
    }
}

/// Parses raw command-line arguments (excluding `argv[0]`).
pub fn parse_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let mut opts = LaunchOptions::default();
    let mut i = 0;
    let mut after_double_dash = false;

    while i < items.len() {
        let arg = &items[i];
        if after_double_dash {
            opts.files.push(PathBuf::from(arg));
            i += 1;
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }
        if arg == "-" || arg == "--stdin" {
            opts.stdin = true;
            i += 1;
            continue;
        }
        if arg == "-h" || arg == "--help" {
            return Ok(CliAction::Help);
        }
        if arg == "-V" || arg == "--version" {
            return Ok(CliAction::Version);
        }
        if arg == "--readonly" {
            opts.read_only = true;
            i += 1;
            continue;
        }
        if arg == "-w" || arg == "--wait" {
            opts.wait = true;
            i += 1;
            continue;
        }
        if arg == "--new-window" {
            if opts.window_policy == WindowPolicy::ReuseWindow {
                return Err(
                    "conflicting options: --new-window and --reuse-window cannot be combined"
                        .into(),
                );
            }
            opts.window_policy = WindowPolicy::NewWindow;
            i += 1;
            continue;
        }
        if arg == "--reuse-window" {
            if opts.window_policy == WindowPolicy::NewWindow {
                return Err(
                    "conflicting options: --new-window and --reuse-window cannot be combined"
                        .into(),
                );
            }
            opts.window_policy = WindowPolicy::ReuseWindow;
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--line=") {
            opts.line = Some(parse_positive_usize("--line", val)?);
            i += 1;
            continue;
        }
        if arg == "-l" || arg == "--line" {
            let val = items
                .get(i + 1)
                .ok_or_else(|| format!("missing integer value for {arg}"))?;
            opts.line = Some(parse_positive_usize(arg, val)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--column=") {
            opts.column = Some(parse_positive_usize("--column", val)?);
            i += 1;
            continue;
        }
        if arg == "-c" || arg == "--column" {
            let val = items
                .get(i + 1)
                .ok_or_else(|| format!("missing integer value for {arg}"))?;
            opts.column = Some(parse_positive_usize(arg, val)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--encoding=") {
            opts.encoding = Some(parse_encoding(val)?);
            i += 1;
            continue;
        }
        if arg == "--encoding" {
            let val = items
                .get(i + 1)
                .ok_or_else(|| "missing encoding name for --encoding".to_owned())?;
            opts.encoding = Some(parse_encoding(val)?);
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!("unknown option: {arg} (try --help)"));
        }
        opts.files.push(PathBuf::from(arg));
        i += 1;
    }

    if opts.column.is_some() && opts.line.is_none() {
        opts.line = Some(1);
    }
    Ok(CliAction::Open(opts))
}

/// Resolves a relative path against `cwd` cleanly without requiring the file to already exist.
pub fn resolve_cli_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("empty file path".into());
    }
    if path.to_string_lossy().contains('\0') {
        return Err("file path contains NUL byte".into());
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("current directory unavailable: {e}"))?
            .join(path)
    };
    if let Ok(canon) = abs.canonicalize() {
        if canon.is_dir() {
            return Err(format!(
                "cannot open directory as document: {}",
                path.display()
            ));
        }
        return Ok(canon);
    }
    Ok(abs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_flags_unicode_spaces_stdin_and_rejects_conflicts() {
        assert_eq!(parse_args(["--help"]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(["-V"]).unwrap(), CliAction::Version);

        let CliAction::Open(opts) = parse_args([
            "-l",
            "120",
            "--column=8",
            "--readonly",
            "--encoding",
            "utf-16le",
            "--wait",
            "--reuse-window",
            "my docs/नमस्ते.rs",
            "--",
            "-literal.txt",
        ])
        .unwrap() else {
            panic!("expected Open");
        };
        assert_eq!(opts.line, Some(120));
        assert_eq!(opts.column, Some(8));
        assert!(opts.read_only);
        assert_eq!(opts.encoding, Some(TextEncoding::Utf16Le));
        assert!(opts.wait);
        assert_eq!(opts.window_policy, WindowPolicy::ReuseWindow);
        assert_eq!(
            opts.files,
            vec![
                PathBuf::from("my docs/नमस्ते.rs"),
                PathBuf::from("-literal.txt")
            ]
        );

        let CliAction::Open(sopts) = parse_args(["-"]).unwrap() else {
            panic!("expected Open stdin");
        };
        assert!(sopts.stdin);

        assert!(parse_args(["--line", "0", "a.txt"]).is_err());
        assert!(parse_args(["--line", "abc", "a.txt"]).is_err());
        assert!(parse_args(["--column"]).is_err());
        assert!(parse_args(["--new-window", "--reuse-window"]).is_err());
        assert!(parse_args(["--encoding", "bogus"]).is_err());
        assert!(parse_args(["--bogus-flag"]).is_err());
    }
}
