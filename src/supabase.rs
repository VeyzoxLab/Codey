//! Optional Supabase Auth (Email/Password + Google/GitHub PKCE) and
//! profile / settings / task sync. All credentials live in Windows DPAPI.
//! Local SQLite remains the source of truth and works 100% offline.

use crate::{
    Res,
    db::{Profile, Store},
    field,
};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::oneshot, time::timeout};
use tokio_util::sync::CancellationToken;

const SESSION_ID: &str = "session";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const CANCELLED: &str = "Sign-in cancelled.";
const LOCAL_ERROR: &str = "Could not open the local sign-in port. Please try again.";
const LAUNCH_ERROR: &str =
    "Could not open the default browser. Check your browser settings and try again.";
const NETWORK_ERROR: &str =
    "Could not connect to Supabase server. Check your network and try again.";

/// Only personalized, non-secret preferences are synced across devices.
/// Never sync `root`, `recentRoots`, `active`, or any provider keys/accounts.
pub const SYNC_SETTINGS_KEYS: &[&str] = &[
    "name",
    "instructions",
    "uiLanguage",
    "responseLanguage",
    "tone",
    "sendKey",
    "fontScale",
    "chatWidth",
    "theme",
    "thinking",
    "expandToolLogs",
    "autoPanel",
    "notifyOnComplete",
];

#[derive(Clone)]
pub struct Config {
    url: String,
    key: String,
}

impl Config {
    // Resolve one complete pair at startup. A partial override must never
    // send a key, password, or session to a project from a different source.
    pub fn load(home: &std::path::Path) -> Option<Self> {
        let url = std::env::var_os("CODEY_SUPABASE_URL");
        let key = std::env::var_os("CODEY_SUPABASE_KEY");
        if url.is_some() || key.is_some() {
            return Self::parse(url?.to_str()?, key?.to_str()?);
        }
        // Do not load .env from the workspace or process working directory.
        match std::fs::read_to_string(home.join(".env")) {
            Ok(text) => Self::from_file(&text),
            #[cfg(feature = "official")]
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::parse(
                env!("CODEY_BUILD_SUPABASE_URL"),
                env!("CODEY_BUILD_SUPABASE_KEY"),
            ),
            Err(_) => None,
        }
    }

    fn from_file(text: &str) -> Option<Self> {
        let mut url = None;
        let mut key = None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line.split_once('=')?;
            let slot = match name.trim() {
                "CODEY_SUPABASE_URL" => &mut url,
                "CODEY_SUPABASE_KEY" => &mut key,
                _ => continue,
            };
            let value = value.trim();
            let value = match value.chars().next()? {
                q @ ('"' | '\'') => value.strip_prefix(q)?.strip_suffix(q)?,
                _ => value,
            };
            if slot.replace(value).is_some() {
                return None;
            }
        }
        Self::parse(url?, key?)
    }

    fn parse(url: &str, key: &str) -> Option<Self> {
        let url = url.trim().trim_end_matches('/');
        let parsed = Url::parse(url).ok()?;
        let local = matches!(parsed.host_str()?, "127.0.0.1" | "localhost" | "[::1]");
        let key = key.trim();
        let suffix = key.strip_prefix("sb_publishable_")?;
        if suffix.is_empty()
            || !suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || !(parsed.scheme() == "https" || (local && parsed.scheme() == "http"))
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || parsed.path() != "/"
            || url.contains(['\\', '\r', '\n', '\t'])
        {
            return None;
        }
        Some(Self {
            url: url.to_owned(),
            key: key.to_owned(),
        })
    }

    pub fn project_id(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(&self.url))
    }
}

fn now_sec() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn random_token() -> Res<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not create a secure sign-in session.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|b| b.is_ascii_graphic())
}

fn auth_error(status: u16, body: &Value, context: &str) -> String {
    let raw = [
        field(body, "msg"),
        field(body, "message"),
        field(body, "error_description"),
        field(body, "error"),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("");
    let lower = raw.to_ascii_lowercase();
    if lower.contains("provider is not enabled") || lower.contains("unsupported provider") {
        return format!(
            "Provider {context} is not enabled on Supabase. Go to Authentication → Providers to enable it and add Redirect URL http://127.0.0.1:*/callback/**"
        );
    }
    if lower.contains("invalid login credentials") {
        return "Incorrect email or password.".into();
    }
    if lower.contains("email not confirmed") {
        return "Email is not confirmed yet. Open your inbox and click the confirmation link."
            .into();
    }
    if lower.contains("user already registered") || lower.contains("already been registered") {
        return "This email is already registered. Switch to Sign in.".into();
    }
    if lower.contains("password should be at least") {
        return "Password must be at least 6 characters.".into();
    }
    if lower.contains("rate limit") || status == 429 {
        return "Too many authentication requests. Please try again in a few minutes.".into();
    }
    if status == 401 || status == 403 {
        return "Sign-in session is invalid or expired. Please sign in again.".into();
    }
    format!("Supabase request failed (HTTP {status}). Please try again.")
}

async fn read_json(res: reqwest::Response) -> Res<(u16, Value)> {
    let status = res.status().as_u16();
    let mut res = res;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| NETWORK_ERROR)? {
        if bytes.len().saturating_add(chunk.len()) > 4 * 1024 * 1024 {
            return Err("Supabase response exceeded the 4 MiB limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Ok((status, Value::Null));
    }
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, v))
}

