//! Workspace file tools only accept relative paths inside the selected folder.
//! Windows commands run inside the shared AppContainer launcher after approval.

use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    rc::Rc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};
use uuid::Uuid;

pub(crate) const MAX_FILE: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 32 * 1024;
const MAX_ENTRIES: usize = 4096;
const MAX_SEARCH: usize = 12 * 1024 * 1024;

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({"name": name, "description": description, "inputSchema": {
            "type":"object", "properties":properties, "required":required, "additionalProperties":false
        }})
    };
    let path = json!({"type":"string", "description":"Relative path within the selected folder."});
    vec![
        tool(
            "list_files",
            "List one directory (list_dir). Defaults to the workspace root. Respects .gitignore unless include_ignored=true.",
            json!({"path":path,"include_ignored":{"type":"boolean","description":"Include files and folders matched by .gitignore rules."}}),
            &[],
        ),
        tool(
            "read_file",
            "Read a UTF-8 text file up to 1 MiB. Line numbers start at 1.",
            json!({"path":path, "start_line":{"type":"integer","minimum":1}, "max_lines":{"type":"integer","minimum":1,"maximum":1000}}),
            &["path"],
        ),
        tool(
            "read_image",
            "Inspect a PNG, JPEG, or WebP image file from the workspace or a saved screenshot artifact visually (multimodal).",
            json!({
                "path": path,
                "artifact_id": {"type":"string", "description":"Optional screenshot/image artifact ID instead of a workspace path."}
            }),
            &[],
        ),
        tool(
            "search_files",
            "Search text (grep) in a file or directory tree. Literal (case-insensitive) by default; set regex=true for a regular expression, glob to filter file paths (e.g. '*.rs', 'src/**/*.ts'), context for surrounding lines, path to scope to a subfolder. Skips .gitignore paths (nested rules included) unless include_ignored=true.",
            json!({
                "path": path,
                "query": {"type":"string","description":"Text or regular expression to search for."},
                "regex": {"type":"boolean","description":"Treat query as a regular expression instead of a literal string."},
                "glob": {"type":"string","description":"Optional path filter using * and ** wildcards, e.g. '*.rs' or 'src/**/*.ts'."},
                "context": {"type":"integer","minimum":0,"maximum":5,"description":"Lines of context before/after each match (default 0)."},
                "include_ignored": {"type":"boolean","description":"Search files matched by .gitignore rules too (default false)."}
            }),
            &["query"],
        ),
        tool(
            "write_file",
            "Create or replace a UTF-8 text file, including missing directories. Supply the complete content. Requires approval.",
            json!({"path":path,"content":{"type":"string"}}),
            &["path", "content"],
        ),
        tool(
            "edit_file",
            "Surgically replace exact text inside an existing UTF-8 file. Fails if target is missing or ambiguous (unless replace_all=true). Tracked in undo history.",
            json!({"path":path,"target":{"type":"string","description":"Exact existing text to replace."},"replacement":{"type":"string","description":"Replacement text."},"replace_all":{"type":"boolean","description":"Replace every occurrence when true."}}),
            &["path", "target", "replacement"],
        ),
        tool(
            "git_status",
            "Show current Git branch and short working tree status for the workspace.",
            json!({}),
            &[],
        ),
        tool(
            "git_diff",
            "Show unified Git diff for the workspace or a single relative path.",
            json!({"path":path,"staged":{"type":"boolean","description":"Inspect staged changes when true."}}),
            &[],
        ),
        tool(
            "run_command",
            if cfg!(windows) {
                "Run a non-interactive Windows PowerShell command (shell) in the workspace AppContainer. Offline by default. Request network or sdk_path with justification when needed. 45-second timeout."
            } else {
                "Run a non-interactive sh command (shell) from the workspace. Requires approval. 45-second timeout."
            },
            json!({"command":{"type":"string"}}),
            &["command"],
        ),
    ]
}

fn string<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .ok_or_else(|| format!("Expected a string for {key}."))
}

pub(crate) fn blocked(name: &str) -> bool {
    let lower = name.to_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    matches!(
        lower.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".kube"
            | ".docker"
            | ".netrc"
            | "_netrc"
            | ".npmrc"
            | ".pypirc"
            | ".git-credentials"
            | ".codex"
            | "credentials"
            | "credentials.json"
            | "auth.json"
            | "token.json"
            | "secrets"
            | ".secrets"
            | "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | "service-account.json"
    ) || lower.starts_with(".env")
        || lower.starts_with(".codey-")
        || lower.starts_with("changes.sqlite")
        || lower.starts_with("codey.sqlite")
        || lower.starts_with("secrets.")
        || [".env", ".key", ".pem", ".pfx", ".p12", ".jks", ".kdbx"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        || matches!(stem, "con" | "prn" | "nul" | "aux" | "conin$" | "conout$")
        || ["com", "lpt"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|s| {
                matches!(
                    s,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
        || (cfg!(windows) && name.contains('~')) // Also reject short DOS aliases of excluded files.
}

pub(crate) fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT covers junctions as well as symlinks.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() > 1 {
            return true;
        }
    }
    meta.is_symlink()
}

pub(crate) fn workspace(root: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err("Select an absolute workspace folder first.".into());
    }
    let meta = fs::symlink_metadata(root).map_err(|e| e.to_string())?;
    if !meta.is_dir() || linked(&meta) {
        return Err("Select a real directory, not a link or junction.".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if root
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(blocked)
    {
        return Err("This directory is protected.".into());
    }
    Ok(root)
}

// Validate ALL components before creating anything, including missing directories.
// Reject both slash styles, drive prefixes, NTFS streams and trailing-dot aliases.
pub(crate) fn relative(raw: &str) -> Result<PathBuf, String> {
    if raw.len() > 2048 || raw.starts_with(['/', '\\']) {
        return Err("Expected a relative workspace path.".into());
    }
    let mut path = PathBuf::new();
    for (index, part) in raw.split(['/', '\\']).enumerate() {
        if part.is_empty() || part == "." {
            continue;
        }
        if index >= 48
            || part == ".."
            || part.ends_with(['.', ' '])
            || part.chars().any(char::is_control)
            || part.contains([':', '*', '?', '"', '<', '>', '|'])
            || blocked(part)
        {
            return Err("Invalid or protected workspace path.".into());
        }
        path.push(part);
    }
    Ok(path)
}

fn resolve(root: &Path, rel: &Path, create_dirs: bool) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    let mut parts = rel.iter().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !create_dirs || parts.peek().is_none() {
                    return Ok(root.join(rel));
                }
                fs::create_dir(&path).map_err(|e| e.to_string())?;
                fs::symlink_metadata(&path).map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        };
        if linked(&meta) || !(meta.is_file() || meta.is_dir()) {
            return Err("Links, junctions and special files are not supported.".into());
        }
        if !path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root)
        {
            return Err("Path outside workspace.".into());
        }
    }
    Ok(path)
}

