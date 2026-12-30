//! Built-in lightweight interactive browser controller.
//! Uses locally installed Edge or Chrome via Chrome DevTools Protocol (CDP) over
//! loopback RFC 6455 WebSocket implemented with zero extra Cargo crates.
//! Gracefully falls back to `web::fetch` HTML extraction if no browser binary is found.

use crate::{Res, artifacts, db::Store, field, web};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::{Child, Command},
    sync::Mutex,
    time::timeout,
};

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "browser_open",
            "Open a URL in Codey's built-in headless browser, wait for load, extract readable text + interactive element refs [e1]..[eN], and capture a screenshot artifact.",
            json!({
                "url": {"type": "string"},
                "allow_local": {"type": "boolean"}
            }),
            &["url"],
        ),
        tool(
            "browser_snapshot",
            "Inspect the currently open page: URL, title, readable text, interactive element refs, and updated screenshot.",
            json!({}),
            &[],
        ),
        tool(
            "browser_click",
            "Click an interactive element by ref (e.g. 'e3'), CSS selector, or viewport coordinates (x, y).",
            json!({
                "target": {"type": "string", "description": "Element ref like 'e1' or CSS selector."},
                "x": {"type": "number"},
                "y": {"type": "number"}
            }),
            &[],
        ),
        tool(
            "browser_type",
            "Focus and type text into an input/textarea by ref (e.g. 'e2') or CSS selector. Optional submit=true presses Enter.",
            json!({
                "target": {"type": "string"},
                "text": {"type": "string"},
                "clear": {"type": "boolean"},
                "submit": {"type": "boolean"}
            }),
            &["target", "text"],
        ),
        tool(
            "browser_press",
            "Press a navigation or editing key on the focused web element. Use Tab to move focus.",
            json!({"key":{"type":"string","enum":["Tab","Enter","Escape","Backspace","Delete","ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Home","End","PageUp","PageDown"]},"shift":{"type":"boolean"}}),
            &["key"],
        ),
        tool(
            "browser_hover",
            "Move the pointer to viewport coordinates to reveal menus or tooltips.",
            json!({"x":{"type":"number"},"y":{"type":"number"}}),
            &["x", "y"],
        ),
        tool(
            "browser_resize",
            "Resize the web viewport in CSS pixels for responsive testing. Restore the original size after checking.",
            json!({"width":{"type":"integer","minimum":320,"maximum":1920},"height":{"type":"integer","minimum":320,"maximum":1440}}),
            &["width", "height"],
        ),
        tool(
            "browser_scroll",
            "Scroll the active browser page.",
            json!({
                "direction": {"type": "string", "enum": ["down", "up", "top", "bottom"]},
                "amount": {"type": "integer", "minimum": 100, "maximum": 4000}
            }),
            &["direction"],
        ),
        tool(
            "browser_eval",
            "Evaluate a JavaScript expression in the active browser tab and return its JSON value. High-risk; requires approval.",
            json!({
                "script": {"type": "string"}
            }),
            &["script"],
        ),
        tool(
            "browser_screenshot",
            "Capture a PNG screenshot of the active browser page as an artifact and attach it for visual inspection.",
            json!({
                "full_page": {"type": "boolean"}
            }),
            &[],
        ),
        tool(
            "browser_back",
            "Navigate back in the built-in browser history.",
            json!({}),
            &[],
        ),
        tool(
            "browser_close",
            "Close the built-in browser process and release resources.",
            json!({}),
            &[],
        ),
    ]
}

// --- Pure-Rust RFC 3174 SHA-1 for RFC 6455 Sec-WebSocket-Accept handshake ---
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, h) in [h0, h1, h2, h3, h4].into_iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

// --- Minimal RFC 6455 loopback WebSocket client for CDP ---
struct WsClient {
    stream: TcpStream,
    buf: Vec<u8>,
    next_id: u64,
}

