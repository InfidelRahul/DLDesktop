//! XDG Desktop Entry scanning, validation, and shell-free `Exec` tokenization.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dl_ipc::AppEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopApp {
    pub entry: AppEntry,
    pub exec: String,
    pub try_exec: Option<String>,
    pub working_dir: Option<String>,
}

/// Returns standard XDG application directories in priority order (highest first).
pub fn default_app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        if !data_home.is_empty() {
            dirs.push(PathBuf::from(data_home).join("applications"));
        }
    } else if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            dirs.push(PathBuf::from(home).join(".local/share/applications"));
        }
    }
    let data_dirs =
        env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for part in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(part).join("applications"));
    }
    dirs
}

/// Validates a `desktop_id` so it cannot contain path traversal or NUL bytes.
pub fn is_valid_desktop_id(id: &str) -> bool {
    !id.is_empty()
        && id.ends_with(".desktop")
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains('\0')
        && !id.contains("..")
}

/// Scans `dirs` in priority order and returns visible launchable applications.
/// Higher-priority entries shadow lower-priority entries with the same `desktop_id`,
/// including when the higher-priority file sets `Hidden=true`.
pub fn scan_applications(dirs: &[PathBuf]) -> Vec<DesktopApp> {
    let current_desktops: Vec<String> = env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_else(|_| "DL".into())
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    scan_applications_for_desktop(dirs, &current_desktops)
}

pub fn scan_applications_for_desktop(
    dirs: &[PathBuf],
    current_desktops: &[String],
) -> Vec<DesktopApp> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for root in dirs {
        let mut files = Vec::new();
        collect_desktop_files(root, root, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (desktop_id, path) in files {
            if !seen.insert(desktop_id.clone()) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some(app) = parse_desktop_entry(&desktop_id, &text, current_desktops) {
                apps.push(app);
            }
        }
    }
    apps.sort_by(|a, b| {
        a.entry
            .name
            .to_ascii_lowercase()
            .cmp(&b.entry.name.to_ascii_lowercase())
            .then_with(|| a.entry.desktop_id.cmp(&b.entry.desktop_id))
    });
    apps
}

fn collect_desktop_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for item in rd.flatten() {
        let path = item.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            // Follow only regular files within the tree; avoid directory symlink loops.
            let Ok(target_meta) = fs::metadata(&path) else {
                continue;
            };
            if !target_meta.is_file() {
                continue;
            }
        } else if meta.is_dir() {
            collect_desktop_files(root, &path, out);
            continue;
        } else if !meta.is_file() {
            continue;
        }
        if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root) {
            let id = rel.to_string_lossy().replace('/', "-");
            if is_valid_desktop_id(&id) {
                out.push((id, path));
            }
        }
    }
}

/// Parses the `[Desktop Entry]` section. Returns `None` if hidden, non-application,
/// excluded by `OnlyShowIn`/`NotShowIn`, failing `TryExec`, or missing required keys.
pub fn parse_desktop_entry(
    desktop_id: &str,
    content: &str,
    current_desktops: &[String],
) -> Option<DesktopApp> {
    if !is_valid_desktop_id(desktop_id) {
        return None;
    }
    let mut in_main = false;
    let mut entry_type = None;
    let mut name = None;
    let mut comment = String::new();
    let mut icon = String::new();
    let mut exec = None;
    let mut try_exec = None;
    let mut working_dir = None;
    let mut categories = Vec::new();
    let mut hidden = false;
    let mut no_display = false;
    let mut terminal = false;
    let mut only_show_in = Vec::new();
    let mut not_show_in = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        // Skip localized keys like `Name[fr]` for now; unlocalized base keys are deterministic.
        if key.contains('[') {
            continue;
        }
        match key {
            "Type" => entry_type = Some(val.to_owned()),
            "Name" => name = Some(unescape_value(val)),
            "Comment" => comment = unescape_value(val),
            "Icon" => icon = unescape_value(val),
            "Exec" => exec = Some(unescape_value(val)),
            "TryExec" => try_exec = Some(unescape_value(val)),
            "Path" => {
                let wd = unescape_value(val);
                if !wd.is_empty() {
                    working_dir = Some(wd);
                }
            }
            "Categories" => categories = split_semicolon(val),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "OnlyShowIn" => only_show_in = split_semicolon_lower(val),
            "NotShowIn" => not_show_in = split_semicolon_lower(val),
            _ => {}
        }
    }

    if entry_type.as_deref() != Some("Application") || hidden || no_display {
        return None;
    }
    if !only_show_in.is_empty() && !current_desktops.iter().any(|d| only_show_in.contains(d)) {
        return None;
    }
    if !not_show_in.is_empty() && current_desktops.iter().any(|d| not_show_in.contains(d)) {
        return None;
    }
    if let Some(ref te) = try_exec {
        find_executable(te)?;
    }
    let name = name.filter(|s| !s.is_empty())?;
    let exec = exec.filter(|s| !s.is_empty())?;

    Some(DesktopApp {
        entry: AppEntry {
            desktop_id: desktop_id.to_owned(),
            name,
            comment,
            icon,
            categories,
            terminal,
        },
        exec,
        try_exec,
        working_dir,
    })
}