fn text(path: &Path, limit: usize) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if linked(&meta) || !meta.is_file() || meta.len() > limit as u64 {
        return Err("Expected a regular text file within the size limit.".into());
    }
    let mut value = String::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_string(&mut value)
        .map_err(|_| "Cannot read UTF-8 text.")?;
    if value.contains('\0') || value.len() > limit {
        return Err("Binary or oversized file.".into());
    }
    Ok(value)
}

fn clipped(value: &str, limit: usize) -> &str {
    &value[..value.floor_char_boundary(limit)]
}

/// Complete bytes for the approval and journal, including any CRLF or BOM.
/// A missing file is different from an existing empty file.
pub(crate) fn snapshot(root: &Path, rel: &Path) -> Result<Option<String>, String> {
    let path = resolve(root, rel, false)?;
    match fs::symlink_metadata(&path) {
        Ok(_) => text(&path, MAX_FILE).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

const CONFLICT: &str = "The file changed. Review its contents before continuing.";

/// Mutate only after rechecking both path and exact on-disk bytes. The journal
/// holds a write transaction across this call, serializing Codey writers even
/// in different app instances. A staging file is always on the target volume.
pub(crate) fn replace(
    root: &Path,
    rel: &Path,
    expected: Option<&str>,
    replacement: Option<&str>,
) -> Result<(), String> {
    if rel.as_os_str().is_empty()
        || !rel.is_relative()
        || replacement.is_some_and(|s| s.len() > MAX_FILE || s.contains('\0'))
        || workspace(root)? != root
    {
        return Err("Invalid path or content.".into());
    }
    if snapshot(root, rel)?.as_deref() != expected {
        return Err(CONFLICT.into());
    }
    if expected == replacement {
        return Ok(());
    }
    let target = resolve(root, rel, expected.is_none())?;
    let temp = target.with_file_name(format!(".codey-{}.tmp", Uuid::new_v4()));
    let mut staged = false;
    let commit = (|| -> Result<(), String> {
        // On Windows keep a handle across the final check and rename, denying
        // writes while permitting reads and atomic replacement by name.
        #[cfg(windows)]
        let _guard = if expected.is_some() {
            use std::os::windows::fs::OpenOptionsExt;
            Some(
                OpenOptions::new()
                    .read(true)
                    .share_mode(1 | 4)
                    .open(&target)
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        let permissions = if expected.is_some() {
            let perms = fs::metadata(&target)
                .map_err(|e| e.to_string())?
                .permissions();
            if perms.readonly() {
                return Err("File is read-only.".into());
            }
            Some(perms)
        } else {
            None
        };
        if let Some(body) = replacement {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|e| e.to_string())?;
            staged = true;
            if let Some(perms) = permissions {
                file.set_permissions(perms).map_err(|e| e.to_string())?;
            }
            file.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        }
        if snapshot(root, rel)?.as_deref() != expected {
            return Err(CONFLICT.into());
        }
        if replacement.is_none() {
            // Undo of a creation never deletes a directory or follows links.
            fs::remove_file(&target).map_err(|e| e.to_string())
        } else if expected.is_none() {
            // Unlike rename, link fails atomically if an external writer
            // creates the same path after the final check.
            fs::hard_link(&temp, &target).map_err(|e| e.to_string())
        } else {
            fs::rename(&temp, &target).map_err(|e| e.to_string())?;
            staged = false;
            Ok(())
        }
    })();
    if staged {
        let _ = fs::remove_file(&temp);
    }
    commit
}

fn read(path: &Path, rel: &Path, args: &Value) -> Result<Value, String> {
    let value = text(path, MAX_FILE)?;
    let start = args["start_line"]
        .as_u64()
        .unwrap_or(1)
        .clamp(1, MAX_FILE as u64 + 1) as usize;
    let count = args["max_lines"].as_u64().unwrap_or(500).clamp(1, 1000) as usize;
    let mut lines = value.split_inclusive('\n').skip(start - 1);
    let mut content = String::new();
    let mut end = start - 1;
    let mut truncated = false;
    for line in lines.by_ref().take(count) {
        let slice = clipped(line, MAX_OUTPUT - content.len());
        if !slice.is_empty() {
            end += 1;
        }
        content.push_str(slice);
        if slice.len() < line.len() {
            truncated = true;
            break;
        }
    }
    Ok(
        json!({"path":rel,"content":content,"start_line":start,"end_line":end,
        "truncated":truncated || lines.next().is_some(),"size":value.len()}),
    )
}

/// Compile a simple path glob (`*`, `**`, `?`) into an anchored regex.
/// Patterns without a slash match the file name at any depth.
fn glob_regex(glob: &str) -> Result<Regex, String> {
    let g = glob.trim().replace('\\', "/");
    if g.is_empty() || g.len() > 256 {
        return Err("Glob must be between 1 and 256 characters.".into());
    }
    let mut out = String::from("^");
    if !g.contains('/') {
        out.push_str("(?:.*/)?");
    }
    let mut chars = g.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    if chars.peek() == Some(&'/') {
                        chars.next();
                        out.push_str("(?:.*/)?");
                    } else {
                        out.push_str(".*");
                    }
                } else {
                    out.push_str("[^/]*");
                }
            }
            '?' => out.push_str("[^/]"),
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out.push('$');
    Regex::new(&out).map_err(|e| format!("Invalid glob: {e}"))
}

#[derive(Clone)]
struct IgnoreRule {
    base: Option<String>,
    negated: bool,
    dir_only: bool,
    regex: Regex,
}

impl IgnoreRule {
    fn matches(&self, rel: &str, is_dir: bool) -> bool {
        if self.dir_only && !is_dir {
            return false;
        }
        let candidate = match &self.base {
            Some(base) => match rel.strip_prefix(base.as_str()) {
                Some(rest) => rest,
                None => return false,
            },
            None => rel,
        };
        self.regex.is_match(candidate)
    }
}

fn gitignore_regex(pattern: &str, anchored: bool) -> Option<Regex> {
    let mut out = String::new();
    if anchored {
        out.push('^');
    } else {
        out.push_str("(?:^|/)");
    }
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    if chars.peek() == Some(&'/') {
                        chars.next();
                        out.push_str("(?:.*/)?");
                    } else {
                        out.push_str(".*");
                    }
                } else {
                    out.push_str("[^/]*");
                }
            }
            '?' => out.push_str("[^/]"),
            '[' => {
                let mut class = String::from("[");
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == ']' {
                        class.push(']');
                        closed = true;
                        break;
                    }
                    if next == '\\' || next == '^' {
                        class.push('\\');
                    }
                    class.push(next);
                }
                if closed {
                    out.push_str(&class);
                } else {
                    out.push_str("\\[");
                }
            }
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out.push_str("(?:/.*)?$");
    Regex::new(&out).ok()
}

