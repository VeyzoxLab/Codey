//! Local history of explicit, approved write_file calls only. A draft binds the
//! user's preview to exact bytes and a canonical workspace. The model receives
//! metadata, never historical file contents or the journal path.

use crate::workspace;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use serde_json::{Value, json};
use similar::{ChangeTag, DiffTag, TextDiff};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

const CHANGED: &str = "The file changed after Codey wrote it. Current contents were kept.";
const NOT_FOUND: &str = "Change not found in the selected folder.";
const MAX_ROWS: usize = 600;
const MAX_LINE: usize = 4096;
const MAX_RENDER_BYTES: usize = 128 * 1024;

#[derive(Default)]
struct Diff {
    rows: Vec<Value>,
    added: usize,
    removed: usize,
    truncated: bool,
    bytes: usize,
}

impl Diff {
    fn push(&mut self, kind: &str, text: &str, old: Option<usize>, new: Option<usize>) -> bool {
        if self.rows.len() >= MAX_ROWS || self.bytes >= MAX_RENDER_BYTES {
            self.truncated = true;
            return false;
        }
        let (text, eol) = if let Some(line) = text.strip_suffix("\r\n") {
            (line, "crlf")
        } else if let Some(line) = text.strip_suffix('\n') {
            (line, "lf")
        } else if let Some(line) = text.strip_suffix('\r') {
            (line, "cr")
        } else {
            (text, "")
        };
        let width = text.floor_char_boundary(MAX_LINE.min(MAX_RENDER_BYTES - self.bytes));
        let clipped = width != text.len();
        self.truncated |= clipped;
        self.bytes += width;
        self.rows.push(json!({
            "kind":kind, "text":&text[..width], "old":old, "new":new, "eol":eol, "clipped":clipped
        }));
        true
    }

    fn between(old: &str, new: &str) -> Self {
        let mut out = Self::default();
        if old == new {
            return out;
        }
        // Limit tokenization independently of the edit algorithm's deadline.
        // A 1 MiB text file can still contain a million empty lines.
        let too_many = [old, new].iter().any(|s| {
            s.bytes()
                .filter(|b| matches!(b, b'\n' | b'\r'))
                .nth(32_768)
                .is_some()
        });
        if too_many {
            return Self::large_file(old, new);
        }
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(80))
            .diff_lines(old, new);
        for op in diff.ops() {
            if op.tag() != DiffTag::Equal {
                out.removed += op.old_range().len();
                out.added += op.new_range().len();
            }
        }
        for (index, group) in diff.grouped_ops(3).iter().enumerate() {
            if index != 0 && !out.push("gap", "…", None, None) {
                break;
            }
            for op in group {
                for change in diff.iter_changes(op) {
                    let kind = match change.tag() {
                        ChangeTag::Delete => "remove",
                        ChangeTag::Insert => "add",
                        ChangeTag::Equal => "context",
                    };
                    if !out.push(
                        kind,
                        change.value(),
                        change.old_index().map(|i| i + 1),
                        change.new_index().map(|i| i + 1),
                    ) {
                        return out;
                    }
                }
            }
        }
        out
    }

    // A single replacement hunk between the shared prefix and suffix gives
    // linear worst-case behavior for very large line counts. Snapshots stay exact.
    fn large_file(old: &str, new: &str) -> Self {
        let mut out = Self {
            truncated: true,
            ..Default::default()
        };
        let prefix = old
            .split_inclusive('\n')
            .zip(new.split_inclusive('\n'))
            .take_while(|(a, b)| a == b)
            .count();
        let old_left = old.split_inclusive('\n').count() - prefix;
        let new_left = new.split_inclusive('\n').count() - prefix;
        let suffix = old
            .split_inclusive('\n')
            .rev()
            .zip(new.split_inclusive('\n').rev())
            .take(old_left.min(new_left))
            .take_while(|(a, b)| a == b)
            .count();
        out.removed = old_left - suffix;
        out.added = new_left - suffix;
        for (text, count, added) in [(old, out.removed, false), (new, out.added, true)] {
            for (i, line) in text
                .split_inclusive('\n')
                .skip(prefix)
                .take(count.min(MAX_ROWS / 2))
                .enumerate()
            {
                let number = prefix + i + 1;
                if !out.push(
                    if added { "add" } else { "remove" },
                    line,
                    (!added).then_some(number),
                    added.then_some(number),
                ) {
                    return out;
                }
            }
        }
        out
    }
}

pub struct Draft {
    selected: PathBuf,
    root: PathBuf,
    path: PathBuf,
    before: Option<String>,
    after: String,
    diff: Diff,
}

impl Draft {
    pub fn preview(&self) -> Value {
        json!({
            "path":self.path, "exists":self.before.is_some(), "content":self.before.as_deref().unwrap_or(""),
            "after":&self.after,
            "diff":self.diff.rows, "added":self.diff.added, "removed":self.diff.removed, "truncated":self.diff.truncated
        })
    }
}

/// Capture a surgical exact-string replacement without rewriting unrelated lines.
pub fn capture_edit(root: &Path, args: &Value) -> Result<Draft> {
    let selected = root.to_owned();
    let root = workspace::workspace(root)?;
    let path = workspace::relative(args["path"].as_str().ok_or("Missing file path.")?)?;
    if path.as_os_str().is_empty() {
        return Err("Invalid file path.".into());
    }
    let target = args["target"]
        .as_str()
        .ok_or("Missing target text to replace.")?;
    let replacement = args["replacement"]
        .as_str()
        .ok_or("Missing replacement content.")?;
    let replace_all = args["replace_all"] == true;
    if target.is_empty() {
        return Err("Target text to replace must not be empty.".into());
    }
    let before = workspace::snapshot(&root, &path)?
        .ok_or("File does not exist yet. Use write_file to create it.")?;
    let count = before.matches(target).count();
    if count == 0 {
        return Err("Target text not found in file.".into());
    }
    if count > 1 && !replace_all {
        return Err(format!(
            "Target text appears {count} times. Add more surrounding context or set replace_all: true."
        ));
    }
    let after = if replace_all {
        before.replace(target, replacement)
    } else {
        before.replacen(target, replacement, 1)
    };
    if after.len() > workspace::MAX_FILE || after.contains('\0') {
        return Err("Updated content exceeds 1 MiB UTF-8 limit.".into());
    }
    let diff = Diff::between(&before, &after);
    Ok(Draft {
        selected,
        root,
        path,
        before: Some(before),
        after,
        diff,
    })
}

