//! Native incremental Code Knowledge Graph (Graphify-compatible).
//! Reads `<root>/graphify-out/graph.json` when present, otherwise builds and
//! caches a structural symbol/import/reference graph under `CODEY_HOME/graphs/`.

use crate::{Res, err, field};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_FILES: usize = 2000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_SYMBOLS_PER_FILE: usize = 80;
const MAX_REF_EDGES_PER_FILE: usize = 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub file: String,
    pub line: usize,
    pub community: String,
    #[serde(default)]
    pub degree: usize,
    #[serde(default)]
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub relation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FileStamp {
    mtime: u64,
    len: u64,
    nodes: Vec<Node>,
    imports: Vec<String>,
    raw_refs: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Graph {
    pub root: String,
    pub source: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub communities: BTreeMap<String, usize>,
    pub god_nodes: Vec<String>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub built_at: i64,
    #[serde(default)]
    manifest: HashMap<String, FileStamp>,
}

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "graph_overview",
            "Get a compact structural overview of the repository (Graphify): communities, god nodes (most connected files/symbols), and counts. Call this FIRST before broad search_files greps to save tokens.",
            json!({}),
            &[],
        ),
        tool(
            "graph_query",
            "Query the code knowledge graph (graph_search) by keyword/symbol/file using BFS or DFS traversal. Returns relevant nodes with exact file:line locations and connected edges.",
            json!({
                "query": {"type": "string"},
                "mode": {"type": "string", "enum": ["bfs", "dfs"]},
                "max_nodes": {"type": "integer", "minimum": 1, "maximum": 40},
                "token_budget": {"type": "integer", "minimum": 200, "maximum": 4000}
            }),
            &["query"],
        ),
        tool(
            "graph_path",
            "Find the shortest dependency/call path between two files or symbols in the knowledge graph.",
            json!({
                "from": {"type": "string"},
                "to": {"type": "string"}
            }),
            &["from", "to"],
        ),
        tool(
            "graph_explain",
            "Explain a file or symbol node in the knowledge graph: its community, defined symbols, imports, callers/references, and exact location.",
            json!({
                "node": {"type": "string"}
            }),
            &["node"],
        ),
        tool(
            "graph_rebuild",
            "Force rebuild of the code knowledge graph. Optionally exports graphify-out/graph.json and graphify-out/GRAPH_REPORT.md.",
            json!({
                "export_graphify_out": {"type": "boolean"}
            }),
            &[],
        ),
    ]
}

fn cache_path(home: &Path, root: &Path) -> PathBuf {
    let key = root.to_string_lossy().replace('\\', "/").to_lowercase();
    let digest = Sha256::digest(key.as_bytes());
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    home.join("graphs").join(format!("{hex}.json"))
}

fn should_skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".hg"
            | ".svn"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "coverage"
            | ".venv"
            | "__pycache__"
            | ".next"
            | "qa-output"
            | "release"
            | ".tools"
            | "graphify-out"
            | ".codey"
            | ".codey-home"
    )
}

fn is_source_ext(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "java"
            | "cs"
            | "rt"
            | "blood"
            | "md"
            | "css"
    )
}

fn community_of(rel: &str) -> String {
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 1 {
        return "root".into();
    }
    if parts.len() >= 3 && matches!(parts[0], "src" | "ui" | "lib" | "packages" | "apps") {
        return format!("{}/{}", parts[0], parts[1]);
    }
    parts[0].to_owned()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn first_ident(s: &str) -> Option<String> {
    let trimmed = s.trim_start();
    let end = trimmed
        .find(|c: char| !is_ident_char(c))
        .unwrap_or(trimmed.len());
    if end == 0 {
        return None;
    }
    let name = &trimmed[..end];
    if name.len() < 2 || name.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(name.to_owned())
}

fn extract_after<'a>(line: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    for p in prefixes {
        if let Some(rest) = line.strip_prefix(p) {
            return Some(rest);
        }
    }
    None
}