impl WsClient {
    async fn connect(ws_url: &str) -> Res<Self> {
        let rest = ws_url
            .strip_prefix("ws://")
            .ok_or("Invalid CDP WebSocket URL.")?;
        let (addr, path_tail) = rest.split_once('/').unwrap_or((rest, ""));
        let path = format!("/{path_tail}");
        let mut stream = timeout(Duration::from_secs(8), TcpStream::connect(addr))
            .await
            .map_err(|_| "CDP connection timed out.")?
            .map_err(|e| format!("Could not connect to CDP: {e}"))?;

        let mut key_bytes = [0u8; 16];
        getrandom::fill(&mut key_bytes).map_err(|e| e.to_string())?;
        let key = STANDARD.encode(key_bytes);
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| e.to_string())?;

        let mut header_buf = Vec::new();
        let mut tmp = [0u8; 1024];
        let split = loop {
            let n = timeout(Duration::from_secs(8), stream.read(&mut tmp))
                .await
                .map_err(|_| "CDP handshake timed out.")?
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("CDP connection closed early.".into());
            }
            header_buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = header_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if header_buf.len() > 16 * 1024 {
                return Err("CDP header too large.".into());
            }
        };
        let header_str = String::from_utf8_lossy(&header_buf[..split]);
        if !header_str.starts_with("HTTP/1.1 101") && !header_str.starts_with("HTTP/1.0 101") {
            return Err("CDP WebSocket handshake failed.".into());
        }
        let expected = STANDARD.encode(sha1(
            format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
        ));
        if !header_str
            .to_ascii_lowercase()
            .contains(&expected.to_ascii_lowercase())
        {
            return Err("Sec-WebSocket-Accept mismatch.".into());
        }
        let leftover = header_buf[split..].to_vec();
        Ok(Self {
            stream,
            buf: leftover,
            next_id: 1,
        })
    }

    async fn read_exact_buf(&mut self, n: usize) -> Res<Vec<u8>> {
        while self.buf.len() < n {
            let mut tmp = [0u8; 8192];
            let got = self
                .stream
                .read(&mut tmp)
                .await
                .map_err(|e| e.to_string())?;
            if got == 0 {
                return Err("CDP connection closed.".into());
            }
            self.buf.extend_from_slice(&tmp[..got]);
        }
        Ok(self.buf.drain(..n).collect())
    }

    async fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Res<()> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | opcode);
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else if len <= 65535 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        let mut mask = [0u8; 4];
        let _ = getrandom::fill(&mut mask);
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        self.stream
            .write_all(&frame)
            .await
            .map_err(|e| e.to_string())
    }

    async fn read_text(&mut self) -> Res<String> {
        let mut message = Vec::new();
        loop {
            let h = self.read_exact_buf(2).await?;
            let fin = (h[0] & 0x80) != 0;
            let opcode = h[0] & 0x0f;
            let masked = (h[1] & 0x80) != 0;
            let mut len = (h[1] & 0x7f) as u64;
            if len == 126 {
                let ext = self.read_exact_buf(2).await?;
                len = u16::from_be_bytes([ext[0], ext[1]]) as u64;
            } else if len == 127 {
                let ext = self.read_exact_buf(8).await?;
                len = u64::from_be_bytes([
                    ext[0], ext[1], ext[2], ext[3], ext[4], ext[5], ext[6], ext[7],
                ]);
            }
            if len > 24 * 1024 * 1024 {
                return Err("CDP packet exceeds 24 MiB.".into());
            }
            let mask = if masked {
                self.read_exact_buf(4).await?
            } else {
                Vec::new()
            };
            let mut data = self.read_exact_buf(len as usize).await?;
            if masked {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= mask[i % 4];
                }
            }
            match opcode {
                0x8 => return Err("CDP browser closed the session.".into()),
                0x9 => {
                    let _ = self.send_frame(0xA, &data).await;
                }
                0xA => {}
                0x0 | 0x1 => {
                    message.extend_from_slice(&data);
                    if fin {
                        return Ok(String::from_utf8_lossy(&message).into_owned());
                    }
                }
                _ => {
                    if fin && !message.is_empty() {
                        return Ok(String::from_utf8_lossy(&message).into_owned());
                    }
                }
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Res<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({"id": id, "method": method, "params": params});
        self.send_frame(0x1, payload.to_string().as_bytes()).await?;
        timeout(Duration::from_secs(20), async {
            loop {
                let raw = self.read_text().await?;
                let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                if v["id"].as_u64() == Some(id) {
                    if let Some(err) = v.get("error") {
                        return Err(format!("CDP {method} error: {}", field(err, "message")));
                    }
                    return Ok(v["result"].clone());
                }
            }
        })
        .await
        .map_err(|_| format!("CDP command {method} timed out."))?
    }
}