/// Capture once, before showing approval. Missing parent directories are not created here.
pub fn capture(root: &Path, args: &Value) -> Result<Draft> {
    let selected = root.to_owned();
    let root = workspace::workspace(root)?;
    let path = workspace::relative(args["path"].as_str().ok_or("Missing file path.")?)?;
    let after = args["content"].as_str().ok_or("Missing file content.")?;
    if path.as_os_str().is_empty() || after.len() > workspace::MAX_FILE || after.contains('\0') {
        return Err("File path and UTF-8 content up to 1 MiB are required.".into());
    }
    let before = workspace::snapshot(&root, &path)?;
    let diff = Diff::between(before.as_deref().unwrap_or_default(), after);
    Ok(Draft {
        selected,
        root,
        path,
        before,
        after: after.to_owned(),
        diff,
    })
}

fn db_error(error: rusqlite::Error) -> String {
    format!("Could not access change history. {error}")
}

fn open(home: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        home.join("changes.sqlite"),
        OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(db_error)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(db_error)?;
    db.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS edits (
            id TEXT NOT NULL PRIMARY KEY,
            root TEXT NOT NULL, path TEXT NOT NULL, thread TEXT NOT NULL,
            updated INTEGER NOT NULL, undone_at INTEGER,
            before_text TEXT, after_text TEXT NOT NULL,
            added INTEGER NOT NULL, removed INTEGER NOT NULL,
            subagent_id TEXT NOT NULL DEFAULT '',
            deleted INTEGER NOT NULL DEFAULT 0,
            mode INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS by_workspace ON edits(root);
        CREATE INDEX IF NOT EXISTS active_file ON edits(root,path) WHERE undone_at IS NULL;
    ",
    )
    .map_err(db_error)?;
    // Safe migration for existing databases created before subagent tagging.
    let _ = db.execute(
        "ALTER TABLE edits ADD COLUMN subagent_id TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Deleted files keep their previous text for undo and a placeholder after_text.
    let _ = db.execute(
        "ALTER TABLE edits ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE edits ADD COLUMN mode INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(db)
}

#[cfg(unix)]
fn file_mode(path: &Path) -> i64 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.permissions().mode() & 0o7777) as i64)
        .unwrap_or(0)
}

#[cfg(not(unix))]
fn file_mode(_path: &Path) -> i64 {
    0
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn as_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| "Path is not valid UTF-8.".into())
}

fn summary(row: &Row<'_>) -> rusqlite::Result<Value> {
    let undone_at = row.get::<_, Option<i64>>("undone_at")?;
    Ok(json!({
        "id":row.get::<_,String>("id")?,
        "path":row.get::<_,String>("path")?,
        "thread":row.get::<_,String>("thread")?,
        "created":row.get::<_,bool>("created")?,
        "updated":row.get::<_,i64>("updated")?,
        "undone":undone_at.is_some(), "undoneAt":undone_at,
        "added":row.get::<_,i64>("added")?,
        "removed":row.get::<_,i64>("removed")?,
        "subagent":row.get::<_,String>("subagent_id").unwrap_or_default(),
        "deleted":row.get::<_,i64>("deleted").unwrap_or(0) != 0,
    }))
}

const SUMMARY: &str = "id, path, thread, before_text IS NULL AS created, updated, undone_at, added, removed, subagent_id, deleted";

/// File mutation is attempted only after staging a valid database transaction.
/// If commit fails, compensate only if the installed bytes are still ours.
fn commit(
    tx: Transaction<'_>,
    root: &Path,
    path: &Path,
    expected: Option<&str>,
    next: Option<&str>,
) -> Result<()> {
    workspace::replace(root, path, expected, next)?;
    if let Err(error) = tx.commit() {
        if workspace::replace(root, path, next, expected).is_err() {
            return Err(format!(
                "Failed to save history. Check file {}. {error}",
                path.display()
            ));
        }
        return Err(db_error(error));
    }
    Ok(())
}

/// Apply only the draft the user saw. An unchanged write is not a new revision.
#[allow(dead_code)]
pub fn apply(home: &Path, draft: &Draft, thread: &str) -> Result<Value> {
    apply_with_subagent(home, draft, thread, "")
}

/// Same as `apply`, tagging the edit with the originating subagent ID for audit/rollback.
pub fn apply_with_subagent(
    home: &Path,
    draft: &Draft,
    thread: &str,
    subagent_id: &str,
) -> Result<Value> {
    if workspace::workspace(&draft.selected)? != draft.root {
        return Err("Folder changed. Select the folder again.".into());
    }
    let expected = draft.before.as_deref();
    let next = Some(draft.after.as_str());
    let mut change = Value::Null;
    if expected == next {
        workspace::replace(&draft.root, &draft.path, expected, next)?;
    } else {
        let mut db = open(home)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let id = Uuid::new_v4().to_string();
        let mode = if expected.is_some() {
            file_mode(&draft.root.join(&draft.path))
        } else {
            0
        };
        tx.execute(
            "INSERT INTO edits(id,root,path,thread,updated,before_text,after_text,added,removed,subagent_id,mode)
                    VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                id,
                as_text(&draft.root)?,
                as_text(&draft.path)?,
                thread,
                now(),
                expected,
                draft.after,
                draft.diff.added as i64,
                draft.diff.removed as i64,
                subagent_id,
                mode,
            ],
        )
        .map_err(db_error)?;
        change = tx
            .query_row(
                &format!("SELECT {SUMMARY} FROM edits WHERE id=?1"),
                [&id],
                summary,
            )
            .map_err(db_error)?;
        commit(tx, &draft.root, &draft.path, expected, next)?;
    }
    Ok(
        json!({"path":draft.path, "created":expected.is_none(),"written":expected!=next,
        "bytes":draft.after.len(),"change":change}),
    )
}