/// Tokenizes an XDG `Exec` string directly into `(program, argv)` without invoking a shell.
/// Expands `%f`/`%u` (first arg), `%F`/`%U` (all args), `%c` (name), `%%` (`%`),
/// and strips deprecated/optional field codes (`%i`, `%k`, `%d`, `%D`, `%n`, `%N`, `%v`, `%m`).
pub fn build_exec_argv(app: &DesktopApp, args: &[String]) -> Option<(String, Vec<String>)> {
    let raw_tokens = tokenize_exec(&app.exec)?;
    let mut expanded = Vec::with_capacity(raw_tokens.len() + args.len());
    for (idx, tok) in raw_tokens.into_iter().enumerate() {
        if idx == 0 {
            // Program name must not be empty or contain NUL.
            if tok.is_empty() || tok.contains('\0') {
                return None;
            }
            expanded.push(tok);
            continue;
        }
        match tok.as_str() {
            "%F" | "%U" => {
                for a in args {
                    if !a.contains('\0') {
                        expanded.push(a.clone());
                    }
                }
            }
            "%f" | "%u" => {
                if let Some(first) = args.first() {
                    if !first.contains('\0') {
                        expanded.push(first.clone());
                    }
                }
            }
            "%i" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => {
                let mut out = String::with_capacity(tok.len());
                let mut chars = tok.chars().peekable();
                let mut skip_token = false;
                while let Some(ch) = chars.next() {
                    if ch == '%' {
                        match chars.next() {
                            Some('%') => out.push('%'),
                            Some('c') => out.push_str(&app.entry.name),
                            Some('f') | Some('u') => {
                                if let Some(first) = args.first() {
                                    out.push_str(first);
                                } else {
                                    skip_token = true;
                                }
                            }
                            Some('F') | Some('U') => {
                                if let Some(first) = args.first() {
                                    out.push_str(first);
                                } else {
                                    skip_token = true;
                                }
                            }
                            Some('i') | Some('k') | Some('d') | Some('D') | Some('n')
                            | Some('N') | Some('v') | Some('m') => {}
                            Some(_) | None => {}
                        }
                    } else if ch != '\0' {
                        out.push(ch);
                    }
                }
                if !skip_token && (!out.is_empty() || tok.is_empty()) {
                    expanded.push(out);
                }
            }
        }
    }
    let program = expanded.remove(0);
    Some((program, expanded))
}