fn parse_gitignore(base: Option<String>, content: &str) -> Vec<IgnoreRule> {
    let mut rules = Vec::new();
    for raw in content.lines().take(2000) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (negated, mut pattern) = match line.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        if pattern.is_empty() {
            continue;
        }
        let dir_only = pattern.ends_with('/');
        if dir_only {
            pattern = &pattern[..pattern.len() - 1];
        }
        let anchored = pattern.starts_with('/');
        if anchored {
            pattern = &pattern[1..];
        }
        if pattern.is_empty() {
            continue;
        }
        let has_slash = pattern.contains('/');
        if let Some(regex) = gitignore_regex(pattern, anchored || has_slash) {
            rules.push(IgnoreRule {
                base: base.clone(),
                negated,
                dir_only,
                regex,
            });
        }
    }
    rules
}

fn read_gitignore(root: &Path, rel_dir: &str) -> Vec<IgnoreRule> {
    let rel = if rel_dir.is_empty() {
        ".gitignore".to_owned()
    } else {
        format!("{rel_dir}/.gitignore")
    };
    if !root.join(&rel).is_file() {
        return Vec::new();
    }
    let Ok(rel_path) = relative(&rel) else {
        return Vec::new();
    };
    let Ok(Some(text)) = snapshot(root, &rel_path) else {
        return Vec::new();
    };
    let base = if rel_dir.is_empty() {
        None
    } else {
        Some(format!("{rel_dir}/"))
    };
    parse_gitignore(base, &text)
}

fn chain_gitignore(root: &Path, rel_dir: &str) -> Vec<IgnoreRule> {
    let mut rules = read_gitignore(root, "");
    if !rel_dir.is_empty() {
        let mut cur = String::new();
        for part in rel_dir.split('/').filter(|p| !p.is_empty()) {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(part);
            rules.extend(read_gitignore(root, &cur));
        }
    }
    rules
}

fn is_ignored(rules: &[IgnoreRule], rel: &str, is_dir: bool) -> bool {
    let mut ignored = false;
    for rule in rules {
        if rule.matches(rel, is_dir) {
            ignored = !rule.negated;
        }
    }
    ignored
}