/// Record changes that were already applied outside Codey (e.g. a shell command)
/// so the existing undo journal can restore them. Never mutates files.
pub fn record_external(
    home: &Path,
    root: &Path,
    path: &Path,
    before: Option<&str>,
    after: Option<&str>,
    thread: &str,
    subagent_id: &str,
) -> Result<Value> {
    if before == after {
        return Ok(Value::Null);
    }
    if before.is_none() && after.is_none() {
        return Ok(Value::Null);
    }
    if before.is_some_and(|text| text.len() > workspace::MAX_FILE || text.contains('\0'))
        || after.is_some_and(|text| text.len() > workspace::MAX_FILE || text.contains('\0'))
    {
        return Err("External change exceeds the 1 MiB UTF-8 undo limit.".into());
    }
    let root = workspace::workspace(root)?;
    let rel = workspace::relative(path.to_str().ok_or("Invalid changed path.")?)?;
    if rel.as_os_str().is_empty() {
        return Err("Invalid changed path.".into());
    }
    let deleted = after.is_none();
    if deleted && before.is_none() {
        return Ok(Value::Null);
    }
    let diff = Diff::between(before.unwrap_or(""), after.unwrap_or(""));
    let mut db = open(home)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let id = Uuid::new_v4().to_string();
    let mode = if before.is_some() {
        file_mode(&root.join(&rel))
    } else {
        0
    };
    tx.execute(
        "INSERT INTO edits(id,root,path,thread,updated,before_text,after_text,added,removed,subagent_id,deleted,mode)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            id,
            as_text(&root)?,
            as_text(&rel)?,
            thread,
            now(),
            before,
            after.unwrap_or(""),
            diff.added as i64,
            diff.removed as i64,
            subagent_id,
            if deleted { 1 } else { 0 },
            mode,
        ],
    )
    .map_err(db_error)?;
    let change = tx
        .query_row(
            &format!("SELECT {SUMMARY} FROM edits WHERE id=?1"),
            [&id],
            summary,
        )
        .map_err(db_error)?;
    tx.commit().map_err(db_error)?;
    Ok(change)
}

pub struct PatchFile {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
    diff: Diff,
    pub deleted: bool,
}

pub struct PatchDraft {
    selected: PathBuf,
    root: PathBuf,
    files: Vec<PatchFile>,
}

impl PatchDraft {
    pub fn preview(&self) -> Value {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|file| {
                json!({
                    "path":file.path,
                    "exists":file.before.is_some(),
                    "deleted":file.deleted,
                    "content":file.before.as_deref().unwrap_or(""),
                    "before":file.before.as_deref().unwrap_or(""),
                    "after":file.after.as_deref().unwrap_or(""),
                    "diff":file.diff.rows,
                    "added":file.diff.added,
                    "removed":file.diff.removed,
                    "truncated":file.diff.truncated,
                })
            })
            .collect();
        let added: usize = self.files.iter().map(|file| file.diff.added).sum();
        let removed: usize = self.files.iter().map(|file| file.diff.removed).sum();
        json!({
            "kind": "patch",
            "files": files,
            "added": added,
            "removed": removed,
            "truncated": self.files.iter().any(|file| file.diff.truncated),
        })
    }
}

#[derive(Default)]
struct Hunk {
    old: Vec<String>,
    new: Vec<String>,
    changes: usize,
}

enum PatchOp {
    Add { path: String, lines: Vec<String> },
    Update { path: String, hunks: Vec<Hunk> },
    Delete { path: String },
}

fn split_lines(content: &str) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let bytes = content.as_bytes();
    let mut start = 0;
    for (i, byte) in bytes.iter().enumerate() {
        if *byte != b'\n' {
            continue;
        }
        let (text_end, eol) = if i > start && bytes[i - 1] == b'\r' {
            (i - 1, "\r\n")
        } else {
            (i, "\n")
        };
        lines.push((content[start..text_end].to_owned(), eol.to_owned()));
        start = i + 1;
    }
    if start < content.len() {
        lines.push((content[start..].to_owned(), String::new()));
    }
    lines
}

fn apply_hunks(path: &Path, before: &str, hunks: &[Hunk]) -> Result<String> {
    let mut lines = split_lines(before);
    let default_eol = if before.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut cursor = 0usize;
    for (index, hunk) in hunks.iter().enumerate() {
        if hunk.old.is_empty() {
            return Err(format!(
                "Update {} hunk {} needs at least one context or removed line.",
                path.display(),
                index + 1
            ));
        }
        if hunk.changes == 0 {
            return Err(format!(
                "Update {} hunk {} has no + or - changes.",
                path.display(),
                index + 1
            ));
        }
        let Some(last) = lines.len().checked_sub(hunk.old.len()) else {
            return Err(format!(
                "Update {} hunk {} does not match the current file.",
                path.display(),
                index + 1
            ));
        };
        let mut found: Option<usize> = None;
        let mut count = 0usize;
        for start in cursor..=last {
            let matched = lines[start..start + hunk.old.len()]
                .iter()
                .zip(&hunk.old)
                .all(|((text, _), old)| text == old);
            if matched {
                count += 1;
                if found.is_none() {
                    found = Some(start);
                }
            }
        }
        let Some(start) = found else {
            return Err(format!(
                "Update {} hunk {} did not match the current file. Read the file and retry with exact context.",
                path.display(),
                index + 1
            ));
        };
        if count > 1 {
            return Err(format!(
                "Update {} hunk {} is ambiguous ({count} matches). Add more context lines.",
                path.display(),
                index + 1
            ));
        }
        let end = start + hunk.old.len();
        let preserve_no_eol = lines[end - 1].1.is_empty() && end == lines.len();
        let mut replacement: Vec<(String, String)> = hunk
            .new
            .iter()
            .map(|text| (text.clone(), default_eol.to_owned()))
            .collect();
        if preserve_no_eol && let Some(last_line) = replacement.last_mut() {
            last_line.1.clear();
        }
        let new_len = replacement.len();
        lines.splice(start..end, replacement);
        cursor = start + new_len;
    }
    Ok(lines
        .into_iter()
        .map(|(text, eol)| format!("{text}{eol}"))
        .collect())
}