fn save_profile(p: &Profile<'_>, session: Value) -> Res<Value> {
    let saved = p.save("cloud", session, None)?;
    p.for_session(saved.clone()).save(
        "cloud_prefs",
        json!({
            "id":saved["userId"],
            "syncSettings":saved["syncSettings"],
            "syncTasks":saved["syncTasks"],
            "lastSync":saved["lastSync"],
            "displayName":saved["displayName"],
        }),
        None,
    )?;
    Ok(saved)
}

fn credentials(payload: &Value) -> Res<String> {
    let access = field(payload, "access_token");
    let refresh = field(payload, "refresh_token");
    if access.is_empty() || refresh.is_empty() {
        return Err("Missing authentication details.".into());
    }
    let expires = payload["expires_at"].as_i64().unwrap_or_else(|| {
        now_sec().saturating_add(payload["expires_in"].as_i64().unwrap_or(3600))
    });
    Ok(json!({"accessToken":access,"refreshToken":refresh,"expiresAt":expires}).to_string())
}

fn persist_session(
    db: &Store,
    token_payload: &Value,
    fallback_provider: &str,
    fallback_name: &str,
) -> Res<Value> {
    let secret = credentials(token_payload)?;
    let user = &token_payload["user"];
    let uid = uuid::Uuid::parse_str(field(user, "id"))
        .map_err(|_| "Missing Supabase user ID.")?
        .to_string();
    let meta = &user["user_metadata"];
    let provider = field(&user["app_metadata"], "provider");
    let mut session = json!({
        "id":SESSION_ID,
        "project":db.cloud_config()?.project_id(),
        "scope":crate::id(),
        "revision":crate::id(),
        "userId":uid,
        "email":field(user,"email"),
        "avatarUrl":field(meta,"avatar_url"),
        "provider":if provider.is_empty(){fallback_provider}else{provider},
    });
    // A second completion from a stale login may not replace an active profile.
    db.with_scope(Some(""), |p| {
        let prefs = p
            .for_session(session.clone())
            .find("cloud_prefs", &uid)?
            .unwrap_or_default();
        // Keep an explicitly cleared name empty on the next login.
        session["displayName"] = json!(prefs["displayName"].as_str().unwrap_or_else(|| {
            [fallback_name, field(meta, "full_name"), field(meta, "name")]
                .into_iter()
                .map(str::trim)
                .find(|s| !s.is_empty())
                .unwrap_or("")
        }));
        session["syncSettings"] = json!(prefs["syncSettings"] == true);
        session["syncTasks"] = json!(prefs["syncTasks"] == true);
        session["lastSync"] = json!(prefs["lastSync"].as_i64().unwrap_or_default());
        session["key"] = json!(secret);
        save_profile(p, session)
    })
}

pub async fn signup(
    client: &Client,
    db: &Store,
    email: &str,
    password: &str,
    display_name: &str,
) -> Res<Value> {
    let email = email.trim();
    let display_name = display_name.trim();
    if !email.contains('@') || email.len() > 254 {
        return Err("Enter a valid email address.".into());
    }
    if password.len() < 6 || password.len() > 256 {
        return Err("Password must be at least 6 characters.".into());
    }
    let cfg = db.cloud_config()?;
    let res = client
        .post(format!("{}/auth/v1/signup", cfg.url))
        .header("apikey", &cfg.key)
        .timeout(Duration::from_secs(20))
        .json(&json!({
            "email": email,
            "password": password,
            "data": { "full_name": display_name }
        }))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    let (status, body) = read_json(res).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body, "email"));
    }
    if field(&body, "access_token").is_empty() || field(&body, "refresh_token").is_empty() {
        return Ok(json!({
            "session": Value::Null,
            "needsConfirmation": true,
            "email": email,
        }));
    }
    let session = persist_session(db, &body, "email", display_name)?;
    Ok(json!({
        "session": session,
        "needsConfirmation": false,
    }))
}

pub async fn login(client: &Client, db: &Store, email: &str, password: &str) -> Res<Value> {
    let email = email.trim();
    if !email.contains('@') || password.is_empty() {
        return Err("Enter both email and password.".into());
    }
    let cfg = db.cloud_config()?;
    let res = client
        .post(format!("{}/auth/v1/token?grant_type=password", cfg.url))
        .header("apikey", &cfg.key)
        .timeout(Duration::from_secs(20))
        .json(&json!({ "email": email, "password": password }))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    let (status, body) = read_json(res).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body, "email"));
    }
    persist_session(db, &body, "email", "")
}

