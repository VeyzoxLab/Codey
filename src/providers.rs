//! Stateless provider adapters. Conversation history belongs to the caller.
//! Keep `Reply::message` in memory for the current tool loop only: it can contain
//! opaque replay data (e.g. signed Gemini parts or encrypted Responses items).

use crate::catalog::{Model, valid_effort};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Method, RequestBuilder, Response, Url, header::HeaderValue};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;
const MAX_RESPONSE: usize = 16 * 1024 * 1024;
const BAD_RESPONSE: &str = "Provider response was malformed.";
pub const BAD_CALL: &str = "Model returned an invalid tool call. No tool was executed.";
/// Prefix shared by harness repair detection; detail is appended in parentheses.
pub const BAD_CALL_PREFIX: &str = "Model returned an invalid tool call";
const TRUNCATED: &str =
    "Response was truncated or exceeded limits. Try again with a shorter request.";

#[derive(Debug)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

pub struct Reply {
    pub text: String,
    pub thinking: String,
    pub calls: Vec<Call>,
    pub message: Value,
    pub usage: crate::usage::TokenUsage,
    pub truncated: bool,
}

/// Versioned API roots. Never route an unrecognized provider to a fallback service.
pub fn default_base(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com/v1",
        "gemini" | "google" => "https://generativelanguage.googleapis.com/v1beta",
        "together" => "https://api.together.ai/v1",
        "cerebras" => "https://api.cerebras.ai/v1",
        "fireworks" => "https://api.fireworks.ai/inference/v1",
        "vercel" => "https://ai-gateway.vercel.sh/v1",
        "huggingface" => "https://router.huggingface.co/v1",
        "nvidia" => "https://integrate.api.nvidia.com/v1",
        "zai" => "https://api.z.ai/api/paas/v4",
        "moonshot" => "https://api.moonshot.ai/v1",
        "lmstudio" => "http://127.0.0.1:1234/v1",
        "ollama" => "http://127.0.0.1:11434/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "groq" => "https://api.groq.com/openai/v1",
        "deepseek" => "https://api.deepseek.com",
        "xai" => "https://api.x.ai/v1",
        "perplexity" => "https://api.perplexity.ai",
        "deepinfra" => "https://api.deepinfra.com/v1/openai",
        "siliconcloud" => "https://api.siliconflow.com/v1",
        "cohere" => "https://api.cohere.ai/compatibility/v1",
        "minimax" => "https://api.minimax.io/v1",
        "qwen" => "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "commandcode" => "https://api.commandcode.ai/provider/v1",
        "opencode" => "https://opencode.ai/zen/v1",
        "sambanova" => "https://api.sambanova.ai/v1",
        "nebius" => "https://api.tokenfactory.nebius.com/v1",
        "novita" => "https://api.novita.ai/openai/v1",
        "hyperbolic" => "https://api.hyperbolic.xyz/v1",
        "friendli" => "https://api.friendli.ai/serverless/v1",
        "chutes" => "https://llm.chutes.ai/v1",
        "baseten" => "https://inference.baseten.co/v1",
        "stepfun" => "https://api.stepfun.com/v1",
        "ai21" => "https://api.ai21.com/studio/v1",
        "doubao" => "https://ark.cn-beijing.volces.com/api/v3",
        "vllm" => "http://127.0.0.1:8000/v1",
        "openwebui" => "http://127.0.0.1:3000/api",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Api {
    Responses,
    Claude,
    Gemini,
    Chat,
}

/// Count the entire conversation, not just the latest message. The API
/// transports use the original base64; the CLI consumes the decoded bytes.
#[derive(Default)]
pub(crate) struct Images {
    count: usize,
    bytes: usize,
}

pub(crate) struct Image<'a> {
    mime: &'static str,
    data_url: &'a str,
    encoded: &'a str,
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

impl Images {
    pub fn read<'a>(&mut self, m: &'a Value) -> Result<Vec<Image<'a>>> {
        const MAX_IMAGE: usize = 5 * 1024 * 1024;
        const BAD: &str = "Invalid image. Use a PNG, JPEG, or WebP file.";
        if m["images"].is_null() || m["role"] != "user" {
            return Ok(Vec::new());
        }
        let files = m["images"].as_array().ok_or(BAD)?;
        self.count += files.len();
        if self.count > 32 {
            return Err("A conversation can send at most 32 images. Start a new chat.".into());
        }
        let mut images = Vec::with_capacity(files.len());
        for file in files {
            let data_url = file["data"].as_str().ok_or(BAD)?;
            let (prefix, encoded) = data_url.split_once(',').ok_or(BAD)?;
            let (mime, extension) = match prefix {
                "data:image/png;base64" => ("image/png", "png"),
                "data:image/jpeg;base64" => ("image/jpeg", "jpg"),
                "data:image/webp;base64" => ("image/webp", "webp"),
                _ => return Err(BAD.into()),
            };
            if encoded.len() > MAX_IMAGE.div_ceil(3) * 4 {
                return Err("Each image must be at most 5 MiB.".into());
            }
            let bytes = STANDARD.decode(encoded).map_err(|_| BAD)?;
            let valid = match extension {
                "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "jpg" => bytes.starts_with(b"\xff\xd8\xff"),
                _ => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            };
            if !valid {
                return Err(BAD.into());
            }
            if bytes.len() > MAX_IMAGE {
                return Err("Each image must be at most 5 MiB.".into());
            }
            self.bytes += bytes.len();
            if self.bytes > MAX_IMAGE * 3 {
                return Err(
                    "Total image size exceeds 15 MiB. Start a new chat or reduce image size."
                        .into(),
                );
            }
            images.push(Image {
                mime,
                data_url,
                encoded,
                extension,
                bytes,
            });
        }
        Ok(images)
    }

    fn parts(&mut self, api: Api, message: &Value) -> Result<Vec<Value>> {
        let images = self.read(message)?;
        Ok(images.into_iter().map(|image| match api {
            Api::Responses => json!({"type":"input_image","image_url":image.data_url}),
            Api::Chat => json!({"type":"image_url","image_url":{"url":image.data_url}}),
            Api::Claude => json!({"type":"image","source":{"type":"base64","media_type":image.mime,"data":image.encoded}}),
            Api::Gemini => json!({"inlineData":{"mimeType":image.mime,"data":image.encoded}}),
        }).collect())
    }

    fn openai_content(&mut self, api: Api, message: &Value) -> Result<Value> {
        let mut parts = self.parts(api, message)?;
        let text = &message["content"];
        if parts.is_empty() {
            return Ok(text.clone());
        }
        if !string(text).is_empty() {
            let kind = if api == Api::Responses {
                "input_text"
            } else {
                "text"
            };
            parts.push(json!({"type": kind, "text":text}));
        }
        Ok(Value::Array(parts))
    }
}

struct Endpoint {
    api: Api,
    base: String,
    google: bool,
}