fn parse_patch(text: &str) -> Result<Vec<PatchOp>> {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    let mut index = 0usize;
    while index < lines.len() && lines[index].trim().is_empty() {
        index += 1;
    }
    if lines.get(index).map(|line| line.trim()) != Some("*** Begin Patch") {
        return Err("Patch must start with `*** Begin Patch`.".into());
    }
    index += 1;
    let mut ops = Vec::new();
    let mut ended = false;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if line.trim() == "*** End Patch" {
            ended = true;
            index += 1;
            break;
        }
        if line.trim() == "*** End of File" {
            index += 1;
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Add File:") {
            let path = path.trim().to_owned();
            if path.is_empty() {
                return Err("Add File needs a path.".into());
            }
            index += 1;
            let mut content = Vec::new();
            while index < lines.len() && !lines[index].starts_with("*** ") {
                let raw = lines[index];
                let Some(rest) = raw.strip_prefix('+') else {
                    return Err(format!("Add File {path} lines must start with `+`: {raw}"));
                };
                content.push(rest.to_owned());
                index += 1;
            }
            ops.push(PatchOp::Add {
                path,
                lines: content,
            });
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Delete File:") {
            let path = path.trim().to_owned();
            if path.is_empty() {
                return Err("Delete File needs a path.".into());
            }
            index += 1;
            while index < lines.len()
                && !lines[index].starts_with("*** ")
                && lines[index].trim().is_empty()
            {
                index += 1;
            }
            if index < lines.len()
                && !lines[index].starts_with("*** ")
                && !lines[index].trim().is_empty()
            {
                return Err(format!("Delete File {path} cannot contain content lines."));
            }
            ops.push(PatchOp::Delete { path });
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Update File:") {
            let path = path.trim().to_owned();
            if path.is_empty() {
                return Err("Update File needs a path.".into());
            }
            index += 1;
            let mut hunks = Vec::new();
            let mut current: Option<Hunk> = None;
            let flush = |current: &mut Option<Hunk>, hunks: &mut Vec<Hunk>| -> Result<()> {
                if let Some(hunk) = current.take() {
                    if hunk.changes == 0 {
                        return Err(format!("Update File {path} hunk has no + or - changes."));
                    }
                    hunks.push(hunk);
                }
                Ok(())
            };
            while index < lines.len() && !lines[index].starts_with("*** ") {
                let raw = lines[index];
                if raw.starts_with("@@") {
                    flush(&mut current, &mut hunks)?;
                    current = Some(Hunk::default());
                    index += 1;
                    continue;
                }
                if raw.is_empty() {
                    if let Some(hunk) = current.as_mut() {
                        hunk.old.push(String::new());
                        hunk.new.push(String::new());
                    }
                    index += 1;
                    continue;
                }
                let Some((prefix, rest)) = raw.split_at_checked(1) else {
                    return Err(format!(
                        "Invalid Update File line (expected space, +, - or @@): {raw}"
                    ));
                };
                let hunk = current.get_or_insert_with(Hunk::default);
                match prefix {
                    " " => {
                        hunk.old.push(rest.to_owned());
                        hunk.new.push(rest.to_owned());
                    }
                    "-" => {
                        hunk.old.push(rest.to_owned());
                        hunk.changes += 1;
                    }
                    "+" => {
                        hunk.new.push(rest.to_owned());
                        hunk.changes += 1;
                    }
                    _ => {
                        return Err(format!(
                            "Invalid Update File line (expected space, +, - or @@): {raw}"
                        ));
                    }
                }
                index += 1;
            }
            flush(&mut current, &mut hunks)?;
            if hunks.is_empty() {
                return Err(format!("Update File {path} needs at least one hunk."));
            }
            ops.push(PatchOp::Update { path, hunks });
            continue;
        }
        if line.starts_with("*** ") {
            return Err(format!(
                "Unsupported patch marker: {}",
                line.split(':').next().unwrap_or(line)
            ));
        }
        return Err(format!("Unexpected patch line: {line}"));
    }
    if !ended {
        return Err("Patch is missing `*** End Patch`.".into());
    }
    if lines[index..].iter().any(|line| !line.trim().is_empty()) {
        return Err("Unexpected content after `*** End Patch`.".into());
    }
    Ok(ops)
}

fn checked_patch_content(content: String) -> Result<String> {
    if content.len() > workspace::MAX_FILE || content.contains('\0') {
        return Err("Patched file exceeds 1 MiB UTF-8 limit.".into());
    }
    Ok(content)
}

/// Parse a multi-file patch string without touching disk. All target paths are
/// validated and every change is computed from the current file snapshots.
pub fn capture_patch(root: &Path, args: &Value) -> Result<PatchDraft> {
    let selected = root.to_owned();
    let root = workspace::workspace(root)?;
    let text = args["patch"]
        .as_str()
        .ok_or("Missing patch text in `patch`.")?;
    if text.trim().is_empty() || text.len() > 2 * 1024 * 1024 {
        return Err("Patch must be between 1 byte and 2 MiB.".into());
    }
    let ops = parse_patch(text)?;
    if ops.is_empty() {
        return Err("Patch has no file changes.".into());
    }
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for op in ops {
        let raw_path = match &op {
            PatchOp::Add { path, .. } | PatchOp::Update { path, .. } | PatchOp::Delete { path } => {
                path.clone()
            }
        };
        let path = workspace::relative(&raw_path)?;
        if path.as_os_str().is_empty() {
            return Err("Patch file path is empty.".into());
        }
        let key = path.to_string_lossy().replace('\\', "/");
        if !seen.insert(key.clone()) {
            return Err(format!("Patch touches {key} more than once."));
        }
        let before = workspace::snapshot(&root, &path)?;
        match op {
            PatchOp::Add { lines, .. } => {
                if before.is_some() {
                    return Err(format!("Add File target already exists: {key}"));
                }
                let content = if lines.is_empty() {
                    String::new()
                } else {
                    format!("{}\n", lines.join("\n"))
                };
                let after = checked_patch_content(content)?;
                let diff = Diff::between("", &after);
                files.push(PatchFile {
                    path,
                    before: None,
                    after: Some(after),
                    diff,
                    deleted: false,
                });
            }
            PatchOp::Delete { .. } => {
                let prev =
                    before.ok_or_else(|| format!("Delete File target does not exist: {key}"))?;
                let diff = Diff::between(&prev, "");
                files.push(PatchFile {
                    path,
                    before: Some(prev),
                    after: None,
                    diff,
                    deleted: true,
                });
            }
            PatchOp::Update { hunks, .. } => {
                let prev = before.ok_or_else(|| {
                    format!("Update File target does not exist: {key}. Use Add File for new files.")
                })?;
                let after = checked_patch_content(apply_hunks(&path, &prev, &hunks)?)?;
                let diff = Diff::between(&prev, &after);
                files.push(PatchFile {
                    path,
                    before: Some(prev),
                    after: Some(after),
                    diff,
                    deleted: false,
                });
            }
        }
    }
    Ok(PatchDraft {
        selected,
        root,
        files,
    })
}

