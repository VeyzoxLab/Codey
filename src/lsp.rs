//! Optional language-server diagnostics after file edits.
//!
//! Disabled by default. Enable with `settings.lspEnabled = true` (auto-detects
//! installed servers) or provide `settings.lspServers`, e.g.
//! `[{"name":"rust","extensions":[".rs"],"command":"rust-analyzer","args":[]}]`.
//! Sessions are reused per workspace root and server process.

use crate::{field, workspace};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::{Mutex as AsyncMutex, oneshot, watch},
    time::{Instant, timeout},
};

type Res<T> = Result<T, String>;
const MAX_LSP_MESSAGE: usize = 8 * 1024 * 1024;
const MAX_DIAGNOSTICS: usize = 120;

pub fn enabled(config: &Value) -> bool {
    if config["lspEnabled"] == false {
        return false;
    }
    config["lspEnabled"] == true
        || config["lspServers"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
}

struct ServerSpec {
    name: String,
    extensions: Vec<String>,
    command: String,
    args: Vec<String>,
}

fn auto_specs() -> Vec<ServerSpec> {
    [
        ("rust-analyzer", &[".rs"][..], "rust-analyzer", &[][..]),
        (
            "typescript-language-server",
            &[".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"][..],
            "typescript-language-server",
            &["--stdio"][..],
        ),
        (
            "pyright",
            &[".py", ".pyi"][..],
            "pyright-langserver",
            &["--stdio"][..],
        ),
        ("gopls", &[".go"][..], "gopls", &[][..]),
        (
            "clangd",
            &[".c", ".cc", ".cpp", ".cxx", ".h", ".hpp"][..],
            "clangd",
            &[][..],
        ),
    ]
    .into_iter()
    .map(|(name, extensions, command, args)| ServerSpec {
        name: name.to_owned(),
        extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect(),
        command: command.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    })
    .collect()
}

fn server_specs(config: &Value) -> Vec<ServerSpec> {
    if let Some(items) = config["lspServers"].as_array() {
        let mut specs = Vec::new();
        for item in items.iter().take(8) {
            let command = field(item, "command").trim();
            if command.is_empty() || command.len() > 260 {
                continue;
            }
            let extensions: Vec<String> = item["extensions"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| s.starts_with('.') && s.len() <= 12)
                        .take(16)
                        .collect()
                })
                .unwrap_or_default();
            if extensions.is_empty() {
                continue;
            }
            let args: Vec<String> = item["args"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str())
                        .take(32)
                        .map(|s| s.chars().take(256).collect())
                        .collect()
                })
                .unwrap_or_default();
            let name = field(item, "name").trim();
            specs.push(ServerSpec {
                name: if name.is_empty() {
                    command.to_owned()
                } else {
                    name.chars().take(80).collect()
                },
                extensions,
                command: command.to_owned(),
                args,
            });
        }
        return specs;
    }
    if config["lspEnabled"] == true {
        auto_specs()
    } else {
        Vec::new()
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_file()
            && path
                .metadata()
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn find_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    if command.is_empty() || command.contains('\0') {
        return None;
    }
    let path = Path::new(command);
    if path.is_absolute() {
        return is_executable(path).then(|| path.to_path_buf());
    }
    if command.contains(['/', '\\']) {
        return None;
    }
    let path_env = std::env::var_os("PATH")?;
    let dirs = std::env::split_paths(&path_env);
    #[cfg(windows)]
    let extensions: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for dir in dirs {
        if !dir.is_absolute() {
            continue;
        }
        #[cfg(windows)]
        {
            let direct = dir.join(command);
            let has_known_ext = direct
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|known| known.trim_start_matches('.').eq_ignore_ascii_case(ext))
                });
            if has_known_ext && is_executable(&direct) {
                return Some(direct);
            }
            for ext in &extensions {
                let candidate = dir.join(format!("{command}{ext}"));
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let direct = dir.join(command);
            if is_executable(&direct) {
                return Some(direct);
            }
        }
    }
    None
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn file_uri(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let normalized = if let Some(rest) = normalized.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else if let Some(rest) = normalized.strip_prefix("//?/") {
        rest.to_owned()
    } else {
        normalized
    };
    if normalized.starts_with("//") {
        format!("file:{}", percent_encode_path(&normalized))
    } else if normalized.starts_with('/') {
        format!("file://{}", percent_encode_path(&normalized))
    } else {
        format!("file:///{}", percent_encode_path(&normalized))
    }
}

