//! Workspace file tools only accept relative paths inside the selected folder.
//! Windows commands run inside the shared AppContainer launcher after approval.

use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    rc::Rc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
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
            "git_log",
            "Show recent Git commits (hash, date, author, subject) for the workspace, optionally limited to a relative path.",
            json!({"path":path,"limit":{"type":"integer","minimum":1,"maximum":50,"description":"Number of commits to return (default 15)."}}),
            &[],
        ),
        tool(
            "git_branch",
            "Create a Git branch in the workspace, switching to it by default. Requires approval.",
            json!({"name":{"type":"string","description":"New branch name."},"checkout":{"type":"boolean","description":"Switch to the new branch (default true)."}}),
            &["name"],
        ),
        tool(
            "git_commit",
            "Stage changes under the workspace and create a Git commit. Requires approval and a commit message.",
            json!({"message":{"type":"string","description":"Commit message."}}),
            &["message"],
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
        let candidate = match &self.base {
            Some(base) => match rel.strip_prefix(base.as_str()) {
                Some(rest) => rest,
                None => return false,
            },
            None => rel,
        };
        if !self.dir_only || is_dir {
            return self.regex.is_match(candidate);
        }
        candidate
            .match_indices('/')
            .any(|(index, _)| self.regex.is_match(&candidate[..index]))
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
                let mut inner = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == ']' && !inner.is_empty() {
                        closed = true;
                        break;
                    }
                    inner.push(next);
                }
                if !closed {
                    out.push_str("\\[");
                    continue;
                }
                let mut body = inner.as_str();
                let negated = body.starts_with(['!', '^']);
                if negated {
                    body = &body[1..];
                }
                if body.is_empty() {
                    return None;
                }
                let escaped: String = body
                    .chars()
                    .map(|c| match c {
                        '\\' | ']' | '[' | '^' | '-' => format!("\\{c}"),
                        other => other.to_string(),
                    })
                    .collect();
                out.push_str(if negated { "[^" } else { "[" });
                out.push_str(&escaped);
                out.push(']');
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
                    let item = if term.is_match(extra) {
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
fn decode_text(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                let bad = error.error_len();
                if valid > 0 {
                    out.push_str(&String::from_utf8_lossy(&pending[..valid]));
                    pending.drain(..valid);
                }
                match bad {
                    Some(len) => {
                        let len = len.clamp(1, pending.len());
                        out.push('\u{fffd}');
                        pending.drain(..len);
                    }
                    None => break,
                }
            }
        }
    }
    out
}

async fn drain(
    mut stream: impl AsyncRead + Unpin,
    redact: &[(String, String)],
) -> io::Result<(String, bool)> {
    let mut output = String::new();
    let mut buffer = [0; 8192];
    let mut truncated = false;
    let mut redactor = crate::vault::StreamRedactor::new(redact);
    let mut pending = Vec::new();
    let push = |text: String, output: &mut String, truncated: &mut bool| {
        let room = (MAX_OUTPUT / 2).saturating_sub(output.len());
        let keep = text.floor_char_boundary(text.len().min(room));
        *truncated |= keep < text.len();
        output.push_str(&text[..keep]);
    };
    loop {
        let n = stream.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&buffer[..n]);
        let text = decode_text(&mut pending);
        if !text.is_empty() {
            push(redactor.push(&text), &mut output, &mut truncated);
        }
    }
    if !pending.is_empty() {
        let text = String::from_utf8_lossy(&pending).into_owned();
        push(redactor.push(&text), &mut output, &mut truncated);
    }
    push(redactor.finish(), &mut output, &mut truncated);
    Ok((output, truncated))
}

pub(crate) async fn command(
    root: &Path,
    script: &str,
    access: crate::sandbox::Access,
    env: &[(String, String)],
    redact: &[(String, String)],
) -> Result<Value, String> {
    command_timeout(root, script, access, 45, env, redact).await
}