fn write_patch_file(
    home: &Path,
    root: &Path,
    file: &PatchFile,
    thread: &str,
    subagent_id: &str,
) -> Result<Value> {
    let expected = file.before.as_deref();
    let next = file.after.as_deref();
    let mut change = Value::Null;
    if expected != next {
        let mut db = open(home)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let id = Uuid::new_v4().to_string();
        let mode = if expected.is_some() {
            file_mode(&root.join(&file.path))
        } else {
            0
        };
        tx.execute(
            "INSERT INTO edits(id,root,path,thread,updated,before_text,after_text,added,removed,subagent_id,deleted,mode)
                    VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                id,
                as_text(root)?,
                as_text(&file.path)?,
                thread,
                now(),
                expected,
                file.after.as_deref().unwrap_or(""),
                file.diff.added as i64,
                file.diff.removed as i64,
                subagent_id,
                if file.deleted { 1 } else { 0 },
                mode,
            ],
        )
        .map_err(db_error)?;
        change = tx
            .query_row(
                &format!("SELECT {SUMMARY} FROM edits WHERE id=?1"),
                [&id],
                summary,
            )
            .map_err(db_error)?;
        commit(tx, root, &file.path, expected, next)?;
    } else {
        workspace::replace(root, &file.path, expected, next)?;
    }
    Ok(json!({
        "path": file.path,
        "created": expected.is_none(),
        "deleted": file.deleted,
        "written": expected != next,
        "bytes": file.after.as_deref().unwrap_or("").len(),
        "change": change,
    }))
}

fn rollback_patch(home: &Path, root: &Path, applied: &[(PathBuf, String)]) -> String {
    if applied.is_empty() {
        return "No earlier files were changed.".into();
    }
    let mut failures = Vec::new();
    for (path, id) in applied.iter().rev() {
        if let Err(error) = undo(home, root, id) {
            failures.push(format!("{} (change {id}): {error}", path.display()));
        }
    }
    if failures.is_empty() {
        "Earlier files were restored.".into()
    } else {
        format!(
            "Rollback incomplete. Review retained history for {}",
            failures.join("; ")
        )
    }
}

/// Apply every file in the patch after re-verifying all snapshots. If a later
/// file fails, undo earlier changes and report any conflicts.
pub fn apply_patch_with_subagent(
    home: &Path,
    draft: &PatchDraft,
    thread: &str,
    subagent_id: &str,
) -> Result<Value> {
    if workspace::workspace(&draft.selected)? != draft.root {
        return Err("Folder changed. Select the folder again.".into());
    }
    for file in &draft.files {
        if workspace::snapshot(&draft.root, &file.path)?.as_deref() != file.before.as_deref() {
            return Err(format!(
                "The file changed. Review its contents before continuing: {}",
                file.path.display()
            ));
        }
    }
    let mut applied = Vec::new();
    let mut files_json = Vec::new();
    let mut changes = Vec::new();
    let mut added = 0i64;
    let mut removed = 0i64;
    for file in &draft.files {
        match write_patch_file(home, &draft.root, file, thread, subagent_id) {
            Ok(value) => {
                let change = value["change"].clone();
                let change_id = change["id"].as_str().map(str::to_owned);
                if change.is_object() {
                    changes.push(change);
                    added += file.diff.added as i64;
                    removed += file.diff.removed as i64;
                }
                files_json.push(value);
                if let Some(id) = change_id {
                    applied.push((file.path.clone(), id));
                }
            }
            Err(error) => {
                let mut recovery = rollback_patch(home, &draft.root, &applied);
                if let Ok(Some(current)) = workspace::snapshot(&draft.root, &file.path)
                    && Some(current.as_str()) == file.after.as_deref()
                {
                    match workspace::replace(
                        &draft.root,
                        &file.path,
                        file.after.as_deref(),
                        file.before.as_deref(),
                    ) {
                        Ok(()) => recovery.push_str(&format!(" Restored {}.", file.path.display())),
                        Err(restore_error) => recovery.push_str(&format!(
                            " Could not restore {} ({restore_error}).",
                            file.path.display()
                        )),
                    }
                }
                return Err(format!(
                    "apply_patch failed for {}: {error}. {recovery}",
                    file.path.display()
                ));
            }
        }
    }
    Ok(json!({
        "written": !changes.is_empty(),
        "files": files_json,
        "changes": changes,
        "added": added,
        "removed": removed,
    }))
}

/// Undo every un-undone edit created by a specific subagent in reverse chronological order.
pub fn rollback_subagent(home: &Path, root: &Path, subagent_id: &str) -> Result<Value> {
    if subagent_id.trim().is_empty() {
        return Err("Missing subagent ID.".into());
    }
    let canon = workspace::workspace(root)?;
    let db = open(home)?;
    let mut stmt = db
        .prepare("SELECT id FROM edits WHERE root=?1 AND subagent_id=?2 AND undone_at IS NULL ORDER BY rowid DESC")
        .map_err(db_error)?;
    let ids: Vec<String> = stmt
        .query_map(params![as_text(&canon)?, subagent_id], |r| r.get(0))
        .map_err(db_error)?
        .collect::<rusqlite::Result<_>>()
        .map_err(db_error)?;
    drop(stmt);
    drop(db);
    let mut rolled_back = Vec::new();
    let mut errors = Vec::new();
    for eid in ids {
        match undo(home, &canon, &eid) {
            Ok(v) => rolled_back.push(v["path"].clone()),
            Err(e) => errors.push(json!({"id": eid, "error": e})),
        }
    }
    Ok(json!({
        "subagent_id": subagent_id,
        "rolledBack": rolled_back,
        "errors": errors,
    }))
}

