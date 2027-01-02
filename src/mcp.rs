//! Short-lived MCP sessions. Discovery only runs on explicit list/call requests.
//! Probe with server/discover so a tools/call is never replayed during negotiation.
use crate::sandbox::{Child, Output as ChildStdout};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap as AxumHeaders, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use reqwest::{
    Client, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::oneshot,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

type Res<T> = Result<T, String>;
const MODERN: &str = "2026-07-28";
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const INVALID: &str = "Invalid MCP response.";
const LARGE: &str = "MCP payload exceeded limit.";
const OFFLINE: &str = "Lost connection to the MCP server.";
const UNSUPPORTED: &str = "Incompatible MCP version.";
const LIMIT: usize = 4 * 1024 * 1024;

#[allow(dead_code)]
pub async fn list(client: &Client, app: &Value, key: &str) -> Res<Vec<Value>> {
    let result = execute(client, app, key, Request::Tools).await?;
    match result {
        Value::Array(tools) => Ok(tools),
        _ => Err(INVALID.into()),
    }
}

#[allow(dead_code)]
pub async fn call(client: &Client, app: &Value, key: &str, name: &str, args: Value) -> Res<Value> {
    let result = call_step(client, app, key, name, args, None, None).await?;
    if input_required(&result)?.is_some() {
        return Err("MCP server requested interactive input.".into());
    }
    Ok(result)
}

/// One round of `tools/call` with Multi Round-Trip Request support. Callers loop
/// on `input_required` results, gather user answers, and retry with the echoed
/// `requestState` and `inputResponses` (MCP 2026-07-28).
pub async fn call_step(
    client: &Client,
    app: &Value,
    key: &str,
    name: &str,
    args: Value,
    request_state: Option<&Value>,
    input_responses: Option<&Value>,
) -> Res<Value> {
    if name.is_empty() || !args.is_object() {
        return Err("Invalid MCP tool name or arguments.".into());
    }
    if let Some(state) = request_state
        && (!state.is_string() || state.as_str().is_some_and(|s| s.len() > 64 * 1024))
    {
        return Err("Invalid MCP requestState.".into());
    }
    if let Some(responses) = input_responses
        && !responses.is_object()
    {
        return Err("MCP input responses must be an object.".into());
    }
    execute(
        client,
        app,
        key,
        Request::Call {
            name,
            args,
            state: request_state,
            responses: input_responses,
        },
    )
    .await
}

/// Returns `(inputRequests, requestState)` when a call result asks for user input.
pub fn input_required(result: &Value) -> Res<Option<(Value, Value)>> {
    let asks = result.get("inputRequests").filter(|v| !v.is_null());
    let required = result["resultType"] == "input_required";
    if !required && asks.is_none() {
        return Ok(None);
    }
    let requests = asks.ok_or("MCP input request is missing inputRequests.")?;
    let map = requests
        .as_object()
        .ok_or("MCP inputRequests must be an object.")?;
    if map.is_empty() || map.len() > 16 {
        return Err("MCP inputRequests must contain 1 to 16 entries.".into());
    }
    for (key, request) in map {
        if key.is_empty()
            || key.len() > 128
            || key.chars().any(char::is_control)
            || !request.is_object()
        {
            return Err("Invalid MCP input request key.".into());
        }
        if request["type"] != "elicitation" {
            return Err("Unsupported MCP input request type.".into());
        }
        let message = request["message"]
            .as_str()
            .ok_or("MCP input request is missing a message.")?;
        if message.len() > 4_000 || message.chars().any(char::is_control) {
            return Err("Invalid MCP input request message.".into());
        }
        let schema = request
            .get("schema")
            .filter(|v| v.is_object())
            .ok_or("MCP input request is missing a schema.")?;
        if schema.to_string().len() > 64 * 1024 {
            return Err("MCP input request schema is too large.".into());
        }
    }
    let state = match result.get("requestState") {
        Some(value) if value.is_string() => value.clone(),
        None | Some(Value::Null) => Value::Null,
        _ => return Err("Invalid MCP requestState.".into()),
    };
    Ok(Some((requests.clone(), state)))
}

pub async fn prompt(
    client: &Client,
    app: &Value,
    key: &str,
    name: &str,
    arguments: Value,
) -> Res<Value> {
    if name.is_empty()
        || name.len() > 512
        || name.chars().any(char::is_control)
        || !arguments.is_object()
    {
        return Err("Invalid MCP prompt name or arguments.".into());
    }
    execute(client, app, key, Request::Prompt { name, arguments }).await
}

/// Discover tools plus any advertised resources and prompts in one session.
pub async fn discover(client: &Client, app: &Value, key: &str) -> Res<Value> {
    execute(client, app, key, Request::Discover).await
}

pub async fn resources(client: &Client, app: &Value, key: &str) -> Res<Value> {
    execute(client, app, key, Request::Resources).await
}

pub async fn read_resource(client: &Client, app: &Value, key: &str, uri: &str) -> Res<Value> {
    if uri.is_empty()
        || uri.len() > 2048
        || !uri
            .bytes()
            .all(|b| b.is_ascii_graphic() || b == b' ' || b == b'\t')
    {
        return Err("Invalid MCP resource URI.".into());
    }
    execute(client, app, key, Request::ReadResource(uri)).await
}

#[allow(dead_code)]
enum Request<'a> {
    Tools,
    Call {
        name: &'a str,
        args: Value,
        state: Option<&'a Value>,
        responses: Option<&'a Value>,
    },
    Discover,
    Resources,
    ReadResource(&'a str),
    Prompt {
        name: &'a str,
        arguments: Value,
    },
}

async fn execute(client: &Client, app: &Value, key: &str, request: Request<'_>) -> Res<Value> {
    let mut session = Session {
        transport: Transport::open(client, app, key)?,
        version: MODERN,
        next_id: 1,
        remaining: LIMIT,
        capabilities: Value::Null,
    };
    let result = timeout(Duration::from_secs(90), async {
        session.negotiate().await?;
        match request {
            Request::Call {
                name,
                args,
                state,
                responses,
            } => {
                let mut headers = HeaderMap::new();
                if session.is_modern_http() {
                    headers.insert("mcp-name", encode(name)?);
                    if let Some(def) = app["tools"]
                        .as_array()
                        .and_then(|a| a.iter().find(|t| t["name"] == name))
                    {
                        mirror_params(&def["inputSchema"], &args, &mut headers)?;
                    }
                }
                let mut params = json!({"name":name,"arguments":args});
                if let Some(value) = state {
                    params["requestState"] = value.clone();
                }
                if let Some(value) = responses {
                    params["inputResponses"] = value.clone();
                }
                // Keep structuredContent, annotations and isError from the original result.
                session
                    .request_inner("tools/call", params, headers, true)
                    .await
            }
            Request::Tools => session.tools().await,
            Request::Discover => {
                let tools = if session.capabilities.is_object()
                    && session.capabilities.get("tools").is_none()
                {
                    Value::Array(Vec::new())
                } else {
                    session.tools().await?
                };
                let resources = if session.capabilities.get("resources").is_some() {
                    session
                        .resources()
                        .await
                        .unwrap_or_else(|_| Value::Array(Vec::new()))
                } else {
                    Value::Array(Vec::new())
                };
                let prompts = if session.capabilities.get("prompts").is_some() {
                    session
                        .prompts()
                        .await
                        .unwrap_or_else(|_| Value::Array(Vec::new()))
                } else {
                    Value::Array(Vec::new())
                };
                Ok(json!({"tools": tools, "resources": resources, "prompts": prompts}))
            }
            Request::Resources => session.resources().await,
            Request::ReadResource(uri) => {
                session
                    .request("resources/read", json!({"uri": uri}), HeaderMap::new())
                    .await
            }
            Request::Prompt { name, arguments } => {
                session
                    .request(
                        "prompts/get",
                        json!({"name": name, "arguments": arguments}),
                        HeaderMap::new(),
                    )
                    .await
            }
        }
    })
    .await;
    session.close().await;
    result.map_err(|_| "MCP server did not respond after 90 seconds.")?
}

fn endpoint(raw: &str) -> Res<Url> {
    let url = Url::parse(raw).map_err(|_| "Invalid MCP URL.")?;
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let local = host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if host.is_empty()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err("MCP requires HTTPS or localhost HTTP. Do not place keys in the URL.".into());
    }
    Ok(url)
}