pub(crate) async fn command_timeout(
    root: &Path,
    script: &str,
    access: crate::sandbox::Access,
    timeout_secs: u64,
    env: &[(String, String)],
    redact: &[(String, String)],
) -> Result<Value, String> {
    if script.trim().is_empty() || script.len() > 16 * 1024 || script.contains('\0') {
        return Err("Expected a non-empty command up to 16 KiB.".into());
    }
    let mut child = crate::sandbox::shell_with_env(&workspace(root)?, script, access, env.to_vec())
        .await
        .map_err(|e| format!("Could not start workspace command: {e}"))?;
    let out = child.stdout.take().ok_or("No stdout pipe.")?;
    let err = child.stderr.take().ok_or("No stderr pipe.")?;
    let wait = async { tokio::try_join!(child.wait(), drain(out, redact), drain(err, redact)) };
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

fn git_base(root: &Path, args: &[&str], paths: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args([
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotePath=false",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "commit.gpgSign=false",
    ])
    .args(args);
    if !paths.is_empty() {
        cmd.arg("--").args(paths);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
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
    cmd.current_dir(root)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn git_error(stderr: &str) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("unknown error");
    line.chars().take(300).collect()
}

async fn git_cmd(root: &Path, args: &[&str], paths: &[&str]) -> Result<(String, bool), String> {
    let mut child = git_base(root, args, paths)
        .spawn()
        .map_err(|_| "git was not found on this machine.")?;
    let out = child.stdout.take().ok_or("No stdout pipe.")?;
    let err = child.stderr.take().ok_or("No stderr pipe.")?;
    let wait = async { tokio::try_join!(child.wait(), drain(out, &[]), drain(err, &[])) };
    let (status, (stdout, out_cut), _) = timeout(Duration::from_secs(15), wait)
        .await
        .map_err(|_| "git command timed out.")?
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Could not read Git repository in this folder.".into());
    }
    Ok((stdout, out_cut))
}

#[allow(clippy::too_many_arguments)]
async fn git_write(
    root: &Path,
    args: &[&str],
    paths: &[&str],
    stdin: Option<&[u8]>,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<(bool, Vec<u8>, String, bool), String> {
    git_output(git_base(root, args, paths), stdin, timeout_secs, max_bytes).await
}

async fn git_output(
    mut command: Command,
    stdin: Option<&[u8]>,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<(bool, Vec<u8>, String, bool), String> {
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|_| "git was not found on this machine.".to_string())?;
    if let Some(data) = stdin {
        let mut pipe = child.stdin.take().ok_or("No stdin pipe.")?;
        pipe.write_all(data)
            .await
            .map_err(|_| "Could not send Git input.".to_string())?;
        drop(pipe);
    }
    let stdout = child.stdout.take().ok_or("No stdout pipe.")?;
    let stderr = child.stderr.take().ok_or("No stderr pipe.")?;
    let read_out = async {
        let mut buf = Vec::new();
        let mut limited = stdout.take(max_bytes as u64 + 1);
        limited
            .read_to_end(&mut buf)
            .await
            .map_err(|_| "Could not read Git output.".to_string())?;
        // Let Git finish writing even when we only keep a bounded prefix.
        tokio::io::copy(&mut limited.into_inner(), &mut tokio::io::sink())
            .await
            .map_err(|e| e.to_string())?;
        Ok::<Vec<u8>, String>(buf)
    };
    let read_err = async {
        let mut buf = Vec::new();
        let mut limited = stderr.take(8_192);
        let _ = limited.read_to_end(&mut buf).await;
        let _ = tokio::io::copy(&mut limited.into_inner(), &mut tokio::io::sink()).await;
        Ok::<String, String>(String::from_utf8_lossy(&buf).into_owned())
    };
    let wait = async {
        let (out, err, status) = tokio::try_join!(read_out, read_err, async {
            child
                .wait()
                .await
                .map_err(|_| "Git process failed.".to_string())
        })?;
        Ok::<_, String>((out, err, status))
    };
    let (mut out, err, status) = timeout(Duration::from_secs(timeout_secs), wait)
        .await
        .map_err(|_| "Git command timed out.".to_string())??;
    let truncated = out.len() > max_bytes;
    out.truncate(max_bytes);
    Ok((status.success(), out, err, truncated))
}

fn valid_git_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.chars().any(|c| c.is_control() || c.is_whitespace())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c))
}

async fn git_branch(root: &Path, args: &Value) -> Result<Value, String> {
    let name = string(args, "name")?.trim();
    if !valid_git_branch(name) {
        return Err("Enter a valid branch name without spaces, .., or control characters.".into());
    }
    let checkout = args["checkout"] != false;
    let (ok, _out, err, _) = if checkout {
        git_write(root, &["switch", "-c", name], &[], None, 15, MAX_OUTPUT).await?
    } else {
        git_write(root, &["branch", name], &[], None, 15, MAX_OUTPUT).await?
    };
    if !ok {
        return Err(format!("Git could not create branch: {}", git_error(&err)));
    }
    Ok(json!({"success":true,"branch":name,"checkedOut":checkout}))
}