/// Never send snapshots when rendering a list of changed files.
pub fn list(home: &Path, root: &Path) -> Result<Value> {
    if root.as_os_str().is_empty()
        || !home
            .join("changes.sqlite")
            .try_exists()
            .map_err(|e| e.to_string())?
    {
        return Ok(json!([]));
    }
    let root = workspace::workspace(root)?;
    let db = open(home)?;
    let mut query = db
        .prepare(&format!(
            "SELECT {SUMMARY} FROM edits WHERE root=?1 ORDER BY rowid DESC"
        ))
        .map_err(db_error)?;
    let rows = query
        .query_map([as_text(&root)?], summary)
        .map_err(db_error)?;
    Ok(Value::Array(
        rows.collect::<rusqlite::Result<_>>().map_err(db_error)?,
    ))
}

struct Edit {
    meta: Value,
    path: PathBuf,
    before: Option<String>,
    after: String,
    newer: bool,
    deleted: bool,
    mode: Option<u32>,
}

impl Edit {
    fn load(db: &Connection, root: &Path, id: &str) -> Result<Self> {
        let (meta, before, after, mode, newer) = db
            .query_row(
                &format!(
                    "
            SELECT {SUMMARY}, before_text, after_text, mode,
                EXISTS(SELECT 1 FROM edits newer WHERE newer.root=e.root
                    AND newer.path=e.path AND newer.rowid>e.rowid AND newer.undone_at IS NULL) AS newer
            FROM edits e WHERE id=?1 AND root=?2"
                ),
                params![id, as_text(root)?],
                |row| {
                    Ok((
                        summary(row)?,
                        row.get("before_text")?,
                        row.get("after_text")?,
                        row.get::<_, i64>("mode")?,
                        row.get::<_, i64>("newer")? != 0,
                    ))
                },
            )
            .optional()
            .map_err(db_error)?
            .ok_or(NOT_FOUND)?;
        // Journal rows are data, not a trusted source of filesystem paths.
        let path = workspace::relative(meta["path"].as_str().ok_or(NOT_FOUND)?)?;
        let deleted = meta["deleted"] == true;
        Ok(Self {
            meta,
            path,
            before,
            after,
            newer,
            deleted,
            mode: (mode != 0).then_some(mode as u32),
        })
    }

    fn check(&self, root: &Path) -> Result<()> {
        if self.meta["undone"] == true {
            return Err("This change has already been undone.".into());
        }
        if self.newer {
            return Err("Undo the newer change to this file first.".into());
        }
        if self.deleted {
            if workspace::snapshot(root, &self.path)?.is_some() {
                return Err(CHANGED.into());
            }
            return Ok(());
        }
        if workspace::snapshot(root, &self.path)?.as_deref() != Some(self.after.as_str()) {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn detail(mut self, root: &Path) -> Value {
        let reason = self.check(root).err();
        let before = self.before.unwrap_or_default();
        let diff = Diff::between(&before, &self.after);
        self.meta["canUndo"] = json!(reason.is_none());
        self.meta["reason"] = json!(reason);
        self.meta["before"] = Value::String(before);
        self.meta["after"] = Value::String(self.after);
        self.meta["diff"] = Value::Array(diff.rows);
        self.meta["truncated"] = Value::Bool(diff.truncated);
        self.meta
    }
}

pub fn detail(home: &Path, root: &Path, id: &str) -> Result<Value> {
    let root = workspace::workspace(root)?;
    Ok(Edit::load(&open(home)?, &root, id)?.detail(&root))
}

/// An explicit GUI action. This is deliberately not offered as an agent tool.
pub fn undo(home: &Path, root: &Path, id: &str) -> Result<Value> {
    let root = workspace::workspace(root)?;
    let mut db = open(home)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let mut edit = Edit::load(&tx, &root, id)?;
    edit.check(&root)?;
    let time = now();
    tx.execute(
        "UPDATE edits SET undone_at=?1 WHERE id=?2",
        params![time, id],
    )
    .map_err(db_error)?;
    if edit.deleted {
        commit(tx, &root, &edit.path, None, edit.before.as_deref())?;
        #[cfg(unix)]
        if let Some(mode) = edit.mode {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                fs::set_permissions(root.join(&edit.path), std::fs::Permissions::from_mode(mode));
        }
        #[cfg(not(unix))]
        let _ = edit.mode;
    } else {
        commit(
            tx,
            &root,
            &edit.path,
            Some(&edit.after),
            edit.before.as_deref(),
        )?;
    }
    edit.meta["undone"] = json!(true);
    edit.meta["undoneAt"] = json!(time);
    Ok(edit.detail(&root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surgical_edit_checks_uniqueness_and_is_reversible() {
        let root = std::env::temp_dir().join(format!("codey-edit-{}", Uuid::new_v4()));
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let file = root.join("sample.txt");
        std::fs::write(&file, "alpha\nbeta\nalpha\n").unwrap();
        assert!(
            capture_edit(
                &root,
                &json!({"path":"sample.txt","target":"alpha","replacement":"gamma"})
            )
            .is_err()
        );
        assert!(
            capture_edit(
                &root,
                &json!({"path":"sample.txt","target":"missing","replacement":"x"})
            )
            .is_err()
        );
        let single = capture_edit(
            &root,
            &json!({"path":"sample.txt","target":"beta","replacement":"BETA"}),
        )
        .unwrap();
        assert_eq!(single.diff.added, 1);
        assert_eq!(single.diff.removed, 1);
        let applied = apply(&home, &single, "t1").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "alpha\nBETA\nalpha\n"
        );
        let change_id = applied["change"]["id"].as_str().unwrap();
        undo(&home, &root, change_id).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "alpha\nbeta\nalpha\n"
        );

        let all = capture_edit(
            &root,
            &json!({"path":"sample.txt","target":"alpha","replacement":"omega","replace_all":true}),
        )
        .unwrap();
        apply(&home, &all, "t2").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "omega\nbeta\nomega\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
    use std::fs;

    struct Fixture {
        home: PathBuf,
        root: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let home = std::env::temp_dir().join(format!("codey-edit-{}", Uuid::new_v4()));
            let root = home.join("project");
            fs::create_dir_all(&root).unwrap();
            Self { home, root }
        }

        fn draft(&self, body: &str) -> Draft {
            capture(&self.root, &json!({"path":"test.txt","content":body})).unwrap()
        }

        fn edit(&self, body: &str) -> String {
            let saved = apply(&self.home, &self.draft(body), "conversation").unwrap();
            saved["change"]["id"].as_str().unwrap().to_owned()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.home).unwrap();
        }
    }

    #[test]
    fn rollback_reports_conflicts_and_continues_without_losing_history() {
        let f = Fixture::new();
        let first = f.edit("ours");
        let other = capture(&f.root, &json!({"path":"other.txt","content":"new"})).unwrap();
        let saved = apply(&f.home, &other, "test").unwrap();
        let second = saved["change"]["id"].as_str().unwrap().to_owned();
        fs::write(f.root.join("other.txt"), "external").unwrap();
        let report = rollback_patch(
            &f.home,
            &f.root,
            &[
                ("test.txt".into(), first.clone()),
                ("other.txt".into(), second.clone()),
            ],
        );
        assert!(report.contains("incomplete") && report.contains("other.txt"));
        assert!(!f.root.join("test.txt").exists());
        assert_eq!(
            fs::read_to_string(f.root.join("other.txt")).unwrap(),
            "external"
        );
        assert_eq!(detail(&f.home, &f.root, &first).unwrap()["undone"], true);
        assert_eq!(detail(&f.home, &f.root, &second).unwrap()["undone"], false);
    }

    #[test]
    fn external_shell_changes_can_be_journaled_and_undone() {
        let f = Fixture::new();
        let path = f.root.join("shell.txt");
        fs::write(&path, "after\n").unwrap();
        let change = record_external(
            &f.home,
            &f.root,
            Path::new("shell.txt"),
            Some("before\n"),
            Some("after\n"),
            "thread",
            "sub-1",
        )
        .unwrap();
        assert_eq!(change["added"], 1);
        assert_eq!(change["removed"], 1);
        let id = change["id"].as_str().unwrap();
        undo(&f.home, &f.root, id).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "before\n");
        // A file created by a shell command is removed on undo.
        fs::write(f.root.join("created.txt"), "new").unwrap();
        let created = record_external(
            &f.home,
            &f.root,
            Path::new("created.txt"),
            None,
            Some("new"),
            "thread",
            "",
        )
        .unwrap();
        undo(&f.home, &f.root, created["id"].as_str().unwrap()).unwrap();
        assert!(!f.root.join("created.txt").exists());
        // A deleted tracked file is restored on undo.
        fs::remove_file(&path).unwrap();
        let deleted = record_external(
            &f.home,
            &f.root,
            Path::new("shell.txt"),
            Some("before\n"),
            None,
            "thread",
            "",
        )
        .unwrap();
        assert_eq!(deleted["deleted"], true);
        undo(&f.home, &f.root, deleted["id"].as_str().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "before\n");
    }