impl Endpoint {
    fn new(provider: &str, base: &str) -> Result<Self> {
        let api = match provider {
            "githubmodels" => {
                return Err("GitHub Models is no longer available. Choose another account.".into());
            }
            "openai" | "xai" => Api::Responses,
            "anthropic" => Api::Claude,
            "google" if !base.is_empty() => {
                return Err("Google OAuth only uses the official URL.".into());
            }
            "gemini" | "google" => Api::Gemini,
            "compatible" => Api::Chat,
            _ if default_base(provider).is_some() => Api::Chat,
            _ => return Err("Provider is not supported yet.".into()),
        };
        let base = if base.trim().is_empty() {
            default_base(provider).ok_or("Enter the API base URL.")?
        } else {
            base.trim()
        };
        let url = Url::parse(base).map_err(|_| "Invalid API base URL.")?;
        let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
        let local = host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !(url.scheme() == "https" || (url.scheme() == "http" && local))
            || host.is_empty()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.query().is_some()
        {
            return Err("Use HTTPS or localhost HTTP. Do not place keys in the URL.".into());
        }
        Ok(Self {
            api,
            google: provider == "google",
            base: url.as_str().trim_end_matches('/').into(),
        })
    }

    fn path(&self, model: &str) -> Result<String> {
        if model.is_empty() || model.len() > 512 || model.chars().any(char::is_control) {
            return Err("Invalid model name.".into());
        }
        Ok(match self.api {
            Api::Responses => "responses".into(),
            Api::Claude => "messages".into(),
            Api::Chat => "chat/completions".into(),
            Api::Gemini => {
                let id = model.strip_prefix("models/").unwrap_or(model);
                if id.is_empty()
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err("Invalid Gemini model name.".into());
                }
                format!("models/{id}:streamGenerateContent?alt=sse")
            }
        })
    }

    fn request(
        &self,
        client: &Client,
        method: Method,
        path: &str,
        key: &str,
    ) -> Result<RequestBuilder> {
        let req = client.request(method, format!("{}/{path}", self.base));
        let key = key.trim();
        if self.google {
            let auth: Value = serde_json::from_str(key).map_err(|_| "Google sign-in required.")?;
            let token = crate::field(&auth, "token");
            let project = crate::field(&auth, "project");
            if token.is_empty() || project.is_empty() {
                return Err("Google sign-in required.".into());
            }
            return Ok(req
                .bearer_auth(token)
                .header("x-goog-user-project", project));
        }
        let (header, value) = match self.api {
            Api::Claude => ("x-api-key", key.to_owned()),
            Api::Gemini => ("x-goog-api-key", key.to_owned()),
            _ if key.is_empty() => return Ok(req),
            _ => ("authorization", format!("Bearer {key}")),
        };
        let mut value = HeaderValue::try_from(value).map_err(|_| "Invalid API key.")?;
        value.set_sensitive(true);
        let req = req.header(header, value);
        Ok(if self.api == Api::Claude {
            req.header("anthropic-version", "2023-06-01")
        } else {
            req
        })
    }
}

// Never log or forward upstream errors: they can echo prompts, keys or full URLs.
mod retry;
pub use retry::complete_with_retry;

const CONNECT: &str =
    "Could not connect. Check the URL, network connection, or local model service.";
const TIMEOUT: &str = "Provider did not respond in time. Please try again.";
const STALLED: &str = "Provider stream stalled while waiting for the next chunk.";
const INTERRUPTED: &str = "Connection to the provider was interrupted.";
fn network_error(err: reqwest::Error) -> String {
    if err.is_connect() {
        CONNECT
    } else if err.is_timeout() {
        TIMEOUT
    } else {
        INTERRUPTED
    }
    .into()
}

async fn send(req: RequestBuilder, model: Option<&str>, has_images: bool) -> Result<Response> {
    let res = req.send().await.map_err(network_error)?;
    if res.status().is_success() {
        return Ok(res);
    }
    let status = res.status().as_u16();
    let hint = match status {
        300..=399 => "The URL redirected. Use the direct API base URL.",
        400 | 415 | 422 if has_images => {
            "Check whether the model supports images, reduce image size, or try a new chat."
        }
        401 | 403 => "Check the API key and model permissions on your account.",
        402 => "This account needs more API credits.",
        404 if model.is_none() => {
            "No model list at this URL. Check the base URL or enter a model ID manually."
        }
        404 => "Check the model name and API base URL.",
        413 if has_images => "Payload too large. Reduce image size or start a new chat.",
        413 => "Context too long. Start a new conversation.",
        429 => "Quota exceeded or too many requests. Try again later.",
        500..=599 => "Model service is temporarily unavailable.",
        _ => "Check the model name, context length, and tool-calling support.",
    };
    let mut detail = match model {
        Some(id) => format!("HTTP {status} · {id} · {hint}"),
        None => format!("HTTP {status} · {hint}"),
    };
    if (status == 429 || (500..=599).contains(&status))
        && let Some(secs) = res
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|secs| *secs <= 600)
    {
        detail.push_str(&format!(" · retry-after={secs}"));
    }
    Err(detail)
}

fn check_size(n: usize) -> Result<()> {
    if n > MAX_RESPONSE {
        return Err("Response exceeded 16 MiB limit.".into());
    }
    Ok(())
}

/// A read-only discovery request. Some compatible servers support chat only.
pub async fn list_models(
    client: &Client,
    provider: &str,
    base_url: &str,
    key: &str,
) -> Result<Vec<Model>> {
    let endpoint = Endpoint::new(provider, base_url)?;
    let path = match endpoint.api {
        Api::Claude => "models?limit=100",
        Api::Gemini => "models?pageSize=1000",
        _ => "models",
    };
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    let mut next = None;
    let mut total = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let mut request = endpoint.request(client, Method::GET, path, key)?;
        if let Some(pair) = next {
            request = request.query(&[pair]);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("Timed out loading model list.".into());
        }
        let mut res = send(request.timeout(remaining), None, false).await?;
        let mut data = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(network_error)? {
            total += chunk.len();
            check_size(total)?;
            data.extend_from_slice(&chunk);
        }
        let page: Value = serde_json::from_slice(&data).map_err(|_| BAD_RESPONSE)?;
        let Some((key, cursor)) = model_page(&endpoint, &page, &mut models)? else {
            break;
        };
        if cursor.len() > 4096 || seen.len() >= 64 || !seen.insert(cursor.to_owned()) {
            return Err(BAD_RESPONSE.into());
        }
        next = Some((key, cursor.to_owned()));
    }
    // Preserve the first entry for IDs that repeat across catalog pages.
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    if provider == "openrouter" {
        models.iter_mut().for_each(Model::openrouter_options);
    }
    Ok(models)
}

