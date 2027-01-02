//! Persistent cross-session memory, scratchpad, and hierarchical rules loader.

use crate::{Res, db::Store, field, id, workspace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const MAX_SCRATCHPAD: usize = 32 * 1024;
const MAX_RULES_BYTES: usize = 14_000;

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "memory_save",
            "Save or update a persistent cross-session memory entry (global or workspace-scoped).",
            json!({
                "key": {"type": "string", "description": "Short unique key, e.g. 'preferred_test_cmd' or 'auth_architecture'."},
                "content": {"type": "string", "description": "Concise fact, decision, preference, or pattern."},
                "scope": {"type": "string", "enum": ["workspace", "global"]},
                "category": {"type": "string", "enum": ["fact", "preference", "decision", "pattern", "rule"]},
                "tags": {"type": "array", "items": {"type": "string"}}
            }),
            &["key", "content"],
        ),
        tool(
            "memory_search",
            "Search persistent cross-session memories by keyword, scope, or category.",
            json!({
                "query": {"type": "string"},
                "scope": {"type": "string", "enum": ["all", "workspace", "global"]},
                "category": {"type": "string", "enum": ["fact", "preference", "decision", "pattern", "rule"]},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50}
            }),
            &[],
        ),
        tool(
            "memory_delete",
            "Delete a persistent memory entry by ID or key.",
            json!({
                "id": {"type": "string"},
                "key": {"type": "string"}
            }),
            &[],
        ),
        tool(
            "scratchpad_read",
            "Read the persistent scratchpad (working notes) for the current thread, workspace, or global scope.",
            json!({
                "scope": {"type": "string", "enum": ["thread", "workspace", "global"]}
            }),
            &[],
        ),
        tool(
            "scratchpad_write",
            "Write or append working notes to the persistent scratchpad.",
            json!({
                "content": {"type": "string"},
                "mode": {"type": "string", "enum": ["replace", "append"]},
                "scope": {"type": "string", "enum": ["thread", "workspace", "global"]}
            }),
            &["content"],
        ),
        tool(
            "read_rules",
            "Read active global and workspace rules files (global rules.md, AGENTS.md, CODEY.md, .codey/rules.md). Nested AGENTS.md/CODEY.md files are discovered by folder; pass `path` to load only rules for that file's ancestor folders.",
            json!({
                "path": {"type": "string", "description": "Optional workspace-relative file or folder path to select only its ancestor rules."}
            }),
            &[],
        ),
    ]
}