    #[cfg(unix)]
    #[test]
    fn undo_restores_deleted_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let path = f.root.join("run.sh");
        fs::write(&path, "#!/bin/sh\necho ok\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let draft = capture_patch(
            &f.root,
            &json!({"patch":"*** Begin Patch\n*** Delete File: run.sh\n*** End Patch\n"}),
        )
        .unwrap();
        let applied = apply_patch_with_subagent(&f.home, &draft, "thread", "").unwrap();
        let id = applied["changes"][0]["id"].as_str().unwrap();
        assert!(!path.exists());
        undo(&f.home, &f.root, id).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "#!/bin/sh\necho ok\n"
        );
        assert_ne!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o111,
            0
        );
    }

    #[test]
    fn review_and_restore_preserve_unicode_crlf_and_missing_newline() {
        let f = Fixture::new();
        let path = f.root.join("test.txt");
        let before = "\u{feff}A\r\nTên cũ\r\nC";
        let after = "\u{feff}A\r\nTên mới\r\nC";
        fs::write(&path, before).unwrap();
        let draft = f.draft(after);
        let preview = draft.preview();
        assert_eq!(preview["diff"][1]["kind"], "remove");
        assert_eq!(preview["diff"][1]["old"], 2);
        assert_eq!(preview["diff"][2]["new"], 2);
        assert_eq!(preview["diff"][2]["text"], "Tên mới");
        assert_eq!(preview["diff"][2]["eol"], "crlf");
        assert_eq!(preview["added"], 1);
        assert_eq!(preview["removed"], 1);
        assert_eq!(list(&f.home, &f.root).unwrap(), json!([]));
        let saved = apply(&f.home, &draft, "thread").unwrap();
        let id = saved["change"]["id"].as_str().unwrap();
        let history = list(&f.home, &f.root).unwrap();
        assert_eq!(history[0], saved["change"]);
        assert!(history[0].get("before").is_none());
        assert_eq!(history[0]["thread"], "thread");
        let review = detail(&f.home, &f.root, id).unwrap();
        assert_eq!(review["before"], before);
        assert_eq!(review["after"], after);
        assert_eq!(review["diff"], preview["diff"]);
        assert_eq!(review["canUndo"], true);
        assert_eq!(undo(&f.home, &f.root, id).unwrap()["undone"], true);
        assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
        assert!(undo(&f.home, &f.root, id).is_err());
        assert_eq!(list(&f.home, &f.root).unwrap()[0]["undone"], true);
    }

    #[test]
    fn conflicts_prevent_stale_approval_and_stale_undo() {
        let f = Fixture::new();
        let path = f.root.join("test.txt");
        let absent = f.draft("A");
        fs::write(&path, "external").unwrap();
        assert!(apply(&f.home, &absent, "").is_err());
        let prefix = "x".repeat(40_000);
        fs::write(&path, format!("{prefix}A")).unwrap();
        let draft = f.draft("new");
        fs::write(&path, format!("{prefix}B")).unwrap();
        assert!(apply(&f.home, &draft, "").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("{prefix}B"));
        assert_eq!(list(&f.home, &f.root).unwrap(), json!([]));
        let id = f.edit("new");
        fs::write(&path, "external").unwrap();
        assert_eq!(detail(&f.home, &f.root, &id).unwrap()["canUndo"], false);
        assert!(undo(&f.home, &f.root, &id).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "external");
        fs::remove_file(&path).unwrap();
        assert!(undo(&f.home, &f.root, &id).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn new_empty_files_and_stacked_edits_are_reversible_in_order() {
        let f = Fixture::new();
        let path = f.root.join("test.txt");
        let original = f.edit("");
        assert!(path.is_file());
        let no_op = apply(&f.home, &f.draft(""), "").unwrap();
        assert!(no_op["change"].is_null());
        let middle = f.edit("changed");
        let latest = f.edit("");
        assert_eq!(list(&f.home, &f.root).unwrap().as_array().unwrap().len(), 3);
        // Bytes match the first edit, but a later active revision takes priority.
        assert!(undo(&f.home, &f.root, &original).is_err());
        undo(&f.home, &f.root, &latest).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "changed");
        undo(&f.home, &f.root, &middle).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        undo(&f.home, &f.root, &original).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn isolated_workspaces_and_new_file_conflicts() {
        let f = Fixture::new();
        let other = Fixture::new();
        let id = f.edit("draft");
        assert_eq!(list(&f.home, &other.root).unwrap(), json!([]));
        assert!(detail(&f.home, &other.root, &id).is_err());
        assert!(undo(&f.home, &other.root, &id).is_err());
        let file = f.root.join("test.txt");
        fs::write(&file, "edited elsewhere").unwrap();
        assert!(undo(&f.home, &f.root, &id).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "edited elsewhere");
    }

    #[test]
    fn long_lines_and_large_repeated_files_have_bounded_previews() {
        let long = "✅".repeat(120_000);
        let diff = Diff::between("", &long);
        assert!(diff.truncated);
        assert!(diff.rows[0]["text"].as_str().unwrap().len() <= MAX_LINE);
        let repeated = "\n".repeat(120_000);
        let diff = Diff::between(&repeated, &format!("{repeated}one more line"));
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 0);
        assert!(diff.rows.len() <= MAX_ROWS);
        assert_eq!(diff.rows[0]["new"], 120_001);
    }

    #[test]
    fn apply_patch_handles_add_update_delete_and_undo_across_files() {
        let f = Fixture::new();
        fs::write(f.root.join("test.txt"), "hello\nworld\n").unwrap();
        fs::write(f.root.join("old.txt"), "legacy\n").unwrap();
        let patch = "*** Begin Patch\n*** Add File: nested/new.txt\n+one\n+two\n*** Update File: test.txt\n@@\n hello\n-world\n+codey\n+world2\n*** Delete File: old.txt\n*** End Patch\n";
        let draft = capture_patch(&f.root, &json!({"patch": patch})).unwrap();
        let preview = draft.preview();
        assert_eq!(preview["kind"], "patch");
        assert_eq!(preview["files"].as_array().unwrap().len(), 3);
        assert_eq!(preview["files"][2]["deleted"], true);
        let applied = apply_patch_with_subagent(&f.home, &draft, "thread", "sub-1").unwrap();
        assert_eq!(applied["written"], true);
        let changes = applied["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(
            fs::read_to_string(f.root.join("nested/new.txt")).unwrap(),
            "one\ntwo\n"
        );
        assert_eq!(
            fs::read_to_string(f.root.join("test.txt")).unwrap(),
            "hello\ncodey\nworld2\n"
        );
        assert!(!f.root.join("old.txt").exists());
        assert_eq!(changes[0]["created"], true);
        assert_eq!(changes[2]["deleted"], true);
        for change in changes {
            let id = change["id"].as_str().unwrap();
            undo(&f.home, &f.root, id).unwrap();
        }
        assert!(!f.root.join("nested/new.txt").exists());
        assert_eq!(
            fs::read_to_string(f.root.join("test.txt")).unwrap(),
            "hello\nworld\n"
        );
        assert_eq!(
            fs::read_to_string(f.root.join("old.txt")).unwrap(),
            "legacy\n"
        );
        // Deleting a file is only undoable while it stays absent.
        let draft = capture_patch(
            &f.root,
            &json!({"patch":"*** Begin Patch\n*** Delete File: old.txt\n*** End Patch\n"}),
        )
        .unwrap();
        let applied = apply_patch_with_subagent(&f.home, &draft, "thread", "").unwrap();
        let id = applied["changes"][0]["id"].as_str().unwrap();
        fs::write(f.root.join("old.txt"), "recreated externally").unwrap();
        assert!(undo(&f.home, &f.root, id).is_err());
        assert_eq!(
            fs::read_to_string(f.root.join("old.txt")).unwrap(),
            "recreated externally"
        );
    }

    #[test]
    fn apply_patch_rejects_stale_ambiguous_or_invalid_patches_before_writing() {
        let f = Fixture::new();
        fs::write(f.root.join("test.txt"), "same\nsame\n").unwrap();
        for patch in [
            "*** Begin Patch\n*** Update File: test.txt\n@@\n-same\n+diff\n*** End Patch\n",
            "*** Begin Patch\n*** Update File: test.txt\n@@\n-missing\n+x\n*** End Patch\n",
            "*** Begin Patch\n*** Update File: missing.txt\n@@\n-x\n+y\n*** End Patch\n",
            "*** Begin Patch\n*** Add File: test.txt\n+new\n*** End Patch\n",
            "*** Begin Patch\n*** Delete File: missing.txt\n*** End Patch\n",
            "*** Begin Patch\n*** Update File: ../escape.txt\n@@\n-x\n+y\n*** End Patch\n",
            "*** Begin Patch\n*** Update File: test.txt\n@@\n same\n-same\n+changed\n@@\n same\n same\n+third\n*** End Patch\n",
            "*** Begin Patch\n*** Update File: test.txt\n@@\nđa dòng\n*** End Patch\n",
        ] {
            assert!(
                capture_patch(&f.root, &json!({ "patch": patch })).is_err(),
                "{patch}"
            );
        }
        let draft = capture_patch(
            &f.root,
            &json!({"patch":"*** Begin Patch\n*** Update File: test.txt\n@@\n-same\n+first\n same\n*** End Patch\n"}),
        )
        .unwrap();
        // A stale snapshot refuses the whole patch.
        fs::write(f.root.join("test.txt"), "external\n").unwrap();
        assert!(apply_patch_with_subagent(&f.home, &draft, "", "").is_err());
        assert_eq!(
            fs::read_to_string(f.root.join("test.txt")).unwrap(),
            "external\n"
        );
        let count = list(&f.home, &f.root).unwrap();
        assert_eq!(count, json!([]));
    }
}