pub async fn recover(client: &Client, db: &Store, email: &str) -> Res<Value> {
    let email = email.trim();
    if !email.contains('@') || email.len() > 254 {
        return Err("Enter a valid email address.".into());
    }
    let cfg = db.cloud_config()?;
    let res = client
        .post(format!("{}/auth/v1/recover", cfg.url))
        .header("apikey", &cfg.key)
        .timeout(Duration::from_secs(20))
        .json(&json!({ "email": email }))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    let (status, body) = read_json(res).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body, "email"));
    }
    Ok(json!(true))
}

async fn refresh_if_needed(
    client: &Client,
    db: &Store,
    cfg: &Config,
    session: &Value,
) -> Res<String> {
    let raw = db.with_cloud(session, |p| p.key("cloud", SESSION_ID))?;
    let tokens: Value = serde_json::from_str(&raw).map_err(|_| "Please sign in again.")?;
    let access = field(&tokens, "accessToken");
    if !access.is_empty() && tokens["expiresAt"].as_i64().unwrap_or(0) > now_sec() + 60 {
        return Ok(access.to_owned());
    }
    let refresh = field(&tokens, "refreshToken");
    if refresh.is_empty() {
        return Err("Sign-in session expired.".into());
    }
    let res = client
        .post(format!(
            "{}/auth/v1/token?grant_type=refresh_token",
            cfg.url
        ))
        .header("apikey", &cfg.key)
        .timeout(Duration::from_secs(20))
        .json(&json!({"refresh_token":refresh}))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    let body = checked_json(res).await?;
    if body["user"].is_object() && body["user"]["id"] != session["userId"] {
        return Err("Sign-in session changed.".into());
    }
    // Refresh tokens can rotate. Persist only the credentials, preserving
    // concurrent changes to consent. Never resurrect a logged-out session.
    let secret = credentials(&body)?;
    db.with_scope(session["scope"].as_str(), |p| {
        let mut current = p.session.clone();
        current["key"] = json!(secret);
        p.save("cloud", current, None)
    })?;
    db.with_cloud(session, |_| Ok(field(&body, "access_token").to_owned()))
}

pub async fn logout(client: &Client, db: &Store, req: &Value) -> Res<Value> {
    // Invalidate the local lease before waiting for remote sign-out. Even an
    // unreadable vault must not prevent dropping the local session.
    let cfg = db.cloud_config()?;
    let raw = db.with_cloud(req, |p| {
        let secret = p.key("cloud", SESSION_ID).ok();
        p.delete("cloud", SESSION_ID, false)?;
        Ok(secret)
    })?;
    if let Some(raw) = raw
        && let Ok(tokens) = serde_json::from_str::<Value>(&raw)
    {
        let access = field(&tokens, "accessToken");
        if !access.is_empty() {
            let _ = client
                .post(format!("{}/auth/v1/logout?scope=local", cfg.url))
                .header("apikey", &cfg.key)
                .bearer_auth(access)
                .timeout(Duration::from_secs(5))
                .send()
                .await;
        }
    }
    Ok(json!(true))
}

pub async fn update_prefs(_client: &Client, db: &Store, req: &Value) -> Res<Value> {
    db.with_cloud(req, |p| {
        let mut session = p.session.clone();
        for key in ["syncSettings", "syncTasks"] {
            if req[key].is_boolean() {
                session[key] = req[key].clone()
            }
        }
        if let Some(name) = req["displayName"].as_str() {
            let trimmed = name.trim();
            if trimmed.chars().count() > 64 {
                return Err("Name is too long.".into());
            }
            if trimmed != field(&session, "displayName") {
                session["displayName"] = json!(trimmed);
                let settings = p.get("settings", "main")?;
                // A clock skew between devices must not undo a later rename.
                let previous = settings["updated"].as_i64().unwrap_or_default();
                let stamp = now_ms().max(previous.saturating_add(1));
                p.save("settings", settings, Some(stamp))?;
            }
        }
        session["revision"] = json!(crate::id());
        save_profile(p, session)
    })
}

/// Explicit one-way copy from the offline profile. Never transfer tombstones,
/// sample rows, keys or permissions. Repeating import skips existing tasks.
pub fn import_local(db: &Store, req: &Value) -> Res<Value> {
    if field(req, "scope").is_empty()
        || field(req, "revision").is_empty()
        || (req["tasks"] != true && req["settings"] != true)
    {
        return Err("Select data to copy.".into());
    }
    db.with_cloud(req, |p| {
        let mut count = 0;
        let local = p.local();
        if req["tasks"] == true {
            for task in local.list("tasks")? {
                let tid = field(&task, "id");
                if task["starter"] == true
                    || p.find("tasks", tid)?.is_some()
                    || p.find("deleted_tasks", tid)?.is_some()
                {
                    continue;
                }
                let stamp = task["updated"].as_i64();
                p.save("tasks", task, stamp)?;
                count += 1;
            }
        }
        if req["settings"] == true {
            let mut settings = p.get("settings", "main")?;
            settings
                .as_object_mut()
                .unwrap()
                .extend(filter_syncable_settings(&local.get("settings", "main")?));
            p.save("settings", settings, None)?;
        }
        let mut session = p.session.clone();
        session["revision"] = json!(crate::id());
        Ok(json!({"cloud":save_profile(p,session)?,"imported":count}))
    })
}