async fn git_commit(root: &Path, args: &Value) -> Result<Value, String> {
    let message = string(args, "message")?.trim();
    if message.is_empty() || message.len() > 2000 || message.contains('\0') {
        return Err("Enter a commit message up to 2000 characters.".into());
    }
    let (prefix, prefix_cut) = git_cmd(root, &["rev-parse", "--show-prefix"], &[]).await?;
    let prefix = prefix.trim_end_matches(['\r', '\n']);
    if prefix_cut || (!prefix.is_empty() && !prefix.ends_with('/')) || prefix.contains('\u{fffd}') {
        return Err("Invalid Git folder path.".into());
    }
    let (raw, cut) = git_cmd(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
        &["."],
    )
    .await?;
    if cut {
        return Err("Too many changes to commit safely in one step.".into());
    }
    let mut paths = Vec::new();
    for entry in git_records(&raw) {
        let Some((code, repo_path)) = entry.split_at_checked(3) else {
            continue;
        };
        if !code.ends_with(' ') {
            continue;
        }
        let Some(name) = repo_path.strip_prefix(prefix) else {
            continue;
        };
        if !name.is_empty() && git_file(root, name) {
            paths.push(name.to_owned());
        }
    }
    if paths.is_empty() {
        return Err(if raw.is_empty() {
            "Nothing to commit in this workspace.".into()
        } else {
            "Nothing safe to commit in this workspace (protected files are excluded).".into()
        });
    }
    let path_refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let (ok, _out, err, _) =
        git_write(root, &["add", "-A"], &path_refs, None, 15, MAX_OUTPUT).await?;
    if !ok {
        return Err(format!("Git could not stage changes: {}", git_error(&err)));
    }
    let (ok, out, err, _) = git_write(
        root,
        &["commit", "-m", message],
        &path_refs,
        None,
        30,
        MAX_OUTPUT,
    )
    .await?;
    if !ok {
        return Err(format!("Git could not commit: {}", git_error(&err)));
    }
    let (hash, hash_cut) = git_cmd(root, &["rev-parse", "HEAD"], &[]).await?;
    if hash_cut || hash.trim().is_empty() {
        return Err("Could not read the new commit hash.".into());
    }
    Ok(json!({
        "success": true,
        "commit": hash.trim(),
        "stdout": String::from_utf8_lossy(&out).trim(),
    }))
}

async fn worktree_cleanup(root: &Path, dest: &Path) {
    if let Some(dest_str) = dest.to_str() {
        let _ = git_write(
            root,
            &["worktree", "remove", "--force", dest_str],
            &[],
            None,
            20,
            4096,
        )
        .await;
    }
}