fn language_id(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("rs") => "rust",
        Some("ts") => "typescript",
        Some("tsx") => "typescriptreact",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("jsx") => "javascriptreact",
        Some("py" | "pyi") => "python",
        Some("go") => "go",
        Some("c" | "h") => "c",
        Some("cc" | "cpp" | "cxx" | "hpp") => "cpp",
        Some("java") => "java",
        Some("json") => "json",
        Some("md") => "markdown",
        Some("css") => "css",
        Some("html" | "htm") => "html",
        Some("yaml" | "yml") => "yaml",
        _ => "plaintext",
    }
}

fn encode_message(value: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

async fn read_frame<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = Vec::new();
        let read = reader.read_until(b'\n', &mut line).await?;
        if read == 0 {
            return Ok(None);
        }
        let trimmed = line
            .strip_suffix(b"\n")
            .and_then(|l| l.strip_suffix(b"\r"))
            .unwrap_or(&line);
        if trimmed.is_empty() {
            break;
        }
        if trimmed.len() > 2048 {
            return Err(std::io::Error::other("LSP header too large"));
        }
        if let Ok(text) = std::str::from_utf8(trimmed)
            && let Some((key, value)) = text.split_once(':')
            && key.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let Some(length) = length else {
        return Err(std::io::Error::other("Missing Content-Length"));
    };
    if length > MAX_LSP_MESSAGE {
        return Err(std::io::Error::other("LSP message too large"));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).await?;
    Ok(Some(body))
}

type Shared<T> = Arc<Mutex<T>>;
type DiagnosticMap = Shared<HashMap<String, (u64, Option<i64>, Vec<Value>)>>;

struct Session {
    child: Option<tokio::process::Child>,
    writer: Option<Arc<AsyncMutex<Option<tokio::process::ChildStdin>>>>,
    pending: Option<Shared<HashMap<u64, oneshot::Sender<Value>>>>,
    diagnostics: Option<DiagnosticMap>,
    generation_tx: Option<watch::Sender<u64>>,
    next_id: u64,
    versions: HashMap<String, i64>,
    initialized: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            child: None,
            writer: None,
            pending: None,
            diagnostics: None,
            generation_tx: None,
            next_id: 1,
            versions: HashMap::new(),
            initialized: false,
        }
    }
}