enum Transport<'a> {
    Http {
        client: &'a Client,
        url: Url,
        headers: HeaderMap,
    },
    Stdio {
        child: Box<Child>,
        reader: BufReader<ChildStdout>,
        input: Vec<u8>,
    },
}

impl<'a> Transport<'a> {
    fn open(client: &'a Client, app: &Value, key: &str) -> Res<Self> {
        match app["type"].as_str() {
            Some("mcp") => {
                let url = endpoint(app["url"].as_str().unwrap_or_default())?;
                let mut headers = HeaderMap::new();
                headers.insert(
                    "accept",
                    HeaderValue::from_static("application/json, text/event-stream"),
                );
                if !key.trim().is_empty() {
                    let mut auth = HeaderValue::try_from(format!("Bearer {}", key.trim()))
                        .map_err(|_| "Invalid MCP key.")?;
                    auth.set_sensitive(true);
                    headers.insert("authorization", auth);
                }
                Ok(Self::Http {
                    client,
                    url,
                    headers,
                })
            }
            Some("stdio") => {
                let exe = app["command"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("Missing MCP command.")?;
                let mut argv = Vec::new();
                if let Some(args) = app.get("args") {
                    for arg in args
                        .as_array()
                        .ok_or("MCP arguments must be an array of strings.")?
                    {
                        argv.push(arg.as_str().ok_or("MCP argument must be a string.")?);
                    }
                }
                let mut child = crate::sandbox::spawn(exe, &argv, None, true)
                    .map_err(|e| format!("Could not start MCP: {e}"))?;
                if let Some(mut errors) = child.stderr.take() {
                    tokio::spawn(async move {
                        let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
                    });
                }
                let reader = BufReader::new(child.stdout.take().ok_or(OFFLINE)?);
                Ok(Self::Stdio {
                    child: Box::new(child),
                    reader,
                    input: Vec::new(),
                })
            }
            _ => Err("Unsupported MCP transport type.".into()),
        }
    }
}

struct Session<'a> {
    transport: Transport<'a>,
    version: &'static str,
    next_id: u64,
    remaining: usize,
    capabilities: Value,
}

fn client_info() -> Value {
    json!({"name":"Codey","version":env!("CODEY_VERSION")})
}

