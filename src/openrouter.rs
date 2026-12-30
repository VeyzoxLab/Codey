//! Shared loopback OAuth for desktop clients, plus OpenRouter's key exchange.
//! https://openrouter.ai/docs/guides/overview/auth/oauth
//! https://developers.google.com/identity/protocols/oauth2/native-app
//! A fresh listener, random callback, state and verifier belong to one request.
//! Only the Rust caller receives the key, for storage in the local OS vault.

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
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::oneshot, time::timeout};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, String>;
const AUTHORIZE: &str = "https://openrouter.ai/auth";
const GOOGLE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const CLOUD_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
const EXCHANGE: &str = "https://openrouter.ai/api/v1/auth/keys";
const LOCAL_ERROR: &str = "Could not open the local sign-in port. Please try again.";
const CANCELLED: &str = "Sign-in cancelled.";
const LAUNCH_ERROR: &str =
    "Could not open the default browser. Check your browser settings and try again.";
const BAD_REPLY: &str = "Invalid OpenRouter sign-in response. Please reconnect.";
const NETWORK_ERROR: &str = "Could not connect to OpenRouter. Check your network and try again.";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

fn random_token() -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not create a secure sign-in session.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Clone, Copy, PartialEq)]
enum Provider {
    OpenRouter,
    Google,
}

struct Login {
    provider: Provider,
    listener: TcpListener,
    host: String,
    path: String,
    state: String,
    verifier: String,
}