fn list_or_search(
    root: &Path,
    dir: &Path,
    query: Option<&str>,
    use_regex: bool,
    glob: Option<&str>,
    context: usize,
    include_ignored: bool,
) -> Result<Value, String> {
    if query.is_some_and(|term| term.is_empty() || term.len() > 512) {
        return Err("Search term must contain 1–512 bytes.".into());
    }
    let matcher = match query {
        Some(term) if use_regex => Some(
            RegexBuilder::new(term)
                .case_insensitive(true)
                .build()
                .map_err(|e| format!("Invalid regular expression: {e}"))?,
        ),
        Some(term) => Some(
            RegexBuilder::new(&regex::escape(term))
                .case_insensitive(true)
                .build()
                .map_err(|e| e.to_string())?,
        ),
        None => None,
    };
    let glob_filter = match glob {
        Some(pattern) => Some(glob_regex(pattern)?),
        None => None,
    };
    let query = matcher.as_ref();
    if query.is_none() && !dir.is_dir() {
        return Err("Expected a directory.".into());
    }
    if !dir.exists() {
        return Err("Path does not exist.".into());
    }
    let start_rel = dir
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let start_rules = if include_ignored {
        Vec::new()
    } else {
        chain_gitignore(root, &start_rel)
    };
    let mut pending: Vec<(PathBuf, Rc<Vec<IgnoreRule>>)> =
        vec![(dir.to_owned(), Rc::new(start_rules))];
    let mut results = Vec::new();
    let mut remaining = MAX_ENTRIES;
    let mut budget = MAX_SEARCH;
    let mut output = 0;
    let mut truncated = false;
    'scan: while let Some((path, rules)) = pending.pop() {
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if linked(&meta) || !(meta.is_file() || meta.is_dir()) {
            continue;
        }
        if meta.is_file() && !include_ignored && is_ignored(&rules, &rel_str, false) {
            continue;
        }
        if meta.is_dir() && (query.is_some() || path == dir) {
            let mut children: Vec<(PathBuf, bool)> = Vec::new();
            let entries = match fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(e) if path == dir => return Err(e.to_string()),
                Err(_) => continue,
            };
            for entry in entries {
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                remaining -= 1;
                let Ok(entry) = entry else {
                    continue;
                };
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if !include_ignored
                    && query.is_some()
                    && matches!(
                        name,
                        "node_modules"
                            | "target"
                            | ".venv"
                            | "dist"
                            | "build"
                            | "coverage"
                            | "__pycache__"
                            | ".next"
                    )
                {
                    continue;
                }
                if relative(name).is_err() || rel.components().count() >= 48 {
                    continue;
                }
                let child_is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
                let child_rel = if rel_str.is_empty() {
                    name.to_owned()
                } else {
                    format!("{rel_str}/{name}")
                };
                if !include_ignored && is_ignored(&rules, &child_rel, child_is_dir) {
                    continue;
                }
                children.push((entry.path(), child_is_dir));
            }
            children.sort_by(|a, b| a.0.cmp(&b.0));
            let mut next: Vec<(PathBuf, Rc<Vec<IgnoreRule>>)> = Vec::with_capacity(children.len());
            for (child, is_dir) in children {
                let child_rules = if include_ignored || !is_dir {
                    rules.clone()
                } else {
                    let child_rel = child
                        .strip_prefix(root)
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    let mut merged = (*rules).clone();
                    merged.extend(read_gitignore(root, &child_rel));
                    Rc::new(merged)
                };
                next.push((child, child_rules));
            }
            pending.extend(next.into_iter().rev());
        } else if let Some(term) = query {
            if let Some(filter) = &glob_filter {
                let rel_match = rel_str;
                if !filter.is_match(&rel_match) {
                    continue;
                }
            }
            if meta.len() > MAX_FILE as u64 {
                continue;
            }
            if meta.len() > budget as u64 {
                truncated = true;
                break;
            }
            budget -= meta.len() as usize;
            let Ok(value) = text(&path, MAX_FILE) else {
                continue;
            };
            let lines: Vec<&str> = value.lines().collect();
            let mut emitted = 0usize;
            for (i, line) in lines.iter().enumerate() {
                if !term.is_match(line) {
                    continue;
                }
                let from = i.saturating_sub(context);
                let to = (i + context).min(lines.len().saturating_sub(1));
                for (j, extra) in lines.iter().enumerate().take(to + 1).skip(from) {
                    if j < emitted {
                        continue;
                    }
                    emitted = j + 1;
                    let item = if j == i {
                        json!({"path":rel,"line":j+1,"text":clipped(extra,512)})
                    } else {
                        json!({"path":rel,"line":j+1,"text":clipped(extra,512),"context":true})
                    };
                    output += item.to_string().len();
                    if results.len() >= 80 || output > MAX_OUTPUT {
                        truncated = true;
                        break 'scan;
                    }
                    results.push(item);
                }
            }
        } else {
            let item = json!({"path":rel,"type": if meta.is_dir() {"directory"} else {"file"}, "size":meta.len()});
            output += item.to_string().len();
            if results.len() >= 256 || output > MAX_OUTPUT {
                truncated = true;
                break;
            }
            results.push(item);
        }
    }
    if query.is_some() {
        Ok(json!({"matches":results,"truncated":truncated}))
    } else {
        Ok(json!({"entries":results,"truncated":truncated}))
    }
}

// Continue draining after the visible limit so a verbose process cannot block
// on a full OS pipe. The time limit covers both streams and process exit.
async fn drain(mut stream: impl AsyncRead + Unpin) -> io::Result<(String, bool)> {
    let mut output = Vec::new();
    let mut buffer = [0; 8192];
    let mut truncated = false;
    loop {
        let n = stream.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        let keep = n.min(MAX_OUTPUT / 2 - output.len());
        truncated |= keep < n;
        output.extend_from_slice(&buffer[..keep]);
    }
    Ok((String::from_utf8_lossy(&output).into_owned(), truncated))
}

pub(crate) async fn command(
    root: &Path,
    script: &str,
    access: crate::sandbox::Access,
) -> Result<Value, String> {
    command_timeout(root, script, access, 45).await
}