impl Session<'_> {
    fn is_modern_http(&self) -> bool {
        self.version == MODERN && matches!(self.transport, Transport::Http { .. })
    }

    async fn negotiate(&mut self) -> Res<()> {
        let stdio = matches!(self.transport, Transport::Stdio { .. });
        let probe = self.send("server/discover", json!({}), HeaderMap::new());
        let reply = if stdio {
            timeout(Duration::from_secs(4), probe)
                .await
                .unwrap_or(Ok(Value::Null))?
        } else {
            probe.await?
        };
        if let Some(versions) = reply["result"]["supportedVersions"].as_array() {
            if versions.iter().any(|v| v == MODERN) {
                self.capabilities = reply["result"]["capabilities"].clone();
                return Ok(());
            }
            if !versions
                .iter()
                .any(|v| v.as_str().is_some_and(|s| LEGACY.contains(&s)))
            {
                return Err(UNSUPPORTED.into());
            }
        }
        if matches!(reply["error"]["code"].as_i64(), Some(-32022..=-32020)) {
            return Err(UNSUPPORTED.into());
        }
        self.version = LEGACY[0];
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion":self.version,"capabilities":{"elicitation":{}},"clientInfo":client_info()
                }),
                HeaderMap::new(),
            )
            .await?;
        self.version = LEGACY
            .iter()
            .copied()
            .find(|v| init["protocolVersion"] == *v)
            .ok_or(UNSUPPORTED)?;
        self.capabilities = init["capabilities"].clone();
        self.send("notifications/initialized", json!({}), HeaderMap::new())
            .await?;
        Ok(())
    }

    async fn tools(&mut self) -> Res<Value> {
        let mut tools = Vec::new();
        let mut cursors = HashSet::new();
        let mut names = HashSet::new();
        let mut params = json!({});
        loop {
            let page = self.request("tools/list", params, HeaderMap::new()).await?;
            for tool in page["tools"].as_array().ok_or(INVALID)? {
                let name = tool["name"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
                    .ok_or(INVALID)?;
                if self.is_modern_http()
                    && mirror_params(&tool["inputSchema"], &Value::Null, &mut HeaderMap::new())
                        .is_err()
                {
                    continue;
                }
                if !names.insert(name.to_owned()) {
                    return Err("Duplicate MCP tool name.".into());
                }
                if tools.len() >= 2048 {
                    return Err(LARGE.into());
                }
                tools.push(tool.clone());
            }
            let Some(next) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            if cursors.len() >= 64 || !cursors.insert(next.to_owned()) {
                return Err("Invalid MCP pagination.".into());
            }
            params = json!({"cursor":next});
        }
        Ok(Value::Array(tools))
    }

    async fn resources(&mut self) -> Res<Value> {
        let mut resources = Vec::new();
        let mut cursors = HashSet::new();
        let mut uris = HashSet::new();
        let mut params = json!({});
        loop {
            let page = self
                .request("resources/list", params, HeaderMap::new())
                .await?;
            for resource in page["resources"].as_array().ok_or(INVALID)? {
                let uri = resource["uri"]
                    .as_str()
                    .filter(|s| {
                        !s.is_empty() && s.len() <= 2048 && !s.chars().any(char::is_control)
                    })
                    .ok_or(INVALID)?;
                if !uris.insert(uri.to_owned()) {
                    return Err("Duplicate MCP resource URI.".into());
                }
                if resources.len() >= 256 {
                    return Err(LARGE.into());
                }
                resources.push(resource.clone());
            }
            let Some(next) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            if cursors.len() >= 32 || !cursors.insert(next.to_owned()) {
                return Err("Invalid MCP pagination.".into());
            }
            params = json!({"cursor": next});
        }
        Ok(Value::Array(resources))
    }

    async fn prompts(&mut self) -> Res<Value> {
        let mut prompts = Vec::new();
        let mut cursors = HashSet::new();
        let mut names = HashSet::new();
        let mut params = json!({});
        loop {
            let page = self
                .request("prompts/list", params, HeaderMap::new())
                .await?;
            for prompt in page["prompts"].as_array().ok_or(INVALID)? {
                let name = prompt["name"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
                    .ok_or(INVALID)?;
                if !names.insert(name.to_owned()) {
                    return Err("Duplicate MCP prompt name.".into());
                }
                if prompts.len() >= 256 {
                    return Err(LARGE.into());
                }
                prompts.push(prompt.clone());
            }
            let Some(next) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            if cursors.len() >= 32 || !cursors.insert(next.to_owned()) {
                return Err("Invalid MCP pagination.".into());
            }
            params = json!({"cursor": next});
        }
        Ok(Value::Array(prompts))
    }

    async fn request(&mut self, method: &str, params: Value, headers: HeaderMap) -> Res<Value> {
        self.request_inner(method, params, headers, false).await
    }

    async fn request_inner(
        &mut self,
        method: &str,
        params: Value,
        headers: HeaderMap,
        allow_input: bool,
    ) -> Res<Value> {
        let mut reply = self.send(method, params, headers).await?;
        if let Some(code) = reply["error"]["code"].as_i64() {
            return Err(format!("MCP server rejected {method} (JSON-RPC {code})."));
        }
        let result = reply["result"].take();
        if !result.is_object() {
            return Err(INVALID.into());
        }
        if !allow_input && result.get("inputRequests").is_some() {
            return Err("This MCP request requires interactive input.".into());
        }
        Ok(result)
    }

    async fn send(&mut self, method: &str, mut params: Value, mut extra: HeaderMap) -> Res<Value> {
        let notify = method == "notifications/initialized";
        let probe = method == "server/discover";
        let id = self.next_id;
        if self.version == MODERN {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": MODERN,
                "io.modelcontextprotocol/clientInfo": client_info(),
                "io.modelcontextprotocol/clientCapabilities": {"elicitation": {}}
            });
            extra.insert(
                "mcp-method",
                HeaderValue::try_from(method).map_err(|_| INVALID)?,
            );
        }
        let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
        if !notify {
            self.next_id += 1;
            body["id"] = json!(id);
        }
        match &mut self.transport {
            Transport::Http {
                client,
                url,
                headers,
            } => {
                if method != "initialize" {
                    extra.insert(
                        "mcp-protocol-version",
                        HeaderValue::from_static(self.version),
                    );
                }
                let response = client
                    .post(url.clone())
                    .headers(headers.clone())
                    .headers(extra)
                    .json(&body)
                    .send()
                    .await
                    .map_err(|_| OFFLINE)?;
                let status = response.status();
                if !status.is_success() {
                    if probe && matches!(status.as_u16(), 400 | 404 | 405) {
                        return match read_http(response, id, &mut self.remaining).await {
                            Err(e) if e == INVALID => Ok(Value::Null),
                            reply => reply,
                        };
                    }
                    return Err(format!("MCP server returned HTTP {}.", status.as_u16()));
                }
                if notify {
                    return Ok(Value::Null);
                }
                if method == "initialize"
                    && let Some(value) = response.headers().get("mcp-session-id")
                {
                    if value.is_empty() || !value.as_bytes().iter().all(u8::is_ascii_graphic) {
                        return Err(INVALID.into());
                    }
                    let mut session = value.clone();
                    session.set_sensitive(true);
                    headers.insert("mcp-session-id", session);
                }
                let value = read_http(response, id, &mut self.remaining).await?;
                if !probe && !is_response(&value, id) {
                    return Err(INVALID.into());
                }
                Ok(value)
            }
            Transport::Stdio {
                child,
                reader,
                input,
            } => {
                let mut bytes = body.to_string().into_bytes();
                bytes.push(b'\n');
                child
                    .stdin
                    .as_mut()
                    .ok_or(OFFLINE)?
                    .write_all(&bytes)
                    .await
                    .map_err(|_| OFFLINE)?;
                if notify {
                    return Ok(Value::Null);
                }
                loop {
                    if let Some(end) = input.iter().position(|b| *b == b'\n') {
                        let mut line: Vec<u8> = input.drain(..=end).collect();
                        while matches!(line.last(), Some(b'\n' | b'\r')) {
                            line.pop();
                        }
                        if line.iter().all(u8::is_ascii_whitespace) {
                            continue;
                        }
                        let reply: Value = serde_json::from_slice(&line).map_err(|_| INVALID)?;
                        if is_response(&reply, id) || (probe && reply.get("error").is_some()) {
                            return Ok(reply);
                        }
                        continue;
                    }
                    let mut chunk = [0u8; 4096];
                    let n = reader.read(&mut chunk).await.map_err(|_| OFFLINE)?;
                    if n == 0 {
                        return Err(OFFLINE.into());
                    }
                    self.remaining = self.remaining.checked_sub(n).ok_or(LARGE)?;
                    input.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }

    async fn close(self) {
        match self.transport {
            Transport::Http {
                client,
                url,
                headers,
            } if headers.contains_key("mcp-session-id") => {
                let _ = client
                    .delete(url)
                    .headers(headers)
                    .header("mcp-protocol-version", self.version)
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await;
            }
            Transport::Stdio { mut child, .. } => {
                drop(child.stdin.take());
                // kill_on_drop handles abandoned or unresponsive children.
                let _ = timeout(Duration::from_millis(500), child.wait()).await;
            }
            _ => {}
        }
    }
}

fn is_response(value: &Value, id: u64) -> bool {
    value["jsonrpc"] == "2.0" && value["id"] == id && value.get("method").is_none()
}

// Consume only up to the matching response. A server may keep the SSE stream open.
async fn read_http(mut response: reqwest::Response, id: u64, remaining: &mut usize) -> Res<Value> {
    let sse = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
        });
    let mut bytes = Vec::new();
    let mut event = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| OFFLINE)? {
        *remaining = remaining.checked_sub(chunk.len()).ok_or(LARGE)?;
        if !sse {
            bytes.extend_from_slice(&chunk);
            continue;
        }
        for b in chunk {
            if b != b'\n' {
                bytes.push(b);
                continue;
            }
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            if bytes.is_empty() && !event.is_empty() {
                if !event.iter().all(u8::is_ascii_whitespace) {
                    let value: Value = serde_json::from_slice(&event).map_err(|_| INVALID)?;
                    if is_response(&value, id) {
                        return Ok(value);
                    }
                }
                event.clear();
            } else if let Some(data) = bytes.strip_prefix(b"data:") {
                event.extend_from_slice(data);
                event.push(b'\n');
            }
            bytes.clear();
        }
    }
    let value: Value =
        serde_json::from_slice(if sse { &event } else { &bytes }).map_err(|_| INVALID)?;
    if is_response(&value, id) || (value["id"].is_null() && value.get("error").is_some()) {
        Ok(value)
    } else {
        Err(INVALID.into())
    }
}

