//! Persistent artifact store for large tool outputs, screenshots, and references.
//! Files live under `CODEY_HOME/artifacts/` and metadata lives in SQLite `artifacts`.

use crate::{Res, db::Store, err, field, id};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const SPILL_THRESHOLD: usize = 12_000;
pub(crate) const MAX_TEXT_ARTIFACT: usize = 8 * 1024 * 1024;
const MAX_BINARY_ARTIFACT: usize = 10 * 1024 * 1024;

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "list_artifacts",
            "List saved artifacts (large tool outputs, screenshots, reports) with IDs, sizes, and previews.",
            json!({
                "thread_id": {"type": "string", "description": "Optional thread ID filter."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100}
            }),
            &[],
        ),
        tool(
            "read_artifact",
            "Read a saved text artifact by ID with line-numbered paging.",
            json!({
                "id": {"type": "string"},
                "start_line": {"type": "integer", "minimum": 1},
                "max_lines": {"type": "integer", "minimum": 1, "maximum": 1000}
            }),
            &["id"],
        ),
        tool(
            "save_artifact",
            "Save text/JSON output as a reusable persistent artifact for future reference or citations.",
            json!({
                "title": {"type": "string"},
                "kind": {"type": "string", "description": "e.g. report, log, web, diff, notes, json"},
                "content": {"type": "string"}
            }),
            &["title", "content"],
        ),
    ]
}

fn dir(home: &Path) -> Res<PathBuf> {
    let d = home.join("artifacts");
    fs::create_dir_all(&d).map_err(err)?;
    Ok(d)
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    format!("{}…", &s[..s.floor_char_boundary(max)])
}

fn file_path(home: &Path, key: &str, ext: &str) -> Res<PathBuf> {
    let parsed = uuid::Uuid::parse_str(key).map_err(|_| "Invalid artifact ID.")?;
    let clean_ext = match ext {
        "txt" | "json" | "md" | "log" | "patch" | "png" | "jpg" | "webp" | "html" => ext,
        _ => "txt",
    };
    Ok(dir(home)?.join(format!("{parsed}.{clean_ext}")))
}

pub fn save_text(
    db: &Store,
    home: &Path,
    thread_id: &str,
    subagent_id: &str,
    title: &str,
    kind: &str,
    content: &str,
) -> Res<Value> {
    if content.len() > MAX_TEXT_ARTIFACT {
        return Err("Text artifact exceeds 8 MiB limit.".into());
    }
    let key = id();
    let ext = if kind == "json" {
        "json"
    } else if kind == "md" || kind == "report" {
        "md"
    } else if kind == "log" {
        "log"
    } else if kind == "patch" {
        "patch"
    } else {
        "txt"
    };
    let mime = match ext {
        "json" => "application/json",
        "md" => "text/markdown",
        _ => "text/plain",
    };
    let path = file_path(home, &key, ext)?;
    fs::write(&path, content.as_bytes()).map_err(err)?;
    let lines = content.lines().count();
    let meta = json!({
        "id": key,
        "thread_id": thread_id,
        "subagent_id": subagent_id,
        "title": clip(title.trim(), 160),
        "kind": if kind.trim().is_empty() { "text" } else { kind.trim() },
        "mime": mime,
        "ext": ext,
        "bytes": content.len(),
        "lines": lines,
        "created": chrono::Utc::now().timestamp_millis(),
        "preview": clip(content, 500),
    });
    db.save("artifacts", meta.clone())?;
    Ok(meta)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep explicit parameters at the tool boundary"
)]
pub fn save_binary(
    db: &Store,
    home: &Path,
    thread_id: &str,
    subagent_id: &str,
    title: &str,
    kind: &str,
    mime: &str,
    ext: &str,
    bytes: &[u8],
) -> Res<Value> {
    if bytes.len() > MAX_BINARY_ARTIFACT {
        return Err("Binary artifact exceeds 10 MiB limit.".into());
    }
    let key = id();
    let path = file_path(home, &key, ext)?;
    fs::write(&path, bytes).map_err(err)?;
    let meta = json!({
        "id": key,
        "thread_id": thread_id,
        "subagent_id": subagent_id,
        "title": clip(title.trim(), 160),
        "kind": kind,
        "mime": mime,
        "ext": ext,
        "bytes": bytes.len(),
        "lines": 0,
        "created": chrono::Utc::now().timestamp_millis(),
        "preview": format!("[{mime} · {} bytes]", bytes.len()),
    });
    db.save("artifacts", meta.clone())?;
    Ok(meta)
}