// Only follow cursors on the original endpoint, never a provider-supplied URL.
fn model_page<'a>(
    endpoint: &Endpoint,
    json: &'a Value,
    models: &mut Vec<Model>,
) -> Result<Option<(&'static str, &'a str)>> {
    let items = json
        .get("data")
        .or_else(|| json.get("models"))
        .and_then(Value::as_array)
        .ok_or(BAD_RESPONSE)?;
    for item in items {
        if item["supportedGenerationMethods"]
            .as_array()
            .is_some_and(|methods| !methods.iter().any(|m| m == "generateContent"))
        {
            continue;
        }
        if let Some(name) = item["id"].as_str().or_else(|| item["name"].as_str()) {
            let name = if endpoint.api == Api::Gemini {
                name.strip_prefix("models/").unwrap_or(name)
            } else {
                name
            };
            if name == name.trim() && !name.starts_with('-') && endpoint.path(name).is_ok() {
                models.push(Model::from_metadata(name, item));
            }
        }
    }
    Ok(match endpoint.api {
        Api::Gemini => json["nextPageToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| ("pageToken", s)),
        Api::Claude if json["has_more"] == true => Some((
            "after_id",
            json["last_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(BAD_RESPONSE)?,
        )),
        _ => None,
    })
}

fn tools_for(api: Api, tools: &[Value]) -> Value {
    let mut list: Vec<Value> = tools.iter().map(|t| {
        let name = &t["name"];
        let description = t["description"].as_str().unwrap_or_default();
        let schema = &t["inputSchema"];
        match api {
            Api::Claude => json!({"name":name,"description":description,"input_schema":schema}),
            Api::Gemini => json!({"name":name,"description":description,"parametersJsonSchema":schema}),
            Api::Responses => json!({"type":"function","name":name,"description":description,"parameters":schema,"strict":false}),
            Api::Chat => json!({"type":"function","function":{"name":name,"description":description,"parameters":schema}}),
        }
    }).collect();
    // Cache the stable tool catalog together with the system prompt for Anthropic.
    if api == Api::Claude
        && let Some(last) = list.last_mut()
    {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
    if api == Api::Gemini {
        json!([{"functionDeclarations":list}])
    } else {
        Value::Array(list)
    }
}

/// Consecutive results must be one user turn for both Claude and Gemini.
fn block_messages(api: Api, messages: &[Value]) -> Result<Vec<Value>> {
    let gemini = api == Api::Gemini;
    let field = if gemini { "parts" } else { "content" };
    let mut out = Vec::<Value>::new();
    let mut last_tool = false;
    let mut images = Images::default();
    for m in messages {
        let content = &m["content"];
        let is_tool = m["role"] == "tool";
        let mut blocks = images.parts(api, m)?;
        let mut role = "user";
        if is_tool {
            let id = &m["tool_call_id"];
            if gemini {
                let mut result = json!({"name":m["name"],"response":{"output":content}});
                if !id.as_str().unwrap_or("").starts_with("local-gemini-") {
                    result["id"] = id.clone();
                }
                blocks.push(json!({"functionResponse":result}));
            } else {
                blocks.push(json!({"type":"tool_result","tool_use_id":id,"content":content}));
            }
            if last_tool {
                let previous = out.last_mut().ok_or(BAD_RESPONSE)?;
                previous[field]
                    .as_array_mut()
                    .ok_or(BAD_RESPONSE)?
                    .extend(blocks);
                continue;
            }
        } else {
            if m["role"] == "assistant" {
                role = if gemini { "model" } else { "assistant" };
            }
            if gemini && role == "model" && m["_gemini"].is_array() {
                out.push(json!({"role":role,"parts":m["_gemini"]}));
                last_tool = false;
                continue;
            }
            if content.as_str().is_some_and(|s| !s.is_empty()) {
                blocks.push(if gemini {
                    json!({"text":content})
                } else {
                    json!({"type":"text","text":content})
                });
            }
            for call in m["tool_calls"].as_array().into_iter().flatten() {
                let f = &call["function"];
                let args = parse_args(&f["arguments"])?;
                blocks.push(if gemini {
                    json!({"functionCall":{"name":f["name"],"args":args}})
                } else {
                    json!({"type":"tool_use","id":call["id"],"name":f["name"],"input":args})
                });
            }
        }
        if !blocks.is_empty() {
            out.push(json!({"role":role,(field):blocks}));
        }
        last_tool = is_tool;
    }
    Ok(out)
}

fn body(api: Api, model: &str, system: &str, messages: &[Value], tools: &[Value]) -> Result<Value> {
    let mut images = Images::default();
    let mut data = match api {
        Api::Responses => {
            let mut input = Vec::new();
            if !system.is_empty() {
                input.push(json!({"role":"system","content":system}));
            }
            for m in messages {
                if m["role"] == "tool" {
                    input.push(json!({"type":"function_call_output","call_id":m["tool_call_id"],"output":m["content"]}));
                } else if let Some(items) = m["_responses"].as_array() {
                    input.extend(items.iter().cloned());
                } else {
                    let content = images.openai_content(api, m)?;
                    if content.is_array() || !string(&content).is_empty() {
                        let mut msg = json!({"role":m["role"]});
                        msg["content"] = content;
                        input.push(msg);
                    }
                    for call in m["tool_calls"].as_array().into_iter().flatten() {
                        let f = &call["function"];
                        input.push(json!({"type":"function_call","call_id":call["id"],"name":f["name"],"arguments":f["arguments"]}));
                    }
                }
            }
            json!({"model":model,"store":false,"stream":true,"input":input,"include":["reasoning.encrypted_content"]})
        }
        Api::Claude => {
            let system = if system.is_empty() {
                json!("")
            } else {
                json!([{"type":"text","text":system,"cache_control":{"type":"ephemeral"}}])
            };
            json!({"model":model,"system":system,"stream":true,"max_tokens":8192,"messages":block_messages(api,messages)?})
        }
        Api::Gemini => {
            json!({"systemInstruction":{"parts":[{"text":system}]},"contents":block_messages(api,messages)?})
        }
        Api::Chat => {
            let mut history = Vec::new();
            if !system.is_empty() {
                history.push(json!({"role":"system","content":system}));
            }
            for m in messages {
                let mut msg = json!({"role":m["role"]});
                msg["content"] = images.openai_content(api, m)?;
                for key in ["tool_calls", "tool_call_id", "name"] {
                    if let Some(v) = m.get(key) {
                        msg[key] = v.clone();
                    }
                }
                history.push(msg);
            }
            json!({"model":model,"messages":history,"stream":true})
        }
    };
    if !tools.is_empty() {
        data["tools"] = tools_for(api, tools);
    }
    Ok(data)
}

fn bad_call(detail: &str) -> String {
    format!("{BAD_CALL} ({detail})")
}

fn parse_args(value: &Value) -> Result<Value> {
    let parsed = match value {
        Value::Null => Value::Object(Default::default()),
        Value::String(s) if s.trim().is_empty() => Value::Object(Default::default()),
        Value::String(s) => serde_json::from_str(s)
            .map_err(|e| bad_call(&format!("arguments is not valid JSON: {e}")))?,
        other => other.clone(),
    };
    if !parsed.is_object() {
        return Err(bad_call("arguments must be a JSON object"));
    }
    Ok(parsed)
}

#[derive(Default)]
struct Fragment {
    id: String,
    name: String,
    args: String,
    initial: Value,
}

#[derive(Default)]
struct Collector {
    text: String,
    thinking: String,
    fragments: BTreeMap<u64, Fragment>,
    replay: Vec<Value>,
    done: bool,
    truncated: bool,
    usage: crate::usage::TokenUsage,
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

impl Collector {
    fn append(&mut self, text: &str, on_delta: &mut impl FnMut(&str)) {
        if !text.is_empty() {
            self.text.push_str(text);
            on_delta(text);
        }
    }

    fn append_thinking(&mut self, text: &str, on_thinking: &mut impl FnMut(&str)) {
        if !text.is_empty() {
            self.thinking.push_str(text);
            on_thinking(text);
        }
    }

    fn event(
        &mut self,
        api: Api,
        v: &Value,
        on_delta: &mut impl FnMut(&str),
        on_thinking: &mut impl FnMut(&str),
    ) -> Result<()> {
        let kind = string(&v["type"]);
        if !v["error"].is_null() || matches!(kind, "error" | "response.failed") {
            return Err("Provider returned an error while processing the request.".into());
        }
        match api {
            Api::Chat => {
                if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                    if let Some(n) = u["prompt_tokens"].as_u64() {
                        self.usage.input_tokens = n;
                    }
                    if let Some(n) = u["completion_tokens"].as_u64() {
                        self.usage.output_tokens = n;
                    }
                    if let Some(n) = u["prompt_tokens_details"]["cached_tokens"].as_u64() {
                        self.usage.cached_tokens = n;
                    }
                    if let Some(n) = u["completion_tokens_details"]["reasoning_tokens"].as_u64() {
                        self.usage.reasoning_tokens = n;
                    }
                }
                let choice = &v["choices"][0];
                let d = choice.get("delta").unwrap_or(&choice["message"]);
                let reasoning = string(&d["reasoning_content"]);
                if !reasoning.is_empty() {
                    self.append_thinking(reasoning, on_thinking);
                } else {
                    self.append_thinking(string(&d["reasoning"]), on_thinking);
                }
                self.append(string(&d["content"]), on_delta);
                self.append(string(&d["refusal"]), on_delta);
                for (i, part) in d["tool_calls"].as_array().into_iter().flatten().enumerate() {
                    let idx = part["index"].as_u64().unwrap_or(i as u64);
                    let entry = self.fragments.entry(idx).or_default();
                    if !string(&part["id"]).is_empty() {
                        if !entry.id.is_empty() && entry.id != string(&part["id"]) {
                            return Err(BAD_CALL.into());
                        }
                        entry.id = string(&part["id"]).to_owned();
                    }
                    let f = &part["function"];
                    if entry.name != string(&f["name"]) {
                        entry.name.push_str(string(&f["name"]));
                    }
                    if f["arguments"].is_object() {
                        entry.initial = f["arguments"].clone();
                    } else {
                        entry.args.push_str(string(&f["arguments"]));
                    }
                }
                match string(&choice["finish_reason"]) {
                    "stop" | "tool_calls" => self.done = true,
                    "length" if !self.text.trim().is_empty() && self.fragments.is_empty() => {
                        self.truncated = true;
                        self.done = true;
                    }
                    "" if choice["message"].is_object() => self.done = true,
                    "" => {}
                    _ => return Err(TRUNCATED.into()),
                }
            }
            Api::Responses => match kind {
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    self.append_thinking(string(&v["delta"]), on_thinking);
                }
                "response.output_text.delta" | "response.refusal.delta" => {
                    self.append(string(&v["delta"]), on_delta);
                }
                "response.incomplete" => {
                    if !self.text.trim().is_empty() && self.fragments.is_empty() {
                        self.truncated = true;
                        self.done = true;
                    } else {
                        return Err(TRUNCATED.into());
                    }
                }
                "response.completed" | "" => {
                    let response = v.get("response").unwrap_or(v);
                    if let Some(u) = response.get("usage").filter(|u| u.is_object()) {
                        if let Some(n) = u["input_tokens"].as_u64() {
                            self.usage.input_tokens = n;
                        }
                        if let Some(n) = u["output_tokens"].as_u64() {
                            self.usage.output_tokens = n;
                        }
                        if let Some(n) = u["input_tokens_details"]["cached_tokens"].as_u64() {
                            self.usage.cached_tokens = n;
                        }
                        if let Some(n) = u["output_tokens_details"]["reasoning_tokens"].as_u64() {
                            self.usage.reasoning_tokens = n;
                        }
                    }
                    if response["status"] == "incomplete" {
                        if !self.text.trim().is_empty() && self.fragments.is_empty() {
                            self.truncated = true;
                            self.done = true;
                            return Ok(());
                        }
                        return Err(TRUNCATED.into());
                    }
                    if response["status"] == "failed" {
                        return Err(TRUNCATED.into());
                    }
                    self.replay = response["output"].as_array().ok_or(BAD_RESPONSE)?.clone();
                    let mut full = String::new();
                    let mut full_thinking = String::new();
                    for (i, item) in self.replay.iter().enumerate() {
                        if item["type"] == "function_call" {
                            self.fragments.insert(
                                i as u64,
                                Fragment {
                                    id: string(&item["call_id"]).to_owned(),
                                    name: string(&item["name"]).to_owned(),
                                    initial: item["arguments"].clone(),
                                    ..Default::default()
                                },
                            );
                        } else if item["type"] == "message" {
                            for part in item["content"].as_array().into_iter().flatten() {
                                full.push_str(string(&part["text"]));
                                full.push_str(string(&part["refusal"]));
                            }
                        } else if item["type"] == "reasoning" {
                            for part in item["summary"].as_array().into_iter().flatten() {
                                full_thinking.push_str(string(&part["text"]));
                            }
                        }
                    }
                    // Some gateways send only the completed snapshot.
                    if let Some(rest) = full_thinking.strip_prefix(&self.thinking) {
                        self.append_thinking(rest, on_thinking);
                    }
                    if let Some(rest) = full.strip_prefix(&self.text) {
                        self.append(rest, on_delta);
                    }
                    self.done = true;
                }
                _ => {}
            },
            Api::Claude => {
                let idx = v["index"].as_u64().unwrap_or_default();
                let delta = &v["delta"];
                match kind {
                    "message_start" => {
                        if let Some(u) = v["message"].get("usage").filter(|u| u.is_object()) {
                            if let Some(n) = u["input_tokens"].as_u64() {
                                self.usage.input_tokens = n;
                            }
                            if let Some(n) = u["output_tokens"].as_u64() {
                                self.usage.output_tokens = n;
                            }
                            if let Some(n) = u["cache_read_input_tokens"].as_u64() {
                                self.usage.cached_tokens = n;
                            }
                        }
                    }
                    "content_block_start" => {
                        self.claude_block(idx, &v["content_block"], on_delta, on_thinking)
                    }
                    "content_block_delta" if delta["type"] == "thinking_delta" => {
                        self.append_thinking(string(&delta["thinking"]), on_thinking);
                    }
                    "content_block_delta" if delta["type"] == "text_delta" => {
                        self.append(string(&delta["text"]), on_delta);
                    }
                    "content_block_delta" if delta["type"] == "input_json_delta" => {
                        let f = self.fragments.get_mut(&idx).ok_or_else(|| {
                            bad_call("input_json_delta has no matching tool_use content_block")
                        })?;
                        f.args.push_str(string(&delta["partial_json"]));
                    }
                    "message_delta" => {
                        if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                            self.usage.output_tokens = n;
                        }
                        if delta["stop_reason"] == "max_tokens" {
                            if !self.text.trim().is_empty() && self.fragments.is_empty() {
                                self.truncated = true;
                                self.done = true;
                            } else {
                                return Err(TRUNCATED.into());
                            }
                        }
                    }
                    "message_stop" => self.done = true,
                    "message" => {
                        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                            if let Some(n) = u["input_tokens"].as_u64() {
                                self.usage.input_tokens = n;
                            }
                            if let Some(n) = u["output_tokens"].as_u64() {
                                self.usage.output_tokens = n;
                            }
                            if let Some(n) = u["cache_read_input_tokens"].as_u64() {
                                self.usage.cached_tokens = n;
                            }
                        }
                        if v["stop_reason"] == "max_tokens" {
                            for (i, block) in
                                v["content"].as_array().into_iter().flatten().enumerate()
                            {
                                self.claude_block(i as u64, block, on_delta, on_thinking);
                            }
                            if !self.text.trim().is_empty() && self.fragments.is_empty() {
                                self.truncated = true;
                                self.done = true;
                            } else {
                                return Err(TRUNCATED.into());
                            }
                        } else {
                            for (i, block) in
                                v["content"].as_array().into_iter().flatten().enumerate()
                            {
                                self.claude_block(i as u64, block, on_delta, on_thinking);
                            }
                            self.done = true;
                        }
                    }
                    _ => {}
                }
            }
            Api::Gemini => {
                if let Some(u) = v.get("usageMetadata").filter(|u| u.is_object()) {
                    if let Some(n) = u["promptTokenCount"].as_u64() {
                        self.usage.input_tokens = n;
                    }
                    if let Some(n) = u["candidatesTokenCount"].as_u64() {
                        self.usage.output_tokens = n;
                    }
                    if let Some(n) = u["cachedContentTokenCount"].as_u64() {
                        self.usage.cached_tokens = n;
                    }
                    if let Some(n) = u["thoughtsTokenCount"].as_u64() {
                        self.usage.reasoning_tokens = n;
                    }
                }
                let candidate = &v["candidates"][0];
                if !v["promptFeedback"]["blockReason"].is_null() {
                    return Err("Gemini refused to process this request.".into());
                }
                for part in candidate["content"]["parts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if part["thought"] == true {
                        self.append_thinking(string(&part["text"]), on_thinking);
                    } else {
                        self.append(string(&part["text"]), on_delta);
                    }
                    if let Some(f) = part.get("functionCall") {
                        let index = self.replay.len() as u64;
                        let id = f["id"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("local-gemini-{index}"));
                        if !f["partialArgs"].is_null() || f["willContinue"] == true {
                            return Err(BAD_CALL.into());
                        }
                        self.fragments.insert(
                            index,
                            Fragment {
                                id,
                                name: string(&f["name"]).to_owned(),
                                initial: f.get("args").cloned().unwrap_or_else(|| json!({})),
                                ..Default::default()
                            },
                        );
                    }
                    // Preserve thoughtSignature on the exact original part.
                    self.replay.push(part.clone());
                }
                match string(&candidate["finishReason"]) {
                    "STOP" => self.done = true,
                    "MAX_TOKENS" if !self.text.trim().is_empty() && self.fragments.is_empty() => {
                        self.truncated = true;
                        self.done = true;
                    }
                    "" | "FINISH_REASON_UNSPECIFIED" => {}
                    "MALFORMED_FUNCTION_CALL" => return Err(BAD_CALL.into()),
                    _ => return Err(TRUNCATED.into()),
                }
            }
        }
        if self.fragments.len() > 32 {
            return Err("At most 32 tool calls are allowed per turn.".into());
        }
        Ok(())
    }

    fn claude_block(
        &mut self,
        idx: u64,
        block: &Value,
        on_delta: &mut impl FnMut(&str),
        on_thinking: &mut impl FnMut(&str),
    ) {
        match string(&block["type"]) {
            "thinking" => self.append_thinking(string(&block["thinking"]), on_thinking),
            "text" => self.append(string(&block["text"]), on_delta),
            "tool_use" => {
                self.fragments.insert(
                    idx,
                    Fragment {
                        id: string(&block["id"]).to_owned(),
                        name: string(&block["name"]).to_owned(),
                        initial: block["input"].clone(),
                        ..Default::default()
                    },
                );
            }
            _ => {}
        }
    }

    fn finish(self, api: Api, tools: &[Value]) -> Result<Reply> {
        if !self.done {
            return Err(INTERRUPTED.into());
        }
        if self.text.trim().is_empty() && self.fragments.is_empty() {
            return Err("Model returned no text or tool calls.".into());
        }
        let mut ids = HashSet::new();
        let mut calls = Vec::new();
        let mut raw = Vec::new();
        for f in self.fragments.into_values() {
            if f.id.is_empty() || !ids.insert(f.id.clone()) {
                return Err(bad_call(
                    "tool_call is missing id or has duplicate id in the same turn",
                ));
            }
            if !tools.iter().any(|t| t["name"] == f.name) {
                let available: Vec<&str> = tools
                    .iter()
                    .filter_map(|t| t["name"].as_str())
                    .collect::<Vec<_>>();
                return Err(bad_call(&format!(
                    "tool name `{}` is not in the allowlist (valid: {})",
                    f.name,
                    available.join(", ")
                )));
            }
            let arguments = if f.args.is_empty() {
                parse_args(&f.initial)?
            } else {
                parse_args(&Value::String(f.args))?
            };
            raw.push(json!({"type":"function","id":f.id,"function":{"name":f.name,"arguments":arguments.to_string()}}));
            calls.push(Call {
                id: f.id,
                name: f.name,
                arguments,
            });
        }
        let mut message = json!({"role":"assistant","content":self.text});
        if !raw.is_empty() {
            message["tool_calls"] = Value::Array(raw);
            match api {
                Api::Gemini => message["_gemini"] = Value::Array(self.replay),
                Api::Responses => message["_responses"] = Value::Array(self.replay),
                _ => {}
            }
        }
        Ok(Reply {
            text: self.text,
            thinking: self.thinking,
            calls,
            message,
            usage: self.usage,
            truncated: self.truncated,
        })
    }
}