fn ws_key(root: &Path) -> String {
    if root.as_os_str().is_empty() {
        return String::new();
    }
    let s = root.to_string_lossy().replace('\\', "/").to_lowercase();
    let digest = Sha256::digest(s.as_bytes());
    let mut out = String::with_capacity(16);
    for b in &digest[..8] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn scratchpad_id(scope: &str, thread_id: &str, root: &Path) -> Res<(String, &'static str)> {
    match scope.trim() {
        "global" => Ok(("global".into(), "global")),
        "workspace" => {
            if root.as_os_str().is_empty() {
                return Err("Select a workspace folder for workspace-scoped scratchpad. Choose a folder in the title bar or use scope='thread' or 'global'.".into());
            }
            Ok((format!("ws_{}", ws_key(root)), "workspace"))
        }
        "" | "thread" => {
            if !thread_id.is_empty() {
                Ok((format!("th_{thread_id}"), "thread"))
            } else {
                Ok(("global".into(), "global"))
            }
        }
        _ => Err("Scratchpad scope must be 'thread', 'workspace', or 'global'.".into()),
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        format!("{}…", &s[..s.floor_char_boundary(max)])
    }
}

pub fn save_memory(db: &Store, root: &Path, args: &Value) -> Res<Value> {
    let key = field(args, "key").trim();
    let content = field(args, "content").trim();
    if key.is_empty() || key.len() > 120 {
        return Err("Memory key must be between 1–120 characters.".into());
    }
    if content.is_empty() || content.len() > 4000 {
        return Err("Memory content must be between 1–4000 characters.".into());
    }
    let scope = match field(args, "scope") {
        "global" => "global",
        _ if root.as_os_str().is_empty() => "global",
        _ => "workspace",
    };
    let ws = if scope == "workspace" {
        ws_key(root)
    } else {
        String::new()
    };
    let category = match field(args, "category") {
        c @ ("fact" | "preference" | "decision" | "pattern" | "rule") => c,
        _ => "fact",
    };
    let tags: Vec<String> = args["tags"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| clip(s.trim(), 32)))
                .filter(|s| !s.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let existing = db.list("memories")?.into_iter().find(|m| {
        field(m, "key").eq_ignore_ascii_case(key)
            && field(m, "scope") == scope
            && field(m, "workspace") == ws
    });
    let item = json!({
        "id": existing.as_ref().map(|m| field(m, "id").to_owned()).unwrap_or_else(id),
        "key": key,
        "scope": scope,
        "workspace": ws,
        "workspacePath": if scope == "workspace" { root.to_string_lossy().into_owned() } else { String::new() },
        "category": category,
        "content": content,
        "tags": tags,
    });
    db.save("memories", item)
}

pub fn search_memories(db: &Store, root: &Path, args: &Value) -> Res<Vec<Value>> {
    let query = field(args, "query").trim().to_lowercase();
    let scope = field(args, "scope");
    let category = field(args, "category");
    let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
    let current_ws = ws_key(root);
    let mut rows: Vec<Value> = db
        .list("memories")?
        .into_iter()
        .filter(|m| {
            let ms = field(m, "scope");
            let mw = field(m, "workspace");
            let visible = ms == "global" || (!current_ws.is_empty() && mw == current_ws);
            if !visible {
                return false;
            }
            if scope == "global" && ms != "global" {
                return false;
            }
            if scope == "workspace" && ms != "workspace" {
                return false;
            }
            if !category.is_empty() && field(m, "category") != category {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            let hay = format!(
                "{} {} {} {}",
                field(m, "key"),
                field(m, "content"),
                field(m, "category"),
                m["tags"]
                    .as_array()
                    .map(|a| a
                        .iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(" "))
                    .unwrap_or_default()
            )
            .to_lowercase();
            hay.contains(&query)
        })
        .collect();
    rows.truncate(limit);
    Ok(rows)
}

pub fn delete_memory(db: &Store, args: &Value) -> Res<Value> {
    let target_id = field(args, "id").trim();
    let target_key = field(args, "key").trim();
    if !target_id.is_empty() {
        return db.delete("memories", target_id);
    }
    if target_key.is_empty() {
        return Err("Provide an id or key to delete a memory entry.".into());
    }
    let found = db
        .list("memories")?
        .into_iter()
        .find(|m| field(m, "key").eq_ignore_ascii_case(target_key))
        .ok_or("Memory entry to delete not found.")?;
    db.delete("memories", field(&found, "id"))
}

pub fn read_scratchpad(db: &Store, scope: &str, thread_id: &str, root: &Path) -> Res<Value> {
    let (key, norm_scope) = scratchpad_id(scope, thread_id, root)?;
    let found = db.with_scope(None, |p| p.find("scratchpads", &key))?;
    Ok(found.unwrap_or_else(|| json!({"id": key, "scope": norm_scope, "content": ""})))
}

pub fn write_scratchpad(
    db: &Store,
    scope: &str,
    thread_id: &str,
    root: &Path,
    content: &str,
    mode: &str,
) -> Res<Value> {
    let (key, norm_scope) = scratchpad_id(scope, thread_id, root)?;
    let prev = if mode == "append" {
        read_scratchpad(db, norm_scope, thread_id, root)?["content"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    } else {
        String::new()
    };
    let next = if mode == "append" && !prev.is_empty() {
        format!("{prev}\n{content}")
    } else {
        content.to_owned()
    };
    if next.len() > MAX_SCRATCHPAD {
        return Err("Scratchpad exceeds 32 KiB limit.".into());
    }
    db.save(
        "scratchpads",
        json!({"id": key, "scope": norm_scope, "content": next}),
    )
}

pub fn prompt_summary(db: &Store, root: &Path) -> String {
    let Ok(rows) = search_memories(db, root, &json!({"limit": 12})) else {
        return String::new();
    };
    if rows.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\nPersistent memory (cross-session):\n");
    for m in rows {
        let line = format!(
            "- [{} · {}] {}: {}\n",
            field(&m, "scope"),
            field(&m, "category"),
            field(&m, "key"),
            clip(field(&m, "content"), 200)
        );
        if out.len() + line.len() > 2500 {
            break;
        }
        out.push_str(&line);
    }
    out
}

const RULE_NAMES: [&str; 3] = ["AGENTS.md", "CODEY.md", ".codey/rules.md"];
const MAX_NESTED_RULE_FILES: usize = 12;
const MAX_NESTED_DEPTH: usize = 3;

fn skip_rule_dir(name: &str) -> bool {
    matches!(
        name,
        "node_modules"
            | "target"
            | "dist"
            | "build"
            | "coverage"
            | ".git"
            | ".hg"
            | ".svn"
            | ".venv"
            | "__pycache__"
            | ".next"
            | "vendor"
    )
}

fn rule_file(canon: &Path, rel: &std::path::Path) -> Option<(String, String)> {
    let rel = workspace::relative(&rel.to_string_lossy()).ok()?;
    let text = workspace::snapshot(canon, &rel).ok()??;
    if text.trim().is_empty() {
        return None;
    }
    let name = rel.to_string_lossy().replace('\\', "/");
    Some((name, text))
}

/// Discover AGENTS.md / CODEY.md / .codey/rules.md in subdirectories,
/// shallowest first, skipping generated folders and link/junction paths.
fn nested_rules(canon: &Path, prefix: Option<&str>) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut queue: Vec<(std::path::PathBuf, usize)> = Vec::new();
    if let Some(prefix) = prefix {
        let Ok(rel) = workspace::relative(prefix) else {
            return found;
        };
        let dir_only = canon.join(&rel).is_dir();
        let take = rel
            .components()
            .count()
            .saturating_sub(usize::from(!dir_only));
        let mut cur = std::path::PathBuf::new();
        for component in rel.iter().take(take) {
            cur.push(component);
            for name in RULE_NAMES {
                let rel_path = cur.join(name);
                if let Some(entry) = rule_file(canon, &rel_path)
                    && !found.iter().any(|(existing, _)| *existing == entry.0)
                {
                    found.push(entry);
                }
            }
        }
        return found;
    }
    queue.push((canon.to_path_buf(), 0));
    let mut head = 0;
    while head < queue.len() && found.len() < MAX_NESTED_RULE_FILES {
        let (dir, depth) = queue[head].clone();
        head += 1;
        let Ok(iter) = fs::read_dir(&dir) else {
            continue;
        };
        let mut dirs = Vec::new();
        let mut entries: Vec<_> = iter.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if workspace::linked(&meta) {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_NESTED_DEPTH && !skip_rule_dir(name) {
                    dirs.push(entry.path());
                }
                continue;
            }
            if meta.is_file()
                && depth > 0
                && (name == "AGENTS.md" || name == "CODEY.md")
                && found.len() < MAX_NESTED_RULE_FILES
                && let Ok(rel) = entry.path().strip_prefix(canon)
                && let Some(entry) = rule_file(canon, rel)
                && !found.iter().any(|(existing, _)| *existing == entry.0)
            {
                found.push(entry);
            }
        }
        if depth == 0 {
            for path in dirs {
                queue.push((path, 1));
            }
            continue;
        }
        for path in dirs {
            queue.push((path, depth + 1));
        }
    }
    // Also honor .codey/rules.md in discovered subdirectories.
    for (dir, _) in queue.iter().skip(1) {
        if found.len() >= MAX_NESTED_RULE_FILES {
            break;
        }
        let rel = dir.join(".codey").join("rules.md");
        if let Ok(rel) = rel.strip_prefix(canon)
            && let Some((name, text)) = rule_file(canon, rel)
            && !found.iter().any(|(existing, _)| *existing == name)
        {
            found.push((name, text));
        }
    }
    found.sort_by(|a, b| {
        a.0.matches('/')
            .count()
            .cmp(&b.0.matches('/').count())
            .then(a.0.cmp(&b.0))
    });
    found.truncate(MAX_NESTED_RULE_FILES);
    found
}

/// Load rules for one path: global + root rules + rules in that path's ancestors.
pub fn load_rules_for_path(
    home: &Path,
    root: &Path,
    config: &Value,
    subpath: &str,
) -> (String, Vec<String>) {
    load_rules_with(home, root, config, Some(subpath))
}

pub fn load_rules(home: &Path, root: &Path, config: &Value) -> (String, Vec<String>) {
    load_rules_with(home, root, config, None)
}

fn load_rules_with(
    home: &Path,
    root: &Path,
    config: &Value,
    subpath: Option<&str>,
) -> (String, Vec<String>) {
    if config["loadProjectRules"] == false {
        return (String::new(), Vec::new());
    }
    let mut sources = Vec::new();
    let mut combined = String::new();
    let global_path = home.join("rules.md");
    if global_path.is_file()
        && let Ok(text) = fs::read_to_string(&global_path)
        && !text.trim().is_empty()
    {
        let chunk = format!(
            "\n\nGlobal rules (CODEY_HOME/rules.md):\n{}",
            clip(text.trim(), 4000)
        );
        combined.push_str(&chunk);
        sources.push("CODEY_HOME/rules.md".to_owned());
    }
    if root.is_dir()
        && let Ok(canon) = workspace::workspace(root)
    {
        for name in RULE_NAMES {
            if combined.len() >= MAX_RULES_BYTES {
                break;
            }
            let rel = name;
            if let Ok(rel) = workspace::relative(rel)
                && let Ok(Some(text)) = workspace::snapshot(&canon, &rel)
                && !text.trim().is_empty()
            {
                let remain = MAX_RULES_BYTES.saturating_sub(combined.len());
                let chunk = format!("\n\nProject rules ({name}):\n{}", clip(text.trim(), remain));
                combined.push_str(&chunk);
                sources.push(name.to_owned());
            }
        }
        let nested = nested_rules(&canon, subpath.map(str::trim).filter(|s| !s.is_empty()));
        for (name, text) in nested {
            if combined.len() >= MAX_RULES_BYTES || sources.len() >= MAX_NESTED_RULE_FILES + 4 {
                break;
            }
            let remain = MAX_RULES_BYTES.saturating_sub(combined.len());
            if remain < 32 {
                break;
            }
            let chunk = format!("\n\nScoped rules ({name}):\n{}", clip(text.trim(), remain));
            combined.push_str(&chunk);
            sources.push(name);
        }
    }
    (combined, sources)
}

pub fn save_workspace_rule(
    home: &Path,
    root: &Path,
    scope: &str,
    name: &str,
    content: &str,
) -> Res<Value> {
    if content.len() > 64 * 1024 {
        return Err("Rules content exceeds 64 KiB limit.".into());
    }
    if scope == "global" {
        fs::create_dir_all(home).map_err(|e| e.to_string())?;
        fs::write(home.join("rules.md"), content).map_err(|e| e.to_string())?;
        return Ok(json!({"saved": "CODEY_HOME/rules.md", "bytes": content.len()}));
    }
    let clean = match name {
        "AGENTS.md" | "CODEY.md" | ".codey/rules.md" => name,
        _ => "AGENTS.md",
    };
    let canon = workspace::workspace(root)?;
    let rel = workspace::relative(clean)?;
    let prev = workspace::snapshot(&canon, &rel)?;
    workspace::replace(&canon, &rel, prev.as_deref(), Some(content))?;
    Ok(json!({"saved": clean, "bytes": content.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_and_scratchpad_persist() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let ws = Path::new("F:/proj/alpha");
        let other = Path::new("F:/proj/beta");
        let m1 = save_memory(
            &db,
            ws,
            &json!({"key":"test_cmd","content":"cargo test","scope":"workspace","category":"fact"}),
        )
        .unwrap();
        save_memory(
            &db,
            ws,
            &json!({"key":"lang","content":"Vietnamese","scope":"global","category":"preference"}),
        )
        .unwrap();
        assert_eq!(search_memories(&db, ws, &json!({})).unwrap().len(), 2);
        assert_eq!(search_memories(&db, other, &json!({})).unwrap().len(), 1);
        let updated = save_memory(
            &db,
            ws,
            &json!({"key":"test_cmd","content":"cargo test --release","scope":"workspace","category":"fact"}),
        )
        .unwrap();
        assert_eq!(field(&updated, "id"), field(&m1, "id"));
        assert_eq!(field(&updated, "key"), "test_cmd");
        assert_eq!(search_memories(&db, ws, &json!({})).unwrap().len(), 2);
        let by_key = search_memories(&db, ws, &json!({"query":"test_cmd"})).unwrap();
        assert_eq!(by_key.len(), 1);
        assert_eq!(field(&by_key[0], "content"), "cargo test --release");
        delete_memory(&db, &json!({"key":"test_cmd"})).unwrap();
        assert_eq!(search_memories(&db, ws, &json!({})).unwrap().len(), 1);
        let remaining = search_memories(&db, ws, &json!({})).unwrap();
        delete_memory(&db, &json!({"id": field(&remaining[0], "id")})).unwrap();
        assert!(search_memories(&db, ws, &json!({})).unwrap().is_empty());

        write_scratchpad(&db, "thread", "t1", ws, "step 1", "replace").unwrap();
        write_scratchpad(&db, "thread", "t1", ws, "step 2", "append").unwrap();
        let pad = read_scratchpad(&db, "thread", "t1", ws).unwrap();
        assert_eq!(field(&pad, "content"), "step 1\nstep 2");

        // Workspace scope must NEVER silently alias thread scratchpad
        assert!(read_scratchpad(&db, "workspace", "t1", Path::new("")).is_err());
        assert!(write_scratchpad(&db, "workspace", "t1", Path::new(""), "x", "replace").is_err());
        let ws_pad = write_scratchpad(&db, "workspace", "t1", ws, "ws note", "replace").unwrap();
        assert!(field(&ws_pad, "id").starts_with("ws_"));
        assert_eq!(field(&ws_pad, "scope"), "workspace");
    }

    #[test]
    fn nested_rules_are_scoped_bounded_and_path_filterable() {
        let base = std::env::temp_dir().join(format!("codey-rules-{}", crate::id()));
        let home = base.join("home");
        let root = base.join("project");
        for dir in [
            home.clone(),
            root.join("src/deep"),
            root.join("docs"),
            root.join("node_modules/pkg"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(root.join("AGENTS.md"), "Root rule").unwrap();
        fs::write(root.join("src/AGENTS.md"), "Source rule").unwrap();
        fs::write(root.join("src/deep/CODEY.md"), "Deep rule").unwrap();
        fs::write(root.join("docs/AGENTS.md"), "Docs rule").unwrap();
        fs::write(root.join("node_modules/pkg/AGENTS.md"), "Dependency rule").unwrap();
        let config = json!({});
        let (all, sources) = load_rules(&home, &root, &config);
        assert!(!all.contains("Dependency rule"), "{all}");
        assert!(sources.contains(&"AGENTS.md".to_owned()), "{sources:?}");
        assert!(sources.contains(&"src/AGENTS.md".to_owned()), "{sources:?}");
        assert!(
            sources.contains(&"src/deep/CODEY.md".to_owned()),
            "{sources:?}"
        );
        assert!(
            sources.contains(&"docs/AGENTS.md".to_owned()),
            "{sources:?}"
        );
        assert!(all.contains("Source rule") && all.contains("Deep rule"));
        let (scoped, scoped_sources) =
            load_rules_for_path(&home, &root, &config, "src/deep/file.rs");
        assert!(scoped_sources.contains(&"src/AGENTS.md".to_owned()));
        assert!(scoped_sources.contains(&"src/deep/CODEY.md".to_owned()));
        assert!(!scoped_sources.contains(&"docs/AGENTS.md".to_owned()));
        assert!(!scoped.contains("Docs rule"));
        assert!(
            load_rules(&home, &root, &json!({"loadProjectRules": false}))
                .1
                .is_empty()
        );
        fs::remove_dir_all(&base).ok();
    }
}