impl Login {
    async fn new(provider: Provider) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|_| LOCAL_ERROR)?;
        let host = listener.local_addr().map_err(|_| LOCAL_ERROR)?.to_string();
        Ok(Self {
            provider,
            listener,
            host,
            path: match provider {
                Provider::Google => "/".to_owned(),
                Provider::OpenRouter => format!("/callback/{}", random_token()?),
            },
            state: random_token()?,
            verifier: random_token()?,
        })
    }

    fn redirect_uri(&self) -> String {
        format!("http://{}{}", self.host, self.path)
    }

    fn authorization_url(&self, client_id: &str) -> Result<Url> {
        let endpoint = match self.provider {
            Provider::OpenRouter => AUTHORIZE,
            Provider::Google => GOOGLE,
        };
        let mut url = Url::parse(endpoint).map_err(|_| LAUNCH_ERROR)?;
        let callback = self.redirect_uri();
        url.query_pairs_mut()
            .append_pair("state", &self.state)
            .append_pair("code_challenge", &challenge(&self.verifier))
            .append_pair("code_challenge_method", "S256");
        match self.provider {
            Provider::OpenRouter => {
                url.query_pairs_mut()
                    .append_pair("callback_url", &callback)
                    .append_pair("key_label", "Codey");
            }
            Provider::Google => {
                if client_id.len() > 512
                    || !client_id
                        .strip_suffix(".apps.googleusercontent.com")
                        .is_some_and(|name| {
                            !name.is_empty()
                                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                {
                    return Err("A Desktop Google Client ID is required.".into());
                }
                url.query_pairs_mut()
                    .append_pair("client_id", client_id)
                    .append_pair("response_type", "code")
                    .append_pair("redirect_uri", &callback)
                    .append_pair("scope", CLOUD_SCOPE)
                    .append_pair("access_type", "offline")
                    .append_pair("prompt", "consent");
            }
        }
        Ok(url)
    }

    async fn authorize(self, client_id: &str) -> Result<(String, String)> {
        let url = self.authorization_url(client_id)?;
        tokio::task::spawn_blocking(move || launch(url))
            .await
            .map_err(|_| LAUNCH_ERROR)??;
        self.receive().await
    }

    async fn receive(self) -> Result<(String, String)> {
        let (send, receive) = oneshot::channel();
        let app = Router::new()
            .route(&self.path, get(callback))
            .with_state(Arc::new(Callback {
                provider: self.provider,
                host: self.host,
                state: self.state,
                send: Mutex::new(Some(send)),
            }));

        // Keep the listener's lifetime tied to the RPC. No detached waiter
        // remains to exchange a code if the user closes the app or cancels.
        let done = CancellationToken::new();
        let _on_drop = done.clone().drop_guard();
        let server = axum::serve(self.listener, app)
            .with_graceful_shutdown(done.clone().cancelled_owned())
            .into_future();
        tokio::pin!(server);
        let result = tokio::select! {
            _ = &mut server => return Err(LOCAL_ERROR.into()),
            response = receive => response.map_err(|_| LOCAL_ERROR)?,
        };
        done.cancel();
        // Flush the browser acknowledgement; unrelated idle connections
        // must never prevent the code exchange.
        let _ = timeout(Duration::from_millis(500), server).await;
        Ok((result?, self.verifier))
    }
}

struct Callback {
    provider: Provider,
    host: String,
    state: String,
    send: Mutex<Option<oneshot::Sender<Result<String>>>>,
}

#[derive(Deserialize)]
struct Parameters {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

async fn callback(
    State(flow): State<Arc<Callback>>,
    method: Method,
    headers: HeaderMap,
    params: std::result::Result<Query<Parameters>, QueryRejection>,
) -> Response {
    let invalid = || StatusCode::BAD_REQUEST.into_response();
    if method != Method::GET || !headers.get("host").is_some_and(|h| h == flow.host.as_str()) {
        return invalid();
    }
    let Ok(Query(params)) = params else {
        return invalid();
    };
    let matches_state = params.state.as_deref() == Some(flow.state.as_str());
    let result = match (params.code, params.error) {
        (Some(code), None) if matches_state && valid_token(&code) => Ok(code),
        // OpenRouter omits state when the user denies access. Only accept
        // this on the exact, independently unguessable path of this flow.
        (None, Some(_))
            if matches_state
                || (flow.provider == Provider::OpenRouter && params.state.is_none()) =>
        {
            Err(CANCELLED.to_owned())
        }
        _ => return invalid(),
    };
    let Ok(mut sender) = flow.send.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(sender) = sender.take() else {
        return StatusCode::GONE.into_response();
    };
    let message = if result.is_ok() {
        "Response received. Return to Codey to check the connection."
    } else {
        CANCELLED
    };
    if sender.send(result).is_err() {
        return StatusCode::GONE.into_response();
    }
    // Use only static text; no callback parameters in the response, logs,
    // errors or external resource requests. Remove the code from browser history.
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
<h1>Codey</h1><p>{message}</p><p>You can close this tab.</p></body></html>"#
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

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Deserialize)]
struct KeyResponse {
    key: String,
}

async fn exchange(client: &Client, endpoint: &str, code: &str, verifier: &str) -> Result<String> {
    let mut response = client
        .post(endpoint)
        .timeout(Duration::from_secs(25))
        .json(&serde_json::json!({
            "code":code,
            "code_verifier":verifier,
            "code_challenge_method":"S256"
        }))
        .send()
        .await
        .map_err(|_| NETWORK_ERROR)?;
    match response.status().as_u16() {
        200 => (),
        400 | 401 | 403 => {
            return Err("OpenRouter code expired or was rejected. Please sign in again.".into());
        }
        429 => return Err("OpenRouter is rate-limiting requests. Try again later.".into()),
        _ => return Err(BAD_REPLY.into()),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK_ERROR)? {
        if bytes.len() + chunk.len() > 64 * 1024 {
            return Err(BAD_REPLY.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let reply: KeyResponse = serde_json::from_slice(&bytes).map_err(|_| BAD_REPLY)?;
    if !valid_token(&reply.key) {
        return Err(BAD_REPLY.into());
    }
    Ok(reply.key)
}

#[cfg(windows)]
fn launch(url: Url) -> Result<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    // No cmd / PowerShell interpolation. This URL is built entirely above and
    // cannot be chosen by the renderer or by a custom base URL setting.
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
fn launch(url: Url) -> Result<()> {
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
fn launch(_: Url) -> Result<()> {
    // The current desktop build only has an OS key vault on Windows.
    Err("Windows credential store is required to connect via browser.".into())
}

/// Use the application's no-redirect HTTP client. Persist the return value via
/// Store::save with provider and API base pinned to the official OpenRouter API.
pub async fn login(client: &Client, cancel: CancellationToken) -> Result<String> {
    let flow = async {
        let login = Login::new(Provider::OpenRouter).await?;
        let (code, verifier) = login.authorize("").await?;
        exchange(client, EXCHANGE, &code, &verifier).await
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CANCELLED.into()),
        result = timeout(LOGIN_TIMEOUT, flow) => result.map_err(|_| "Timed out after 5 minutes waiting for OpenRouter. Please sign in again.")?,
    }
}

/// The caller exchanges these once using Google's token endpoint. All three
/// values are session-bound; use the exact redirect URI including its port.
pub async fn authorize_google(
    client_id: &str,
    cancel: CancellationToken,
) -> Result<(String, String, String)> {
    let flow = async {
        let login = Login::new(Provider::Google).await?;
        let redirect = login.redirect_uri();
        let (code, verifier) = login.authorize(client_id.trim()).await?;
        Ok((code, verifier, redirect))
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CANCELLED.into()),
        result = timeout(LOGIN_TIMEOUT, flow) => result.map_err(|_| "Timed out after 5 minutes waiting for Google. Please sign in again.")?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, routing::post};
    use serde_json::{Value, json};
    use std::collections::HashMap;

    const CLIENT_ID: &str = "12345-example.apps.googleusercontent.com";
    const TEST_CODE: &str = "fixture-code";
    // RFC 7636, Appendix B.
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

    fn local() -> Client {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(4))
            .no_proxy()
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn providers_use_fresh_s256_and_loopback_request_binding() {
        assert_eq!(
            challenge(VERIFIER),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let router = Login::new(Provider::OpenRouter).await.unwrap();
        let google = Login::new(Provider::Google).await.unwrap();
        assert_ne!(router.verifier, google.verifier);
        assert_ne!(router.state, google.state);
        assert_ne!(router.host, google.host);
        assert!(google.authorization_url("invalid").is_err());
        for login in [&router, &google] {
            let url = login.authorization_url(CLIENT_ID).unwrap();
            let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
            assert!(login.host.starts_with("127.0.0.1:"));
            assert!(!url.as_str().contains(&login.verifier));
            assert_eq!(query["state"], login.state);
            assert_eq!(query["code_challenge"], challenge(&login.verifier));
            assert_eq!(query["code_challenge_method"], "S256");
            assert_eq!(login.verifier.len(), 43);
            match login.provider {
                Provider::OpenRouter => {
                    assert!(url.as_str().starts_with(AUTHORIZE));
                    assert_eq!(query["callback_url"], login.redirect_uri());
                    assert_eq!(query["key_label"], "Codey");
                    assert!(!query.contains_key("client_id"));
                }
                Provider::Google => {
                    assert!(url.as_str().starts_with(GOOGLE));
                    assert_eq!(query["redirect_uri"], format!("http://{}/", login.host));
                    assert_eq!(query["response_type"], "code");
                    assert_eq!(query["client_id"], CLIENT_ID);
                    assert_eq!(query["scope"], CLOUD_SCOPE);
                    assert_eq!(query["access_type"], "offline");
                    assert_eq!(query["prompt"], "consent");
                }
            }
        }
    }

    #[tokio::test]
    async fn ignores_invalid_callbacks_then_acknowledges_one_bound_code() {
        let client = local();
        for provider in [Provider::OpenRouter, Provider::Google] {
            let login = Login::new(provider).await.unwrap();
            let uri = login.redirect_uri();
            let state = login.state.clone();
            let verifier = login.verifier.clone();
            let pending = tokio::spawn(login.receive());
            for query in [
                "code=missing-state".to_owned(),
                "code=x&state=invalid".to_owned(),
                format!("code=one&code=two&state={state}"),
                format!("code=x&state={state}&error=denied"),
                format!("code=&state={state}"),
            ] {
                let rejected = client.get(format!("{uri}?{query}")).send().await.unwrap();
                assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
            }
            let url = format!("{uri}?state={state}&code={TEST_CODE}");
            let bad_host = client
                .get(&url)
                .header("host", "invalid.example")
                .send()
                .await
                .unwrap();
            assert_eq!(bad_host.status(), StatusCode::BAD_REQUEST);
            let response = client.get(&url).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(response.headers()["referrer-policy"], "no-referrer");
            let body = response.text().await.unwrap();
            assert!(!body.contains(TEST_CODE) && !body.contains(&state));
            let (code, proof) = timeout(Duration::from_secs(2), pending)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(code, TEST_CODE);
            assert_eq!(proof, verifier);
        }
    }

    #[tokio::test]
    async fn denial_is_provider_bound_and_cancellation_never_opens_browser() {
        let client = local();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(login(&client, cancel.clone()).await.unwrap_err(), CANCELLED);
        assert_eq!(
            authorize_google(CLIENT_ID, cancel).await.unwrap_err(),
            CANCELLED
        );
        for provider in [Provider::Google, Provider::OpenRouter] {
            let flow = Login::new(provider).await.unwrap();
            let mut uri = format!("{}?error=access_denied", flow.redirect_uri());
            let state = flow.state.clone();
            let pending = tokio::spawn(flow.receive());
            if provider == Provider::Google {
                assert_eq!(
                    client.get(&uri).send().await.unwrap().status(),
                    StatusCode::BAD_REQUEST
                );
                uri.push_str(&format!("&state={state}"));
            }
            assert_eq!(
                client.get(&uri).send().await.unwrap().status(),
                StatusCode::OK
            );
            assert_eq!(
                timeout(Duration::from_secs(2), pending)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap_err(),
                CANCELLED
            );
        }
    }

    #[tokio::test]
    async fn openrouter_exchange_posts_verifier_and_hides_failure_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app=Router::new()
            .route("/auth/keys", post(|Json(body):Json<Value>|async move {
                assert_eq!(body, json!({"code":TEST_CODE,"code_verifier":VERIFIER,"code_challenge_method":"S256"}));
                Json(json!({"key":"local-fixture-key"}))
            }))
            .route("/error", post(||async { (StatusCode::FORBIDDEN, TEST_CODE) }))
            .route("/invalid", post(||async {Json(json!({"key":"invalid\nvalue"}))}));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = local();
        let result = exchange(&client, &format!("{base}/auth/keys"), TEST_CODE, VERIFIER)
            .await
            .unwrap();
        assert_eq!(result, "local-fixture-key");
        for path in ["error", "invalid"] {
            let error = exchange(&client, &format!("{base}/{path}"), TEST_CODE, VERIFIER)
                .await
                .unwrap_err();
            assert!(!error.contains(TEST_CODE) && !error.contains(VERIFIER));
        }
        server.abort();
    }
}