fn extract_file_structure(
    rel: &str,
    ext: &str,
    content: &str,
) -> (Vec<Node>, Vec<String>, Vec<String>) {
    let comm = community_of(rel);
    let file_id = format!("file:{rel}");
    let file_label = rel.rsplit('/').next().unwrap_or(rel).to_owned();
    let mut nodes = vec![Node {
        id: file_id.clone(),
        label: file_label,
        kind: "file".into(),
        file: rel.to_owned(),
        line: 1,
        community: comm.clone(),
        degree: 0,
        signature: rel.to_owned(),
    }];
    let mut imports = Vec::new();
    let mut raw_refs = HashSet::new();
    let mut sym_count = 0usize;

    for (idx, line) in content.lines().enumerate() {
        let lineno = idx + 1;
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with("/*") {
            continue;
        }
        // Extract imports
        if matches!(ext, "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs")
            && (t.starts_with("import ") || t.starts_with("export "))
            && let Some(pos) = t.find(" from ")
        {
            let rest = t[pos + 6..].trim().trim_start_matches(['\'', '"']);
            if let Some(spec) = rest.split(['\'', '"']).next()
                && !spec.is_empty()
            {
                imports.push(spec.to_owned());
            }
        } else if ext == "rs" {
            if let Some(rest) = t.strip_prefix("mod ")
                && let Some(name) = first_ident(rest)
            {
                imports.push(name);
            } else if let Some(rest) = t.strip_prefix("use crate::")
                && let Some(name) = first_ident(rest)
            {
                imports.push(name);
            }
        } else if ext == "py" {
            if let Some(rest) = t.strip_prefix("from ")
                && let Some(modname) = rest.split_whitespace().next()
            {
                imports.push(modname.to_owned());
            } else if let Some(rest) = t.strip_prefix("import ")
                && let Some(name) = first_ident(rest)
            {
                imports.push(name);
            }
        } else if ext == "go"
            && let Some(quoted) = t.strip_prefix('"').and_then(|r| r.split('"').next())
            && !quoted.is_empty()
        {
            imports.push(quoted.to_owned());
        }

        // Extract symbols
        if sym_count < MAX_SYMBOLS_PER_FILE {
            let mut found: Option<(&str, String)> = None;
            if matches!(ext, "rs" | "rt") {
                if let Some(r) = extract_after(
                    t,
                    &[
                        "pub async fn ",
                        "pub(crate) async fn ",
                        "pub(crate) fn ",
                        "pub fn ",
                        "async fn ",
                        "fn ",
                    ],
                ) {
                    found = first_ident(r).map(|n| ("fn", n));
                } else if let Some(r) =
                    extract_after(t, &["pub(crate) struct ", "pub struct ", "struct "])
                {
                    found = first_ident(r).map(|n| ("struct", n));
                } else if let Some(r) = extract_after(t, &["pub enum ", "enum "]) {
                    found = first_ident(r).map(|n| ("enum", n));
                } else if let Some(r) = extract_after(t, &["pub trait ", "trait "]) {
                    found = first_ident(r).map(|n| ("trait", n));
                }
            } else if matches!(ext, "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs") {
                if let Some(r) = extract_after(
                    t,
                    &[
                        "export default async function ",
                        "export default function ",
                        "export async function ",
                        "export function ",
                        "async function ",
                        "function ",
                    ],
                ) {
                    found = first_ident(r).map(|n| {
                        let k = if n.starts_with(|c: char| c.is_ascii_uppercase()) {
                            "component"
                        } else {
                            "fn"
                        };
                        (k, n)
                    });
                } else if let Some(r) = extract_after(t, &["export class ", "class "]) {
                    found = first_ident(r).map(|n| ("class", n));
                } else if let Some(r) = extract_after(t, &["export interface ", "interface "]) {
                    found = first_ident(r).map(|n| ("interface", n));
                } else if let Some(r) = extract_after(t, &["export type ", "type "]) {
                    found = first_ident(r).map(|n| ("type", n));
                } else if let Some(r) = extract_after(t, &["export const ", "const "])
                    && (t.contains("=>") || t.contains("= async"))
                {
                    found = first_ident(r).map(|n| ("fn", n));
                }
            } else if ext == "py" {
                if let Some(r) = extract_after(t, &["async def ", "def "]) {
                    found = first_ident(r).map(|n| ("fn", n));
                } else if let Some(r) = extract_after(t, &["class "]) {
                    found = first_ident(r).map(|n| ("class", n));
                }
            } else if ext == "go" {
                if let Some(r) = extract_after(t, &["func "]) {
                    let clean = if let Some(pos) = r.find(')') {
                        if r.starts_with('(') { &r[pos + 1..] } else { r }
                    } else {
                        r
                    };
                    found = first_ident(clean).map(|n| ("fn", n));
                } else if let Some(r) = extract_after(t, &["type "]) {
                    found = first_ident(r).map(|n| ("type", n));
                }
            } else if ext == "md" && (t.starts_with("# ") || t.starts_with("## ")) {
                let h = t.trim_start_matches('#').trim();
                if !h.is_empty() && h.len() <= 80 {
                    found = Some(("heading", h.to_owned()));
                }
            }

            if let Some((kind, name)) = found {
                sym_count += 1;
                let sig = if t.len() > 110 {
                    format!("{}…", &t[..t.floor_char_boundary(110)])
                } else {
                    t.to_owned()
                };
                nodes.push(Node {
                    id: format!("sym:{rel}:{name}"),
                    label: name,
                    kind: kind.into(),
                    file: rel.to_owned(),
                    line: lineno,
                    community: comm.clone(),
                    degree: 0,
                    signature: sig,
                });
            }
        }

        // Collect call/reference tokens
        if raw_refs.len() < 400 && ext != "md" && ext != "css" {
            for word in t.split(|c: char| !is_ident_char(c)) {
                if word.len() >= 4
                    && word.len() <= 48
                    && word.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                {
                    raw_refs.insert(word.to_owned());
                }
            }
        }
    }

    (nodes, imports, raw_refs.into_iter().collect())
}