fn encode(text: &str) -> Res<HeaderValue> {
    let plain = text.trim() == text
        && text
            .bytes()
            .all(|b| b.is_ascii_graphic() || b == b' ' || b == b'\t')
        && !(text.starts_with("=?base64?") && text.ends_with("?="));
    let mut value = if plain {
        HeaderValue::try_from(text)
    } else {
        HeaderValue::try_from(format!("=?base64?{}?=", STANDARD.encode(text)))
    }
    .map_err(|_| INVALID)?;
    value.set_sensitive(true);
    Ok(value)
}

fn mirror_params(schema: &Value, args: &Value, headers: &mut HeaderMap) -> Res<()> {
    if schema.get("x-mcp-header").is_some() {
        return Err(INVALID.into());
    }
    visit_properties(schema, args, headers, &mut HashSet::new())
}

// A header outside a statically reachable property path is an invalid tool definition.
fn has_annotation(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.contains_key("x-mcp-header") || map.values().any(has_annotation),
        Value::Array(items) => items.iter().any(has_annotation),
        _ => false,
    }
}

fn visit_properties(
    schema: &Value,
    args: &Value,
    headers: &mut HeaderMap,
    seen: &mut HashSet<HeaderName>,
) -> Res<()> {
    if let Some(fields) = schema.as_object()
        && fields
            .iter()
            .any(|(k, v)| k != "properties" && has_annotation(v))
    {
        return Err(INVALID.into());
    }
    let Some(props) = schema["properties"].as_object() else {
        return Ok(());
    };
    for (prop, def) in props {
        let arg = &args[prop];
        if let Some(annotation) = def.get("x-mcp-header") {
            let key = annotation
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 256)
                .ok_or(INVALID)?;
            let header = HeaderName::try_from(format!("mcp-param-{key}")).map_err(|_| INVALID)?;
            if seen.len() >= 256
                || !seen.insert(header.clone())
                || !matches!(def["type"].as_str(), Some("string" | "integer" | "boolean"))
            {
                return Err(INVALID.into());
            }
            if !arg.is_null() {
                let value = match def["type"].as_str() {
                    Some("string") => encode(arg.as_str().ok_or(INVALID)?)?,
                    Some("boolean") if arg.is_boolean() => encode(&arg.to_string())?,
                    Some("integer")
                        if arg
                            .as_i64()
                            .is_some_and(|n| n.unsigned_abs() <= 9_007_199_254_740_991) =>
                    {
                        encode(&arg.to_string())?
                    }
                    _ => return Err("MCP data does not match the expected title type.".into()),
                };
                headers.insert(header, value);
            }
        }
        visit_properties(def, arg, headers, seen)?;
    }
    Ok(())
}

fn random_token() -> Res<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not create a secure OAuth session.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn secure_url(raw: &str, allow_query: bool) -> Res<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| "Invalid OAuth URL.")?;
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
    let local = host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if host.is_empty()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || (!allow_query && url.query().is_some())
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err("OAuth requires HTTPS or localhost HTTP.".into());
    }
    Ok(url)
}

async fn read_json_limited(mut response: reqwest::Response, limit: usize) -> Res<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "OAuth response failed.".to_owned())?
    {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err("OAuth response is too large.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid OAuth JSON response.".into())
}

async fn fetch_json(client: &Client, raw: &str) -> Res<Value> {
    let url = secure_url(raw, false)?;
    let response = client
        .get(url)
        .header("accept", "application/json")
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "Could not reach OAuth metadata.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "OAuth metadata returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    read_json_limited(response, 256 * 1024).await
}

fn origin_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    match url.port() {
        Some(port) => format!("{}://{}:{}", url.scheme(), host, port),
        None => format!("{}://{}", url.scheme(), host),
    }
}

fn header_param(header: &str, key: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let position = lower.find(&key.to_ascii_lowercase())?;
    let rest = header[position + key.len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    let value = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next()?
    } else {
        rest.split(',').next()?.trim()
    };
    (!value.is_empty()).then(|| value.to_owned())
}

async fn discover_protected(client: &Client, resource_url: &Url) -> Res<(Value, String)> {
    let mut candidates: Vec<String> = Vec::new();
    let origin = origin_of(resource_url);
    let path = resource_url.path().trim_end_matches('/');
    // A 401 from the MCP endpoint may point directly at the metadata document.
    if let Ok(response) = client
        .post(resource_url.clone())
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", MODERN)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"server/discover","params":{}}))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        && let Some(header) = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .and_then(|text| header_param(text, "resource_metadata"))
    {
        candidates.push(header);
    }
    if !path.is_empty() && path != "/" {
        candidates.push(format!(
            "{origin}/.well-known/oauth-protected-resource{path}"
        ));
    }
    candidates.push(format!("{origin}/.well-known/oauth-protected-resource"));
    candidates.dedup();
    for candidate in candidates {
        let Ok(metadata) = fetch_json(client, &candidate).await else {
            continue;
        };
        let issuer = metadata["authorization_servers"]
            .as_array()
            .and_then(|servers| servers.first())
            .and_then(|value| value.as_str())
            .or_else(|| metadata["authorization_server"].as_str())
            .map(str::to_owned);
        if let Some(issuer) = issuer
            && secure_url(&issuer, false).is_ok()
        {
            return Ok((metadata, issuer));
        }
    }
    Err("Could not discover MCP OAuth metadata. Unauthenticated servers can still use a Bearer token.".into())
}

async fn discover_auth_server(client: &Client, issuer: &str) -> Res<Value> {
    let issuer_url = secure_url(issuer, false)?;
    let origin = origin_of(&issuer_url);
    let issuer_path = issuer_url.path().trim_end_matches('/');
    let mut candidates = Vec::new();
    if issuer_path.is_empty() || issuer_path == "/" {
        candidates.push(format!("{origin}/.well-known/oauth-authorization-server"));
        candidates.push(format!("{origin}/.well-known/openid-configuration"));
    } else {
        candidates.push(format!(
            "{origin}/.well-known/oauth-authorization-server{issuer_path}"
        ));
        candidates.push(format!(
            "{origin}/.well-known/openid-configuration{issuer_path}"
        ));
        candidates.push(format!(
            "{origin}{issuer_path}/.well-known/openid-configuration"
        ));
        candidates.push(format!(
            "{origin}{issuer_path}/.well-known/oauth-authorization-server"
        ));
    }
    candidates.dedup();
    for candidate in candidates {
        let Ok(metadata) = fetch_json(client, &candidate).await else {
            continue;
        };
        let valid_authorize = metadata["authorization_endpoint"]
            .as_str()
            .is_some_and(|url| secure_url(url, true).is_ok());
        let valid_token = metadata["token_endpoint"]
            .as_str()
            .is_some_and(|url| secure_url(url, false).is_ok());
        if valid_authorize && valid_token {
            return Ok(metadata);
        }
    }
    Err("Could not discover the OAuth authorization server metadata.".into())
}