pub(crate) async fn command_timeout(
    root: &Path,
    script: &str,
    access: crate::sandbox::Access,
    timeout_secs: u64,
) -> Result<Value, String> {
    if script.trim().is_empty() || script.len() > 16 * 1024 || script.contains('\0') {
        return Err("Expected a non-empty command up to 16 KiB.".into());
    }
    let mut child = crate::sandbox::shell(&workspace(root)?, script, access)
        .await
        .map_err(|e| format!("Could not start workspace command: {e}"))?;
    let out = child.stdout.take().ok_or("No stdout pipe.")?;
    let err = child.stderr.take().ok_or("No stderr pipe.")?;
    let wait = async { tokio::try_join!(child.wait(), drain(out), drain(err)) };
    let (status, (stdout, out_cut), (stderr, err_cut)) =
        timeout(Duration::from_secs(timeout_secs), wait)
            .await
            .map_err(|_| format!("Command timed out after {timeout_secs} seconds."))?
            .map_err(|e| e.to_string())?;
    Ok(
        json!({"exit_code":status.code(),"success":status.success(),"stdout":stdout,
        "stderr":stderr,"truncated":out_cut||err_cut}),
    )
}

// Never expose unfiltered output or diagnostics. Git can include paths outside
// the opened folder even when the command was launched in a subdirectory.
async fn git_cmd(root: &Path, args: &[&str], paths: &[&str]) -> Result<(String, bool), String> {
    let mut cmd = Command::new("git");
    cmd.args([
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotePath=false",
    ])
    .args(args);
    if !paths.is_empty() {
        cmd.arg("--").args(paths);
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd.env_clear();
    for name in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "LANG",
        "LC_ALL",
        "TEMP",
        "TMP",
        "TMPDIR",
        "SystemRoot",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_OPTIONAL_LOCKS", "0");
    let mut child = cmd
        .current_dir(root)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "git was not found on this machine.")?;
    let out = child.stdout.take().ok_or("No stdout pipe.")?;
    let err = child.stderr.take().ok_or("No stderr pipe.")?;
    let wait = async { tokio::try_join!(child.wait(), drain(out), drain(err)) };
    let (status, (stdout, out_cut), _) = timeout(Duration::from_secs(15), wait)
        .await
        .map_err(|_| "git command timed out.")?
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Could not read Git repository in this folder.".into());
    }
    Ok((stdout, out_cut))
}

// -z gives complete, unquoted names. Discard any partial record at the
// capture limit. A replacement character can indicate invalid UTF-8.
fn git_records(output: &str) -> impl Iterator<Item = &str> {
    output
        .split_inclusive('\0')
        .filter_map(|s| s.strip_suffix('\0'))
}

fn git_file(root: &Path, name: &str) -> bool {
    if name.contains(['\\', '\u{fffd}'])
        || name.split('/').any(|part| part.is_empty() || part == ".")
    {
        return false;
    }
    // Deletions may no longer exist. Never turn a file path into a
    // recursive pathspec for an entire folder that replaced the file.
    let Ok(file) = relative(name).and_then(|rel| resolve(root, &rel, false)) else {
        return false;
    };
    match fs::symlink_metadata(file) {
        Ok(meta) => meta.is_file() && !linked(&meta),
        Err(e) => e.kind() == ErrorKind::NotFound,
    }
}

async fn git_status(root: &Path) -> Result<Value, String> {
    // Porcelain v1 -z always reports repository-relative names. Strip only
    // the exact directory prefix and require the same checks as read_file.
    let (prefix, cut) = git_cmd(root, &["rev-parse", "--show-prefix"], &[]).await?;
    let prefix = prefix.trim_end_matches(['\r', '\n']);
    if cut || (!prefix.is_empty() && !prefix.ends_with('/')) || prefix.contains('\u{fffd}') {
        return Err("Invalid Git folder path.".into());
    }
    let (raw, truncated) = git_cmd(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--branch",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
        &["."],
    )
    .await?;
    let mut entries = git_records(&raw);
    let branch = entries
        .next()
        .and_then(|entry| entry.strip_prefix("## "))
        .unwrap_or_default();
    let mut stdout = format!("## {branch}\n");
    let mut files = Vec::new();
    for entry in entries {
        let Some((code, path)) = entry.split_at_checked(3) else {
            continue;
        };
        let Some(name) = path.strip_prefix(prefix) else {
            continue;
        };
        if !code.ends_with(' ') || !git_file(root, name) {
            continue;
        }
        stdout.push_str(code);
        stdout.push_str(name);
        stdout.push('\n');
        files.push(json!({"code":code.trim(),"path":name}));
    }
    Ok(
        json!({"exit_code":0,"success":true,"stdout":stdout,"stderr":"","truncated":truncated,"branch":branch,"files":files}),
    )
}

async fn git_diff(root: &Path, args: &Value) -> Result<Value, String> {
    let rel = if args.get("path").is_some() {
        relative(string(args, "path")?)?
    } else {
        PathBuf::new()
    };
    resolve(root, &rel, false)?;
    let scope = if rel.as_os_str().is_empty() {
        ".".to_owned()
    } else {
        rel.to_string_lossy().replace('\\', "/")
    };
    // Enumerate first, then request patches only for allowed literal names.
    // Disable rename detection so a cross-boundary rename never contributes
    // the original name or contents of the out-of-scope side of the move.
    let mut flags = vec![
        "diff",
        "--relative",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=all",
    ];
    if args["staged"] == true {
        flags.push("--staged");
    }
    let mut lookup = flags.clone();
    lookup.extend(["--name-only", "-z"]);
    let (names, mut truncated) = git_cmd(root, &lookup, &[&scope]).await?;
    let permitted: Vec<_> = git_records(&names)
        .filter(|name| git_file(root, name))
        .collect();
    let stdout = if permitted.is_empty() {
        String::new()
    } else {
        let (patch, cut) = git_cmd(root, &flags, &permitted).await?;
        truncated |= cut;
        patch
    };
    Ok(json!({"exit_code":0,"success":true,"stdout":stdout,"stderr":"","truncated":truncated}))
}