fn load_external_graphify(root: &Path) -> Option<Graph> {
    let path = root.join("graphify-out").join("graph.json");
    let raw = fs::read_to_string(&path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let raw_nodes = val["nodes"].as_array()?;
    let raw_links = val["links"]
        .as_array()
        .or_else(|| val["edges"].as_array())?;
    let mut nodes = Vec::with_capacity(raw_nodes.len());
    let mut communities: BTreeMap<String, usize> = BTreeMap::new();
    for n in raw_nodes {
        let id = field(n, "id").to_owned();
        if id.is_empty() {
            continue;
        }
        let comm = n["community_name"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| n["community"].as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("Community {}", n["community"].as_i64().unwrap_or(0)));
        *communities.entry(comm.clone()).or_insert(0) += 1;
        nodes.push(Node {
            label: field(n, "label").to_owned(),
            kind: if field(n, "kind").is_empty() {
                "symbol".into()
            } else {
                field(n, "kind").to_owned()
            },
            file: field(n, "source_file").to_owned(),
            line: n["source_location"]
                .as_str()
                .and_then(|s| s.trim_start_matches('L').parse::<usize>().ok())
                .unwrap_or(1),
            community: comm,
            degree: 0,
            signature: field(n, "signature").to_owned(),
            id,
        });
    }
    let mut edges = Vec::with_capacity(raw_links.len());
    let mut deg: HashMap<String, usize> = HashMap::new();
    for e in raw_links {
        let s = field(e, "source").to_owned();
        let t = field(e, "target").to_owned();
        if s.is_empty() || t.is_empty() {
            continue;
        }
        *deg.entry(s.clone()).or_insert(0) += 1;
        *deg.entry(t.clone()).or_insert(0) += 1;
        edges.push(Edge {
            source: s,
            target: t,
            relation: if field(e, "relation").is_empty() {
                "RELATES".into()
            } else {
                field(e, "relation").to_owned()
            },
        });
    }
    for n in &mut nodes {
        n.degree = *deg.get(&n.id).unwrap_or(&0);
    }
    let mut sorted_ids: Vec<&Node> = nodes.iter().collect();
    sorted_ids.sort_by_key(|a| std::cmp::Reverse(a.degree));
    let god_nodes = sorted_ids
        .into_iter()
        .take(12)
        .map(|n| n.id.clone())
        .collect();
    Some(Graph {
        root: root.to_string_lossy().into_owned(),
        source: "graphify-out".into(),
        total_files: nodes.iter().filter(|n| n.kind == "file").count().max(1),
        total_bytes: 0,
        nodes,
        edges,
        communities,
        god_nodes,
        built_at: chrono::Utc::now().timestamp_millis(),
        manifest: HashMap::new(),
    })
}

fn collect_source_files(root: &Path) -> Vec<(String, PathBuf, u64, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if !should_skip_dir(name) {
                    dirs.push(path);
                }
            } else if meta.is_file() && meta.len() <= MAX_FILE_BYTES {
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if is_source_ext(&ext) {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let rel = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    files.push((rel, path, mtime, meta.len()));
                }
            }
        }
        dirs.sort();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        stack.extend(dirs.into_iter().rev());
        for f in files {
            if out.len() >= MAX_FILES {
                return out;
            }
            out.push(f);
        }
    }
    out
}