/// Checks whether `cmd` exists and is executable (absolute path or searched in `$PATH`).
pub fn find_executable(cmd: &str) -> Option<PathBuf> {
    if cmd.is_empty() || cmd.contains('\0') {
        return None;
    }
    let p = Path::new(cmd);
    if cmd.contains('/') {
        return is_executable_file(p).then(|| p.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(cmd);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111) != 0
}

fn tokenize_exec(input: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut in_quote = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quote {
            match ch {
                '"' => in_quote = false,
                '\\' => {
                    let esc = chars.next()?;
                    cur.push(esc);
                }
                _ => cur.push(ch),
            }
            continue;
        }
        match ch {
            ' ' | '\t' | '\r' | '\n' => {
                if in_token {
                    tokens.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            '"' => {
                in_quote = true;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                cur.push(chars.next()?);
            }
            _ => {
                in_token = true;
                cur.push(ch);
            }
        }
    }
    if in_quote {
        return None;
    }
    if in_token {
        tokens.push(cur);
    }
    (!tokens.is_empty()).then_some(tokens)
}

fn unescape_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    let mut chars = val.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn split_semicolon(val: &str) -> Vec<String> {
    val.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn split_semicolon_lower(val: &str) -> Vec<String> {
    val.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entry_and_respects_visibility_rules() {
        let dl = vec!["dl".to_owned()];
        let text = "\
[Desktop Entry]
Type=Application
Name=Files
Comment=Browse\\sfiles
Icon=system-file-manager
Exec=/bin/echo \"hello world\" %F %i %k
Categories=System;FileManager;
Terminal=false

[Desktop Action NewWindow]
Name=New Window
Exec=/bin/false
";
        let app = parse_desktop_entry("org.dl.files.desktop", text, &dl).unwrap();
        assert_eq!(app.entry.name, "Files");
        assert_eq!(app.entry.comment, "Browse files");
        assert_eq!(app.entry.categories, vec!["System", "FileManager"]);

        let (prog, argv) = build_exec_argv(&app, &["/home/u/a b.txt".into()]).unwrap();
        assert_eq!(prog, "/bin/echo");
        assert_eq!(argv, vec!["hello world", "/home/u/a b.txt"]);

        let hidden = "[Desktop Entry]\nType=Application\nName=X\nExec=/bin/true\nHidden=true\n";
        assert!(parse_desktop_entry("x.desktop", hidden, &dl).is_none());

        let nodisp = "[Desktop Entry]\nType=Application\nName=X\nExec=/bin/true\nNoDisplay=true\n";
        assert!(parse_desktop_entry("x.desktop", nodisp, &dl).is_none());

        let only_other =
            "[Desktop Entry]\nType=Application\nName=X\nExec=/bin/true\nOnlyShowIn=KDE;\n";
        assert!(parse_desktop_entry("x.desktop", only_other, &dl).is_none());

        let not_dl = "[Desktop Entry]\nType=Application\nName=X\nExec=/bin/true\nNotShowIn=DL;\n";
        assert!(parse_desktop_entry("x.desktop", not_dl, &dl).is_none());
    }

    #[test]
    fn rejects_invalid_desktop_ids_and_unclosed_quotes() {
        assert!(!is_valid_desktop_id("../evil.desktop"));
        assert!(!is_valid_desktop_id("a/b.desktop"));
        assert!(!is_valid_desktop_id("not-desktop"));
        assert!(is_valid_desktop_id("org.dl.terminal.desktop"));
        assert!(tokenize_exec("/bin/echo \"unterminated").is_none());
    }

    #[test]
    fn scans_priority_dirs_and_honors_hidden_shadow() {
        let base = env::temp_dir().join(format!("dl-desktop-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let hi = base.join("hi");
        let lo = base.join("lo");
        fs::create_dir_all(&hi).unwrap();
        fs::create_dir_all(lo.join("sub")).unwrap();

        fs::write(
            lo.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=Low\nExec=/bin/true\n",
        )
        .unwrap();
        fs::write(
            hi.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=High\nExec=/bin/true\n",
        )
        .unwrap();
        fs::write(
            lo.join("hidden.desktop"),
            "[Desktop Entry]\nType=Application\nName=ShouldHide\nExec=/bin/true\n",
        )
        .unwrap();
        fs::write(
            hi.join("hidden.desktop"),
            "[Desktop Entry]\nType=Application\nName=Mask\nExec=/bin/true\nHidden=true\n",
        )
        .unwrap();
        fs::write(
            lo.join("sub/nested.desktop"),
            "[Desktop Entry]\nType=Application\nName=Nested\nExec=/bin/true\n",
        )
        .unwrap();

        let apps = scan_applications_for_desktop(&[hi, lo], &["dl".into()]);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].entry.desktop_id, "app.desktop");
        assert_eq!(apps[0].entry.name, "High");
        assert_eq!(apps[1].entry.desktop_id, "sub-nested.desktop");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn handles_field_codes_and_percent_escaping() {
        let app = DesktopApp {
            entry: AppEntry {
                desktop_id: "t.desktop".into(),
                name: "Viewer".into(),
                comment: String::new(),
                icon: String::new(),
                categories: Vec::new(),
                terminal: false,
            },
            exec: "/bin/viewer --title=%c --pct=100%% --file=%f %U".into(),
            try_exec: None,
            working_dir: None,
        };
        let (prog, argv) = build_exec_argv(&app, &["one.txt".into(), "two.txt".into()]).unwrap();
        assert_eq!(prog, "/bin/viewer");
        assert_eq!(
            argv,
            vec![
                "--title=Viewer",
                "--pct=100%",
                "--file=one.txt",
                "one.txt",
                "two.txt"
            ]
        );
        let (_, argv_empty) = build_exec_argv(&app, &[]).unwrap();
        assert_eq!(argv_empty, vec!["--title=Viewer", "--pct=100%"]);
    }
}