async fn register_client(
    client: &Client,
    endpoint: &str,
    redirect_uri: &str,
) -> Res<(String, String)> {
    let url = secure_url(endpoint, false)?;
    let response = client
        .post(url)
        .header("accept", "application/json")
        .json(&json!({
            "client_name": "Codey",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "Could not register the OAuth client.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "OAuth client registration returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    let metadata = read_json_limited(response, 256 * 1024).await?;
    let client_id = metadata["client_id"]
        .as_str()
        .filter(|value| {
            !value.is_empty() && value.len() <= 512 && value.bytes().all(|b| b.is_ascii_graphic())
        })
        .ok_or("OAuth registration did not return a client_id.")?;
    let client_secret = metadata["client_secret"]
        .as_str()
        .map(|value| value.chars().take(1024).collect())
        .unwrap_or_default();
    Ok((client_id.to_owned(), client_secret))
}

async fn token_request(client: &Client, endpoint: &str, fields: &[(&str, &str)]) -> Res<Value> {
    let url = secure_url(endpoint, false)?;
    let mut form = Url::parse("http://localhost/").unwrap();
    form.query_pairs_mut().extend_pairs(fields.iter().copied());
    let body = form.query().unwrap_or_default().to_owned();
    let response = client
        .post(url)
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|_| "Could not reach the OAuth token endpoint.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "OAuth token request returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    read_json_limited(response, 256 * 1024).await
}

fn valid_oauth_token(value: &str) -> bool {
    !value.is_empty() && value.len() <= 8192 && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn expires_at(token: &Value) -> i64 {
    token["expires_in"]
        .as_i64()
        .filter(|seconds| *seconds > 0 && *seconds <= 365 * 24 * 3600)
        .map(|seconds| chrono::Utc::now().timestamp_millis() + seconds * 1000)
        .unwrap_or(0)
}

fn launch_browser(url: &str) -> Res<()> {
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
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
            return Err("Could not open the default browser.".into());
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| "Could not open the default browser.".into())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = url;
        Err("Could not open the default browser.".into())
    }
}

struct OAuthCallback {
    host: String,
    state: String,
    send: Mutex<Option<oneshot::Sender<Res<String>>>>,
}

#[derive(Deserialize)]
struct OAuthParams {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

async fn oauth_callback(
    State(flow): State<Arc<OAuthCallback>>,
    method: Method,
    headers: AxumHeaders,
    params: std::result::Result<Query<OAuthParams>, QueryRejection>,
) -> Response {
    let invalid = || StatusCode::BAD_REQUEST.into_response();
    if method != Method::GET || !headers.get("host").is_some_and(|h| h == flow.host.as_str()) {
        return invalid();
    }
    let Ok(Query(params)) = params else {
        return invalid();
    };
    if params.state.as_deref() != Some(flow.state.as_str()) {
        return invalid();
    }
    let result = match (params.code.as_deref(), params.error.as_ref()) {
        (Some(code), None) if valid_oauth_token(code) => Ok(code.to_owned()),
        (None, Some(_)) => Err("OAuth sign-in was cancelled.".to_owned()),
        _ => return invalid(),
    };
    let Ok(mut sender) = flow.send.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(sender) = sender.take() else {
        return StatusCode::GONE.into_response();
    };
    let ok = result.is_ok();
    if sender.send(result).is_err() {
        return StatusCode::GONE.into_response();
    }
    let message = if ok {
        "Response received. Return to Codey to finish connecting."
    } else {
        "OAuth sign-in was cancelled."
    };
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Codey</title><body style="font:17px/1.5 system-ui;background:#101012;color:#eee;margin:12vh auto;max-width:34em;padding:2rem"><h1>Codey</h1><p>{message}</p><p>You can close this tab.</p></body></html>"#
    );
    (
        [
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("connection", "close"),
            ("x-content-type-options", "nosniff"),
            (
                "content-security-policy",
                "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            ),
        ],
        Html(html),
    )
        .into_response()
}

pub struct OAuthLogin {
    pub secret: Value,
    pub meta: Value,
    pub bearer: String,
}

/// Browser OAuth 2.1 + PKCE sign-in for a Streamable HTTP MCP server.
pub async fn oauth_login(client: &Client, app: &Value) -> Res<OAuthLogin> {
    let resource_url = endpoint(app["url"].as_str().unwrap_or_default())?;
    let (protected, auth_server) = discover_protected(client, &resource_url).await?;
    let auth_meta = discover_auth_server(client, &auth_server).await?;
    let authorize_endpoint = auth_meta["authorization_endpoint"]
        .as_str()
        .ok_or("OAuth metadata has no authorization_endpoint.")?;
    let token_endpoint = auth_meta["token_endpoint"]
        .as_str()
        .ok_or("OAuth metadata has no token_endpoint.")?;
    let resource = protected["resource"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 2048)
        .unwrap_or(resource_url.as_str())
        .to_owned();
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "Could not open the OAuth callback port.".to_owned())?;
    let host = listener
        .local_addr()
        .map_err(|_| "Could not open the OAuth callback port.".to_owned())?
        .to_string();
    let path = format!("/callback/{}", random_token()?);
    let redirect_uri = format!("http://{host}{path}");
    let state = random_token()?;
    let verifier = random_token()?;
    let configured_id = app["oauthClientId"]
        .as_str()
        .or_else(|| app["clientId"].as_str())
        .unwrap_or("")
        .trim();
    let configured_secret = app["oauthClientSecret"]
        .as_str()
        .or_else(|| app["clientSecret"].as_str())
        .unwrap_or("")
        .trim();
    let (client_id, client_secret) = if !configured_id.is_empty() {
        if configured_id.len() > 512
            || !configured_id
                .bytes()
                .all(|b| b.is_ascii_graphic() || b == b' ')
        {
            return Err("Invalid OAuth client ID.".into());
        }
        (
            configured_id.to_owned(),
            configured_secret.chars().take(1024).collect(),
        )
    } else if let Some(registration) = auth_meta["registration_endpoint"].as_str() {
        register_client(client, registration, &redirect_uri).await?
    } else {
        return Err("This MCP server does not support dynamic OAuth registration. Configure oauthClientId/oauthClientSecret.".into());
    };
    let mut authorize = secure_url(authorize_endpoint, true)?;
    let scope = app["oauthScope"]
        .as_str()
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let supported = protected["scopes_supported"].as_array()?;
            let joined = supported
                .iter()
                .filter_map(|value| value.as_str())
                .take(16)
                .collect::<Vec<_>>()
                .join(" ");
            (!joined.is_empty()).then_some(joined)
        });
    {
        let mut query = authorize.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("state", &state)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &resource);
        if let Some(scope) = &scope {
            query.append_pair("scope", scope);
        }
    }
    let target = authorize.as_str().to_owned();
    tokio::task::spawn_blocking(move || launch_browser(&target))
        .await
        .map_err(|_| "Could not open the default browser.".to_owned())??;
    let (send, receive) = oneshot::channel();
    let callback_state = Arc::new(OAuthCallback {
        host: host.clone(),
        state: state.clone(),
        send: Mutex::new(Some(send)),
    });
    let router = Router::new()
        .route(&path, get(oauth_callback))
        .with_state(callback_state);
    let done = CancellationToken::new();
    let _drop = done.clone().drop_guard();
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(done.clone().cancelled_owned())
        .into_future();
    tokio::pin!(server);
    let code = timeout(Duration::from_secs(300), async {
        tokio::select! {
            _ = &mut server => Err("OAuth callback server stopped.".to_owned()),
            response = receive => response.map_err(|_| "OAuth callback was cancelled.".to_owned())?,
        }
    })
    .await
    .map_err(|_| "Timed out after 5 minutes waiting for OAuth sign-in.".to_owned())??;
    done.cancel();
    let _ = timeout(Duration::from_millis(500), server).await;
    let mut fields: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect_uri),
        ("client_id", &client_id),
        ("code_verifier", &verifier),
        ("resource", &resource),
    ];
    if !client_secret.is_empty() {
        fields.push(("client_secret", &client_secret));
    }
    let token = token_request(client, token_endpoint, &fields).await?;
    let access = token["access_token"]
        .as_str()
        .filter(|value| valid_oauth_token(value))
        .ok_or("OAuth token response is missing access_token.")?
        .to_owned();
    let refresh = token["refresh_token"]
        .as_str()
        .filter(|value| valid_oauth_token(value))
        .unwrap_or("")
        .to_owned();
    let expires = expires_at(&token);
    let secret = json!({
        "kind": "mcp_oauth",
        "access": access,
        "refresh": refresh,
        "expiresAt": expires,
        "tokenEndpoint": token_endpoint,
        "clientId": client_id,
        "clientSecret": client_secret,
        "resource": resource,
    });
    let meta = json!({
        "issuer": auth_server,
        "authorizationEndpoint": authorize_endpoint,
        "tokenEndpoint": token_endpoint,
        "registrationEndpoint": auth_meta["registration_endpoint"],
        "resource": resource,
    });
    Ok(OAuthLogin {
        bearer: access,
        secret,
        meta,
    })
}