/// Create a detached worktree at HEAD and overlay the current tracked diff and
/// untracked files so the isolated agent starts from the same working state.
pub(crate) async fn worktree_create(root: &Path, dest: &Path) -> Result<String, String> {
    let root = workspace(root)?;
    let (prefix, prefix_cut) = git_cmd(&root, &["rev-parse", "--show-prefix"], &[]).await?;
    if prefix_cut || !prefix.trim().is_empty() {
        return Err(
            "Worktree isolation requires the workspace folder to be the Git repository root."
                .into(),
        );
    }
    let dest_str = dest.to_str().ok_or("Worktree path is not valid UTF-8.")?;
    if dest.exists() {
        return Err("Worktree folder already exists.".into());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let (ok, _out, err, cut) = git_write(
        &root,
        &[
            "-c",
            "core.autocrlf=false",
            "worktree",
            "add",
            "--detach",
            dest_str,
            "HEAD",
        ],
        &[],
        None,
        30,
        64 * 1024,
    )
    .await?;
    if !ok || cut {
        worktree_cleanup(&root, dest).await;
        return Err(format!(
            "Git could not create worktree: {}",
            git_error(&err)
        ));
    }
    let (ok, patch, err, cut) = git_write(
        &root,
        &[
            "diff",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "HEAD",
        ],
        &[],
        None,
        15,
        2 * 1024 * 1024,
    )
    .await?;
    if !ok || cut {
        worktree_cleanup(&root, dest).await;
        return Err(if cut {
            "Workspace changes are too large for a worktree.".into()
        } else {
            format!("Could not read workspace changes: {}", git_error(&err))
        });
    }
    if !patch.is_empty() {
        let (ok, _out, err, cut) = git_write(
            dest,
            &[
                "-c",
                "core.autocrlf=false",
                "apply",
                "--binary",
                "--whitespace=nowarn",
                "-",
            ],
            &[],
            Some(&patch),
            20,
            64 * 1024,
        )
        .await?;
        if !ok || cut {
            worktree_cleanup(&root, dest).await;
            return Err(format!(
                "Could not copy current workspace changes into the worktree: {}",
                git_error(&err)
            ));
        }
    }
    let (raw, cut) = git_cmd(
        &root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        &[],
    )
    .await?;
    if cut {
        worktree_cleanup(&root, dest).await;
        return Err("Too many untracked files for worktree isolation.".into());
    }
    let entries: Vec<String> = git_records(&raw).map(str::to_owned).collect();
    if entries.len() > 512 {
        worktree_cleanup(&root, dest).await;
        return Err("Too many untracked files for worktree isolation.".into());
    }
    let copied: Result<(), String> = (|| {
        let mut total = 0_u64;
        for entry in entries {
            let Ok(rel) = relative(&entry) else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let source = resolve(&root, &rel, false).map_err(|_| {
                "Links and special files cannot be copied into a worktree.".to_owned()
            })?;
            let meta = fs::symlink_metadata(&source).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
                return Err("Untracked file is binary or too large for worktree isolation.".into());
            }
            total += meta.len();
            if total > 32 * 1024 * 1024 {
                return Err("Untracked files exceed the 32 MiB worktree limit.".into());
            }
            let target = dest.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(&source, &target).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(error) = copied {
        worktree_cleanup(&root, dest).await;
        return Err(error);
    }
    let baseline = worktree_snapshot(dest).await;
    if baseline.is_err() {
        worktree_cleanup(&root, dest).await;
    }
    baseline
}

// Snapshot the files, including untracked additions, without staging anything
// in the worker's index or moving its HEAD. Both endpoints are immutable trees.
async fn worktree_snapshot(dest: &Path) -> Result<String, String> {
    let index = dest.with_file_name(format!("{}.index", Uuid::new_v4()));
    let run = async |args: &[&str]| {
        let mut cmd = git_base(dest, args, &[]);
        cmd.env("GIT_INDEX_FILE", &index);
        let (ok, out, err, cut) = git_output(cmd, None, 30, 4096).await?;
        if !ok || cut {
            return Err(format!("Could not snapshot worktree: {}", git_error(&err)));
        }
        Ok(out)
    };
    let result = async {
        run(&["read-tree", "HEAD"]).await?;
        run(&["add", "-A", "--", "."]).await?;
        let tree = run(&["write-tree"]).await?;
        let tree = String::from_utf8(tree).map_err(|e| e.to_string())?;
        let tree = tree.trim();
        if tree.is_empty() || !tree.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid worktree snapshot ID.".into());
        }
        Ok(tree.to_owned())
    }
    .await;
    let _ = fs::remove_file(index);
    result
}

pub(crate) async fn worktree_capture(
    dest: &Path,
    baseline: &str,
    max_bytes: usize,
) -> Result<Value, String> {
    let end = worktree_snapshot(dest).await?;
    let (ok, out, err, cut) = git_write(
        dest,
        &[
            "diff",
            "--binary",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            baseline,
            &end,
        ],
        &[],
        None,
        15,
        max_bytes,
    )
    .await?;
    if !ok {
        return Err(format!("Could not read worktree diff: {}", git_error(&err)));
    }
    if cut {
        return Err(format!(
            "Worktree patch exceeds the {max_bytes} byte artifact limit."
        ));
    }
    if baseline != end && out.is_empty() {
        return Err("Git returned an empty patch for different worktree snapshots.".into());
    }
    let diff = String::from_utf8(out).map_err(|_| "Worktree patch is not valid UTF-8.")?;
    let (names, names_cut) =
        git_cmd(dest, &["diff", "--name-only", "-z", baseline, &end], &[]).await?;
    let mut records = git_records(&names);
    let files: Vec<_> = records.by_ref().take(200).collect();
    Ok(json!({
        "diff": diff,
        "bytes": diff.len(),
        "truncated": false,
        "filesTruncated": names_cut || records.next().is_some(),
        "files": files,
    }))
}

pub(crate) async fn worktree_remove(root: &Path, dest: &Path) -> Result<(), String> {
    let root = workspace(root)?;
    let dest_str = dest.to_str().ok_or("Worktree path is not valid UTF-8.")?;
    let (ok, _out, err, _) = git_write(
        &root,
        &["worktree", "remove", "--force", dest_str],
        &[],
        None,
        20,
        4096,
    )
    .await?;
    if !ok {
        let _ = git_write(&root, &["worktree", "prune"], &[], None, 10, 4096).await;
        if dest.exists() {
            return Err(format!("Could not remove worktree: {}", git_error(&err)));
        }
    }
    Ok(())
}

pub(crate) struct GitBaseline {
    pub commit: String,
    pub prefix: String,
    pub untracked: HashSet<String>,
}

pub(crate) struct ExternalChange {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
}

async fn git_blob(root: &Path, commit: &str, repo_path: &str) -> Result<String, String> {
    let spec = format!("{commit}:{repo_path}");
    let (ok, out, _err, cut) =
        git_write(root, &["cat-file", "blob", &spec], &[], None, 10, MAX_FILE).await?;
    if !ok {
        return Err("Cannot read the pre-command blob.".into());
    }
    if cut || out.len() > MAX_FILE {
        return Err("File too large to checkpoint.".into());
    }
    if out.contains(&0) {
        return Err("Binary file skipped.".into());
    }
    String::from_utf8(out).map_err(|_| "Non-UTF-8 file skipped.".into())
}

/// Capture a baseline for shell commands without mutating the repository.
/// Uses a stash commit for pre-existing tracked edits and refuses when a safe
/// baseline cannot be established.
pub(crate) async fn git_baseline(root: &Path) -> Option<GitBaseline> {
    let root = workspace(root).ok()?;
    let (head, head_cut) = git_cmd(&root, &["rev-parse", "--verify", "HEAD"], &[])
        .await
        .ok()?;
    let head = head.trim();
    if head_cut || head.is_empty() {
        return None;
    }
    let (prefix, prefix_cut) = git_cmd(&root, &["rev-parse", "--show-prefix"], &[])
        .await
        .ok()?;
    let prefix = prefix.trim_end_matches(['\r', '\n']).to_owned();
    if prefix_cut || prefix.contains('\u{fffd}') || prefix.chars().any(char::is_control) {
        return None;
    }
    let (dirty, dirty_cut) = git_cmd(
        &root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ],
        &[],
    )
    .await
    .ok()?;
    if dirty_cut {
        return None;
    }
    let commit = if dirty.is_empty() {
        head.to_owned()
    } else {
        let (stash, stash_cut) = git_cmd(&root, &["stash", "create"], &[]).await.ok()?;
        let stash = stash.trim();
        if stash_cut || stash.is_empty() {
            return None;
        }
        stash.to_owned()
    };
    let (raw, raw_cut) = git_cmd(
        &root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
        ],
        &["."],
    )
    .await
    .ok()?;
    if raw_cut {
        return None;
    }
    let untracked = git_records(&raw).map(str::to_owned).collect();
    Some(GitBaseline {
        commit,
        prefix,
        untracked,
    })
}