/// If serialized JSON exceeds `threshold`, persist full payload as an artifact
/// and return a compact reference preserving key fields.
pub fn spill_if_large(
    db: &Store,
    home: &Path,
    thread_id: &str,
    subagent_id: &str,
    tool_name: &str,
    value: Value,
    threshold: usize,
) -> Res<Value> {
    let serialized = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    if serialized.len() <= threshold {
        return Ok(value);
    }
    let meta = save_text(
        db,
        home,
        thread_id,
        subagent_id,
        &format!("{tool_name} output"),
        "json",
        &serialized,
    )?;
    let preview = clip(&serialized, threshold.min(6_000));
    Ok(json!({
        "artifact_id": meta["id"],
        "tool": tool_name,
        "truncated": true,
        "total_bytes": serialized.len(),
        "lines": meta["lines"],
        "preview": preview,
        "hint": format!("Output stored in artifact {}. Call read_artifact(id=\"{}\") to inspect full output.", field(&meta, "id"), field(&meta, "id")),
    }))
}

pub fn read_text(
    db: &Store,
    home: &Path,
    key: &str,
    start_line: usize,
    max_lines: usize,
) -> Res<Value> {
    let meta = db.get("artifacts", key)?;
    let mime = field(&meta, "mime");
    if mime.starts_with("image/") {
        return Ok(json!({
            "id": meta["id"],
            "title": meta["title"],
            "kind": meta["kind"],
            "mime": mime,
            "bytes": meta["bytes"],
            "is_image": true,
            "hint": "Use read_image(artifact_id=...) to inspect this image visually.",
        }));
    }
    let path = file_path(home, key, field(&meta, "ext"))?;
    let raw = fs::read_to_string(&path).map_err(|_| "Could not read artifact file from disk.")?;
    let start = start_line.max(1);
    let count = max_lines.clamp(1, 1000);
    let mut out = String::new();
    let mut end = start - 1;
    let mut iter = raw.split_inclusive('\n').skip(start - 1);
    let mut truncated = false;
    for line in iter.by_ref().take(count) {
        if out.len() + line.len() > 32_768 {
            let avail = 32_768_usize.saturating_sub(out.len());
            out.push_str(&line[..line.floor_char_boundary(avail)]);
            truncated = true;
            end += 1;
            break;
        }
        out.push_str(line);
        end += 1;
    }
    truncated |= iter.next().is_some();
    Ok(json!({
        "id": meta["id"],
        "title": meta["title"],
        "kind": meta["kind"],
        "mime": mime,
        "bytes": meta["bytes"],
        "start_line": start,
        "end_line": end,
        "truncated": truncated,
        "content": out,
    }))
}

pub fn read_image_data_url(db: &Store, home: &Path, key: &str) -> Res<(String, String, Vec<u8>)> {
    let meta = db.get("artifacts", key)?;
    let mime = field(&meta, "mime").to_owned();
    if !mime.starts_with("image/") {
        return Err("This artifact is not an image.".into());
    }
    let path = file_path(home, key, field(&meta, "ext"))?;
    let bytes = fs::read(&path).map_err(|_| "Could not read artifact image file.")?;
    let data_url = format!("data:{mime};base64,{}", STANDARD.encode(&bytes));
    Ok((mime, data_url, bytes))
}

pub fn list(db: &Store, thread_filter: Option<&str>, limit: usize) -> Res<Vec<Value>> {
    let all = db.list("artifacts")?;
    let out: Vec<Value> = all
        .into_iter()
        .filter(|a| match thread_filter {
            Some(t) if !t.is_empty() => field(a, "thread_id") == t,
            _ => true,
        })
        .take(limit.clamp(1, 200))
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spillover_and_paged_read_work() {
        let dir = std::env::temp_dir().join(format!("codey-art-{}", id()));
        fs::create_dir_all(&dir).unwrap();
        let db = Store::open(&PathBuf::from(":memory:")).unwrap();
        let big = json!({"lines": (0..400).map(|i| format!("line-{i:04}-payload-text")).collect::<Vec<_>>()});
        let spilled = spill_if_large(&db, &dir, "t1", "", "search_files", big, 500).unwrap();
        assert_eq!(spilled["truncated"], true);
        let art_id = field(&spilled, "artifact_id");
        assert!(!art_id.is_empty());
        let page = read_text(&db, &dir, art_id, 1, 10).unwrap();
        assert!(field(&page, "content").contains("line-0000"));
        assert_eq!(list(&db, Some("t1"), 10).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_image_roundtrip() {
        let dir = std::env::temp_dir().join(format!("codey-art-img-{}", id()));
        fs::create_dir_all(&dir).unwrap();
        let db = Store::open(&PathBuf::from(":memory:")).unwrap();
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let meta = save_binary(
            &db,
            &dir,
            "t1",
            "",
            "shot",
            "screenshot",
            "image/png",
            "png",
            png,
        )
        .unwrap();
        let (mime, url, raw) = read_image_data_url(&db, &dir, field(&meta, "id")).unwrap();
        assert_eq!(mime, "image/png");
        assert!(url.starts_with("data:image/png;base64,"));
        assert_eq!(raw, png);
        let _ = fs::remove_dir_all(&dir);
    }
}