fn find_browser_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    #[cfg(not(windows))]
    let candidates = [
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
        "/usr/bin/microsoft-edge",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

const SNAPSHOT_JS: &str = r#"(() => {
  const els = [];
  document.querySelectorAll("[data-codey-ref]").forEach(el => el.removeAttribute("data-codey-ref"));
  const candidates = document.querySelectorAll('a[href],button,input,textarea,select,[role="button"],[role="link"],[tabindex]');
  let idx = 1;
  for (const el of candidates) {
    if (els.length >= 60) break;
    const r = el.getBoundingClientRect();
    if (r.width < 4 || r.height < 4 || r.bottom < 0 || r.top > window.innerHeight * 2.5) continue;
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden' || Number(style.opacity) === 0) continue;
    const ref = 'e' + idx++;
    el.setAttribute('data-codey-ref', ref);
    const label = (el.innerText || (el.type === "password" ? "" : el.value) || el.getAttribute('aria-label') || el.getAttribute('placeholder') || el.getAttribute('title') || '').trim().replace(/\s+/g, ' ').slice(0, 80);
    els.push({
      ref,
      tag: el.tagName.toLowerCase(),
      type: el.getAttribute('type') || '',
      role: el.getAttribute('role') || '',
      text: label,
      href: el.href || '',
      x: Math.round(r.left + r.width / 2),
      y: Math.round(r.top + r.height / 2),
      w: Math.round(r.width),
      h: Math.round(r.height),
    });
  }
  const text = (document.body ? document.body.innerText : '').replace(/\n{3,}/g, '\n\n').trim().slice(0, 16000);
  return {
    url: location.href,
    title: document.title || '',
    scrollY: Math.round(window.scrollY),
    scrollHeight: document.documentElement ? document.documentElement.scrollHeight : 800,
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
    text,
    elements: els,
  };
})()"#;

struct LiveBrowser {
    child: Child,
    ws: WsClient,
    profile_dir: PathBuf,
    last_url: String,
    last_title: String,
    last_screenshot: Option<String>,
}

impl Drop for LiveBrowser {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        let _ = std::fs::remove_dir_all(&self.profile_dir);
    }
}

#[derive(Clone, Default)]
struct FallbackState {
    url: String,
    title: String,
    text: String,
    elements: Vec<Value>,
    history: Vec<String>,
    cdp_error: String,
}

#[derive(Default)]
pub struct BrowserManager {
    pub manual: bool,
    inner: Mutex<Option<LiveBrowser>>,
    fallback: Mutex<Option<FallbackState>>,
}

#[path = "browser_view.rs"]
mod view;
pub use view::BrowserPool;