struct OAuthCallback {
    host: String,
    send: Mutex<Option<oneshot::Sender<Res<String>>>>,
}

#[derive(Deserialize)]
struct CallbackParams {
    code: Option<String>,
    error: Option<String>,
}

async fn oauth_callback(
    State(flow): State<Arc<OAuthCallback>>,
    method: Method,
    headers: HeaderMap,
    params: std::result::Result<Query<CallbackParams>, QueryRejection>,
) -> Response {
    let invalid = || StatusCode::BAD_REQUEST.into_response();
    if method != Method::GET || !headers.get("host").is_some_and(|h| h == flow.host.as_str()) {
        return invalid();
    }
    let Ok(Query(params)) = params else {
        return invalid();
    };
    let result = match (params.code, params.error) {
        (Some(code), None) if valid_token(&code) => Ok(code),
        (None, Some(_)) => Err(CANCELLED.to_owned()),
        _ => return invalid(),
    };
    let Ok(mut sender) = flow.send.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(sender) = sender.take() else {
        return StatusCode::GONE.into_response();
    };
    let msg = if result.is_ok() {
        "Return to Codey to finish signing in."
    } else {
        CANCELLED
    };
    if sender.send(result).is_err() {
        return StatusCode::GONE.into_response();
    }
    const SCRIPT: &str = r#"history.replaceState(null,"","/")"#;
    let hash = STANDARD.encode(Sha256::digest(SCRIPT.as_bytes()));
    let policy = format!(
        "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'; script-src 'sha256-{hash}'"
    );
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>Codey</title>
<script>{SCRIPT}</script>
<body style="font:17px/1.5 system-ui;background:#101012;color:#eee;margin:12vh auto;max-width:34em;padding:2rem">
<h1>Codey</h1><p>{msg}</p><p>You can close this tab.</p></body></html>"#
    );
    (
        [
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("connection", "close"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", policy.as_str()),
        ],
        Html(html),
    )
        .into_response()
}

#[cfg(windows)]
fn launch(url: Url) -> Res<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target: Vec<u16> = url.as_str().encode_utf16().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::core::w!("open"),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(LAUNCH_ERROR.into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn launch(url: Url) -> Res<()> {
    use std::process::{Command, Stdio};
    Command::new("xdg-open")
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| LAUNCH_ERROR.into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn launch(_: Url) -> Res<()> {
    Err("Windows credential store is required to sign in via browser.".into())
}

async fn exchange_pkce(
    client: &Client,
    cfg: &Config,
    provider: &str,
    code: &str,
    verifier: &str,
) -> Res<Value> {
    let res = client
        .post(format!("{}/auth/v1/token?grant_type=pkce", cfg.url))
        .header("apikey", &cfg.key)
        .timeout(Duration::from_secs(25))
        .json(&json!({
            "auth_code": code,
            "code_verifier": verifier,
        }))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    let (status, body) = read_json(res).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body, provider));
    }
    Ok(body)
}

pub async fn oauth_login(
    client: &Client,
    db: &Store,
    provider: &str,
    mut emit: impl FnMut(Value) + Send,
    cancel: CancellationToken,
) -> Res<Value> {
    if !matches!(provider, "google" | "github") {
        return Err("Only Google or GitHub sign-in is supported.".into());
    }
    let cfg = db.cloud_config()?;
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| LOCAL_ERROR)?;
    let host = listener.local_addr().map_err(|_| LOCAL_ERROR)?.to_string();
    let path = format!("/callback/{}", random_token()?);
    let verifier = random_token()?;
    let redirect_to = format!("http://{host}{path}");

    let mut url =
        Url::parse(&format!("{}/auth/v1/authorize", cfg.url)).map_err(|_| LAUNCH_ERROR)?;
    url.query_pairs_mut()
        .append_pair("provider", provider)
        .append_pair("redirect_to", &redirect_to)
        .append_pair("code_challenge", &challenge(&verifier))
        .append_pair("code_challenge_method", "s256");

    let (send, receive) = oneshot::channel();
    let app = Router::new()
        .route(&path, get(oauth_callback))
        .with_state(Arc::new(OAuthCallback {
            host,
            send: Mutex::new(Some(send)),
        }));

    let open_url = url.clone();
    tokio::task::spawn_blocking(move || launch(open_url))
        .await
        .map_err(|_| LAUNCH_ERROR)??;
    emit(json!({"event": "auth", "stage": "browser"}));

    let done = CancellationToken::new();
    let _guard = done.clone().drop_guard();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(done.clone().cancelled_owned())
        .into_future();
    tokio::pin!(server);

    let flow = async {
        let code = tokio::select! {
            biased;
            _ = &mut server => return Err(LOCAL_ERROR.into()),
            response = receive => response.map_err(|_| LOCAL_ERROR)??,
        };
        done.cancel();
        let _ = timeout(Duration::from_millis(500), server).await;
        let body = exchange_pkce(client, cfg, provider, &code, &verifier).await?;
        persist_session(db, &body, provider, "")
    };

    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CANCELLED.into()),
        res = timeout(LOGIN_TIMEOUT, flow) => {
            res.map_err(|_| "Timed out after 5 minutes waiting to sign in. Please try again.")?
        }
    }
}