/// Frame bytes before decoding to avoid corrupting UTF-8 split across packets.
/// Accept CRLF, comments, multiline data, and JSON-only compatible servers.
#[derive(Default)]
struct Stream {
    line: Vec<u8>,
    event: Vec<u8>,
    json: bool,
    size: usize,
    collector: Collector,
}

impl Stream {
    fn feed(
        &mut self,
        api: Api,
        bytes: &[u8],
        on_delta: &mut impl FnMut(&str),
        on_thinking: &mut impl FnMut(&str),
    ) -> Result<()> {
        self.size += bytes.len();
        check_size(self.size)?;
        for &b in bytes {
            if self.json {
                self.event.push(b);
            } else if self.line.is_empty() && (b == b' ' || b == b'\t') {
                continue;
            } else if self.line.is_empty() && self.event.is_empty() && b == b'{' {
                self.json = true;
                self.event.push(b);
            } else if b == b'\n' {
                let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
                if line.is_empty() {
                    self.dispatch(api, on_delta, on_thinking)?;
                } else if let Some(data) = line.strip_prefix(b"data:") {
                    if !self.event.is_empty() {
                        self.event.push(b'\n');
                    }
                    self.event.extend_from_slice(data);
                }
                self.line.clear();
            } else {
                self.line.push(b);
            }
        }
        Ok(())
    }