pub(crate) async fn git_external_changes(
    root: &Path,
    baseline: &GitBaseline,
) -> Result<Vec<ExternalChange>, String> {
    let root = workspace(root)?;
    // Compare with the pre-command tree, not HEAD. A command can revert a
    // dirty file or commit its result, leaving a clean git status.
    let (raw, cut) = git_cmd(
        &root,
        &[
            "diff",
            "--name-status",
            "--no-relative",
            "-z",
            "--no-renames",
            "--ignore-submodules=all",
            &baseline.commit,
        ],
        &["."],
    )
    .await?;
    let (others, others_cut) = git_cmd(
        &root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
        ],
        &["."],
    )
    .await?;
    if cut || others_cut {
        return Err("Too many changed files to checkpoint.".into());
    }
    let mut fields = git_records(&raw);
    let tracked = std::iter::from_fn(|| Some((fields.next()?, fields.next()?)));
    let new_files = git_records(&others)
        .filter(|path| !baseline.untracked.contains(*path))
        .map(|path| ("A", path));
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    for (code, repo_path) in tracked.chain(new_files) {
        let Some(path) = repo_path.strip_prefix(&baseline.prefix) else {
            continue;
        };
        if !seen.insert(repo_path) || path.contains(['\u{fffd}', '\\']) {
            continue;
        }
        let rel = match relative(path) {
            Ok(rel) if !rel.as_os_str().is_empty() => rel,
            _ => continue,
        };
        let before = match code {
            "A" if !baseline.untracked.contains(repo_path) => None,
            "M" | "D" => match git_blob(&root, &baseline.commit, repo_path).await {
                Ok(value) => Some(value),
                Err(_) => continue,
            },
            _ => continue,
        };
        let after = match snapshot(&root, &rel) {
            Ok(value) => value,
            Err(_) => continue,
        };
        if before == after {
            continue;
        }
        changes.push(ExternalChange {
            path: rel,
            before,
            after,
        });
        if changes.len() >= 50 {
            break;
        }
    }
    Ok(changes)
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