impl Session {
    fn alive(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn spawn(&mut self, executable: &Path, spec: &ServerSpec, root: &Path) -> Res<()> {
        let mut command = tokio::process::Command::new(executable);
        command.args(&spec.args);
        command.env_clear();
        for name in [
            "PATH",
            "PATHEXT",
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "LANG",
            "LC_ALL",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "GOPATH",
            "GOMODCACHE",
            "JAVA_HOME",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.current_dir(root);
        command.kill_on_drop(true);
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());
        #[cfg(windows)]
        {
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start LSP {}: {e}", spec.name))?;
        if let Some(mut stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            });
        }
        let stdin = child.stdin.take().ok_or("Missing LSP stdin.")?;
        let stdout = child.stdout.take().ok_or("Missing LSP stdout.")?;
        let writer: Arc<AsyncMutex<Option<tokio::process::ChildStdin>>> =
            Arc::new(AsyncMutex::new(Some(stdin)));
        let pending: Shared<HashMap<u64, oneshot::Sender<Value>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let diagnostics: DiagnosticMap = Arc::new(Mutex::new(HashMap::new()));
        let (generation_tx, _) = watch::channel(0u64);
        let counter = Arc::new(AtomicU64::new(0));
        let reader_writer = writer.clone();
        let reader_pending = pending.clone();
        let reader_diags = diagnostics.clone();
        let reader_gen = generation_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            loop {
                let frame = match read_frame(&mut reader).await {
                    Ok(Some(body)) => body,
                    _ => break,
                };
                let Ok(message) = serde_json::from_slice::<Value>(&frame) else {
                    continue;
                };
                let method = message["method"].as_str();
                if method.is_none()
                    && let Some(id) = message["id"].as_u64()
                {
                    let sender = reader_pending.lock().unwrap().remove(&id);
                    if let Some(sender) = sender {
                        let _ = sender.send(message);
                    }
                    continue;
                }
                match method.unwrap_or_default() {
                    "textDocument/publishDiagnostics" => {
                        let uri = message["params"]["uri"].as_str().unwrap_or("");
                        if uri.is_empty() {
                            continue;
                        }
                        let items = message["params"]["diagnostics"]
                            .as_array()
                            .map(|list| list.iter().take(200).cloned().collect::<Vec<_>>())
                            .unwrap_or_default();
                        let generation = counter.fetch_add(1, Ordering::Relaxed) + 1;
                        let version = message["params"]["version"].as_i64();
                        reader_diags
                            .lock()
                            .unwrap()
                            .insert(uri.to_owned(), (generation, version, items));
                        let _ = reader_gen.send_replace(generation);
                    }
                    other => {
                        // Reply to server-initiated requests so the server does not block.
                        if let Some(id) = message.get("id").cloned() {
                            let result = if other == "workspace/configuration" {
                                let count = message["params"]["items"]
                                    .as_array()
                                    .map(|items| items.len().min(64))
                                    .unwrap_or(0);
                                Value::Array(vec![Value::Null; count])
                            } else {
                                Value::Null
                            };
                            let reply = json!({"jsonrpc":"2.0","id":id,"result":result});
                            if let Some(writer) = reader_writer.lock().await.as_mut() {
                                let _ = writer.write_all(&encode_message(&reply)).await;
                                let _ = writer.flush().await;
                            }
                        }
                    }
                }
            }
            reader_pending.lock().unwrap().clear();
        });
        *self = Self {
            child: Some(child),
            writer: Some(writer),
            pending: Some(pending),
            diagnostics: Some(diagnostics),
            generation_tx: Some(generation_tx),
            next_id: 1,
            versions: HashMap::new(),
            initialized: false,
        };
        Ok(())
    }

    async fn send_value(&self, value: &Value, limit: Duration) -> Res<()> {
        let Some(writer) = &self.writer else {
            return Err("LSP writer closed.".into());
        };
        let bytes = encode_message(value);
        let write = async {
            let mut guard = writer.lock().await;
            let Some(stdin) = guard.as_mut() else {
                return Err::<(), String>("LSP writer closed.".into());
            };
            stdin
                .write_all(&bytes)
                .await
                .map_err(|_| "LSP server disconnected.".to_owned())?;
            stdin
                .flush()
                .await
                .map_err(|_| "LSP server disconnected.".to_owned())
        };
        timeout(limit.max(Duration::from_millis(500)), write)
            .await
            .map_err(|_| "LSP server is not reading requests.".to_owned())?
    }

    async fn request(&mut self, method: &str, params: Value, limit: Duration) -> Res<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let (tx, rx) = oneshot::channel();
        let Some(pending) = &self.pending else {
            return Err("LSP session not running.".into());
        };
        pending.lock().unwrap().insert(id, tx);
        let message = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        if let Err(error) = self.send_value(&message, limit).await {
            if let Some(pending) = &self.pending {
                pending.lock().unwrap().remove(&id);
            }
            return Err(error);
        }
        match timeout(limit, rx).await {
            Ok(Ok(reply)) => {
                if reply.get("error").is_some() {
                    return Err(format!("LSP rejected {method}."));
                }
                Ok(reply["result"].clone())
            }
            _ => {
                if let Some(pending) = &self.pending {
                    pending.lock().unwrap().remove(&id);
                }
                Err(format!("LSP {method} timed out."))
            }
        }
    }

    async fn ensure(&mut self, executable: &Path, spec: &ServerSpec, root: &Path) -> Res<()> {
        if self.alive() && self.initialized {
            return Ok(());
        }
        self.spawn(executable, spec, root)?;
        let root_uri = file_uri(root);
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_owned();
        let params = json!({
            "processId": Value::Null,
            "clientInfo": {"name":"Codey","version":env!("CODEY_VERSION")},
            "rootUri": root_uri,
            "workspaceFolders": [{"uri": root_uri, "name": name}],
            "capabilities": {
                "textDocument": {
                    "synchronization": {"dynamicRegistration": false},
                    "publishDiagnostics": {"relatedInformation": false, "versionSupport": true},
                    "diagnostic": {"dynamicRegistration": false}
                },
                "workspace": {"configuration": true, "workspaceFolders": true}
            }
        });
        let reply = self
            .request("initialize", params, Duration::from_secs(15))
            .await?;
        if !reply.is_object() {
            return Err("LSP initialize returned an invalid response.".into());
        }
        self.send_value(
            &json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            Duration::from_secs(15),
        )
        .await?;
        self.initialized = true;
        Ok(())
    }

    async fn diagnose(
        &mut self,
        root: &Path,
        rel: &Path,
        content: &str,
        timeout_ms: u64,
    ) -> Res<Vec<Value>> {
        let full = root.join(rel);
        let uri = file_uri(&full);
        let Ok(rel_path) = workspace::relative(rel.to_string_lossy().as_ref()) else {
            return Err("Invalid diagnostic file path.".into());
        };
        let rel_label = rel_path.to_string_lossy().replace('\\', "/");
        let Some(generation_tx) = &self.generation_tx else {
            return Err("LSP session not running.".into());
        };
        let mut changes = generation_tx.subscribe();
        let before = *changes.borrow_and_update();
        let limit = Duration::from_millis(timeout_ms.max(500));
        let version = self.versions.get(&uri).copied().unwrap_or(0) + 1;
        self.versions.insert(uri.clone(), version);
        if version == 1 {
            self.send_value(
                &json!({
                    "jsonrpc":"2.0","method":"textDocument/didOpen",
                    "params":{"textDocument":{
                        "uri":uri,"languageId":language_id(rel),"version":version,"text":content
                    }}
                }),
                limit,
            )
            .await?;
        } else {
            self.send_value(
                &json!({
                    "jsonrpc":"2.0","method":"textDocument/didChange",
                    "params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":content}]}
                }),
                limit,
            )
            .await?;
        }
        let deadline = Instant::now() + limit;
        loop {
            let found = self
                .diagnostics
                .as_ref()
                .and_then(|map| map.lock().unwrap().get(&uri).cloned());
            if let Some((generation, published_version, raw)) = found
                && generation > before
                && published_version.is_none_or(|v| v == version)
            {
                return Ok(format_diagnostics(&rel_label, &raw));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("LSP diagnostics timed out.".into());
            }
            if timeout(remaining, changes.changed()).await.is_err() {
                return Err("LSP diagnostics timed out.".into());
            }
        }
    }
}