    fn dispatch(
        &mut self,
        api: Api,
        on_delta: &mut impl FnMut(&str),
        on_thinking: &mut impl FnMut(&str),
    ) -> Result<()> {
        let data = std::str::from_utf8(&self.event)
            .map_err(|_| BAD_RESPONSE)?
            .trim();
        if data == "[DONE]" && api == Api::Chat {
            self.collector.done = true;
        } else if !data.is_empty() && data != "[DONE]" {
            let v = serde_json::from_str(data).map_err(|e| {
                if e.is_eof() {
                    INTERRUPTED
                } else {
                    BAD_RESPONSE
                }
            })?;
            self.collector.event(api, &v, on_delta, on_thinking)?;
        }
        self.event.clear();
        Ok(())
    }

    fn finish(
        mut self,
        api: Api,
        tools: &[Value],
        on_delta: &mut impl FnMut(&str),
        on_thinking: &mut impl FnMut(&str),
    ) -> Result<Reply> {
        if self.json {
            self.dispatch(api, on_delta, on_thinking)?;
        } else if !self.line.is_empty() || !self.event.is_empty() {
            self.feed(api, b"\n\n", on_delta, on_thinking)?;
        }
        self.collector.finish(api, tools)
    }
}

fn apply_effort(api: Api, provider: &str, payload: &mut Value, effort: &str) {
    if provider == "deepseek" && payload.get("tools").is_some() {
        // Keep the reusable assistant message independent of private reasoning.
        payload["thinking"] = json!({"type":"disabled"});
        return;
    }
    if !valid_effort(effort)
        || provider == "openrouter" && effort.eq_ignore_ascii_case("persistent")
    {
        return;
    }
    match api {
        Api::Responses => payload["reasoning"]["effort"] = json!(effort),
        Api::Claude => payload["output_config"]["effort"] = json!(effort),
        Api::Gemini => {
            payload["generationConfig"]["thinkingConfig"]["thinkingLevel"] = json!(effort)
        }
        Api::Chat if provider == "openrouter" => payload["reasoning"]["effort"] = json!(effort),
        Api::Chat => payload["reasoning_effort"] = json!(effort),
    }
}