async fn git_log(root: &Path, args: &Value) -> Result<Value, String> {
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
    let limit = args["limit"].as_u64().unwrap_or(15).clamp(1, 50);
    let (raw, cut) = git_cmd(
        root,
        &[
            "log",
            "--date=short",
            "--no-show-signature",
            "--no-notes",
            "--format=%H\u{1f}%ad\u{1f}%an\u{1f}%s\u{1e}",
            "-n",
            &limit.to_string(),
        ],
        &[&scope],
    )
    .await?;
    let mut commits = Vec::new();
    for record in raw.split('\u{1e}') {
        let record = record.trim_start_matches(['\r', '\n']);
        let fields: Vec<&str> = record.split('\u{1f}').collect();
        if fields.len() < 4 || fields[0].trim().is_empty() {
            continue;
        }
        commits.push(json!({
            "hash": fields[0].trim(),
            "date": fields[1].trim(),
            "author": fields[2].trim(),
            "subject": fields[3].trim(),
        }));
    }
    Ok(json!({"count": commits.len(), "commits": commits, "truncated": cut}))
}

pub async fn call(root: &Path, name: &str, args: Value) -> Result<Value, String> {
    let root = workspace(root)?;
    if name == "run_command" {
        return command(
            &root,
            string(&args, "command")?,
            Default::default(),
            &[],
            &[],
        )
        .await;
    }
    if name == "git_status" {
        return git_status(&root).await;
    }
    if name == "git_diff" {
        return git_diff(&root, &args).await;
    }
    if name == "git_log" {
        return git_log(&root, &args).await;
    }
    if name == "git_commit" {
        return git_commit(&root, &args).await;
    }
    if name == "git_branch" {
        return git_branch(&root, &args).await;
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

    fn test_git(cwd: &Path, args: &[&str]) {
        let mut cmd = std::process::Command::new("git");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let result = cmd.current_dir(cwd).args(args).output().unwrap();
        assert!(
            result.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[tokio::test]
    async fn git_stays_within_selected_directory_and_omits_protected_files() {
        let dir = Fixture::new();
        let root = dir.0.join("dự án");
        fs::create_dir_all(root.join("sub")).unwrap();
        let git = |args: &[&str]| test_git(&dir.0, args);
        git(&["init", "--quiet"]);
        git(&["config", "user.name", "Codey"]);
        git(&["config", "user.email", "test@example.org"]);
        git(&["config", "commit.gpgSign", "false"]);
        git(&["config", "core.autocrlf", "false"]);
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
        let inside = call(
            root,
            "search_files",
            json!({"query":"needle","path":"build"}),
        )
        .await
        .unwrap();
        assert!(
            inside["matches"].as_array().unwrap().is_empty(),
            "search inside ignored folder leaked: {inside}"
        );
        let list_inside = call(root, "list_files", json!({"path":"build"}))
            .await
            .unwrap();
        assert!(
            list_inside["entries"].as_array().unwrap().is_empty(),
            "list inside ignored folder leaked: {list_inside}"
        );
    }

    #[test]
    fn gitignore_negated_classes_and_dir_rules() {
        let rules = parse_gitignore(None, "[!a]b\nsecrets/\n");
        assert!(is_ignored(&rules, "cb", false));
        assert!(!is_ignored(&rules, "ab", false));
        assert!(is_ignored(&rules, "secrets", true));
        assert!(is_ignored(&rules, "secrets/file.txt", false));
        assert!(is_ignored(&rules, "nested/secrets/file.txt", false));
        assert!(!is_ignored(&rules, "secrets", false));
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
    async fn git_branch_commit_worktree_and_shell_baseline() {
        let root = std::env::temp_dir().join(format!("codey-git-{}", Uuid::new_v4()));
        let home = root.join("home");
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&home).unwrap();
        let git = test_git;
        git(&project, &["init"]);
        git(&project, &["config", "user.name", "Codey Test"]);
        git(&project, &["config", "user.email", "codey@example.invalid"]);
        fs::write(project.join("readme.md"), "first\n").unwrap();
        git(&project, &["add", "."]);
        git(&project, &["commit", "-m", "initial"]);
        git(&project, &["branch", "-M", "main"]);

        let branched = call(&project, "git_branch", json!({"name":"feature"}))
            .await
            .unwrap();
        assert_eq!(branched["branch"], "feature");
        assert_eq!(branched["checkedOut"], true);
        let rejected = call(&project, "git_branch", json!({"name":"../bad"})).await;
        assert!(rejected.is_err());

        fs::write(project.join("readme.md"), "second\n").unwrap();
        fs::write(project.join(".env.local"), "SECRET").unwrap();
        let hook = project.join(".git").join("hooks").join("pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let committed = call(&project, "git_commit", json!({"message":"second commit"}))
            .await
            .unwrap();
        assert_eq!(committed["success"], true);
        assert_eq!(committed["commit"].as_str().unwrap().len(), 40);
        let (show, _) = git_cmd(&project, &["show", "--stat", "--format=", "HEAD"], &[])
            .await
            .unwrap();
        assert!(!show.contains(".env.local"), "{show}");
        let (others, _) = git_cmd(
            &project,
            &["ls-files", "--others", "--exclude-standard"],
            &[],
        )
        .await
        .unwrap();
        assert!(others.contains(".env.local"), "{others}");
        let log = call(&project, "git_log", json!({"limit": 5}))
            .await
            .unwrap();
        assert_eq!(log["count"], 2, "{log}");
        assert_eq!(log["commits"][0]["subject"], "second commit");
        assert_eq!(log["commits"][1]["subject"], "initial");
        assert_eq!(log["commits"][0]["hash"].as_str().unwrap().len(), 40);
        assert!(
            call(&project, "git_log", json!({"path": ".env.local"}))
                .await
                .is_err()
        );
        fs::remove_file(&hook).unwrap();
        assert!(
            call(&project, "git_commit", json!({"message":"empty"}))
                .await
                .is_err()
        );

        // Worktree isolation starts from the current tracked + untracked state.
        fs::write(project.join("readme.md"), "dirty\n").unwrap();
        fs::write(project.join("new.txt"), "untracked\n").unwrap();
        let wt = home.join("worktrees").join("sub-1");
        let start = worktree_create(&project, &wt).await.unwrap();
        assert_eq!(fs::read_to_string(wt.join("readme.md")).unwrap(), "dirty\n");
        assert_eq!(
            fs::read_to_string(wt.join("new.txt")).unwrap(),
            "untracked\n"
        );
        assert!(
            !wt.join(".env.local").exists(),
            "protected files must not be copied into a worktree"
        );
        let empty = worktree_capture(&wt, &start, MAX_FILE).await.unwrap();
        assert_eq!(empty["bytes"], 0);
        git(&wt, &["diff", "--cached", "--exit-code"]);
        fs::write(wt.join("inside.txt"), "isolated\n").unwrap();
        git(&wt, &["add", "inside.txt"]);
        git(&wt, &["commit", "-m", "isolated"]);
        let capture = worktree_capture(&wt, &start, MAX_FILE).await.unwrap();
        assert_eq!(capture["files"], json!(["inside.txt"]));
        let patch = home.join("worker.patch");
        fs::write(&patch, capture["diff"].as_str().unwrap()).unwrap();
        git(&project, &["apply", "--check", patch.to_str().unwrap()]);
        assert!(
            capture["diff"].as_str().unwrap().contains("inside.txt"),
            "{capture}"
        );
        assert!(
            capture["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "inside.txt")
        );
        fs::write(wt.join("large.txt"), "line\n".repeat(110_000)).unwrap();
        assert!(worktree_capture(&wt, &start, 512 * 1024).await.is_err());
        let large = worktree_capture(&wt, &start, crate::artifacts::MAX_TEXT_ARTIFACT)
            .await
            .unwrap();
        assert!(large["bytes"].as_u64().unwrap() > 512 * 1024);
        assert_eq!(large["truncated"], false);
        fs::write(&patch, large["diff"].as_str().unwrap()).unwrap();
        git(&project, &["apply", "--check", patch.to_str().unwrap()]);
        worktree_remove(&project, &wt).await.unwrap();
        assert!(!wt.exists());

        // Shell baseline captures pre-existing tracked dirty state safely.
        git(&project, &["worktree", "prune"]);
        let baseline = git_baseline(&project).await.unwrap();
        fs::write(project.join("readme.md"), "shell changed\n").unwrap();
        fs::write(project.join("created-by-shell.txt"), "new\n").unwrap();
        fs::remove_file(project.join("new.txt")).unwrap();
        let changes = git_external_changes(&project, &baseline).await.unwrap();
        let readme = changes
            .iter()
            .find(|c| c.path == Path::new("readme.md"))
            .unwrap();
        assert_eq!(readme.before.as_deref(), Some("dirty\n"));
        assert_eq!(readme.after.as_deref(), Some("shell changed\n"));
        let created = changes
            .iter()
            .find(|c| c.path == Path::new("created-by-shell.txt"))
            .unwrap();
        assert!(created.before.is_none());
        assert_eq!(created.after.as_deref(), Some("new\n"));
        // The pre-existing untracked file is skipped rather than risking data loss.
        assert!(!changes.iter().any(|c| c.path == Path::new("new.txt")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn shell_history_in_subfolder_includes_reverted_files_and_skips_existing_untracked() {
        let dir = Fixture::new();
        let project = &dir.0;
        let sub = project.join("sub");
        fs::create_dir_all(sub.join("sub")).unwrap();
        let git = |args: &[&str]| test_git(project, args);
        git(&["init"]);
        git(&["config", "user.name", "Codey Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
        git(&["config", "core.autocrlf", "false"]);
        fs::write(sub.join("file.txt"), "clean").unwrap();
        fs::write(sub.join("sub/file.txt"), "other").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "initial"]);
        fs::write(sub.join("prior.txt"), "prior").unwrap();
        let before = git_baseline(&sub).await.unwrap();
        fs::write(sub.join("file.txt"), "edit").unwrap();
        fs::write(sub.join("prior.txt"), "changed").unwrap();
        fs::write(project.join("outside.txt"), "outside").unwrap();
        let changes = git_external_changes(&sub, &before).await.unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, Path::new("file.txt"));
        assert_eq!(changes[0].before.as_deref(), Some("clean"));
        assert_eq!(changes[0].after.as_deref(), Some("edit"));
        let edited = git_baseline(&sub).await.unwrap();
        fs::write(sub.join("file.txt"), "clean").unwrap();
        let restored = git_external_changes(&sub, &edited).await.unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].before.as_deref(), Some("edit"));
        assert_eq!(restored[0].after.as_deref(), Some("clean"));
    }

    #[tokio::test]
    async fn approved_shell_receives_injected_environment() {
        let dir = Fixture::new();
        let script = if cfg!(windows) {
            "if ($env:VAULT_TEST_SECRET -ne 's3cr3t-value') { exit 2 }; 'env-ok'"
        } else {
            "test \"$VAULT_TEST_SECRET\" = 's3cr3t-value' && printf env-ok"
        };
        let value = command_timeout(
            &dir.0,
            script,
            Default::default(),
            45,
            &[("VAULT_TEST_SECRET".into(), "s3cr3t-value".into())],
            &[],
        )
        .await
        .unwrap();
        assert_eq!(value["success"], true, "{value}");
        assert!(value["stdout"].as_str().unwrap_or("").contains("env-ok"));
        let leak_script = if cfg!(windows) {
            "if ($env:VAULT_TEST_SECRET) { $env:VAULT_TEST_SECRET }"
        } else {
            "printf '%s' \"$VAULT_TEST_SECRET\""
        };
        let redacted = command_timeout(
            &dir.0,
            leak_script,
            Default::default(),
            45,
            &[("VAULT_TEST_SECRET".into(), "s3cr3t-value".into())],
            &[("VAULT_TEST_SECRET".into(), "s3cr3t-value".into())],
        )
        .await
        .unwrap();
        assert!(
            !redacted["stdout"]
                .as_str()
                .unwrap_or("")
                .contains("s3cr3t-value"),
            "{redacted}"
        );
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