impl BrowserManager {
    async fn fetch_fallback(
        &self,
        client: &reqwest::Client,
        raw_url: &str,
        allow_local: bool,
        cdp_error: &str,
        push_history: bool,
    ) -> Res<Value> {
        let fetched = web::fetch(client, raw_url, 16_000, allow_local).await?;
        let url_str = field(&fetched, "url").to_owned();
        let title_str = field(&fetched, "title").to_owned();
        let text_str = field(&fetched, "text").to_owned();
        let elements: Vec<Value> = fetched["links"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, l)| {
                json!({"ref": format!("e{}", i + 1), "tag": "a", "text": l["text"], "href": l["href"]})
            })
            .collect();
        let mut fb = self.fallback.lock().await;
        let mut history = fb.as_ref().map(|s| s.history.clone()).unwrap_or_default();
        if push_history && history.last().map(String::as_str) != Some(url_str.as_str()) {
            history.push(url_str.clone());
        }
        *fb = Some(FallbackState {
            url: url_str.clone(),
            title: title_str.clone(),
            text: text_str.clone(),
            elements: elements.clone(),
            history,
            cdp_error: cdp_error.to_owned(),
        });
        Ok(json!({
            "engine": "html_fallback",
            "cdp_fallback_reason": cdp_error,
            "url": url_str,
            "title": title_str,
            "text": text_str,
            "elements": elements,
        }))
    }

    async fn ensure_session(&self, home: &Path) -> Res<()> {
        let mut guard = self.inner.lock().await;
        if guard.is_some() {
            return Ok(());
        }
        let binary = find_browser_binary().ok_or("NO_BROWSER_BINARY")?;
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")
                .map_err(|e| format!("Could not allocate loopback port for browser: {e}"))?;
            listener
                .local_addr()
                .map_err(|e| format!("Could not read loopback port: {e}"))?
                .port()
        };
        let profile_dir = home
            .join("browser-profile")
            .join(format!("run-{}", crate::id()));
        std::fs::create_dir_all(&profile_dir)
            .map_err(|e| format!("Could not create browser profile directory: {e}"))?;
        let mut cmd = Command::new(binary);
        cmd.args([
            "--headless=new",
            "--disable-gpu",
            "--disable-dev-shm-usage",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
        ])
        .arg(format!("--remote-debugging-port={port}"))
        .arg("--window-size=1280,800")
        .arg(format!("--user-data-dir={}", profile_dir.to_string_lossy()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&profile_dir);
                return Err(format!("Could not launch browser: {e}"));
            }
        };

        let detected_port = std::sync::Arc::new(std::sync::atomic::AtomicU16::new(port));
        if let Some(stderr) = child.stderr.take() {
            let dp = detected_port.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(pos) = line.find("ws://127.0.0.1:")
                        && let Some(p_str) = line[pos + "ws://127.0.0.1:".len()..].split('/').next()
                        && let Ok(p) = p_str.parse::<u16>()
                    {
                        dp.store(p, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|e| e.to_string())?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut page_ws = String::new();
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                let _ = std::fs::remove_dir_all(&profile_dir);
                return Err(format!(
                    "Browser process exited early (exit={}).",
                    status.code().unwrap_or(-1)
                ));
            }
            let p = detected_port.load(std::sync::atomic::Ordering::Relaxed);
            if let Ok(resp) = client
                .get(format!("http://127.0.0.1:{p}/json/list"))
                .send()
                .await
                && let Ok(pages) = resp.json::<Value>().await
                && let Some(ws_url) = pages
                    .as_array()
                    .and_then(|arr| arr.iter().find(|item| item["type"] == "page"))
                    .and_then(|item| item["webSocketDebuggerUrl"].as_str())
            {
                page_ws = ws_url.to_owned();
                break;
            }
            if let Ok(resp) = client
                .put(format!("http://127.0.0.1:{p}/json/new?about:blank"))
                .send()
                .await
                && let Ok(created) = resp.json::<Value>().await
                && let Some(ws_url) = created["webSocketDebuggerUrl"].as_str()
            {
                page_ws = ws_url.to_owned();
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if page_ws.is_empty() {
            let _ = child.kill().await;
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err("Browser DevTools port not found.".into());
        }
        let mut ws = match WsClient::connect(&page_ws).await {
            Ok(w) => w,
            Err(e) => {
                let _ = child.kill().await;
                let _ = std::fs::remove_dir_all(&profile_dir);
                return Err(e);
            }
        };
        let _ = ws.call("Page.enable", json!({})).await;
        let _ = ws.call("Runtime.enable", json!({})).await;
        *guard = Some(LiveBrowser {
            child,
            ws,
            profile_dir,
            last_url: String::new(),
            last_title: String::new(),
            last_screenshot: None,
        });
        Ok(())
    }

    async fn capture_png(
        live: &mut LiveBrowser,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        full_page: bool,
    ) -> Res<(String, String)> {
        let shot = live
            .ws
            .call(
                "Page.captureScreenshot",
                json!({"format": "png", "captureBeyondViewport": full_page}),
            )
            .await?;
        let encoded = field(&shot, "data");
        if encoded.is_empty() {
            return Err("Could not capture web page screenshot.".into());
        }
        let bytes = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
        let meta = artifacts::save_binary(
            db,
            home,
            thread_id,
            subagent_id,
            &format!(
                "Browser: {}",
                if live.last_title.is_empty() {
                    &live.last_url
                } else {
                    &live.last_title
                }
            ),
            "screenshot",
            "image/png",
            "png",
            &bytes,
        )?;
        let art_id = field(&meta, "id").to_owned();
        live.last_screenshot = Some(art_id.clone());
        Ok((art_id, format!("data:image/png;base64,{encoded}")))
    }

    async fn eval_snapshot(live: &mut LiveBrowser) -> Res<Value> {
        let r = live
            .ws
            .call(
                "Runtime.evaluate",
                json!({"expression": SNAPSHOT_JS, "returnByValue": true}),
            )
            .await?;
        let val = r["result"]["value"].clone();
        if val.is_object() {
            live.last_url = field(&val, "url").to_owned();
            live.last_title = field(&val, "title").to_owned();
        }
        Ok(val)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep explicit parameters at the tool boundary"
    )]
    pub async fn open(
        &self,
        client: &reqwest::Client,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        raw_url: &str,
        allow_local: bool,
    ) -> Res<Value> {
        let url = web::validate_url(raw_url, allow_local).await?;
        if let Err(cdp_err) = self.ensure_session(home).await {
            return self
                .fetch_fallback(client, url.as_str(), allow_local, &cdp_err, true)
                .await;
        }
        let cdp_result: Res<Value> = async {
            let mut guard = self.inner.lock().await;
            let live = guard.as_mut().ok_or("CDP browser session is not ready.")?;
            live.ws
                .call("Page.navigate", json!({"url": url.as_str()}))
                .await?;
            tokio::time::sleep(Duration::from_millis(900)).await;
            for _ in 0..8 {
                let ready = live
                    .ws
                    .call(
                        "Runtime.evaluate",
                        json!({"expression": "document.readyState", "returnByValue": true}),
                    )
                    .await;
                if ready
                    .ok()
                    .and_then(|v| v["result"]["value"].as_str().map(|s| s == "complete"))
                    .unwrap_or(false)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
            let mut snap = Self::eval_snapshot(live).await?;
            let shot_res = Self::capture_png(live, db, home, thread_id, subagent_id, false).await;
            if let Some(obj) = snap.as_object_mut() {
                obj.insert("engine".into(), json!("cdp"));
                if let Ok((art_id, _)) = shot_res {
                    obj.insert("screenshot_artifact_id".into(), json!(art_id));
                }
            }
            Ok(snap)
        }
        .await;
        match cdp_result {
            Ok(snap) => {
                *self.fallback.lock().await = None;
                Ok(snap)
            }
            Err(cdp_err) => {
                *self.inner.lock().await = None;
                self.fetch_fallback(client, url.as_str(), allow_local, &cdp_err, true)
                    .await
            }
        }
    }

    pub async fn snapshot(
        &self,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if let Some(live) = guard.as_mut() {
            let mut snap = Self::eval_snapshot(live).await?;
            let shot = Self::capture_png(live, db, home, thread_id, subagent_id, false).await;
            if let Some(obj) = snap.as_object_mut() {
                obj.insert("engine".into(), json!("cdp"));
                if let Ok((art_id, _)) = shot {
                    obj.insert("screenshot_artifact_id".into(), json!(art_id));
                }
            }
            return Ok(snap);
        }
        drop(guard);
        if let Some(fb) = self.fallback.lock().await.clone() {
            return Ok(json!({
                "engine": "html_fallback",
                "cdp_fallback_reason": fb.cdp_error,
                "url": fb.url,
                "title": fb.title,
                "text": fb.text,
                "elements": fb.elements,
            }));
        }
        Err("No page is open in the browser. Call browser_open first.".into())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep explicit parameters at the tool boundary"
    )]
    pub async fn click(
        &self,
        client: &reqwest::Client,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        target: &str,
        x: Option<f64>,
        y: Option<f64>,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            drop(guard);
            let href = self.fallback.lock().await.as_ref().and_then(|fb| {
                fb.elements
                    .iter()
                    .find(|el| field(el, "ref") == target)
                    .and_then(|el| el["href"].as_str().map(str::to_owned))
            });
            if let Some(url) = href {
                let allow_local = url.contains("127.0.0.1") || url.contains("localhost");
                return self
                    .open(client, db, home, thread_id, subagent_id, &url, allow_local)
                    .await;
            }
            return Err("Session is in html_fallback mode. Pass an <a> link ref with an href to navigate, or call browser_open.".into());
        }
        let live = guard.as_mut().unwrap();
        let (cx, cy) = if let (Some(px), Some(py)) = (x, y) {
            (px, py)
        } else {
            let sel = if target.starts_with('e') && target[1..].bytes().all(|b| b.is_ascii_digit())
            {
                format!("[data-codey-ref=\"{target}\"]")
            } else {
                target.to_owned()
            };
            let js = format!(
                "(() => {{ const el = document.querySelector({}); if (!el) return null; el.scrollIntoView({{block:'center'}}); const r = el.getBoundingClientRect(); return {{x: r.left + r.width/2, y: r.top + r.height/2}}; }})()",
                serde_json::to_string(&sel).unwrap()
            );
            let res = live
                .ws
                .call(
                    "Runtime.evaluate",
                    json!({"expression": js, "returnByValue": true}),
                )
                .await?;
            let val = &res["result"]["value"];
            if val.is_null() {
                return Err(format!("Element '{target}' not found."));
            }
            (
                val["x"].as_f64().unwrap_or(0.0),
                val["y"].as_f64().unwrap_or(0.0),
            )
        };
        live.ws
            .call(
                "Input.dispatchMouseEvent",
                json!({"type": "mousePressed", "x": cx, "y": cy, "button": "left", "clickCount": 1}),
            )
            .await?;
        live.ws
            .call(
                "Input.dispatchMouseEvent",
                json!({"type": "mouseReleased", "x": cx, "y": cy, "button": "left", "clickCount": 1}),
            )
            .await?;
        tokio::time::sleep(Duration::from_millis(650)).await;
        let mut snap = Self::eval_snapshot(live).await?;
        if let Ok((art_id, _)) =
            Self::capture_png(live, db, home, thread_id, subagent_id, false).await
            && let Some(obj) = snap.as_object_mut()
        {
            obj.insert("screenshot_artifact_id".into(), json!(art_id));
            obj.insert(
                "clicked".into(),
                json!({"x": cx, "y": cy, "target": target}),
            );
        }
        Ok(snap)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep explicit parameters at the tool boundary"
    )]
    pub async fn type_text(
        &self,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        target: &str,
        text: &str,
        clear: bool,
        submit: bool,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        let Some(live) = guard.as_mut() else {
            return Err("No page is open in the browser.".into());
        };
        let sel = if target.starts_with('e') && target[1..].bytes().all(|b| b.is_ascii_digit()) {
            format!("[data-codey-ref=\"{target}\"]")
        } else {
            target.to_owned()
        };
        let js = format!(
            "(() => {{ const el = document.querySelector({}); if (!el) return false; el.scrollIntoView({{block:'center'}}); el.focus(); if ({}) {{ el.value = ''; el.dispatchEvent(new Event('input', {{bubbles:true}})); }} return true; }})()",
            serde_json::to_string(&sel).unwrap(),
            clear
        );
        let ok = live
            .ws
            .call(
                "Runtime.evaluate",
                json!({"expression": js, "returnByValue": true}),
            )
            .await?;
        if ok["result"]["value"] != true {
            return Err(format!("Input field '{target}' not found."));
        }
        live.ws
            .call("Input.insertText", json!({"text": text}))
            .await?;
        if submit {
            live.ws
                .call(
                    "Input.dispatchKeyEvent",
                    json!({"type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r"}),
                )
                .await?;
            live.ws
                .call(
                    "Input.dispatchKeyEvent",
                    json!({"type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13}),
                )
                .await?;
            tokio::time::sleep(Duration::from_millis(800)).await;
        }
        let mut snap = Self::eval_snapshot(live).await?;
        if let Ok((art_id, _)) =
            Self::capture_png(live, db, home, thread_id, subagent_id, false).await
            && let Some(obj) = snap.as_object_mut()
        {
            obj.insert("screenshot_artifact_id".into(), json!(art_id));
        }
        Ok(snap)
    }

    pub async fn scroll(
        &self,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        direction: &str,
        amount: i64,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            drop(guard);
            if let Some(fb) = self.fallback.lock().await.clone() {
                return Ok(json!({
                    "engine": "html_fallback",
                    "note": "html_fallback mode returns full text (no scrolling needed).",
                    "url": fb.url,
                    "title": fb.title,
                    "text": fb.text,
                    "elements": fb.elements,
                }));
            }
            return Err("No page is open in the browser.".into());
        }
        let live = guard.as_mut().unwrap();
        let amt = amount.clamp(100, 4000);
        let expr = match direction {
            "up" => format!("window.scrollBy(0, -{amt})"),
            "top" => "window.scrollTo(0, 0)".into(),
            "bottom" => "window.scrollTo(0, document.documentElement.scrollHeight)".into(),
            _ => format!("window.scrollBy(0, {amt})"),
        };
        let _ = live
            .ws
            .call("Runtime.evaluate", json!({"expression": expr}))
            .await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut snap = Self::eval_snapshot(live).await?;
        if let Ok((art_id, _)) =
            Self::capture_png(live, db, home, thread_id, subagent_id, false).await
            && let Some(obj) = snap.as_object_mut()
        {
            obj.insert("screenshot_artifact_id".into(), json!(art_id));
        }
        Ok(snap)
    }

    pub async fn eval_js(&self, script: &str) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        let Some(live) = guard.as_mut() else {
            return Err("No page is open in the browser.".into());
        };
        let res = live
            .ws
            .call(
                "Runtime.evaluate",
                json!({"expression": script, "returnByValue": true, "awaitPromise": true}),
            )
            .await?;
        if let Some(exc) = res.get("exceptionDetails") {
            return Err(format!("JS error: {}", field(exc, "text")));
        }
        Ok(json!({"result": res["result"]["value"], "url": live.last_url}))
    }

    pub async fn screenshot(
        &self,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
        full_page: bool,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        let Some(live) = guard.as_mut() else {
            return Err("No page is open in the browser.".into());
        };
        let (art_id, data_url) =
            Self::capture_png(live, db, home, thread_id, subagent_id, full_page).await?;
        Ok(json!({
            "artifact_id": art_id,
            "url": live.last_url,
            "title": live.last_title,
            "mime": "image/png",
            "data_url": data_url,
        }))
    }

    pub async fn back(
        &self,
        client: &reqwest::Client,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            drop(guard);
            let prev = {
                let mut fb = self.fallback.lock().await;
                if let Some(state) = fb.as_mut()
                    && state.history.len() >= 2
                {
                    state.history.pop();
                    state
                        .history
                        .last()
                        .cloned()
                        .map(|u| (u, state.cdp_error.clone()))
                } else {
                    None
                }
            };
            if let Some((url, reason)) = prev {
                let allow_local = url.contains("127.0.0.1") || url.contains("localhost");
                return self
                    .fetch_fallback(client, &url, allow_local, &reason, false)
                    .await;
            }
            return Err("No previous page in browser history.".into());
        }
        let live = guard.as_mut().unwrap();
        let _ = live
            .ws
            .call("Runtime.evaluate", json!({"expression": "history.back()"}))
            .await;
        tokio::time::sleep(Duration::from_millis(650)).await;
        let mut snap = Self::eval_snapshot(live).await?;
        if let Ok((art_id, _)) =
            Self::capture_png(live, db, home, thread_id, subagent_id, false).await
            && let Some(obj) = snap.as_object_mut()
        {
            obj.insert("screenshot_artifact_id".into(), json!(art_id));
        }
        Ok(snap)
    }

    pub async fn reload(
        &self,
        client: &reqwest::Client,
        db: &Store,
        home: &Path,
        thread_id: &str,
        subagent_id: &str,
    ) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            drop(guard);
            let cur = self
                .fallback
                .lock()
                .await
                .as_ref()
                .map(|s| (s.url.clone(), s.cdp_error.clone()));
            if let Some((url, reason)) = cur {
                let allow_local = url.contains("127.0.0.1") || url.contains("localhost");
                return self
                    .fetch_fallback(client, &url, allow_local, &reason, false)
                    .await;
            }
            return Err("No page is open in the browser.".into());
        }
        let live = guard.as_mut().unwrap();
        let _ = live.ws.call("Page.reload", json!({})).await;
        tokio::time::sleep(Duration::from_millis(750)).await;
        let mut snap = Self::eval_snapshot(live).await?;
        if let Ok((art_id, _)) =
            Self::capture_png(live, db, home, thread_id, subagent_id, false).await
            && let Some(obj) = snap.as_object_mut()
        {
            obj.insert("screenshot_artifact_id".into(), json!(art_id));
        }
        Ok(snap)
    }

    pub async fn close(&self) -> Res<Value> {
        if let Some(mut live) = self.inner.lock().await.take() {
            let _ = live.child.kill().await;
            for _ in 0..6 {
                if std::fs::remove_dir_all(&live.profile_dir).is_ok() || !live.profile_dir.exists()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(70)).await;
            }
        }
        *self.fallback.lock().await = None;
        Ok(json!({"closed": true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_sha1_matches_test_vector() {
        let accept = STANDARD.encode(sha1(
            b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11",
        ));
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[tokio::test]
    async fn fallback_state_stores_snapshot_and_clears_on_close() {
        let mgr = BrowserManager::default();
        *mgr.fallback.lock().await = Some(FallbackState {
            url: "https://example.com".into(),
            title: "Example".into(),
            text: "Hello fallback".into(),
            elements: vec![
                json!({"ref":"e1","tag":"a","text":"More","href":"https://example.com/more"}),
            ],
            history: vec!["https://example.com".into()],
            cdp_error: "simulated cdp error".into(),
        });
        let db = Store::open(Path::new(":memory:")).unwrap();
        let snap = mgr.snapshot(&db, Path::new("."), "t1", "").await.unwrap();
        assert_eq!(snap["engine"], "html_fallback");
        assert_eq!(snap["cdp_fallback_reason"], "simulated cdp error");
        assert_eq!(snap["title"], "Example");
        mgr.close().await.unwrap();
        assert!(mgr.snapshot(&db, Path::new("."), "t1", "").await.is_err());
    }
}