/// Call with a no-redirect client. Dropping the future cancels the HTTP stream.
/// Messages are OpenAI chat-style text messages and tools use MCP inputSchema.
#[allow(clippy::too_many_arguments)]
pub async fn complete(
    client: &Client,
    provider: &str,
    base_url: &str,
    key: &str,
    model: &str,
    system: &str,
    messages: &[Value],
    tools: &[Value],
    prefs: &Value,
    mut on_delta: impl FnMut(&str) + Send,
    mut on_thinking: impl FnMut(&str) + Send,
) -> Result<Reply> {
    let endpoint = Endpoint::new(provider, base_url)?;
    let model = model.trim();
    if provider == "deepseek"
        && base_url.trim().is_empty()
        && matches!(model, "deepseek-chat" | "deepseek-reasoner")
    {
        return Err("DeepSeek retired this model ID. Select another model.".into());
    }
    let path = endpoint.path(model)?;
    let mut payload = body(endpoint.api, model, system, messages, tools)?;
    if let Some(max) = prefs["maxTokens"]
        .as_u64()
        .filter(|n| (64..=131072).contains(n))
    {
        match endpoint.api {
            Api::Responses => payload["max_output_tokens"] = json!(max),
            Api::Gemini => payload["generationConfig"]["maxOutputTokens"] = json!(max),
            _ => payload["max_tokens"] = json!(max),
        }
    }
    apply_effort(
        endpoint.api,
        provider,
        &mut payload,
        crate::field(prefs, "effort"),
    );
    let req = endpoint
        .request(client, Method::POST, &path, key)?
        .json(&payload);
    let has_images = messages
        .iter()
        .any(|m| m["images"].as_array().is_some_and(|i| !i.is_empty()));
    drop(payload);
    let mut response = send(req, Some(model), has_images).await?;
    let mut stream = Stream::default();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            STALLED.into()
        } else {
            network_error(e)
        }
    })? {
        stream.feed(endpoint.api, &chunk, &mut on_delta, &mut on_thinking)?;
        if stream.collector.done {
            break;
        }
    }
    let est_in = crate::usage::estimate_messages_tokens(system, messages)
        .saturating_add(crate::usage::estimate_tools_tokens(tools));
    let mut reply = stream.finish(endpoint.api, tools, &mut on_delta, &mut on_thinking)?;
    if reply.usage.is_empty() {
        reply.usage.input_tokens = est_in;
        reply.usage.output_tokens = crate::usage::estimate_tokens(&reply.text);
        reply.usage.estimated = true;
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/a34AAAAASUVORK5CYII=";

    #[test]
    fn multimodal_content_uses_the_provider_wire_format() {
        let url = format!("data:image/png;base64,{PNG}");
        let history = [
            json!({"role":"user","content":"ảnh này","images":[{"name":"private.png","data":url}]}),
            json!({"role":"assistant","content":"ok"}),
            json!({"role":"user","content":"","images":[{"data":url}]}),
        ];
        for api in [Api::Responses, Api::Claude, Api::Gemini, Api::Chat] {
            let payload = body(api, "model", "", &history, &[]).unwrap();
            assert!(!payload.to_string().contains("private.png"));
            let turns = match api {
                Api::Responses => &payload["input"],
                Api::Gemini => &payload["contents"],
                _ => &payload["messages"],
            };
            let field = if api == Api::Gemini {
                "parts"
            } else {
                "content"
            };
            let first = &turns[0][field];
            assert_eq!(first[1]["text"], "ảnh này");
            assert_eq!(turns[2][field], json!([first[0]]));
            match api {
                Api::Chat => assert_eq!(
                    first[0],
                    json!({"type":"image_url","image_url":{"url":url}})
                ),
                Api::Responses => {
                    assert_eq!(first[0], json!({"type":"input_image","image_url":url}))
                }
                Api::Claude => assert_eq!(
                    first[0],
                    json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":PNG}})
                ),
                Api::Gemini => assert_eq!(
                    first[0],
                    json!({"inlineData":{"mimeType":"image/png","data":PNG}})
                ),
            }
        }
    }

    #[test]
    fn rejects_external_or_spoofed_images_before_network_io() {
        let mut images = Images::default();
        for data in [
            "https://example.org/image.png",
            "file:///note",
            "data:text/plain;base64,QQ==",
            "data:image/png;base64,QQ==",
            "data:image/png;base64,**",
        ] {
            let m = json!({"role":"user","content":"","images":[{"data":data}]});
            assert!(images.read(&m).is_err());
        }
        let encoded = format!("data:image/png;base64,{PNG}");
        let message = json!({"role":"user","images":vec![json!({"data":encoded});33]});
        assert!(Images::default().read(&message).is_err());
        let mut images = Images::default();
        let files = json!({"role":"user","images":[
            {"data":format!("data:image/jpeg;base64,{}",STANDARD.encode(b"\xff\xd8\xff\xe0"))},
            {"data":format!("data:image/webp;base64,{}",STANDARD.encode(b"RIFF....WEBP"))}
        ]});
        let parsed = images.read(&files).unwrap();
        assert_eq!(parsed[0].extension, "jpg");
        assert_eq!(parsed[1].extension, "webp");
    }

    fn tools() -> Vec<Value> {
        vec![
            json!({"name":"todo","description":"Tasks","inputSchema":{"type":"object","properties":{"label":{"type":"string"}}}}),
        ]
    }

    fn parse(api: Api, events: &[Value]) -> Result<Reply> {
        let mut wire = String::from(": ping\r\n\r\n");
        for event in events {
            wire.push_str(&format!("event: model\r\ndata: {event}\r\n\r\n"));
        }
        let mut stream = Stream::default();
        let mut delivered = String::new();
        let mut thought = String::new();
        let mut delta = |s: &str| delivered.push_str(s);
        let mut thinking = |s: &str| thought.push_str(s);
        for byte in wire.as_bytes().chunks(1) {
            stream.feed(api, byte, &mut delta, &mut thinking)?;
        }
        let reply = stream.finish(api, &tools(), &mut delta, &mut thinking)?;
        assert_eq!(reply.text, delivered);
        assert_eq!(reply.thinking, thought);
        Ok(reply)
    }

    fn answer(id: &str) -> Value {
        json!({"role":"tool","tool_call_id":id,"name":"todo","content":"ok"})
    }

    #[test]
    fn chat_reassembles_interleaved_calls_and_multibyte_tokens() {
        let reply = parse(Api::Chat, &[
            json!({"choices":[{"delta":{"content":"Cà phê ☕","tool_calls":[
                {"index":1,"id":"b","function":{"name":"todo","arguments":"{}"}},
                {"index":0,"id":"a","function":{"name":"todo","arguments":"{\"lab"}}
            ]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"el\":\"tối\"}"}}]},"finish_reason":"tool_calls"}]}),
        ]).unwrap();
        assert_eq!(reply.text, "Cà phê ☕");
        assert_eq!(reply.calls.len(), 2);
        assert_eq!(reply.calls[0].arguments["label"], "tối");
        let messages = [reply.message, answer("a"), answer("b")];
        let history = body(Api::Chat, "m", "system", &messages, &tools()).unwrap();
        assert_eq!(history["messages"][1]["tool_calls"][0]["id"], "a");
        assert_eq!(history["messages"][2]["tool_call_id"], "a");
        assert_eq!(
            history["tools"][0]["function"]["parameters"]["type"],
            "object"
        );
    }

    #[test]
    fn chat_accepts_empty_or_missing_tool_arguments() {
        for part in [
            json!({"index":0,"id":"a","function":{"name":"todo","arguments":""}}),
            json!({"index":0,"id":"a","function":{"name":"todo"}}),
        ] {
            let reply = parse(
                Api::Chat,
                &[json!({"choices":[{"delta":{"tool_calls":[part]},"finish_reason":"tool_calls"}]})],
            )
            .unwrap();
            assert_eq!(reply.calls.len(), 1);
            assert_eq!(reply.calls[0].arguments, json!({}));
        }
    }

    #[test]
    fn stateless_responses_preserves_signed_items_without_duplicating_text() {
        let items = json!([
            {"type":"reasoning","encrypted_content":"opaque"},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"Checking"}]},
            {"type":"function_call","id":"item-1","call_id":"a","name":"todo","arguments":"{}"}
        ]);
        let reply = parse(
            Api::Responses,
            &[
                json!({"type":"response.output_text.delta","delta":"Checking"}),
                json!({"type":"response.completed","response":{"output":items}}),
            ],
        )
        .unwrap();
        assert_eq!(reply.text, "Checking");
        assert_eq!(reply.calls[0].id, "a");
        let messages = [reply.message, answer("a")];
        let history = body(Api::Responses, "m", "", &messages, &tools()).unwrap();
        assert_eq!(history["store"], false);
        assert_eq!(history["input"][0], items[0]);
        assert_eq!(
            history["input"][3],
            json!({"type":"function_call_output","call_id":"a","output":"ok"})
        );
        let chat = body(Api::Chat, "m", "", &messages, &[]).unwrap();
        assert!(!chat.to_string().contains("opaque"));
    }

    #[test]
    fn claude_combines_tool_results_in_one_turn() {
        let reply = parse(Api::Claude, &[
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"a","name":"todo","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"label\":"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"x\"}"}}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"b","name":"todo","input":{}}}),
            json!({"type":"message_stop"}),
        ]).unwrap();
        assert_eq!(reply.calls[0].arguments, json!({"label":"x"}));
        let messages = [reply.message, answer("a"), answer("b")];
        let history = body(Api::Claude, "m", "s", &messages, &tools()).unwrap();
        assert_eq!(history["messages"].as_array().unwrap().len(), 2);
        assert_eq!(history["messages"][0]["content"][1]["id"], "b");
        assert_eq!(history["messages"][1]["content"][1]["tool_use_id"], "b");
        assert_eq!(history["tools"][0]["input_schema"]["type"], "object");
    }

    #[test]
    fn claude_caches_system_prompt_and_stable_tool_catalog() {
        let payload = body(Api::Claude, "m", "system prompt", &[], &tools()).unwrap();
        assert_eq!(payload["system"][0]["type"], "text");
        assert_eq!(payload["system"][0]["text"], "system prompt");
        assert_eq!(payload["system"][0]["cache_control"]["type"], "ephemeral");
        let list = payload["tools"].as_array().unwrap();
        assert_eq!(list.last().unwrap()["cache_control"]["type"], "ephemeral");
        if list.len() > 1 {
            assert!(list[0].get("cache_control").is_none());
        }
    }

    #[test]
    fn gemini_preserves_signatures_and_omits_synthetic_ids() {
        let parts = json!([
            {"thought":true,"text":"internal"},
            {"text":"OK"},
            {"functionCall":{"name":"todo","args":{}},"thoughtSignature":"opaque"},
            {"functionCall":{"name":"todo","args":{},"id":"b"}}
        ]);
        let reply = parse(
            Api::Gemini,
            &[json!({"candidates":[{"content":{"parts":parts},"finishReason":"STOP"}]})],
        )
        .unwrap();
        assert_eq!(reply.text, "OK");
        let messages = [reply.message, answer(&reply.calls[0].id), answer("b")];
        let history = body(Api::Gemini, "m", "s", &messages, &tools()).unwrap();
        assert_eq!(history["contents"][0]["parts"], parts);
        assert!(
            history["contents"][1]["parts"][0]["functionResponse"]
                .get("id")
                .is_none()
        );
        assert_eq!(
            history["contents"][1]["parts"][1]["functionResponse"]["id"],
            "b"
        );
        assert_eq!(
            history["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"]["type"],
            "object"
        );
    }

    #[test]
    fn incomplete_invalid_or_unlisted_calls_cannot_execute() {
        for (name, args, stop) in [
            ("todo", "{}", ""),
            ("todo", "{", "tool_calls"),
            ("shell", "{}", "tool_calls"),
            ("todo", "[]", "tool_calls"),
        ] {
            let result = parse(
                Api::Chat,
                &[json!({"choices":[{"delta":{"tool_calls":[{
                "id":"a","function":{"name":name,"arguments":args}
            }]},"finish_reason":stop}]})],
            );
            assert!(result.is_err());
        }
        let error = parse(Api::Chat, &[json!({"error":{"message":"secret"}})])
            .err()
            .unwrap();
        assert!(!error.contains("secret"));
    }

    #[test]
    fn endpoints_reject_credentials_in_urls_and_insecure_transport() {
        for invalid in [
            "http://example.com",
            "https://a:b@example.com/v1",
            "https://example.com?key=hidden",
            "file:///x",
        ] {
            assert!(Endpoint::new("compatible", invalid).is_err());
        }
        for local in [
            "http://localhost:8080/v1",
            "http://127.0.0.1:8081/v1",
            "http://[::1]:11434/v1/",
        ] {
            assert!(Endpoint::new("compatible", local).is_ok());
        }
        assert!(Endpoint::new("unknown", "https://example.com").is_err());
        let google = Endpoint::new("gemini", "").unwrap();
        assert!(google.path("a?key=secret").is_err());
        assert_eq!(
            google.path("models/gemini-2.5-flash").unwrap(),
            "models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn provider_catalog_handles_retired_services_and_model_cursors() {
        assert!(default_base("githubmodels").is_none());
        assert!(Endpoint::new("githubmodels", "https://example.com").is_err());
        let mut models = Vec::new();
        let gemini = Endpoint::new("gemini", "").unwrap();
        let first = json!({"models":[
            {"name":"models/alpha", "supportedGenerationMethods":["generateContent"]},
            {"name":"models/embedding","supportedGenerationMethods":["embedContent"]},
            {"name":"models/bad?v=1"}
        ],"nextPageToken":"next?foo=bar"});
        assert_eq!(
            model_page(&gemini, &first, &mut models).unwrap(),
            Some(("pageToken", "next?foo=bar"))
        );
        let claude = Endpoint::new("anthropic", "").unwrap();
        let next = json!({"data":[{"id":"beta","capabilities":{"effort":{
            "supported":true, "low":{"supported":false}, "max":{"supported":true}
        }}}],"has_more":true,"last_id":"beta"});
        assert_eq!(
            model_page(&claude, &next, &mut models).unwrap(),
            Some(("after_id", "beta"))
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "alpha");
        assert!(models[0].efforts.is_empty());
        assert_eq!(models[1].id, "beta");
        assert_eq!(models[1].efforts, ["max"]);
        assert!(model_page(&claude, &json!({"data":[],"has_more":true}), &mut models).is_err());
    }

    #[test]
    fn reasoning_effort_follows_the_transport_and_preserves_other_options() {
        for (provider, path) in [
            ("openai", "/reasoning/effort"),
            ("xai", "/reasoning/effort"),
            ("anthropic", "/output_config/effort"),
            ("gemini", "/generationConfig/thinkingConfig/thinkingLevel"),
            ("google", "/generationConfig/thinkingConfig/thinkingLevel"),
            ("openrouter", "/reasoning/effort"),
            ("ollama", "/reasoning_effort"),
            ("deepseek", "/reasoning_effort"),
        ] {
            let api = Endpoint::new(provider, "").unwrap().api;
            let mut payload = body(api, "m", "", &[], &[]).unwrap();
            if api == Api::Gemini {
                payload["generationConfig"]["maxOutputTokens"] = json!(4096);
            }
            let original = payload.clone();
            for invalid in ["", "bad\noption", "a=b"] {
                apply_effort(api, provider, &mut payload, invalid);
                assert_eq!(payload, original, "{provider}");
            }
            apply_effort(api, provider, &mut payload, "future");
            assert_eq!(payload.pointer(path).unwrap(), "future", "{provider}");
            if api == Api::Gemini {
                assert_eq!(payload["generationConfig"]["maxOutputTokens"], 4096);
            }
        }
        let mut payload = body(Api::Chat, "m", "", &[], &tools()).unwrap();
        apply_effort(Api::Chat, "deepseek", &mut payload, "high");
        assert_eq!(payload["thinking"]["type"], "disabled");
        assert!(payload.get("reasoning_effort").is_none());
    }

    #[test]
    fn captures_thinking_deltas_across_providers() {
        let chat = parse(
            Api::Chat,
            &[
                json!({"choices":[{"delta":{"reasoning_content":"step 1. "}}]}),
                json!({"choices":[{"delta":{"reasoning":"step 2"}}]}),
                json!({"choices":[{"delta":{"content":"Answer"},"finish_reason":"stop"}]}),
            ],
        )
        .unwrap();
        assert_eq!(chat.thinking, "step 1. step 2");
        assert_eq!(chat.text, "Answer");

        let claude = parse(
            Api::Claude,
            &[
                json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"hmm "}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"more"}}),
                json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":"OK"}}),
                json!({"type":"message_stop"}),
            ],
        )
        .unwrap();
        assert_eq!(claude.thinking, "hmm more");
        assert_eq!(claude.text, "OK");

        let gemini = parse(
            Api::Gemini,
            &[json!({"candidates":[{"content":{"parts":[
                {"thought":true,"text":"plan first"},
                {"text":"Done"}
            ]},"finishReason":"STOP"}]})],
        )
        .unwrap();
        assert_eq!(gemini.thinking, "plan first");
        assert_eq!(gemini.text, "Done");
    }

    #[test]
    fn compatible_server_can_return_one_json_object() {
        let mut stream = Stream::default();
        let mut delta = |_: &str| {};
        let mut thinking = |_: &str| {};
        stream
            .feed(
                Api::Chat,
                br#"{"choices":[{"message":{"role":"assistant","content":"Done"}}]}"#,
                &mut delta,
                &mut thinking,
            )
            .unwrap();
        assert_eq!(
            stream
                .finish(Api::Chat, &[], &mut delta, &mut thinking)
                .unwrap()
                .text,
            "Done"
        );
    }

    #[tokio::test]
    async fn loopback_model_discovery_and_chat_do_not_share_credentials() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for (operation, key, status, body) in [
                (
                    "GET /v1/models ",
                    "first",
                    "200 OK",
                    r#"{"data":[{"id":"local-model","supported_reasoning_efforts":["future"]},{"id":"local-model"}]}"#,
                ),
                (
                    "POST /v1/chat/completions ",
                    "second",
                    "200 OK",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Xin chào\"}}]}\n\ndata: [DONE]\n\n",
                ),
                (
                    "POST /v1/chat/completions ",
                    "third",
                    "400 Bad Request",
                    r#"{"error":{"message":"image not supported for private-api-key"}}"#,
                ),
            ] {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut headers).await.unwrap() > 0);
                }
                assert!(headers.starts_with(operation));
                let headers = headers.to_ascii_lowercase();
                assert!(headers.contains(&format!("authorization: bearer {key}\r\n")));
                if let Some(len) = headers
                    .lines()
                    .find_map(|h| h.strip_prefix("content-length: "))
                {
                    let mut bytes = vec![0; len.parse().unwrap()];
                    reader.read_exact(&mut bytes).await.unwrap();
                    let payload: Value = serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(payload["model"], "local-model");
                    assert_eq!(payload["stream"], true);
                    if key == "second" {
                        assert_eq!(payload["reasoning_effort"], "future");
                    } else if key == "third" {
                        assert!(payload.get("reasoning_effort").is_none());
                        assert_eq!(payload["messages"][0]["content"][0]["type"], "image_url");
                    }
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                reader
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
            }
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let models = list_models(&client, "compatible", &base, "first")
            .await
            .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "local-model");
        assert_eq!(models[0].efforts, ["future"]);
        let mut text = String::new();
        let messages = [json!({"role":"user","content":"hello"})];
        let reply = complete(
            &client,
            "compatible",
            &base,
            "second",
            &models[0].id,
            "",
            &messages,
            &[],
            &json!({"effort": models[0].efforts[0]}),
            |d| text.push_str(d),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(text, "Xin chào");
        assert_eq!(reply.text, text);
        let data = format!("data:image/png;base64,{PNG}");
        let images = [json!({"role":"user","images":[{"data":data}]})];
        let error = complete(
            &client,
            "compatible",
            &base,
            "third",
            &models[0].id,
            "",
            &images,
            &[],
            &Value::Null,
            |_| panic!("unexpected text from failed request"),
            |_| {},
        )
        .await
        .err()
        .unwrap();
        assert!(error.contains("400") && error.contains("local-model") && error.contains("image"));
        assert!(!error.contains("private-api-key"));
        server.await.unwrap();
    }
}
