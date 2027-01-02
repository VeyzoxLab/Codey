use crate::{db::Store, *};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub struct App {
    pub db: Store,
    pub client: reqwest::Client,
    pub streaming: reqwest::Client,
    pub home: PathBuf,
    pub signin: tokio::sync::Mutex<()>,
    pub catalogs: catalog::Catalogs,
    pub approvals: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    pub inputs: Mutex<HashMap<String, oneshot::Sender<Option<Value>>>>,
    pub subagent_cancels: Mutex<HashMap<String, tokio_util::sync::CancellationToken>>,
    pub browser: browser::BrowserPool,
    pub hook: hooks::PreToolUse,
    pub jobs: jobs::JobManager,
    pub lsp: lsp::Manager,
    host: String,
    token: String,
}
type Shared = Arc<App>;
impl App {
    pub fn project_for(&self, thread: &str) -> Res<String> {
        if thread.is_empty() {
            return Ok(String::new());
        }
        if let Some(saved) = self.db.find("threads", thread)? {
            return Ok(field(&saved, "projectId").to_owned());
        }
        // The project home uses its own ID for drafts and file previews.
        Ok(if self.db.find("projects", thread)?.is_some() {
            thread.to_owned()
        } else {
            String::new()
        })
    }
    pub fn workspace_for(&self, req: &Value) -> Res<PathBuf> {
        let thread = field(req, "thread");
        let project = self.project_for(thread)?;
        let config = self.config();
        let default = field(&config, "root");
        let saved = self.db.find("threads", thread)?;
        let bound = if !project.is_empty() {
            field(&self.db.get("projects", &project)?, "root").to_owned()
        } else if let Some(saved) = &saved {
            field(saved, "root").to_owned()
        } else if thread.is_empty() {
            req["root"].as_str().unwrap_or(default).to_owned()
        } else {
            field(req, "root").to_owned()
        };
        if req["root"].as_str().is_some_and(|v| v != bound)
            || (project.is_empty() && saved.is_none() && !bound.is_empty() && bound != default)
        {
            return Err("Folder changed. Select it again.".into());
        }
        let root = PathBuf::from(bound);
        if !root.as_os_str().is_empty() && (!root.is_absolute() || !root.is_dir()) {
            return Err("Could not open this folder. Select the path again.".into());
        }
        Ok(root)
    }
    pub fn config(&self) -> Value {
        self.db
            .get("settings", "main")
            .unwrap_or(json!({"id":"main","root":"","disabled":[]}))
    }
    pub fn profile(&self, account: &Value) -> Res<PathBuf> {
        let uuid = uuid::Uuid::parse_str(field(account, "id")).map_err(err)?;
        Ok(self.home.join("codex").join(uuid.to_string()))
    }
    fn valid(&self, h: &HeaderMap) -> bool {
        h.get("host").is_some_and(|v| v == self.host.as_str())
    }
}