pub fn ensure_index(home: &Path, root: &Path, force: bool) -> Res<Graph> {
    if !root.is_dir() {
        return Err("No valid workspace folder selected.".into());
    }
    if !force && let Some(ext_graph) = load_external_graphify(root) {
        return Ok(ext_graph);
    }
    let cache = cache_path(home, root);
    let prev: Option<Graph> = if force {
        None
    } else {
        fs::read_to_string(&cache)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
    };
    let prev_manifest = prev.as_ref().map(|g| &g.manifest);
    let files = collect_source_files(root);
    let mut new_manifest: HashMap<String, FileStamp> = HashMap::with_capacity(files.len());
    let mut changed = prev.is_none();
    let mut total_bytes = 0u64;

    for (rel, path, mtime, len) in &files {
        total_bytes += len;
        if let Some(pm) = prev_manifest
            && let Some(stamp) = pm.get(rel)
            && stamp.mtime == *mtime
            && stamp.len == *len
        {
            new_manifest.insert(rel.clone(), stamp.clone());
            continue;
        }
        changed = true;
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        if content.contains('\0') {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let (nodes, imports, raw_refs) = extract_file_structure(rel, &ext, &content);
        new_manifest.insert(
            rel.clone(),
            FileStamp {
                mtime: *mtime,
                len: *len,
                nodes,
                imports,
                raw_refs,
            },
        );
    }

    if let Some(p) = prev
        && !changed
        && p.manifest.len() == new_manifest.len()
    {
        return Ok(p);
    }

    // Assemble global nodes, lookup tables, and edges
    let mut nodes: Vec<Node> = Vec::new();
    let mut file_by_stem: HashMap<String, Vec<String>> = HashMap::new();
    let mut sym_by_name: HashMap<String, Vec<String>> = HashMap::new();
    let mut communities: BTreeMap<String, usize> = BTreeMap::new();
    let mut keys: Vec<&String> = new_manifest.keys().collect();
    keys.sort();

    for rel in &keys {
        let stamp = &new_manifest[*rel];
        let file_id = format!("file:{rel}");
        let stem = Path::new(rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !stem.is_empty() {
            file_by_stem.entry(stem).or_default().push(file_id.clone());
        }
        for n in &stamp.nodes {
            *communities.entry(n.community.clone()).or_insert(0) += 1;
            if n.kind != "file" && n.kind != "heading" && n.label.len() >= 4 {
                sym_by_name
                    .entry(n.label.clone())
                    .or_default()
                    .push(n.id.clone());
            }
            nodes.push(n.clone());
        }
    }

    let mut edges: Vec<Edge> = Vec::new();
    let mut edge_seen: HashSet<(String, String, &'static str)> = HashSet::new();
    let mut deg: HashMap<String, usize> = HashMap::new();
    let mut add_edge = |s: String, t: String, rel: &'static str| {
        if s == t {
            return;
        }
        if edge_seen.insert((s.clone(), t.clone(), rel)) {
            *deg.entry(s.clone()).or_insert(0) += 1;
            *deg.entry(t.clone()).or_insert(0) += 1;
            edges.push(Edge {
                source: s,
                target: t,
                relation: rel.into(),
            });
        }
    };

    for rel in &keys {
        let stamp = &new_manifest[*rel];
        let file_id = format!("file:{rel}");
        // DEFINES
        for n in &stamp.nodes {
            if n.id != file_id {
                add_edge(file_id.clone(), n.id.clone(), "DEFINES");
            }
        }
        // IMPORTS
        for imp in &stamp.imports {
            let tail = imp
                .trim_start_matches("./")
                .trim_start_matches("../")
                .rsplit('/')
                .next()
                .unwrap_or(imp)
                .to_lowercase();
            if let Some(targets) = file_by_stem.get(&tail) {
                for tid in targets.iter().take(2) {
                    if *tid != file_id {
                        add_edge(file_id.clone(), tid.clone(), "IMPORTS");
                    }
                }
            }
        }
        // REFERENCES (only unambiguous symbols defined in <= 3 files)
        let mut refs_added = 0usize;
        for token in &stamp.raw_refs {
            if refs_added >= MAX_REF_EDGES_PER_FILE {
                break;
            }
            if let Some(targets) = sym_by_name.get(token)
                && targets.len() <= 3
            {
                for tid in targets {
                    if !tid.starts_with(&format!("sym:{rel}:")) {
                        add_edge(file_id.clone(), tid.clone(), "REFERENCES");
                        refs_added += 1;
                    }
                }
            }
        }
    }

    for n in &mut nodes {
        n.degree = *deg.get(&n.id).unwrap_or(&0);
    }
    let mut ranked: Vec<&Node> = nodes.iter().collect();
    ranked.sort_by(|a, b| b.degree.cmp(&a.degree).then(a.id.cmp(&b.id)));
    let god_nodes: Vec<String> = ranked.into_iter().take(15).map(|n| n.id.clone()).collect();

    let graph = Graph {
        root: root.to_string_lossy().into_owned(),
        source: "codey-graphify".into(),
        nodes,
        edges,
        communities,
        god_nodes,
        total_files: files.len(),
        total_bytes,
        built_at: chrono::Utc::now().timestamp_millis(),
        manifest: new_manifest,
    };
    if let Some(parent) = cache.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(encoded) = serde_json::to_string(&graph) {
        let _ = fs::write(&cache, encoded);
    }
    Ok(graph)
}

pub fn overview(graph: &Graph) -> Value {
    let by_id: HashMap<&str, &Node> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let gods: Vec<Value> = graph
        .god_nodes
        .iter()
        .filter_map(|id| by_id.get(id.as_str()))
        .map(|n| {
            json!({
                "id": n.id,
                "label": n.label,
                "kind": n.kind,
                "file": n.file,
                "line": n.line,
                "community": n.community,
                "degree": n.degree,
            })
        })
        .collect();
    let mut comms: Vec<(&String, &usize)> = graph.communities.iter().collect();
    comms.sort_by(|a, b| b.1.cmp(a.1));
    let comm_list: Vec<Value> = comms
        .into_iter()
        .take(20)
        .map(|(k, v)| json!({"name": k, "nodes": v}))
        .collect();
    json!({
        "source": graph.source,
        "totalFiles": graph.total_files,
        "totalNodes": graph.nodes.len(),
        "totalEdges": graph.edges.len(),
        "communities": comm_list,
        "godNodes": gods,
        "builtAt": graph.built_at,
    })
}

pub fn prompt_summary(home: &Path, root: &Path) -> String {
    let Ok(g) = ensure_index(home, root, false) else {
        return String::new();
    };
    let by_id: HashMap<&str, &Node> = g.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut comms: Vec<(&String, &usize)> = g.communities.iter().collect();
    comms.sort_by(|a, b| b.1.cmp(a.1));
    let comm_str = comms
        .into_iter()
        .take(8)
        .map(|(k, v)| format!("{k}({v})"))
        .collect::<Vec<_>>()
        .join(", ");
    let god_str = g
        .god_nodes
        .iter()
        .take(8)
        .filter_map(|id| by_id.get(id.as_str()))
        .map(|n| format!("{} ({}:{}, deg={})", n.label, n.file, n.line, n.degree))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "\n\nCode Knowledge Graph (Graphify · {} · {} files, {} nodes, {} edges):\nCommunities: {}\nGod nodes: {}\nTOKEN-SAVING RULE: Query `graph_overview`, `graph_query`, `graph_path`, or `graph_explain` FIRST before running broad `search_files` greps.",
        g.source,
        g.total_files,
        g.nodes.len(),
        g.edges.len(),
        comm_str,
        god_str
    )
}

fn adjacency(graph: &Graph) -> HashMap<&str, Vec<(&str, &str, bool)>> {
    let mut adj: HashMap<&str, Vec<(&str, &str, bool)>> = HashMap::new();
    for e in &graph.edges {
        adj.entry(e.source.as_str()).or_default().push((
            e.target.as_str(),
            e.relation.as_str(),
            true,
        ));
        adj.entry(e.target.as_str()).or_default().push((
            e.source.as_str(),
            e.relation.as_str(),
            false,
        ));
    }
    adj
}

fn match_nodes<'a>(graph: &'a Graph, query: &str) -> Vec<&'a Node> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(i32, &'a Node)> = Vec::new();
    for n in &graph.nodes {
        let lbl = n.label.to_lowercase();
        let file = n.file.to_lowercase();
        let sig = n.signature.to_lowercase();
        let mut s = 0i32;
        if lbl == q {
            s += 100;
        } else if lbl.starts_with(&q) {
            s += 60;
        } else if lbl.contains(&q) {
            s += 40;
        }
        if file.contains(&q) {
            s += 25;
        }
        for t in &terms {
            if lbl.contains(t) {
                s += 15;
            } else if file.contains(t) || sig.contains(t) {
                s += 6;
            }
        }
        if s > 0 {
            s += (n.degree as i32).min(20);
            scored.push((s, n));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    scored.into_iter().map(|(_, n)| n).collect()
}

pub fn query(graph: &Graph, q: &str, mode: &str, max_nodes: usize, token_budget: usize) -> Value {
    let cap = max_nodes.clamp(1, 40);
    let budget_bytes = token_budget.clamp(200, 4000) * 4;
    let seeds = match_nodes(graph, q);
    let by_id: HashMap<&str, &Node> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let adj = adjacency(graph);

    let mut visited: HashSet<&str> = HashSet::new();
    let mut order: Vec<&str> = Vec::new();
    let mut frontier: VecDeque<&str> = VecDeque::new();
    for seed in seeds.into_iter().take(6) {
        if visited.insert(seed.id.as_str()) {
            frontier.push_back(seed.id.as_str());
        }
    }

    let use_dfs = mode == "dfs";
    while order.len() < cap {
        let next = if use_dfs {
            frontier.pop_back()
        } else {
            frontier.pop_front()
        };
        let Some(nid) = next else { break };
        order.push(nid);
        if let Some(neighbors) = adj.get(nid) {
            let mut sorted = neighbors.clone();
            sorted.sort_by(|a, b| {
                let da = by_id.get(a.0).map(|n| n.degree).unwrap_or(0);
                let db = by_id.get(b.0).map(|n| n.degree).unwrap_or(0);
                db.cmp(&da)
            });
            for (nb, _, _) in sorted.into_iter().take(8) {
                if visited.insert(nb) {
                    frontier.push_back(nb);
                }
            }
        }
    }

    let mut used_bytes = 0usize;
    let mut result_nodes = Vec::new();
    let mut included: HashSet<&str> = HashSet::new();
    for nid in order {
        let Some(n) = by_id.get(nid) else { continue };
        let item = json!({
            "id": n.id,
            "label": n.label,
            "kind": n.kind,
            "file": n.file,
            "line": n.line,
            "community": n.community,
            "degree": n.degree,
            "signature": n.signature,
        });
        let sz = item.to_string().len();
        if used_bytes + sz > budget_bytes && !result_nodes.is_empty() {
            break;
        }
        used_bytes += sz;
        included.insert(nid);
        result_nodes.push(item);
    }

    let mut result_edges = Vec::new();
    for e in &graph.edges {
        if included.contains(e.source.as_str()) && included.contains(e.target.as_str()) {
            result_edges.push(json!({"from": e.source, "to": e.target, "rel": e.relation}));
            if result_edges.len() >= 60 {
                break;
            }
        }
    }

    let naive_tokens = (graph.total_bytes / 4).min(120_000);
    let actual_tokens = (used_bytes / 4) as u64;
    let saved = naive_tokens.saturating_sub(actual_tokens).min(20_000);

    json!({
        "query": q,
        "mode": if use_dfs { "dfs" } else { "bfs" },
        "nodes": result_nodes,
        "edges": result_edges,
        "estimated_tokens_saved": saved,
        "source": graph.source,
    })
}

pub fn shortest_path(graph: &Graph, from: &str, to: &str) -> Value {
    let start = match_nodes(graph, from).first().map(|n| n.id.as_str());
    let goal = match_nodes(graph, to).first().map(|n| n.id.as_str());
    let (Some(s), Some(g)) = (start, goal) else {
        return json!({"found": false, "reason": "Start or end node not found in graph."});
    };
    if s == g {
        return json!({"found": true, "path": [s], "hops": 0});
    }
    let adj = adjacency(graph);
    let mut prev: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut q = VecDeque::new();
    let mut seen = HashSet::new();
    seen.insert(s);
    q.push_back(s);
    let mut found = false;
    while let Some(cur) = q.pop_front() {
        if cur == g {
            found = true;
            break;
        }
        if let Some(nbs) = adj.get(cur) {
            for (nb, rel, _) in nbs {
                if seen.insert(*nb) {
                    prev.insert(*nb, (cur, *rel));
                    q.push_back(*nb);
                }
            }
        }
    }
    if !found {
        return json!({"found": false, "from": s, "to": g, "reason": "No path exists between these two nodes."});
    }
    let mut steps = Vec::new();
    let mut cur = g;
    while cur != s {
        let (p, rel) = prev[cur];
        steps.push(json!({"from": p, "to": cur, "relation": rel}));
        cur = p;
    }
    steps.reverse();
    json!({"found": true, "from": s, "to": g, "hops": steps.len(), "steps": steps})
}

pub fn explain(graph: &Graph, target: &str) -> Value {
    let matched = match_nodes(graph, target);
    let Some(n) = matched.first() else {
        return json!({"found": false, "reason": "Node not found in graph."});
    };
    let by_id: HashMap<&str, &Node> = graph.nodes.iter().map(|x| (x.id.as_str(), x)).collect();
    let mut outbound = Vec::new();
    let mut inbound = Vec::new();
    for e in &graph.edges {
        if e.source == n.id {
            if let Some(t) = by_id.get(e.target.as_str()) {
                outbound.push(json!({"relation": e.relation, "id": t.id, "label": t.label, "file": t.file, "line": t.line}));
            }
        } else if e.target == n.id
            && let Some(s) = by_id.get(e.source.as_str())
        {
            inbound.push(json!({"relation": e.relation, "id": s.id, "label": s.label, "file": s.file, "line": s.line}));
        }
    }
    outbound.truncate(30);
    inbound.truncate(30);
    json!({
        "found": true,
        "node": {
            "id": n.id,
            "label": n.label,
            "kind": n.kind,
            "file": n.file,
            "line": n.line,
            "community": n.community,
            "degree": n.degree,
            "signature": n.signature,
        },
        "outbound": outbound,
        "inbound": inbound,
    })
}

pub fn export_graphify_out(root: &Path, graph: &Graph) -> Res<Value> {
    let out_dir = root.join("graphify-out");
    fs::create_dir_all(&out_dir).map_err(err)?;
    let links: Vec<Value> = graph
        .edges
        .iter()
        .map(|e| json!({"source": e.source, "target": e.target, "relation": e.relation}))
        .collect();
    let nodes: Vec<Value> = graph
        .nodes
        .iter()
        .map(|n| {
            json!({
                "id": n.id,
                "label": n.label,
                "kind": n.kind,
                "source_file": n.file,
                "source_location": format!("L{}", n.line),
                "community_name": n.community,
                "degree": n.degree,
                "signature": n.signature,
            })
        })
        .collect();
    let payload = json!({"directed": true, "nodes": nodes, "links": links});
    fs::write(
        out_dir.join("graph.json"),
        serde_json::to_string_pretty(&payload).map_err(err)?,
    )
    .map_err(err)?;
    let mut report = format!(
        "# Graphify Report\n\n- Files: {}\n- Nodes: {}\n- Edges: {}\n- Source: {}\n\n## Top Communities\n",
        graph.total_files,
        graph.nodes.len(),
        graph.edges.len(),
        graph.source
    );
    for (k, v) in &graph.communities {
        report.push_str(&format!("- **{k}**: {v} nodes\n"));
    }
    report.push_str("\n## God Nodes\n");
    for id in &graph.god_nodes {
        report.push_str(&format!("- `{id}`\n"));
    }
    fs::write(out_dir.join("GRAPH_REPORT.md"), report).map_err(err)?;
    Ok(
        json!({"exported": true, "path": "graphify-out/graph.json", "nodes": graph.nodes.len(), "edges": graph.edges.len()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_queries_and_paths() {
        let dir = std::env::temp_dir().join(format!("codey-graph-{}", crate::id()));
        let home = dir.join("home");
        let ws = dir.join("ws");
        fs::create_dir_all(ws.join("src")).unwrap();
        fs::write(
            ws.join("src/auth.rs"),
            "pub fn verify_token(s: &str) -> bool { !s.is_empty() }\n",
        )
        .unwrap();
        fs::write(
            ws.join("src/api.rs"),
            "use crate::auth;\npub fn handle() { verify_token(\"x\"); }\n",
        )
        .unwrap();
        let g = ensure_index(&home, &ws, false).unwrap();
        assert!(g.nodes.len() >= 4);
        assert!(!g.edges.is_empty());
        let q = query(&g, "verify_token", "bfs", 10, 1500);
        assert!(!q["nodes"].as_array().unwrap().is_empty());
        let p = shortest_path(&g, "api.rs", "verify_token");
        assert_eq!(p["found"], true);
        let ex = explain(&g, "verify_token");
        assert_eq!(ex["found"], true);
        // Incremental rebuild reuses cached index
        let g2 = ensure_index(&home, &ws, false).unwrap();
        assert_eq!(g2.built_at, g.built_at);
        let _ = fs::remove_dir_all(&dir);
    }
}