pub fn filter_syncable_settings(settings: &Value) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    if let Some(obj) = settings.as_object() {
        for &key in SYNC_SETTINGS_KEYS {
            let flag = matches!(key, "expandToolLogs" | "autoPanel" | "notifyOnComplete");
            if let Some(val) = obj.get(key)
                && (if flag {
                    val.is_boolean()
                } else {
                    val.as_str().is_some_and(|s| s.len() <= 64_000)
                })
            {
                out.insert(key.to_owned(), val.clone());
            }
        }
    }
    out
}

fn parse_rfc3339_ms(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

const BAD_DATA: &str = "Invalid sync data.";
const CONFLICT: &str = "Data changed on another device. Please sync again.";

async fn checked_json(res: reqwest::Response) -> Res<Value> {
    let (status, body) = read_json(res).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body, "Supabase"));
    }
    Ok(body)
}

struct SyncClient<'a> {
    db: &'a Store,
    cfg: &'a Config,
    client: &'a Client,
    session: Value,
    token: String,
}

impl SyncClient<'_> {
    fn endpoint(&self, table: &str) -> String {
        format!(
            "{}/rest/v1/{}?user_id=eq.{}",
            self.cfg.url,
            table,
            field(&self.session, "userId")
        )
    }
    async fn send(&self, request: reqwest::RequestBuilder) -> Res<(Option<usize>, Value)> {
        self.db.with_cloud(&self.session, |_| Ok(()))?;
        let response = request
            .header("apikey", &self.cfg.key)
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(|_| NETWORK_ERROR)?;
        let count = response
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit_once('/'))
            .and_then(|(_, n)| n.parse::<usize>().ok());
        let body = checked_json(response).await?;
        self.db.with_cloud(&self.session, |_| Ok((count, body)))
    }

    // Inserts cannot overwrite a concurrent insert. Updates compare the
    // observed version on the server rather than upserting a stale copy.
    async fn write(
        &self,
        request: reqwest::RequestBuilder,
        insert: bool,
        expected: usize,
    ) -> Res<()> {
        let prefer = if insert {
            "resolution=ignore-duplicates,return=representation"
        } else {
            "return=representation"
        };
        let (_, body) = self.send(request.header("prefer", prefer)).await?;
        if body.as_array().is_none_or(|rows| rows.len() != expected) {
            return Err(CONFLICT.into());
        }
        Ok(())
    }

    async fn profile(&self) -> Res<Option<Value>> {
        let (_, rows) = self
            .send(self.client.get(format!(
                "{}&select=user_id,display_name,avatar_url,settings,updated_at",
                self.endpoint("user_profiles")
            )))
            .await?;
        let rows = rows.as_array().ok_or(BAD_DATA)?;
        if rows.len() > 1
            || rows
                .first()
                .is_some_and(|r| r["user_id"] != self.session["userId"])
        {
            return Err(BAD_DATA.into());
        }
        Ok(rows.first().cloned())
    }

    async fn save_profile(&self, local: &Value, remote: Option<&Value>) -> Res<()> {
        let mut prefs = filter_syncable_settings(local);
        let stamp = local["updated"].as_i64().unwrap_or(0);
        prefs.insert("_updated".into(), json!(stamp));
        let payload = json!({
            "user_id":self.session["userId"],
            "display_name":field(&self.session,"displayName"),
            "avatar_url":field(&self.session,"avatarUrl"),
            "settings":prefs,
            "updated_at":chrono::Utc::now().to_rfc3339(),
        });
        let request = if let Some(r) = remote {
            let stamp = field(r, "updated_at");
            if chrono::DateTime::parse_from_rfc3339(stamp).is_err() {
                return Err(BAD_DATA.into());
            }
            self.client
                .patch(self.endpoint("user_profiles"))
                .query(&[("updated_at", format!("eq.{stamp}"))])
        } else {
            self.client.post(format!(
                "{}/rest/v1/user_profiles?on_conflict=user_id",
                self.cfg.url
            ))
        };
        self.write(request.json(&payload), remote.is_none(), 1)
            .await
    }

    async fn tasks(&self) -> Res<HashMap<String, Value>> {
        let mut map = HashMap::new();
        let mut expected = None;
        loop {
            let offset = map.len();
            let get = self
                .client
                .get(format!(
                    "{}&select=*&order=id.asc&limit=500&offset={offset}",
                    self.endpoint("user_tasks")
                ))
                .header("prefer", "count=exact");
            let (count, rows) = self.send(get).await?;
            let rows = rows.as_array().ok_or(BAD_DATA)?;
            if expected.is_some() && expected != count {
                return Err(CONFLICT.into());
            }
            expected = count;
            for r in rows {
                let tid = field(r, "id");
                if r["user_id"] != self.session["userId"]
                    || uuid::Uuid::parse_str(tid).is_err()
                    || r["updated_ms"].as_i64().is_none_or(|n| n < 0)
                    || !r["deleted"].is_boolean()
                    || map.insert(tid.to_owned(), r.clone()).is_some()
                {
                    return Err(BAD_DATA.into());
                }
            }
            // Some projects cap the page size below the requested limit.
            // Without an exact count we keep paging until the first empty page.
            if rows.is_empty() || count == Some(map.len()) {
                break;
            }
        }
        if expected.is_some_and(|n| n != map.len()) {
            return Err(CONFLICT.into());
        }
        Ok(map)
    }

    async fn push_tasks(&self, local: Vec<Value>, remote: &HashMap<String, Value>) -> Res<usize> {
        let mut inserts = Vec::new();
        let mut changed = 0;
        for task in local {
            let tid = field(&task, "id");
            let prior = remote.get(tid);
            let stamp = task["updated"].as_i64().unwrap_or(0);
            let version = prior.and_then(|r| r["updated_ms"].as_i64()).unwrap_or(-1);
            if stamp <= version {
                continue;
            }
            let mut payload = task_data(&task);
            payload["user_id"] = self.session["userId"].clone();
            payload["updated_ms"] = json!(stamp);
            payload["updated_at"] = json!(chrono::Utc::now().to_rfc3339());
            payload["deleted"] = json!(task["deleted"] == true);
            if payload["deleted"] == true {
                payload["title"] = json!("(deleted)")
            }
            if prior.is_none() {
                inserts.push(payload);
            } else {
                let request = self.client.patch(format!(
                    "{}&id=eq.{tid}&updated_ms=eq.{version}",
                    self.endpoint("user_tasks")
                ));
                self.write(request.json(&payload), false, 1).await?;
            }
            changed += 1;
        }
        // Deleted rows and active tasks must have identical column sets.
        for batch in inserts.chunks(200) {
            let request = self.client.post(format!(
                "{}/rest/v1/user_tasks?on_conflict=user_id,id",
                self.cfg.url
            ));
            self.write(request.json(batch), true, batch.len()).await?;
        }
        Ok(changed)
    }
}