pub async fn call(root: &Path, name: &str, args: Value) -> Result<Value, String> {
    let root = workspace(root)?;
    if name == "run_command" {
        return command(&root, string(&args, "command")?, Default::default()).await;
    }
    if name == "git_status" {
        return git_status(&root).await;
    }
    if name == "git_diff" {
        return git_diff(&root, &args).await;
    }
    let name = name.to_owned();
    tokio::task::spawn_blocking(move || {
        let raw = match name.as_str() {
            "list_files" | "search_files" if args.get("path").is_none() => ".",
            _ => string(&args, "path")?,
        };
        let rel = relative(raw)?;
        // write_file is handled exclusively through changes::apply, including
        // calls from Code Mode. There is no untracked write path here.
        let path = resolve(&root, &rel, false)?;
        let include_ignored = args["include_ignored"] == true;
        match name.as_str() {
            "list_files" => list_or_search(&root, &path, None, false, None, 0, include_ignored),
            "search_files" => {
                let query = string(&args, "query")?.to_owned();
                let regex = args["regex"] == true;
                let glob = args["glob"].as_str().map(str::to_owned);
                let context = args["context"].as_u64().unwrap_or(0).min(5) as usize;
                list_or_search(
                    &root,
                    &path,
                    Some(&query),
                    regex,
                    glob.as_deref(),
                    context,
                    include_ignored,
                )
            }
            "read_file" => read(&path, &rel, &args),
            "read_image" => read_image(&path, &rel),
            _ => Err("Unknown workspace tool.".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn image_dimensions(ext: &str, bytes: &[u8]) -> (u32, u32) {
    if ext == "png" && bytes.len() >= 24 {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w, h);
    }
    if ext == "jpg" && bytes.len() > 4 {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0xD9 {
                i += 2;
                continue;
            }
            let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC2) && i + 9 <= bytes.len() {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return (w, h);
            }
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }
    if ext == "webp" && bytes.len() >= 30 && bytes.get(12..16) == Some(b"VP8X") {
        let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
        let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
        return (w, h);
    }
    (0, 0)
}

fn read_image(path: &Path, rel: &Path) -> Result<Value, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    const MAX_IMAGE: usize = 5 * 1024 * 1024;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if linked(&meta) || !meta.is_file() || meta.len() > MAX_IMAGE as u64 {
        return Err("Expected a regular PNG/JPEG/WebP image up to 5 MiB.".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let (mime, ext) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", "jpg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ("image/webp", "webp")
    } else {
        return Err("Unsupported image format. Only PNG, JPEG, and WebP are supported.".into());
    };
    let (width, height) = image_dimensions(ext, &bytes);
    let data_url = format!("data:{mime};base64,{}", STANDARD.encode(&bytes));
    Ok(json!({
        "path": rel,
        "mime": mime,
        "bytes": bytes.len(),
        "width": width,
        "height": height,
        "data_url": data_url,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("codey-test-{}", Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[tokio::test]
    async fn git_stays_within_selected_directory_and_omits_protected_files() {
        let dir = Fixture::new();
        let root = dir.0.join("dự án");
        fs::create_dir_all(root.join("sub")).unwrap();
        let git = |args: &[&str]| {
            let mut cmd = std::process::Command::new("git");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let result = cmd
                .current_dir(&dir.0)
                .args([
                    "-c",
                    "user.name=Codey",
                    "-c",
                    "user.email=test@example.org",
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "core.autocrlf=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init", "--quiet"]);
        let files = [
            ("outer.txt", "PARENT"),
            ("dự án/sub/.env.local", "HIDDEN"),
            ("dự án/auth.json", "CREDENTIALS"),
            ("dự án/sub/đổi [1].md", "INSIDE"),
            ("dự án/sub/đổi 1.md", "SECOND"),
            ("dự án/old.txt", "MOVED"),
        ];
        for (path, label) in files {
            fs::write(dir.0.join(path), format!("{label} base\n")).unwrap();
        }
        git(&["add", "--force", "--", "."]);
        git(&["commit", "--quiet", "-m", "base"]);
        for (path, label) in &files[..5] {
            fs::write(dir.0.join(path), format!("{label} staged\n")).unwrap();
        }
        fs::rename(root.join("old.txt"), dir.0.join("moved-out.txt")).unwrap();
        git(&["add", "-A", "--", "."]);
        for (path, label) in &files[..5] {
            fs::write(dir.0.join(path), format!("{label} unstaged\n")).unwrap();
        }
        fs::write(root.join("sub").join("new.pem"), "secret").unwrap();
        let status = call(&root, "git_status", json!({})).await.unwrap();
        let staged = call(&root, "git_diff", json!({"staged":true}))
            .await
            .unwrap();
        let current = call(&root, "git_diff", json!({})).await.unwrap();
        let single = call(&root, "git_diff", json!({"path":"sub/đổi [1].md"}))
            .await
            .unwrap();
        for response in [&status, &staged, &current, &single] {
            let text = response.to_string();
            for denied in [
                "outer.txt",
                "moved-out.txt",
                "auth.json",
                ".env",
                "new.pem",
                "PARENT",
                "HIDDEN",
                "CREDENTIALS",
                "dự án/",
            ] {
                assert!(!text.contains(denied), "{text}");
            }
            assert!(text.contains("sub/đổi [1].md"), "{text}");
        }
        assert_eq!(status["files"].as_array().unwrap().len(), 3);
        assert!(staged.to_string().contains("old.txt"));
        assert!(staged.to_string().contains("+INSIDE staged"));
        assert!(!staged.to_string().contains("unstaged"));
        assert!(current.to_string().contains("+INSIDE unstaged"));
        assert!(current.to_string().contains("+SECOND unstaged"));
        assert!(!single.to_string().contains("SECOND"));
        for bad in [
            "../outer.txt",
            ":(top)outer.txt",
            "sub/.env.local",
            "auth.json",
        ] {
            assert!(call(&root, "git_diff", json!({"path":bad})).await.is_err());
        }
    }

    #[tokio::test]
    async fn write_read_list_and_search() {
        let dir = Fixture::new();
        let root = &dir.0;
        let canonical = workspace(root).unwrap();
        let rel = relative("new/file.txt").unwrap();
        let contents = Some("one\nHai\nthree");
        assert_eq!(snapshot(&canonical, &rel).unwrap(), None);
        assert!(!root.join("new").exists());
        replace(&canonical, &rel, None, contents).unwrap();
        assert_eq!(snapshot(&canonical, &rel).unwrap().as_deref(), contents);
        let read = call(
            root,
            "read_file",
            json!({"path":"new/file.txt","start_line":2,"max_lines":1}),
        )
        .await
        .unwrap();
        assert_eq!(read["content"], "Hai\n");
        assert_eq!(read["truncated"], true);
        fs::write(root.join(".env.local"), "hai").unwrap();
        let list = call(root, "list_files", json!({})).await.unwrap();
        assert_eq!(list["entries"].as_array().unwrap().len(), 1);
        let search = call(root, "search_files", json!({"query":"HAI"}))
            .await
            .unwrap();
        assert_eq!(search["matches"].as_array().unwrap().len(), 1);
        assert_eq!(search["matches"][0]["line"], 2);
        // Regex search, glob filtering and context lines
        let rx = call(
            root,
            "search_files",
            json!({"query":"h[ai]+$","regex":true,"glob":"*.txt"}),
        )
        .await
        .unwrap();
        assert!(!rx["matches"].as_array().unwrap().is_empty());
        assert!(
            call(root, "search_files", json!({"query":"(","regex":true}))
                .await
                .is_err()
        );
        let globbed = call(root, "search_files", json!({"query":"hai","glob":"*.rs"}))
            .await
            .unwrap();
        assert!(globbed["matches"].as_array().unwrap().is_empty());
        let ctx = call(root, "search_files", json!({"query":"Hai","context":1}))
            .await
            .unwrap();
        let hits = ctx["matches"].as_array().unwrap();
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0]["context"], true);
        assert!(hits[1].get("context").is_none());
        replace(&canonical, &rel, contents, Some("replacement")).unwrap();
        assert_eq!(fs::read_to_string(root.join(&rel)).unwrap(), "replacement");
    }

    #[tokio::test]
    async fn search_and_list_respect_nested_gitignore_rules() {
        let dir = Fixture::new();
        let root = &dir.0;
        fs::create_dir_all(root.join("build")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::create_dir_all(root.join("nested/out")).unwrap();
        fs::write(
            root.join(".gitignore"),
            "ignored.txt\nbuild/\n*.log\n!keep.log\n/out/*.js\n",
        )
        .unwrap();
        fs::write(root.join("ignored.txt"), "needle ignored").unwrap();
        fs::write(root.join("build/out.txt"), "needle build").unwrap();
        fs::write(root.join("logs/debug.log"), "needle log").unwrap();
        fs::write(root.join("logs/keep.log"), "needle keep").unwrap();
        fs::write(root.join("src/visible.txt"), "needle src").unwrap();
        fs::write(root.join("src/.gitignore"), "secret.txt\n").unwrap();
        fs::write(root.join("src/secret.txt"), "needle secret").unwrap();
        fs::write(root.join("out/a.js"), "needle outroot").unwrap();
        fs::write(root.join("nested/out/a.js"), "needle nestedout").unwrap();
        let slash = |value: &str| value.replace('\\', "/");
        let search = call(root, "search_files", json!({"query": "needle"}))
            .await
            .unwrap();
        let paths: Vec<String> = search["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| slash(m["path"].as_str().unwrap()))
            .collect();
        assert!(paths.contains(&"src/visible.txt".to_owned()), "{paths:?}");
        assert!(paths.contains(&"logs/keep.log".to_owned()), "{paths:?}");
        assert!(
            paths.contains(&"nested/out/a.js".to_owned()),
            "anchored /out rule must not hide nested folders: {paths:?}"
        );
        for denied in [
            "ignored.txt",
            "build/out.txt",
            "logs/debug.log",
            "src/secret.txt",
            "out/a.js",
        ] {
            assert!(
                !paths.iter().any(|p| p == denied),
                "{denied} should be ignored: {paths:?}"
            );
        }
        let included = call(
            root,
            "search_files",
            json!({"query": "needle", "include_ignored": true}),
        )
        .await
        .unwrap();
        let included_paths: Vec<String> = included["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| slash(m["path"].as_str().unwrap()))
            .collect();
        for expected in ["ignored.txt", "build/out.txt", "src/secret.txt", "out/a.js"] {
            assert!(
                included_paths.iter().any(|p| p == expected),
                "{expected} missing from include_ignored: {included_paths:?}"
            );
        }
        let list = call(root, "list_files", json!({})).await.unwrap();
        let names: Vec<String> = list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| slash(e["path"].as_str().unwrap()))
            .collect();
        assert!(names.contains(&"src".to_owned()));
        assert!(names.contains(&"logs".to_owned()));
        assert!(!names.contains(&"ignored.txt".to_owned()), "{names:?}");
        assert!(!names.contains(&"build".to_owned()), "{names:?}");
        let list_included = call(root, "list_files", json!({"include_ignored": true}))
            .await
            .unwrap();
        let all_names: Vec<String> = list_included["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| slash(e["path"].as_str().unwrap()))
            .collect();
        assert!(
            all_names.contains(&"ignored.txt".to_owned()),
            "{all_names:?}"
        );
        assert!(all_names.contains(&"build".to_owned()), "{all_names:?}");
        // Listing a subfolder applies its own nested .gitignore.
        let src = call(root, "list_files", json!({"path": "src"}))
            .await
            .unwrap();
        let src_names: Vec<String> = src["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| slash(e["path"].as_str().unwrap()))
            .collect();
        assert!(
            !src_names.iter().any(|n| n.ends_with("secret.txt")),
            "{src_names:?}"
        );
        assert!(
            src_names.iter().any(|n| n.ends_with("visible.txt")),
            "{src_names:?}"
        );
    }

    #[tokio::test]
    async fn rejects_traversal_devices_and_hidden_secrets() {
        let dir = Fixture::new();
        for path in [
            "../x",
            "a/../../x",
            r"..\x",
            r"\foo",
            r"C:\foo",
            r"\\host\share",
            "/etc/passwd",
            "thing:ads",
            "prn.txt",
            "NUL",
            "aux.md",
            "foo/.git/config",
            "foo/.env.local",
            "file.pem",
            "a/.. /file",
            "credentials.json",
        ] {
            assert!(relative(path).is_err(), "{path}");
        }
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
        assert!(call(Path::new(""), "list_files", json!({})).await.is_err());
    }

    #[tokio::test]
    async fn rejects_links_including_intermediate_paths() {
        let dir = Fixture::new();
        let outside = Fixture::new();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside.0, dir.0.join("link")).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
            let status = std::process::Command::new(shell)
                .creation_flags(0x0800_0000)
                .env("CODEY_TEST_TARGET", &outside.0)
                .current_dir(&dir.0)
                .args(["-NoProfile", "-NonInteractive", "-Command",
                    "New-Item -ItemType Junction -Path link -Target $env:CODEY_TEST_TARGET -ErrorAction Stop | Out-Null"])
                .status().unwrap();
            assert!(status.success());
        }
        fs::write(outside.0.join("file"), "private").unwrap();
        let request = json!({"path":"link/file","content":"forbidden"});
        assert!(call(&dir.0, "read_file", request.clone()).await.is_err());
        assert!(
            replace(
                &workspace(&dir.0).unwrap(),
                Path::new("link/file"),
                Some("private"),
                Some("forbidden")
            )
            .is_err()
        );
        assert!(
            call(&dir.0, "search_files", json!({"query":"private"}))
                .await
                .unwrap()["matches"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn sandbox_limits_files_and_loopback() {
        let dir = Fixture::new();
        let work = dir.0.join("demo project");
        fs::create_dir(&work).unwrap();
        fs::write(dir.0.join("private.txt"), "private").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let script = format!(
            r#"
            $ErrorActionPreference='Stop'
            Set-Content -LiteralPath inside.txt -Value 'ok'
            node.exe -e "const fs=require('fs');fs.writeFileSync('test.js','console.log(42)')"
            if ($LASTEXITCODE -ne 0 -or (node.exe test.js) -ne '42') {{exit 13}}
            try {{[IO.File]::ReadAllText('..\private.txt');exit 10}} catch {{'read blocked'}}
            try {{[IO.File]::WriteAllText('..\outside.txt','bad');exit 11}} catch {{'write blocked'}}
            $c=New-Object System.Net.Sockets.TcpClient
            try {{if ($c.ConnectAsync('127.0.0.1',{port}).Wait(2000)) {{exit 12}}}} catch {{}}
            $c.Dispose()
            'network blocked'
        "#
        );
        let v = call(&work, "run_command", json!({"command":script}))
            .await
            .unwrap();
        assert_eq!(v["success"], true, "{v}");
        assert!(work.join("inside.txt").is_file(), "{v}");
        assert!(!dir.0.join("outside.txt").exists());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(v["stdout"].as_str().unwrap().contains("network blocked"));
    }

    #[tokio::test]
    async fn approved_shell_starts_in_selected_folder_and_bounds_output() {
        let dir = Fixture::new();
        fs::write(dir.0.join("sample.txt"), "selected folder").unwrap();
        let script = if cfg!(windows) {
            "Get-Content -LiteralPath sample.txt; 'x' * 40000"
        } else {
            "cat sample.txt; printf '%40000s' x"
        };
        let value = call(&dir.0, "run_command", json!({"command":script}))
            .await
            .unwrap();
        assert_eq!(value["success"], true, "{}", value["stderr"]);
        assert!(
            value["stdout"]
                .as_str()
                .unwrap()
                .starts_with("selected folder"),
            "stderr: {}",
            value["stderr"]
        );
        assert_eq!(value["truncated"], true);
    }
}