/// Return a valid bearer token, refreshing an expired MCP OAuth secret when
/// possible. Returns the updated secret JSON alongside a new token.
pub async fn fresh_credential(
    client: &Client,
    app: &Value,
    stored: &str,
) -> Res<(String, Option<String>)> {
    let Ok(parsed) = serde_json::from_str::<Value>(stored.trim()) else {
        return Ok((stored.trim().to_owned(), None));
    };
    if parsed["kind"] != "mcp_oauth" {
        return Ok((stored.trim().to_owned(), None));
    }
    let access = parsed["access"].as_str().unwrap_or("").to_owned();
    let expires = parsed["expiresAt"].as_i64().unwrap_or(0);
    let now = chrono::Utc::now().timestamp_millis();
    if !access.is_empty() && (expires == 0 || now + 30_000 < expires) {
        return Ok((access, None));
    }
    let refresh = parsed["refresh"].as_str().unwrap_or("").to_owned();
    if refresh.is_empty() {
        return Ok((access, None));
    }
    let token_endpoint = parsed["tokenEndpoint"]
        .as_str()
        .or_else(|| app["oauth"]["tokenEndpoint"].as_str())
        .ok_or("OAuth token endpoint is missing.")?;
    let client_id = parsed["clientId"].as_str().unwrap_or("");
    let client_secret = parsed["clientSecret"].as_str().unwrap_or("");
    let resource = parsed["resource"].as_str().unwrap_or("");
    let mut fields: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", &refresh),
        ("client_id", client_id),
    ];
    if !client_secret.is_empty() {
        fields.push(("client_secret", client_secret));
    }
    if !resource.is_empty() {
        fields.push(("resource", resource));
    }
    let token = token_request(client, token_endpoint, &fields).await?;
    let new_access = token["access_token"]
        .as_str()
        .filter(|value| valid_oauth_token(value))
        .ok_or("OAuth refresh did not return an access_token.")?
        .to_owned();
    let new_refresh = token["refresh_token"]
        .as_str()
        .filter(|value| valid_oauth_token(value))
        .map(str::to_owned)
        .unwrap_or(refresh);
    let expires = expires_at(&token);
    let mut updated = parsed;
    updated["access"] = json!(new_access);
    updated["refresh"] = json!(new_refresh);
    updated["expiresAt"] = json!(expires);
    Ok((new_access, Some(updated.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::post,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    async fn serve(router: Router) -> (Client, Value) {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", socket.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        (client, json!({"type":"mcp","url":url}))
    }

    #[test]
    fn endpoints() {
        for url in [
            "https://example.org/mcp",
            "http://localhost:8181/",
            "http://[::1]/",
            "http://127.0.0.1/",
        ] {
            assert!(endpoint(url).is_ok());
        }
        for url in [
            "file:///foo",
            "http://localhost.example/",
            "http://localhost@example.org",
            "https://example.org/?token=1",
            "https://me:secret@example.org/",
        ] {
            assert!(endpoint(url).is_err());
        }
    }

    #[tokio::test]
    async fn modern_list_rejects_ambiguous_header_definitions() {
        async fn handle(Json(body): Json<Value>) -> Json<Value> {
            let result = if body["method"] == "server/discover" {
                json!({"supportedVersions":[MODERN]})
            } else {
                json!({"tools":[
                    {"name":"duplicate","inputSchema":{"properties":{
                        "a":{"type":"integer","x-mcp-header":"Region"},
                        "b":{"type":"string","x-mcp-header":"region"}
                    }}},
                    {"name":"dynamic","inputSchema":{"properties":{
                        "a":{"type":"array","items":{"type":"string","x-mcp-header":"zone"}}
                    }}},
                    {"name":"simple","inputSchema":{"type":"object"}}
                ]})
            };
            Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
        }
        let (client, app) = serve(Router::new().route("/mcp", post(handle))).await;
        let result = list(&client, &app, "").await.unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["name"], "simple");
    }

    #[tokio::test]
    async fn modern_http_call_with_nested_header() {
        async fn handle(h: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
            assert_eq!(h["mcp-protocol-version"], MODERN);
            assert_eq!(h["mcp-method"], body["method"].as_str().unwrap());
            assert_eq!(
                body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
                MODERN
            );
            assert_eq!(h["authorization"], "Bearer test-token");
            let result = match body["method"].as_str().unwrap() {
                "server/discover" => {
                    json!({"supportedVersions":[MODERN],"capabilities":{"tools":{}}})
                }
                "tools/call" => {
                    assert_eq!(h["mcp-name"], "weather");
                    assert_eq!(h["mcp-param-place"], "=?base64?SGVsbG8sIOS4lueVjA==?=");
                    assert_eq!(body["params"]["arguments"]["city"]["name"], "Hello, 世界");
                    json!({"content":[{"type":"text","text":"OK"}]})
                }
                _ => panic!("Unexpected method"),
            };
            Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
        }
        let (client, mut app) = serve(Router::new().route("/mcp", post(handle))).await;
        app["tools"] = json!([{"name":"weather","inputSchema":{"properties":{
            "city":{"properties":{"name":{"type":"string","x-mcp-header":"Place"}}}
        }}}]);
        let result = call(
            &client,
            &app,
            "test-token",
            "weather",
            json!({"city":{"name":"Hello, 世界"}}),
        )
        .await
        .unwrap();
        assert_eq!(result["content"][0]["text"], "OK");
    }

    #[tokio::test]
    async fn modern_input_required_mrtr_and_prompt() {
        async fn handle(Json(body): Json<Value>) -> Json<Value> {
            let result = match body["method"].as_str().unwrap() {
                "server/discover" => json!({
                    "supportedVersions":[MODERN],
                    "capabilities":{"tools":{},"prompts":{}}
                }),
                "tools/call" => {
                    if body["params"].get("inputResponses").is_none() {
                        assert!(body["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"]["elicitation"].is_object());
                        json!({
                            "resultType":"input_required",
                            "inputRequests":{"confirm":{
                                "type":"elicitation",
                                "message":"Delete 3 files?",
                                "schema":{"type":"boolean"}
                            }},
                            "requestState":"state-1"
                        })
                    } else {
                        assert_eq!(body["params"]["inputResponses"]["confirm"], true);
                        assert_eq!(body["params"]["requestState"], "state-1");
                        json!({"content":[{"type":"text","text":"deleted"}]})
                    }
                }
                "prompts/get" => {
                    assert_eq!(body["params"]["name"], "hello");
                    assert_eq!(body["params"]["arguments"]["name"], "Codey");
                    json!({"messages":[{"role":"user","content":{"type":"text","text":"Hi Codey"}}]})
                }
                _ => panic!("Unexpected method"),
            };
            Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
        }
        let (client, mut app) = serve(Router::new().route("/mcp", post(handle))).await;
        app["tools"] = json!([{"name":"cleanup","inputSchema":{"type":"object"}}]);
        app["prompts"] = json!([{"name":"hello"}]);
        let first = call_step(&client, &app, "", "cleanup", json!({}), None, None)
            .await
            .unwrap();
        let (requests, state) = input_required(&first).unwrap().unwrap();
        assert_eq!(requests["confirm"]["message"], "Delete 3 files?");
        assert_eq!(state, "state-1");
        let done = call_step(
            &client,
            &app,
            "",
            "cleanup",
            json!({}),
            Some(&state),
            Some(&json!({"confirm":true})),
        )
        .await
        .unwrap();
        assert_eq!(done["content"][0]["text"], "deleted");
        assert!(call(&client, &app, "", "cleanup", json!({})).await.is_err());
        assert!(
            input_required(&json!({
                "resultType":"input_required",
                "inputRequests":{"x":{"type":"sampling"}}
            }))
            .is_err()
        );
        let prompt_result = prompt(&client, &app, "", "hello", json!({"name":"Codey"}))
            .await
            .unwrap();
        assert_eq!(prompt_result["messages"][0]["content"]["text"], "Hi Codey");
    }

    #[tokio::test]
    async fn legacy_sse_paging_and_session_cleanup() {
        async fn handle(h: HeaderMap, Json(body): Json<Value>) -> Response {
            if body["method"] == "server/discover" {
                return StatusCode::BAD_REQUEST.into_response();
            }
            let id = &body["id"];
            if body["method"] == "initialize" {
                return (
                    [("mcp-session-id", "my-session")],
                    Json(json!({
                        "jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-06-18"}
                    })),
                )
                    .into_response();
            }
            assert_eq!(h["mcp-session-id"], "my-session");
            assert_eq!(h["mcp-protocol-version"], "2025-06-18");
            if body["method"] == "notifications/initialized" {
                assert!(body.get("id").is_none());
                return StatusCode::ACCEPTED.into_response();
            }
            assert_eq!(body["method"], "tools/list");
            let page = if body["params"]["cursor"] == "after" {
                json!({"tools":[{"name":"xyz","inputSchema":{"type":"object"}}]})
            } else {
                json!({"tools":[{"name":"abc","inputSchema":{"type":"object"}}],"nextCursor":"after"})
            };
            let msg = json!({"jsonrpc":"2.0","id":id,"result":page});
            let sse = format!(
                ": ping\r\n\r\ndata:\r\n\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\r\n\r\ndata: {msg}\r\n\r\n"
            );
            ([("content-type", "text/event-stream; charset=utf-8")], sse).into_response()
        }
        let count = Arc::new(AtomicUsize::new(0));
        let deleted = count.clone();
        let router = Router::new().route(
            "/mcp",
            post(handle).delete(move |h: HeaderMap| async move {
                assert_eq!(h["mcp-session-id"], "my-session");
                deleted.fetch_add(1, Ordering::Relaxed);
                StatusCode::NO_CONTENT
            }),
        );
        let (client, app) = serve(router).await;
        let result = list(&client, &app, "").await.unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0]["name"], "abc");
        assert_eq!(result[1]["name"], "xyz");
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn legacy_stdio_discovery_and_call() {
        let fixture = r#"
            let ready = false
            require('node:readline').createInterface({input:process.stdin}).on('line', line => {
                const {method, id, params} = JSON.parse(line)
                const send = obj => console.log(JSON.stringify({jsonrpc:'2.0',id,...obj}))
                if (method === 'server/discover') return send({error:{code:-32601}})
                if (method === 'initialize') return send({result:{protocolVersion:'2025-11-25'}})
                if (method === 'notifications/initialized') {ready=true; return}
                if (!ready) return send({error:{code:-1}})
                if (method === 'tools/list') return send({result:{tools:[{name:'echo',inputSchema:{type:'object'}}]}})
                if (method === 'tools/call') return send({result:{content:[{type:'text',text:params.arguments.text}]}})
            })
        "#;
        let client = Client::new();
        let app = json!({"type":"stdio","command":"node","args":["-e",fixture]});
        let tools = list(&client, &app, "").await.unwrap();
        assert_eq!(tools[0]["name"], "echo");
        let result = call(&client, &app, "", "echo", json!({"text":"Xin chào\nCodey"}))
            .await
            .unwrap();
        assert_eq!(result["content"][0]["text"], "Xin chào\nCodey");
    }

    #[tokio::test]
    async fn modern_discover_resources_and_read_resource() {
        async fn handle(Json(body): Json<Value>) -> Json<Value> {
            let result = match body["method"].as_str().unwrap() {
                "server/discover" => {
                    json!({"supportedVersions":[MODERN],"capabilities":{"tools":{},"resources":{},"prompts":{}}})
                }
                "tools/list" => json!({"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}),
                "resources/list" => json!({"resources":[
                    {"uri":"file:///sample","name":"Sample","mimeType":"text/plain"}
                ]}),
                "prompts/list" => json!({"prompts":[{"name":"hello","description":"Greeting"}]}),
                "resources/read" => {
                    assert_eq!(body["params"]["uri"], "file:///sample");
                    json!({"contents":[{"uri":"file:///sample","mimeType":"text/plain","text":"resource body"}]})
                }
                _ => panic!("Unexpected method"),
            };
            Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
        }
        let (client, app) = serve(Router::new().route("/mcp", post(handle))).await;
        let found = discover(&client, &app, "").await.unwrap();
        assert_eq!(found["tools"].as_array().unwrap().len(), 1);
        assert_eq!(found["resources"][0]["uri"], "file:///sample");
        assert_eq!(found["prompts"][0]["name"], "hello");
        let listed = resources(&client, &app, "").await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        let read = read_resource(&client, &app, "", "file:///sample")
            .await
            .unwrap();
        assert_eq!(read["contents"][0]["text"], "resource body");
        assert!(read_resource(&client, &app, "", "").await.is_err());
        assert!(read_resource(&client, &app, "", "bad\nuri").await.is_err());
    }

    #[tokio::test]
    async fn discover_skips_tools_list_when_capability_is_absent() {
        async fn handle(Json(body): Json<Value>) -> Json<Value> {
            let method = body["method"].as_str().unwrap();
            assert_ne!(method, "tools/list", "tools capability is absent");
            let result = match method {
                "server/discover" => json!({
                    "supportedVersions": [MODERN],
                    "capabilities": {"resources": {}}
                }),
                "resources/list" => json!({
                    "resources": [{"uri": "file:///sample", "name": "Sample"}]
                }),
                _ => panic!("Unexpected method {method}"),
            };
            Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
        }
        let (client, app) = serve(Router::new().route("/mcp", post(handle))).await;
        let found = discover(&client, &app, "").await.unwrap();
        assert!(found["tools"].as_array().unwrap().is_empty());
        assert_eq!(found["resources"][0]["uri"], "file:///sample");
        assert!(found["prompts"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn oauth_discovery_registration_exchange_and_refresh() {
        use axum::{Json, Router, body::Bytes, http::StatusCode, routing::get};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let base_meta = base.clone();
        let base_endpoint = base.clone();
        let refreshes = Arc::new(AtomicUsize::new(0));
        let refresh_count = refreshes.clone();
        let router = Router::new()
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                get(move || async move {
                    Json(json!({
                        "resource": format!("{base_meta}/mcp"),
                        "authorization_servers": [base_meta],
                        "scopes_supported": ["read"]
                    }))
                }),
            )
            .route(
                "/.well-known/oauth-authorization-server",
                get(move || {
                    let base = base_endpoint.clone();
                    async move {
                        Json(json!({
                            "authorization_endpoint": format!("{base}/authorize"),
                            "token_endpoint": format!("{base}/token"),
                            "registration_endpoint": format!("{base}/register")
                        }))
                    }
                }),
            )
            .route(
                "/register",
                post(|Json(body): Json<Value>| async move {
                    assert_eq!(body["client_name"], "Codey");
                    assert!(
                        body["redirect_uris"][0]
                            .as_str()
                            .unwrap()
                            .contains("/callback/")
                    );
                    Json(json!({"client_id":"client-123","client_secret":"secret-456"}))
                }),
            )
            .route(
                "/token",
                post(move |body: Bytes| {
                    let count = refresh_count.clone();
                    async move {
                        let text = String::from_utf8(body.to_vec()).unwrap();
                        let parsed = Url::parse(&format!("http://localhost/?{text}")).unwrap();
                        let pairs: std::collections::HashMap<String, String> = parsed
                            .query_pairs()
                            .map(|(k, v)| (k.into_owned(), v.into_owned()))
                            .collect();
                        if pairs.get("grant_type").map(String::as_str) == Some("refresh_token") {
                            count.fetch_add(1, Ordering::Relaxed);
                            assert_eq!(
                                pairs.get("refresh_token").map(String::as_str),
                                Some("old-refresh")
                            );
                            assert_eq!(
                                pairs.get("client_id").map(String::as_str),
                                Some("client-123")
                            );
                            assert_eq!(
                                pairs.get("client_secret").map(String::as_str),
                                Some("secret-456")
                            );
                            Json(json!({
                                "access_token":"refreshed-access",
                                "refresh_token":"new-refresh",
                                "expires_in":3600
                            }))
                        } else {
                            assert_eq!(
                                pairs.get("grant_type").map(String::as_str),
                                Some("authorization_code")
                            );
                            assert_eq!(pairs.get("code").map(String::as_str), Some("code-abc"));
                            assert!(pairs.get("code_verifier").is_some_and(|v| v.len() >= 20));
                            Json(json!({
                                "access_token":"code-access",
                                "refresh_token":"code-refresh",
                                "expires_in":3600
                            }))
                        }
                    }
                }),
            )
            .route("/mcp", post(|| async { StatusCode::UNAUTHORIZED }));
        tokio::spawn(async move {
            axum::serve(socket, router).await.unwrap();
        });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let resource = Url::parse(&format!("{base}/mcp")).unwrap();
        let (protected, issuer) = discover_protected(&client, &resource).await.unwrap();
        assert_eq!(protected["scopes_supported"][0], "read");
        assert_eq!(issuer, base);
        let meta = discover_auth_server(&client, &issuer).await.unwrap();
        let (client_id, client_secret) = register_client(
            &client,
            meta["registration_endpoint"].as_str().unwrap(),
            &format!("{base}/callback/random"),
        )
        .await
        .unwrap();
        assert_eq!(client_id, "client-123");
        assert_eq!(client_secret, "secret-456");
        let token = token_request(
            &client,
            meta["token_endpoint"].as_str().unwrap(),
            &[
                ("grant_type", "authorization_code"),
                ("code", "code-abc"),
                ("client_id", &client_id),
                (
                    "code_verifier",
                    "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
                ),
            ],
        )
        .await
        .unwrap();
        assert_eq!(token["access_token"], "code-access");
        let app = json!({"type":"mcp","url":format!("{base}/mcp")});
        let expired = json!({
            "kind":"mcp_oauth",
            "access":"old-access",
            "refresh":"old-refresh",
            "expiresAt": 1,
            "tokenEndpoint": format!("{base}/token"),
            "clientId": "client-123",
            "clientSecret": "secret-456",
            "resource": format!("{base}/mcp")
        })
        .to_string();
        let (bearer, updated) = fresh_credential(&client, &app, &expired).await.unwrap();
        assert_eq!(bearer, "refreshed-access");
        let updated = updated.expect("updated secret");
        assert!(updated.contains("refreshed-access"));
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
        let (cached, unchanged) = fresh_credential(&client, &app, &updated).await.unwrap();
        assert_eq!(cached, "refreshed-access");
        assert!(unchanged.is_none());
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
        let plain = fresh_credential(&client, &app, "plain-token")
            .await
            .unwrap();
        assert_eq!(plain, ("plain-token".to_owned(), None));
    }
}