fn task_data(row: &Value) -> Value {
    let done = row["done"] == true || field(row, "status") == "done";
    let status = if done {
        "done"
    } else if field(row, "status") == "doing" {
        "doing"
    } else {
        "todo"
    };
    let checklist = row["subtasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|sub| {
            let title = field(sub, "title");
            if title.is_empty() {
                return None;
            }
            let key = uuid::Uuid::parse_str(field(sub, "id"))
                .map(|u| u.to_string())
                .unwrap_or_else(|_| crate::id());
            Some(json!({"id":key,"title":title,"done":sub["done"]==true}))
        })
        .collect::<Vec<_>>();
    json!({
        "id":field(row,"id"),"title":field(row,"title"),"tag":field(row,"tag"),
        "date":field(row,"date"),"priority":row["priority"].as_i64().unwrap_or(1).clamp(0,2),
        "done":done,"status":status,"note":field(row,"note"),"subtasks":checklist
    })
}

fn apply_tasks(p: &Profile<'_>, rows: &HashMap<String, Value>) -> Res<usize> {
    let mut pulled = 0;
    for (tid, row) in rows {
        let version = row["updated_ms"].as_i64().ok_or(BAD_DATA)?;
        let current = p.find("tasks", tid)?;
        let deleted = p.find("deleted_tasks", tid)?;
        let local = current
            .as_ref()
            .or(deleted.as_ref())
            .and_then(|t| t["updated"].as_i64())
            .unwrap_or(-1);
        if version < local || version == local && (current.is_none() || row["deleted"] != true) {
            continue;
        }
        if row["deleted"] == true {
            p.delete("tasks", tid, false)?;
            p.save("deleted_tasks", json!({"id":tid}), Some(version))?;
        } else {
            p.save("tasks", task_data(row), Some(version))?;
        }
        pulled += 1;
    }
    Ok(pulled)
}

pub async fn sync(client: &Client, db: &Store, req: &Value) -> Res<Value> {
    sync_with(client, db, req, db.cloud_config()?).await
}