fn format_diagnostics(path: &str, raw: &[Value]) -> Vec<Value> {
    let mut items = Vec::new();
    for item in raw.iter().take(MAX_DIAGNOSTICS) {
        let Some(message) = item["message"].as_str() else {
            continue;
        };
        if message.trim().is_empty() {
            continue;
        }
        let line = item["range"]["start"]["line"].as_u64().unwrap_or(0) + 1;
        let column = item["range"]["start"]["character"].as_u64().unwrap_or(0) + 1;
        let severity = match item["severity"].as_u64().unwrap_or(3) {
            1 => "error",
            2 => "warning",
            4 => "hint",
            _ => "information",
        };
        let source = item["source"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(80)
            .collect::<String>();
        let code = match &item["code"] {
            Value::String(text) => json!(text.chars().take(80).collect::<String>()),
            Value::Number(number) => json!(number),
            _ => Value::Null,
        };
        items.push(json!({
            "path": path,
            "line": line,
            "column": column,
            "severity": severity,
            "message": message.chars().take(500).collect::<String>(),
            "source": source,
            "code": code,
        }));
    }
    items
}

#[derive(Default)]
pub struct Manager {
    sessions: AsyncMutex<HashMap<String, Arc<AsyncMutex<Session>>>>,
}

impl Manager {
    /// Return aggregated diagnostics for changed files, or None when LSP is
    /// disabled/unavailable. Never fails the tool call.
    pub async fn diagnose(
        &self,
        root: &Path,
        files: &[(PathBuf, String)],
        config: &Value,
    ) -> Option<Value> {
        if !enabled(config) || files.is_empty() {
            return None;
        }
        let canon = workspace::workspace(root).ok()?;
        let timeout_ms = config["lspTimeoutMs"]
            .as_u64()
            .unwrap_or(4_000)
            .clamp(500, 15_000);
        let specs = server_specs(config);
        let mut items = Vec::new();
        let mut servers = Vec::new();
        let mut received = false;
        for spec in specs {
            let matched: Vec<&(PathBuf, String)> = files
                .iter()
                .filter(|(path, _)| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| format!(".{}", ext.to_ascii_lowercase()))
                        .is_some_and(|ext| spec.extensions.contains(&ext))
                })
                .collect();
            if matched.is_empty() {
                continue;
            }
            let Some(executable) = find_command(&spec.command) else {
                servers.push(json!({"name":spec.name,"error":"server executable not found"}));
                continue;
            };
            let key = format!(
                "{}|{}|{}",
                canon.to_string_lossy(),
                executable.to_string_lossy(),
                spec.args.join("\u{1f}")
            );
            let cell = {
                let mut sessions = self.sessions.lock().await;
                sessions
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(Session::default())))
                    .clone()
            };
            let mut session = cell.lock().await;
            if let Err(error) = session.ensure(&executable, &spec, &canon).await {
                *session = Session::default();
                drop(session);
                self.sessions.lock().await.remove(&key);
                servers.push(json!({"name":spec.name,"error":error}));
                continue;
            }
            let mut count = 0usize;
            let mut timed_out = false;
            let mut broken = false;
            for (path, content) in matched {
                match session
                    .diagnose(&canon, path.as_path(), content, timeout_ms)
                    .await
                {
                    Ok(found) => {
                        received = true;
                        count += found.len();
                        items.extend(found);
                    }
                    Err(_) => {
                        timed_out = true;
                        broken = true;
                        break;
                    }
                }
            }
            if broken {
                *session = Session::default();
                drop(session);
                self.sessions.lock().await.remove(&key);
            } else {
                drop(session);
            }
            servers.push(json!({
                "name":spec.name,
                "diagnostics":count,
                "timedOut":timed_out && count == 0,
            }));
        }
        if !received {
            return None;
        }
        let errors = items
            .iter()
            .filter(|item| item["severity"] == "error")
            .count();
        let warnings = items
            .iter()
            .filter(|item| item["severity"] == "warning")
            .count();
        Some(json!({
            "count": items.len(),
            "errors": errors,
            "warnings": warnings,
            "items": items,
            "servers": servers,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn configuration_and_command_resolution() {
        assert!(!enabled(&json!({})));
        assert!(enabled(&json!({"lspEnabled":true})));
        assert!(enabled(
            &json!({"lspServers":[{"extensions":[".rs"],"command":"rust-analyzer"}]})
        ));
        assert!(!enabled(
            &json!({"lspEnabled":false,"lspServers":[{"extensions":[".rs"],"command":"rust-analyzer"}]})
        ));
        let specs = server_specs(&json!({"lspServers":[
            {"name":"custom","extensions":[".RS"],"command":"rust-analyzer","args":["--stdio"]},
            {"extensions":[],"command":"ignored"},
            {"extensions":[".x"],"command":""}
        ]}));
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].name, "custom");
        assert_eq!(specs[0].extensions, [".rs"]);
        assert!(file_uri(Path::new("/tmp/a b.rs")).contains("a%20b.rs"));
        assert_eq!(
            file_uri(Path::new(r"\\?\C:\work\a b.ts")),
            "file:///C:/work/a%20b.ts"
        );
        assert_eq!(
            file_uri(Path::new(r"\\?\UNC\server\share\a.ts")),
            "file://server/share/a.ts"
        );
        assert!(find_command("").is_none());
        assert!(find_command("../node").is_none());
    }

    #[tokio::test]
    async fn fake_lsp_publishes_and_updates_diagnostics() {
        if find_command("node").is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("codey-lsp-{}", crate::id()));
        fs::create_dir_all(&root).unwrap();
        let script = root.join("fake-lsp.cjs");
        fs::write(
            &script,
            r#"const fs=require('fs');
let buffer=Buffer.alloc(0);
function send(obj){const s=JSON.stringify(obj);process.stdout.write(`Content-Length: ${Buffer.byteLength(s)}\r\n\r\n${s}`);}
function handle(msg){
 if(msg.method==='initialize'){send({jsonrpc:'2.0',id:msg.id,result:{capabilities:{textDocumentSync:1}}});return;}
 if(msg.method==='initialized')return;
 if(msg.method==='textDocument/didOpen'||msg.method==='textDocument/didChange'){
  const td=msg.params.textDocument; const uri=td.uri;
  const text=msg.method==='textDocument/didOpen'?td.text:msg.params.contentChanges[0].text;
  const diags=text.includes('bad')?[{range:{start:{line:0,character:0},end:{line:0,character:3}},severity:1,message:'Found bad token',source:'fake',code:'E1'}]:[];
  send({jsonrpc:'2.0',method:'textDocument/publishDiagnostics',params:{uri,diagnostics:diags}});
 }
}
process.stdin.on('data',c=>{buffer=Buffer.concat([buffer,c]);for(;;){const idx=buffer.indexOf('\r\n\r\n');if(idx<0)return;const header=buffer.slice(0,idx).toString();const m=/content-length:\s*(\d+)/i.exec(header);if(!m)return;const len=Number(m[1]);if(buffer.length<idx+4+len)return;const body=buffer.slice(idx+4,idx+4+len).toString();buffer=buffer.slice(idx+4+len);handle(JSON.parse(body));}});
"#,
        )
        .unwrap();
        let config = json!({
            "lspEnabled": true,
            "lspTimeoutMs": 3000,
            "lspServers": [{
                "name": "fake",
                "extensions": [".txt"],
                "command": "node",
                "args": [script.to_string_lossy()]
            }]
        });
        let manager = Manager::default();
        let output = manager
            .diagnose(
                &root,
                &[(PathBuf::from("sample.txt"), "bad token here".into())],
                &config,
            )
            .await
            .expect("fake LSP diagnostics");
        assert_eq!(output["errors"], 1, "{output}");
        assert_eq!(output["items"][0]["message"], "Found bad token");
        assert_eq!(output["items"][0]["line"], 1);
        assert_eq!(output["items"][0]["path"], "sample.txt");
        let clean = manager
            .diagnose(
                &root,
                &[(PathBuf::from("sample.txt"), "clean content".into())],
                &config,
            )
            .await
            .expect("clean diagnostics");
        assert_eq!(clean["count"], 0, "{clean}");
        assert_eq!(clean["errors"], 0);
        fs::remove_dir_all(&root).ok();
    }
}