fn vault_context(s: &App, req: &Value) -> Res<(String, String)> {
    let raw = field(req, "thread").to_owned();
    let mut project = s.project_for(&raw)?;
    if project.is_empty() {
        let requested = field(req, "projectId").trim();
        if !requested.is_empty() {
            s.db.get("projects", requested)?;
            project = requested.to_owned();
        }
    }
    let thread = if raw.is_empty() || (raw == project && s.db.find("threads", &raw)?.is_none()) {
        String::new()
    } else {
        raw
    };
    Ok((thread, project))
}
pub async fn serve(home: PathBuf, port: u16) -> Res<String> {
    std::fs::create_dir_all(&home).map_err(err)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(err)?;
    let host = listener.local_addr().map_err(err)?.to_string();
    let url = format!("http://{host}");
    let state = Arc::new(App {
        db: Store::open_with_cloud(&home.join("codey.sqlite"), supabase::Config::load(&home))?,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Codey/", env!("CODEY_VERSION")))
            .build()
            .map_err(err)?,
        streaming: reqwest::Client::builder()
            .read_timeout(Duration::from_secs(90))
            .connect_timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Codey/", env!("CODEY_VERSION")))
            .build()
            .map_err(err)?,
        approvals: Mutex::default(),
        inputs: Mutex::default(),
        subagent_cancels: Mutex::default(),
        browser: browser::BrowserPool::default(),
        hook: hooks::PreToolUse::load(),
        jobs: jobs::JobManager::default(),
        lsp: lsp::Manager::default(),
        catalogs: catalog::Catalogs::default(),
        signin: tokio::sync::Mutex::new(()),
        home,
        host,
        token: id(),
    });
    jobs::spawn_scheduler(state.clone());
    let app = Router::new()
        .route("/api", post(api))
        .fallback(get(index))
        .layer(DefaultBodyLimit::max(24 * 1024 * 1024))
        .with_state(state);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(url)
}
async fn index(State(s): State<Shared>, h: HeaderMap, uri: Uri) -> Response {
    if !s.valid(&h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = match uri.path() {
        "/" => "/index.html",
        p => p,
    };
    let Some(bytes) = asset(path) else {
        return (
            StatusCode::NOT_FOUND,
            "Run npm run build and rebuild Codey.",
        )
            .into_response();
    };
    let (content, body) = match path.rsplit('.').next().unwrap_or("") {
        "html" => (
            "text/html; charset=utf-8",
            Body::from(String::from_utf8_lossy(bytes).replace("__CODEY_TOKEN__", &s.token)),
        ),
        "js" => ("text/javascript", Body::from(bytes)),
        "css" => ("text/css", Body::from(bytes)),
        "wasm" => ("application/wasm", Body::from(bytes)),
        "woff2" => ("font/woff2", Body::from(bytes)),
        "svg" => ("image/svg+xml", Body::from(bytes)),
        _ => ("application/octet-stream", Body::from(bytes)),
    };
    Response::builder().header("content-type",content).header("Cache-Control","no-store")
        .header("Content-Security-Policy","default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https://*.googleusercontent.com https://avatars.githubusercontent.com; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'")
        .header("X-Content-Type-Options","nosniff").header("Referrer-Policy","no-referrer").body(body).unwrap()
}
async fn api(State(s): State<Shared>, h: HeaderMap, Json(req): Json<Value>) -> Response {
    if !s.valid(&h)
        || h.get("x-codey").is_none_or(|v| v != s.token.as_str())
        || h.get("origin")
            .is_some_and(|v| v != format!("http://{}", s.host).as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if matches!(field(&req, "op"), "run" | "authorize") {
        let (tx, rx) = mpsc::unbounded_channel::<Result<String, std::convert::Infallible>>();
        tokio::spawn(async move {
            let stop = tokio_util::sync::CancellationToken::new();
            let result = if field(&req, "op") == "authorize" {
                let emit = |v: Value| {
                    let _ = tx.send(Ok(format!("{v}\n")));
                };
                let provider = field(&req["item"], "provider");
                if matches!(provider, "supabase_google" | "supabase_github") {
                    let oauth_provider = if provider == "supabase_google" {
                        "google"
                    } else {
                        "github"
                    };
                    let flow = async {
                        let _lock = s
                            .signin
                            .try_lock()
                            .map_err(|_| "Another sign-in flow is already running.")?;
                        supabase::oauth_login(&s.client, &s.db, oauth_provider, emit, stop.clone())
                            .await
                    };
                    tokio::select! {
                        biased;
                        _=tx.closed()=>{stop.cancel();return},
                        r=flow=>r.map(|cloud| { let _ = tx.send(Ok(format!("{}\n", json!({"event":"cloud","item":cloud})))); }),
                    }
                } else {
                    tokio::select! {
                        biased;
                        _=tx.closed()=>{stop.cancel();return},
                        r=auth::authorize(&s,&req,emit,stop.clone())=>r.map(|account|emit(json!({"event":"account","item":account}))),
                    }
                }
            } else {
                tokio::select! {
                    _=tx.closed()=>{stop.cancel();return},
                    r=crate::agent::run(s,req,tx.clone(),stop.clone())=>r,
                }
            };
            stop.cancel();
            if let Err(e) = result {
                let _ = tx.send(Ok(format!("{}\n", json!({"event":"error","text":e}))));
            }
            let _ = tx.send(Ok("{\"event\":\"end\"}\n".into()));
        });
        return Response::builder()
            .header("cache-control", "no-store")
            .header("Content-Type", "application/x-ndjson")
            .body(Body::from_stream(
                tokio_stream::wrappers::UnboundedReceiverStream::new(rx),
            ))
            .unwrap();
    }
    match rpc(&s, req).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error":e}))).into_response(),
    }
}
async fn rpc(s: &Shared, req: Value) -> Res<Value> {
    let kind = field(&req, "kind");
    let key = field(&req, "id");
    let data = &req["item"];
    match field(&req, "op") {
        "thread_get" => s.db.get("threads", key),
        "thread_search" => Ok(json!(s.db.search_threads(field(&req, "query"))?)),
        "load" => {
            let threads = if req["summary"] == true {
                s.db.thread_index()?
            } else {
                s.db.list("threads")?
            };
            let profile = s.db.profile()?;
            Ok(
                json!({"projects":s.db.list("projects")?, "projectTasks":s.db.list("projectTasks")?, "tasks": profile["tasks"], "threads": threads, "drafts":s.db.list("drafts")?, "accounts":s.db.list("accounts")?, "apps":s.db.list("apps")?, "settings":profile["settings"], "cloud":profile["cloud"],"cloudConfigured":s.db.cloud_config().is_ok(),"home":s.home}),
            )
        }
        "cloud_signup" => {
            supabase::signup(
                &s.client,
                &s.db,
                field(&req, "email"),
                field(&req, "password"),
                field(&req, "displayName"),
            )
            .await
        }
        "cloud_login" => {
            supabase::login(
                &s.client,
                &s.db,
                field(&req, "email"),
                field(&req, "password"),
            )
            .await
        }
        "cloud_recover" => supabase::recover(&s.client, &s.db, field(&req, "email")).await,
        "cloud_logout" => supabase::logout(&s.client, &s.db, &req).await,
        "cloud_sync" => supabase::sync(&s.client, &s.db, &req).await,
        "cloud_import" => supabase::import_local(&s.db, &req),
        "cloud_prefs" => supabase::update_prefs(&s.client, &s.db, &req).await,
        "save"
            if matches!(
                kind,
                "projects"
                    | "projectTasks"
                    | "accounts"
                    | "tasks"
                    | "threads"
                    | "apps"
                    | "settings"
                    | "drafts"
            ) =>
        {
            if kind == "settings" {
                let root = field(data, "root");
                if !root.is_empty()
                    && root != field(&s.config(), "root")
                    && (!std::path::Path::new(root).is_absolute()
                        || !std::path::Path::new(root).is_dir())
                {
                    return Err("Enter an absolute path to an existing folder".into());
                }
            }
            if kind == "accounts" {
                let _lock = s
                    .signin
                    .try_lock()
                    .map_err(|_| "Sign-in is in progress. Wait or cancel.")?;
                let p = field(data, "provider");
                agent::validate_model(p, field(data, "model"))?;
                catalog::validate_preferences(data)?;
                if !field(data, "id").is_empty()
                    && let Ok(previous) = s.db.get(kind, field(data, "id"))
                {
                    if field(&previous, "provider") != p {
                        return Err("Create a new account when changing providers.".into());
                    }
                    auth::validate_account_edit(&previous, data)?;
                    if !field(data, "key").is_empty()
                        || field(&previous, "base") != field(data, "base")
                    {
                        s.catalogs.forget(field(data, "id"));
                    }
                    if field(&previous, "auth") == "oauth"
                        && (field(data, "auth") != "oauth"
                            || !field(data, "key").is_empty()
                            || !field(data, "base").is_empty())
                    {
                        return Err("OAuth accounts only use the official host.".into());
                    }
                } else if matches!(p, "google" | "codex") || field(data, "auth") == "oauth" {
                    return Err("Sign in before adding an OAuth profile.".into());
                }
                if !matches!(
                    p,
                    "codex" | "compatible" | "ollama" | "lmstudio" | "vllm" | "openwebui"
                ) && (providers::default_base(p).is_none()
                    || field(data, "key").is_empty()
                        && s.db
                            .key(kind, field(data, "id"))
                            .unwrap_or_default()
                            .is_empty())
                {
                    return Err("A valid API key is required".into());
                }
                return s.db.save(kind, data.clone());
            }
            if matches!(kind, "settings" | "tasks")
                && let Some(scope) = req["scope"].as_str()
            {
                return s.db.save_in(scope, kind, data.clone());
            }
            s.db.save(kind, data.clone())
        }
        "delete"
            if matches!(
                kind,
                "projects" | "projectTasks" | "accounts" | "tasks" | "threads" | "apps" | "drafts"
            ) =>
        {
            if kind == "threads" {
                s.db.delete("drafts", key)?;
            }
            if kind == "accounts" {
                let _lock = s
                    .signin
                    .try_lock()
                    .map_err(|_| "Sign-in is in progress. Wait or cancel.")?;
                let account = s.db.get(kind, key)?;
                if field(&account, "provider") == "codex" {
                    codex::logout(&s.profile(&account)?).await?;
                }
                s.catalogs.forget(key);
                return s.db.delete(kind, key);
            }
            if kind == "tasks"
                && let Some(scope) = req["scope"].as_str()
            {
                return s.db.delete_in(scope, kind, key);
            }
            s.db.delete(kind, key)
        }
        "models" => {
            let mut secret = field(data, "key").to_owned();
            let saved = if secret.is_empty() && !field(data, "id").is_empty() {
                let prev = s.db.get("accounts", field(data, "id"))?;
                if field(&prev, "provider") != field(data, "provider")
                    || field(&prev, "base") != field(data, "base")
                {
                    return Err("Re-enter the API key for the new address".into());
                }
                if field(&prev, "provider") != "codex" {
                    secret = auth::credential(s, &prev).await?;
                }
                Some(prev)
            } else {
                None
            };
            let models = if field(data, "provider") == "codex" {
                let account = saved.as_ref().ok_or("Sign in to ChatGPT first.")?;
                codex::list_models(&s.profile(account)?).await?
            } else {
                providers::list_models(
                    &s.client,
                    field(data, "provider"),
                    field(data, "base"),
                    &secret,
                )
                .await?
            };
            if let Some(previous) = saved
                && let Ok(current) = s.db.get("accounts", field(&previous, "id"))
                && previous["updated"] == current["updated"]
            {
                s.catalogs.remember(&previous, &models);
            }
            if req["detailed"] == true {
                Ok(json!(models))
            } else {
                Ok(Value::Array(
                    models.into_iter().map(|m| Value::String(m.id)).collect(),
                ))
            }
        }
        "workspace" => {
            let name = field(&req, "tool");
            if !matches!(
                name,
                "read_file" | "list_files" | "search_files" | "git_status" | "git_diff"
            ) {
                return Err("Only file and Git views are supported".into());
            }
            let root = s.workspace_for(&req)?;
            if root.as_os_str().is_empty() {
                return Err("Select a workspace folder first.".into());
            }
            workspace::call(&root, name, req["args"].clone()).await
        }
        "changes" | "change" | "undo" => {
            let root = s.workspace_for(&req)?;
            let home = s.home.clone();
            let action = field(&req, "op").to_owned();
            let key = key.to_owned();
            tokio::task::spawn_blocking(move || match action.as_str() {
                "changes" => changes::list(&home, &root),
                "change" => changes::detail(&home, &root, &key),
                _ => changes::undo(&home, &root, &key),
            })
            .await
            .map_err(err)?
        }
        "codex_info" => Ok(codex::info().await),
        "open_link" => auth::external(field(&req, "url")),
        "logout" | "login_status" => {
            let _lock = s
                .signin
                .try_lock()
                .map_err(|_| "Another sign-in flow is already running.")?;
            let a = s.db.get("accounts", key)?;
            if field(&a, "provider") != "codex" {
                return Err("Select a ChatGPT account".into());
            }
            if field(&req, "op") == "login_status" {
                return Ok(json!(codex::status(&s.profile(&a)?).await?));
            }
            codex::logout(&s.profile(&a)?).await?;
            s.catalogs.forget(key);
            Ok(json!(true))
        }
        "connect" => {
            let mut item = data.clone();
            let item_id = field(&item, "id").to_owned();
            let mut secret = field(&item, "key").trim().to_owned();
            if secret.is_empty() && !item_id.is_empty() {
                secret = s.db.key("apps", &item_id).unwrap_or_default();
                if !secret.is_empty() {
                    let old = s.db.get("apps", &item_id)?;
                    if ["base", "provider", "url", "type"]
                        .iter()
                        .any(|k| field(&old, k) != field(&item, k))
                    {
                        return Err("Re-enter the API key when changing the service URL".into());
                    }
                }
            }
            if matches!(field(&item, "type"), "mcp" | "stdio") {
                let mut bearer = secret.clone();
                if field(&item, "type") == "mcp" && field(&item, "auth") == "oauth" {
                    if secret.is_empty() {
                        let login = mcp::oauth_login(&s.client, &item).await?;
                        item["oauth"] = login.meta;
                        item["key"] = json!(login.secret.to_string());
                        bearer = login.bearer;
                    } else {
                        let (fresh, updated) =
                            mcp::fresh_credential(&s.client, &item, &secret).await?;
                        bearer = fresh;
                        if let Some(updated) = updated {
                            if !item_id.is_empty() && s.db.find("apps", &item_id)?.is_some() {
                                s.db.update_key("apps", &item_id, &updated)?;
                            }
                            item["key"] = json!(updated);
                        }
                    }
                }
                let found = mcp::discover(&s.client, &item, &bearer).await?;
                item["tools"] = found["tools"].clone();
                item["resources"] = found["resources"].clone();
                item["prompts"] = found["prompts"].clone();
            } else {
                apps::issues(&s.client, &item, &secret).await?;
            }
            s.db.save("apps", item)
        }
        "refresh_app" => {
            let id = if !key.is_empty() {
                key.to_owned()
            } else {
                field(data, "id").to_owned()
            };
            let mut item = s.db.get("apps", &id)?;
            if !matches!(field(&item, "type"), "mcp" | "stdio") {
                return Err("Refresh is only supported for MCP connections.".into());
            }
            let secret = s.db.key("apps", &id).unwrap_or_default();
            let (bearer, updated) = mcp::fresh_credential(&s.client, &item, &secret).await?;
            if let Some(new_secret) = updated {
                s.db.update_key("apps", &id, &new_secret)?;
            }
            let found = mcp::discover(&s.client, &item, &bearer).await?;
            item["tools"] = found["tools"].clone();
            item["resources"] = found["resources"].clone();
            item["prompts"] = found["prompts"].clone();
            s.db.save("apps", item)
        }
        "issues" => {
            let app = s.db.get("apps", key)?;
            apps::issues(&s.client, &app, &s.db.key("apps", key)?).await
        }
        "input_response" => {
            let value = &req["value"];
            if req["cancel"] == true {
                if let Some(channel) = s.inputs.lock().unwrap().remove(key) {
                    let _ = channel.send(None);
                }
                return Ok(json!({"cancelled":true}));
            }
            if !value.is_object() || value.to_string().len() > 256 * 1024 {
                return Err("MCP input answers must be a bounded object.".into());
            }
            let channel = s
                .inputs
                .lock()
                .unwrap()
                .remove(key)
                .ok_or("Request expired")?;
            channel
                .send(Some(value.clone()))
                .map_err(|_| "Session ended")?;
            Ok(json!(true))
        }
        "allow_rule" => {
            let tool = field(&req, "tool").trim();
            let pattern = field(&req, "match").trim();
            if !harness::valid_rule(tool, pattern) {
                return Err("Choose an eligible local tool and a bounded match pattern.".into());
            }
            let mut config = s.config();
            let mut rules = config["approvalRules"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if !rules
                .iter()
                .any(|rule| field(rule, "tool") == tool && field(rule, "match") == pattern)
            {
                if rules.len() >= 100 {
                    return Err("Too many saved approval rules. Remove one first.".into());
                }
                rules.push(json!({"tool":tool,"match":pattern}));
            }
            config["approvalRules"] = json!(rules);
            s.db.save("settings", config)
        }
        "remove_rule" => {
            let tool = field(&req, "tool").trim();
            let pattern = field(&req, "match").trim();
            let mut config = s.config();
            let rules: Vec<Value> = config["approvalRules"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|rule| !(field(rule, "tool") == tool && field(rule, "match") == pattern))
                .collect();
            config["approvalRules"] = json!(rules);
            s.db.save("settings", config)
        }
        "approve" => {
            let channel = s
                .approvals
                .lock()
                .unwrap()
                .remove(key)
                .ok_or("Request expired")?;
            channel
                .send(req["allow"] == true)
                .map_err(|_| "Session ended")?;
            Ok(json!(true))
        }
        "folder" => {
            #[cfg(windows)]
            {
                let result=tokio::process::Command::new("powershell.exe").creation_flags(0x08000000)
                    .args(["-NoProfile","-STA","-Command","[Console]::OutputEncoding=[Text.Encoding]::UTF8; $f=(New-Object -ComObject Shell.Application).BrowseForFolder(0,'Codey',0x51,0);if($f){$f.Self.Path}"]).output().await.map_err(err)?;
                Ok(json!(String::from_utf8_lossy(&result.stdout).trim()))
            }
            #[cfg(not(windows))]
            Err("Enter the path manually".into())
        }
        "usage_stats" => {
            let now = chrono::Utc::now().timestamp_millis();
            let since = match field(&req, "range") {
                "day" => now - 24 * 3600 * 1000,
                "week" => now - 7 * 24 * 3600 * 1000,
                "month" => now - 30 * 24 * 3600 * 1000,
                _ => 0,
            };
            let mut stats = s.db.query_usage(since)?;
            stats["rpmRecent"] = json!(s.db.recent_rpm(60_000).unwrap_or(0));
            Ok(stats)
        }
        "usage_clear" => {
            s.db.clear_usage()?;
            Ok(json!(true))
        }
        "workspace_env" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            tokio::task::spawn_blocking(move || harness::gather_environment(&root))
                .await
                .map_err(err)
        }
        "graph_overview" => {
            let root = s.workspace_for(&req)?;
            if root.as_os_str().is_empty() {
                return Err("Select a workspace folder first.".into());
            }
            let home = s.home.clone();
            tokio::task::spawn_blocking(move || {
                let g = graph::ensure_index(&home, &root, false)?;
                Ok::<_, String>(graph::overview(&g))
            })
            .await
            .map_err(err)?
        }
        "graph_query" => {
            let root = s.workspace_for(&req)?;
            if root.as_os_str().is_empty() {
                return Err("Select a workspace folder first.".into());
            }
            let home = s.home.clone();
            let q = field(&req, "query").to_owned();
            let mode = field(&req, "mode").to_owned();
            let max_nodes = req["maxNodes"].as_u64().unwrap_or(16) as usize;
            let budget = req["tokenBudget"].as_u64().unwrap_or(1500) as usize;
            let res = tokio::task::spawn_blocking(move || {
                let g = graph::ensure_index(&home, &root, false)?;
                Ok::<_, String>(graph::query(&g, &q, &mode, max_nodes, budget))
            })
            .await
            .map_err(err)??;
            let saved = res["estimated_tokens_saved"].as_u64().unwrap_or(0);
            if saved > 0 {
                let _ = s.db.log_usage(&json!({"tokens_saved": saved, "ok": true}));
            }
            Ok(res)
        }
        "graph_path" => {
            let root = s.workspace_for(&req)?;
            let home = s.home.clone();
            let from = field(&req, "from").to_owned();
            let to = field(&req, "to").to_owned();
            tokio::task::spawn_blocking(move || {
                let g = graph::ensure_index(&home, &root, false)?;
                Ok::<_, String>(graph::shortest_path(&g, &from, &to))
            })
            .await
            .map_err(err)?
        }
        "graph_explain" => {
            let root = s.workspace_for(&req)?;
            let home = s.home.clone();
            let node = field(&req, "node").to_owned();
            tokio::task::spawn_blocking(move || {
                let g = graph::ensure_index(&home, &root, false)?;
                Ok::<_, String>(graph::explain(&g, &node))
            })
            .await
            .map_err(err)?
        }
        "graph_rebuild" => {
            let root = s.workspace_for(&req)?;
            if root.as_os_str().is_empty() {
                return Err("Select a workspace folder first.".into());
            }
            let home = s.home.clone();
            let export = req["export"] == true;
            tokio::task::spawn_blocking(move || {
                let g = graph::ensure_index(&home, &root, true)?;
                let mut out = graph::overview(&g);
                if export {
                    out["exported"] = graph::export_graphify_out(&root, &g)?;
                }
                Ok::<_, String>(out)
            })
            .await
            .map_err(err)?
        }
        "memory_list" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            Ok(json!(memory::search_memories(&s.db, &root, &req)?))
        }
        "memory_save" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            memory::save_memory(&s.db, &root, data)
        }
        "memory_delete" => memory::delete_memory(&s.db, &req),
        "scratchpad_read" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            memory::read_scratchpad(&s.db, field(&req, "scope"), field(&req, "thread"), &root)
        }
        "scratchpad_write" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            memory::write_scratchpad(
                &s.db,
                field(&req, "scope"),
                field(&req, "thread"),
                &root,
                field(&req, "content"),
                field(&req, "mode"),
            )
        }
        "rules_read" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            let config = s.config();
            let path = field(&req, "path").trim();
            let (content, sources) = if path.is_empty() {
                memory::load_rules(&s.home, &root, &config)
            } else {
                memory::load_rules_for_path(&s.home, &root, &config, path)
            };
            let global_path = s.home.join("rules.md");
            let global = std::fs::read_to_string(&global_path).unwrap_or_default();
            let workspace_rule = if root.is_dir() {
                workspace::workspace(&root)
                    .ok()
                    .and_then(|c| {
                        workspace::relative("AGENTS.md")
                            .ok()
                            .and_then(|r| workspace::snapshot(&c, &r).ok().flatten())
                    })
                    .unwrap_or_default()
            } else {
                String::new()
            };
            Ok(json!({
                "sources": sources,
                "combined": content,
                "global": global,
                "workspace": workspace_rule,
            }))
        }
        "rules_save" => {
            let root = s.workspace_for(&req).unwrap_or_default();
            memory::save_workspace_rule(
                &s.home,
                &root,
                field(&req, "scope"),
                field(&req, "name"),
                field(&req, "content"),
            )
        }
        "artifacts_list" => {
            let limit = req["limit"].as_u64().unwrap_or(40) as usize;
            Ok(json!(artifacts::list(
                &s.db,
                req["thread"].as_str(),
                limit
            )?))
        }
        "artifact_read" => {
            let meta = s.db.get("artifacts", key)?;
            if field(&meta, "mime").starts_with("image/") {
                let (mime, data_url, _) = artifacts::read_image_data_url(&s.db, &s.home, key)?;
                Ok(json!({
                    "id": meta["id"],
                    "title": meta["title"],
                    "kind": meta["kind"],
                    "mime": mime,
                    "bytes": meta["bytes"],
                    "is_image": true,
                    "data_url": data_url,
                }))
            } else {
                let start = req["start_line"].as_u64().unwrap_or(1) as usize;
                let max = req["max_lines"].as_u64().unwrap_or(400) as usize;
                artifacts::read_text(&s.db, &s.home, key, start, max)
            }
        }
        "subagent_list" => {
            let thread_filter = field(&req, "thread");
            let mut rows = s.db.list("subagent_runs")?;
            if !thread_filter.is_empty() {
                rows.retain(|r| field(r, "threadId") == thread_filter);
            }
            for r in &mut rows {
                if let Some(obj) = r.as_object_mut() {
                    obj.remove("history");
                }
            }
            rows.truncate(50);
            Ok(json!(rows))
        }
        "subagent_transcript" => {
            let mut run = s.db.get("subagent_runs", key)?;
            if let Some(obj) = run.as_object_mut() {
                obj.remove("history");
            }
            Ok(run)
        }
        "cancel_subagent" => {
            if let Some(tok) = s.subagent_cancels.lock().unwrap().get(key) {
                tok.cancel();
                Ok(json!({"id": key, "cancelled": true}))
            } else {
                Ok(json!({"id": key, "cancelled": false}))
            }
        }
        "subagent_rollback" => {
            let root = s.workspace_for(&req)?;
            let run = s.db.get("subagent_runs", key)?;
            let thread = field(&req, "thread");
            if thread.is_empty()
                || field(&run, "threadId") != thread
                || field(&run, "projectId") != s.project_for(thread)?
                || std::path::Path::new(field(&run, "root")) != root
            {
                return Err(
                    "Undo this subagent's edits from its original conversation and workspace."
                        .into(),
                );
            }
            if s.subagent_cancels.lock().unwrap().contains_key(key) {
                return Err("Wait for the subagent to stop before undoing its edits.".into());
            }
            let home = s.home.clone();
            let sub_id = key.to_owned();
            tokio::task::spawn_blocking(move || changes::rollback_subagent(&home, &root, &sub_id))
                .await
                .map_err(err)?
        }
        "skills" => {
            let root = s.workspace_for(&req).unwrap_or_else(|_| {
                let configured = field(&s.config(), "root").to_owned();
                let path = PathBuf::from(&configured);
                if !configured.is_empty() && path.is_absolute() && path.is_dir() {
                    path
                } else {
                    PathBuf::new()
                }
            });
            Ok(json!(crate::skills::catalog_for(&root)))
        }
        "browser_action" => {
            let thread = field(&req, "thread");
            let action = field(&req, "action");
            let scope = s.db.scope()?;
            if req["scope"].as_str().is_some_and(|id| id != scope) {
                return Err("Account changed. Reopen the browser.".into());
            }
            let session = if action == "frame" {
                let Some(session) = s.browser.existing(&scope, thread)? else {
                    return Ok(json!({"closed":true}));
                };
                session
            } else {
                s.browser.session(&scope, thread)?
            };
            let mut browser = session.lock().await;
            let mut res = match action {
                "frame" => return browser.frame().await,
                "elements" => return browser.elements().await,
                "control" => {
                    browser.manual = req["manual"] == true;
                    return Ok(json!({"manual":browser.manual}));
                }
                "input" => return browser.input(&req).await,
                "open" => {
                    let allow_local =
                        req["allow_local"] == true || web::is_local_url(field(&req, "url"));
                    browser
                        .open(
                            &s.client,
                            &s.db,
                            &s.home,
                            thread,
                            "",
                            field(&req, "url"),
                            allow_local,
                        )
                        .await?
                }
                "snapshot" => browser.snapshot(&s.db, &s.home, thread, "").await?,
                "click" => {
                    browser
                        .click(
                            &s.client,
                            &s.db,
                            &s.home,
                            thread,
                            "",
                            field(&req, "target"),
                            req["x"].as_f64(),
                            req["y"].as_f64(),
                        )
                        .await?
                }
                "type" => {
                    browser
                        .type_text(
                            &s.db,
                            &s.home,
                            thread,
                            "",
                            field(&req, "target"),
                            field(&req, "text"),
                            req["clear"] == true,
                            req["submit"] == true,
                        )
                        .await?
                }
                "scroll" => {
                    browser
                        .scroll(
                            &s.db,
                            &s.home,
                            thread,
                            "",
                            field(&req, "direction"),
                            req["amount"].as_i64().unwrap_or(600),
                        )
                        .await?
                }
                "back" => browser.back(&s.client, &s.db, &s.home, thread, "").await?,
                "reload" => {
                    browser
                        .reload(&s.client, &s.db, &s.home, thread, "")
                        .await?
                }
                "screenshot" => {
                    browser
                        .screenshot(&s.db, &s.home, thread, "", req["full_page"] == true)
                        .await?
                }
                "close" => {
                    browser.manual = false;
                    browser.close().await?
                }
                _ => return Err("Invalid browser action.".into()),
            };
            if let Some(art_id) = res["screenshot_artifact_id"].as_str().map(str::to_owned)
                && let Ok((_, data_url, _)) =
                    artifacts::read_image_data_url(&s.db, &s.home, &art_id)
            {
                res["screenshotDataUrl"] = json!(data_url);
            }
            Ok(res)
        }
        "jobs_list" => Ok(json!(s.jobs.list())),
        "vault_list" => {
            let (thread, project) = vault_context(s, &req)?;
            Ok(json!({"entries": vault::metadata(&s.db, &thread, &project)?}))
        }
        "vault_save" => {
            let (thread, project) = vault_context(s, &req)?;
            let name = field(data, "name").trim().to_owned();
            if !vault::valid_name(&name) {
                return Err("Use an environment variable name (letters, digits, underscore; max 64; not a reserved sandbox variable).".into());
            }
            let scope = field(data, "scope");
            let owner = match scope {
                "thread" if !thread.is_empty() => thread.as_str(),
                "project" if !project.is_empty() => project.as_str(),
                _ => return Err("Choose this chat or a project for the vault entry.".into()),
            };
            let value = data["value"].as_str().unwrap_or("");
            if !value.is_empty() {
                vault::validate_value(value)?;
            }
            let note = data
                .get("note")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if note.chars().count() > 200 {
                return Err("Vault note is limited to 200 characters.".into());
            }
            let existing = s.db.list("vault")?.into_iter().find(|row| {
                field(row, "scope") == scope
                    && field(row, "name").eq_ignore_ascii_case(&name)
                    && match scope {
                        "thread" => field(row, "threadId") == owner,
                        _ => field(row, "projectId") == owner,
                    }
            });
            if existing.is_none() && value.is_empty() {
                return Err("Enter a secret value to store.".into());
            }
            let item_id = existing
                .as_ref()
                .map(|row| field(row, "id").to_owned())
                .unwrap_or_else(id);
            let kept_note = existing
                .as_ref()
                .map(|row| field(row, "note").to_owned())
                .unwrap_or_default();
            let mut item = json!({
                "id": item_id,
                "name": name,
                "scope": scope,
                "threadId": if scope == "thread" { owner.to_owned() } else { String::new() },
                "projectId": if scope == "project" { owner.to_owned() } else { String::new() },
                "note": if data.get("note").is_none() { kept_note } else { note.to_owned() },
            });
            if !value.is_empty() {
                item["key"] = json!(value);
            }
            let saved = s.db.save("vault", item)?;
            Ok(json!({
                "id": field(&saved, "id"),
                "name": field(&saved, "name"),
                "scope": field(&saved, "scope"),
                "note": field(&saved, "note"),
                "updated": saved["updated"],
            }))
        }
        "vault_delete" => {
            let (thread, project) = vault_context(s, &req)?;
            let target = s.db.get("vault", key)?;
            let visible = match field(&target, "scope") {
                "thread" => !thread.is_empty() && field(&target, "threadId") == thread,
                "project" => !project.is_empty() && field(&target, "projectId") == project,
                _ => false,
            };
            if !visible {
                return Err("Vault entry not found for this conversation.".into());
            }
            s.db.delete("vault", key)?;
            Ok(json!(true))
        }
        "job_read" => s
            .jobs
            .read(key, req["tail_lines"].as_u64().unwrap_or(120) as usize),
        "job_stop" => s.jobs.stop(key),
        "schedules_list" => Ok(json!(s.db.list("schedules")?)),
        "schedule_save" => {
            if !field(data, "id").is_empty() {
                let mut saved = s.db.get("schedules", field(data, "id"))?;
                saved["enabled"] = json!(data["enabled"] == true);
                return s.db.save("schedules", saved);
            }
            let root = s.workspace_for(&req).unwrap_or_default();
            jobs::create_schedule(s, &root, &s.project_for(field(&req, "thread"))?, data)
        }
        "schedule_delete" => s.db.delete("schedules", key),
        "schedule_run_now" => jobs::run_schedule_now(s, key),
        _ => Err("Invalid request".into()),
    }
}