async fn sync_with(client: &Client, db: &Store, req: &Value, cfg: &Config) -> Res<Value> {
    // Capture the caller's session even when this request waits behind another sync.
    let caller = db.with_cloud(req, |p| Ok(p.session.clone()))?;
    let _lock = db.sync_gate.lock().await;
    let session = db.with_cloud(&caller, |p| Ok(p.session.clone()))?;
    let profiles = session["syncSettings"] == true;
    let tasks = session["syncTasks"] == true;
    if !profiles && !tasks {
        return db.with_cloud(&session, |p| {
            let mut res = p.snapshot()?;
            res["pulled"] = json!(0);
            res["pushed"] = json!(0);
            Ok(res)
        });
    }
    let token = refresh_if_needed(client, db, cfg, &session).await?;
    let api = SyncClient {
        db,
        cfg,
        client,
        session,
        token,
    };
    let mut pushed = 0;
    let mut profile_pull = None;
    if profiles {
        let remote = api.profile().await?;
        let local = db.with_cloud(&api.session, |p| p.get("settings", "main"))?;
        let local_time = local["updated"].as_i64().unwrap_or(0);
        let remote_time = remote
            .as_ref()
            .map(|r| {
                r["settings"]["_updated"]
                    .as_i64()
                    .unwrap_or_else(|| parse_rfc3339_ms(field(r, "updated_at")))
            })
            .unwrap_or(-1);
        if local_time > remote_time {
            api.save_profile(&local, remote.as_ref()).await?;
            pushed += 1;
        } else if let Some(r) = remote
            && (local_time < remote_time || local_time == 0)
        {
            profile_pull = Some((r, remote_time));
        }
    }

    let mut remote = HashMap::new();
    if tasks {
        remote = api.tasks().await?;
        let local = db.with_cloud(&api.session, |p| {
            let mut active = p.list("tasks")?;
            for item in &mut active {
                item["deleted"] = json!(false)
            }
            for mut tomb in p.list("deleted_tasks")? {
                tomb["deleted"] = json!(true);
                active.push(tomb);
            }
            Ok(active)
        })?;
        pushed += api.push_tasks(local, &remote).await?;
    }

    // Apply all pulls as a unit. Re-read local versions and machine preferences
    // inside the transaction; a user edit may have arrived during the requests.
    db.with_cloud(&api.session, |p| {
        let mut session = p.session.clone();
        let mut pulled = apply_tasks(p, &remote)?;
        if let Some((r, stamp)) = profile_pull {
            let mut local = p.get("settings", "main")?;
            if local["updated"].as_i64().unwrap_or(0) <= stamp {
                if let Some(name) = r["display_name"].as_str() {
                    session["displayName"] = json!(name)
                }
                let avatar = field(&r, "avatar_url");
                if !avatar.is_empty() {
                    session["avatarUrl"] = json!(avatar)
                }
                local
                    .as_object_mut()
                    .unwrap()
                    .extend(filter_syncable_settings(&r["settings"]));
                p.save("settings", local, Some(stamp))?;
                pulled += 1;
            }
        }
        session["lastSync"] = json!(now_ms());
        let mut response = p.snapshot()?;
        response["cloud"] = save_profile(p, session)?;
        response["pulled"] = json!(pulled);
        response["pushed"] = json!(pushed);
        Ok(response)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use axum::{Json, routing::post};
    #[cfg(windows)]
    use std::path::Path;

    #[test]
    fn cloud_config_requires_a_complete_client_pair() {
        let url = "https://project.example.test";
        let key = "sb_publishable_abc-123";
        for invalid in [
            "",
            "service_role",
            "sb_secret_test",
            "sb_publishable_",
            "sb_publishable_a b",
        ] {
            assert!(Config::parse(url, invalid).is_none());
        }
        for invalid in [
            "http://project.example.test",
            "https://login:pass@project.example.test",
            "https://project.example.test/path",
            "https://project.example.test?foo",
            "https://project.example.test#fragment",
        ] {
            assert!(Config::parse(invalid, key).is_none());
        }
        assert!(Config::parse("http://127.0.0.1:54321", key).is_some());
        assert!(Config::from_file("CODEY_SUPABASE_URL=https://project.example.test").is_none());
        let text = format!("# Codey\r\nCODEY_SUPABASE_URL='{url}/'\r\nCODEY_SUPABASE_KEY={key}");
        let cfg = Config::from_file(&text).unwrap();
        assert_eq!(
            cfg.project_id(),
            URL_SAFE_NO_PAD.encode(Sha256::digest(url))
        );
        assert!(Config::from_file(&format!("{text}\nCODEY_SUPABASE_KEY={key}")).is_none());
    }

    #[test]
    fn settings_whitelist_excludes_local_paths_and_secrets() {
        let input = json!({
            "id": "main",
            "name": "Minh",
            "tone": "concise",
            "fontScale": "large",
            "root": "F:\\Secret\\Repo",
            "recentRoots": ["F:\\Secret\\Repo"],
            "active": "1234",
            "key": "sk-secret",
            "unknown": "drop-me"
        });
        let filtered = filter_syncable_settings(&input);
        assert_eq!(filtered.get("name").unwrap(), "Minh");
        assert_eq!(filtered.get("tone").unwrap(), "concise");
        assert_eq!(filtered.get("fontScale").unwrap(), "large");
        assert!(!filtered.contains_key("root"));
        assert!(!filtered.contains_key("recentRoots"));
        assert!(!filtered.contains_key("active"));
        assert!(!filtered.contains_key("key"));
        assert!(!filtered.contains_key("unknown"));
    }

    #[tokio::test]
    async fn oauth_callback_rejects_bad_requests_and_accepts_one_code() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (send, recv) = oneshot::channel();
        let app = Router::new()
            .route("/callback/test", get(oauth_callback))
            .with_state(Arc::new(OAuthCallback {
                host: host.clone(),
                send: Mutex::new(Some(send)),
            }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::builder().no_proxy().build().unwrap();
        let bad = client
            .get(format!("http://{host}/callback/test?code=abc"))
            .header("host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        let ok = client
            .get(format!("http://{host}/callback/test?code=valid-code"))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.headers()["cache-control"], "no-store");
        assert_eq!(recv.await.unwrap().unwrap(), "valid-code");
        server.abort();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn pkce_exchange_and_sync_merge_profiles_and_tasks() {
        let remote_profile = Arc::new(Mutex::new(json!({
            "user_id": "11111111-1111-1111-1111-111111111111",
            "display_name": "Remote User",
            "avatar_url": "https://avatars.githubusercontent.com/u/1?v=4",
            "settings": { "tone": "technical", "_updated": now_ms() + 10_000 }
        })));
        let remote_task_id = "22222222-2222-2222-2222-222222222222";
        let remote_tasks = Arc::new(Mutex::new(vec![json!({
            "user_id":"11111111-1111-1111-1111-111111111111",
            "id": remote_task_id,
            "title": "Từ đám mây",
            "tag": "Sync",
            "date": "2026-12-30",
            "priority": 2,
            "done": false,
            "status": "todo",
            "note": "",
            "subtasks": [],
            "deleted": false,
            "updated_ms": now_ms() + 10_000
        })]));
        let pushed_tasks = Arc::new(Mutex::new(Vec::<Value>::new()));
        let pt_clone = pushed_tasks.clone();
        let rp_clone = remote_profile.clone();
        let rt_clone = remote_tasks.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/auth/v1/token",
                post(|Json(body): Json<Value>| async move {
                    assert_eq!(body["auth_code"], "demo-code");
                    assert_eq!(body["code_verifier"], "demo-verifier");
                    Json(json!({
                        "access_token": "tok-access",
                        "refresh_token": "tok-refresh",
                        "expires_in": 3600,
                        "user": {
                            "id": "11111111-1111-1111-1111-111111111111",
                            "email": "user@example.com",
                            "app_metadata": { "provider": "github" },
                            "user_metadata": { "full_name": "Demo User", "avatar_url": "https://avatars.githubusercontent.com/u/1?v=4" }
                        }
                    }))
                }),
            )
            .route(
                "/rest/v1/user_profiles",
                get(move || {
                    let rp = rp_clone.clone();
                    async move { Json(json!([rp.lock().unwrap().clone()])) }
                }),
            )
            .route(
                "/rest/v1/user_tasks",
                get(move || {
                    let rt = rt_clone.clone();
                    async move { ([("content-range","0-0/1")],Json(json!(rt.lock().unwrap().clone()))) }
                })
                .post(move |Json(rows): Json<Vec<Value>>| {
                    let pt = pt_clone.clone();
                    async move {
                        pt.lock().unwrap().extend(rows.clone());
                        (StatusCode::CREATED,Json(rows))
                    }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::builder().no_proxy().build().unwrap();
        let cfg = Config {
            url: base.clone(),
            key: "sb_publishable_test".into(),
        };
        let db = Store::open_with_cloud(Path::new(":memory:"), Some(cfg.clone())).unwrap();
        db.save(
            "settings",
            json!({"id": "main", "root": "F:\\LocalOnly", "disabled": []}),
        )
        .unwrap();
        let body = exchange_pkce(&client, &cfg, "github", "demo-code", "demo-verifier")
            .await
            .unwrap();
        let session = persist_session(&db, &body, "github", "").unwrap();
        assert!(!session.to_string().contains("tok-access"));
        assert_eq!(session["syncSettings"], false);
        assert_eq!(session["syncTasks"], false);
        db.save("tasks", json!({"title":"Task A"})).unwrap();
        let session = update_prefs(&client, &db, &json!({"syncSettings":true,"syncTasks":true}))
            .await
            .unwrap();
        let result = sync_with(&client, &db, &session, &cfg).await.unwrap();
        assert_eq!(result["settings"]["tone"], "technical");
        assert_eq!(result["settings"]["root"], "F:\\LocalOnly");
        assert!(
            db.list("tasks")
                .unwrap()
                .iter()
                .any(|t| field(t, "id") == remote_task_id && field(t, "title") == "Từ đám mây")
        );
        // Offline starter tasks stay on the machine.
        assert_eq!(pushed_tasks.lock().unwrap().len(), 1);
        server.abort();
    }
}
