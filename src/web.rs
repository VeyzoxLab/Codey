//! Web search and safe HTML/text fetching with SSRF validation.
//! All outputs are meant to be framed through `harness::wrap_untrusted`.

use crate::{Res, field};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "web_search",
            "Search the live web and return ranked results (title, url, snippet). Uses custom SearXNG endpoint if configured, otherwise zero-key DuckDuckGo.",
            json!({
                "query": {"type": "string"},
                "max_results": {"type": "integer", "minimum": 1, "maximum": 15},
                "site": {"type": "string", "description": "Optional domain filter, e.g. docs.rs"}
            }),
            &["query"],
        ),
        tool(
            "web_fetch",
            "Fetch a public HTTP/HTTPS webpage and extract clean readable text and links. SSRF-protected against private/loopback IPs unless allow_local=true (requires approval).",
            json!({
                "url": {"type": "string"},
                "max_chars": {"type": "integer", "minimum": 500, "maximum": 40000},
                "allow_local": {"type": "boolean", "description": "Allow localhost/private IP when explicitly needed."}
            }),
            &["url"],
        ),
    ]
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.octets()[0] == 0
                || (v4.octets()[0] == 169 && v4.octets()[1] == 254)
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_ip(IpAddr::V4(mapped));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // unique local
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // link-local
        }
    }
}

pub fn is_local_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

pub async fn validate_url(raw: &str, allow_local: bool) -> Res<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| "Invalid URL.")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only http:// and https:// protocols are supported.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs containing credentials are not supported.".into());
    }
    let host = url
        .host_str()
        .ok_or("URL is missing a host.")?
        .trim_matches(['[', ']']);
    if !allow_local {
        if host.eq_ignore_ascii_case("localhost") || host.ends_with(".local") {
            return Err(
                "Blocked access to localhost/private network (enable allow_local if needed)."
                    .into(),
            );
        }
        if let Ok(ip) = host.parse::<IpAddr>() {
            if is_blocked_ip(ip) {
                return Err("Blocked access to private IP address.".into());
            }
        } else {
            let port = url.port_or_known_default().unwrap_or(80);
            if let Ok(addrs) = tokio::net::lookup_host((host, port)).await {
                for addr in addrs {
                    if is_blocked_ip(addr.ip()) {
                        return Err("Domain resolves to a private IP address (SSRF guard).".into());
                    }
                }
            }
        }
    }
    Ok(url)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        if ch == '&' {
            let mut ent = String::new();
            let mut closed = false;
            while let Some(&(_, c)) = chars.peek() {
                if c == ';' {
                    chars.next();
                    closed = true;
                    break;
                }
                if ent.len() > 10 || !(c.is_ascii_alphanumeric() || c == '#') {
                    break;
                }
                ent.push(c);
                chars.next();
            }
            if closed {
                match ent.as_str() {
                    "amp" => out.push('&'),
                    "lt" => out.push('<'),
                    "gt" => out.push('>'),
                    "quot" => out.push('"'),
                    "apos" | "#39" => out.push('\''),
                    "nbsp" => out.push(' '),
                    "ndash" => out.push('–'),
                    "mdash" => out.push('—'),
                    "hellip" => out.push('…'),
                    s if s.starts_with("#x") || s.starts_with("#X") => {
                        if let Some(c) = u32::from_str_radix(&s[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                        {
                            out.push(c);
                        }
                    }
                    s if s.starts_with('#') => {
                        if let Some(c) = s[1..].parse::<u32>().ok().and_then(char::from_u32) {
                            out.push(c);
                        }
                    }
                    _ => {
                        out.push('&');
                        out.push_str(&ent);
                        out.push(';');
                    }
                }
            } else {
                out.push('&');
                out.push_str(&ent);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn attr_value(tag_inner: &str, name: &str) -> Option<String> {
    let lower = tag_inner.to_ascii_lowercase();
    let needle = format!("{name}=");
    let idx = lower.find(&needle)?;
    let rest = tag_inner[idx + needle.len()..].trim_start();
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(decode_entities(&stripped[..end]))
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        let end = stripped.find('\'')?;
        Some(decode_entities(&stripped[..end]))
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some(decode_entities(&rest[..end]))
    }
}

/// Pure-Rust HTML-to-readable-text converter extracting title, clean prose, and links.
pub fn extract_html(html: &str, base_url: Option<&Url>) -> (String, String, Vec<Value>) {
    let mut title = String::new();
    let mut text = String::new();
    let mut links: Vec<Value> = Vec::new();
    let mut skip_tag: Option<&str> = None;
    let mut in_title = false;
    let mut link_href: Option<String> = None;
    let mut link_text = String::new();
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Skip HTML comments
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            let Some(rel_end) = html[i + 1..].find('>') else {
                break;
            };
            let raw_tag = &html[i + 1..i + 1 + rel_end];
            i = i + 1 + rel_end + 1;
            let trimmed = raw_tag.trim();
            if trimmed.is_empty() {
                continue;
            }
            let closing = trimmed.starts_with('/');
            let body = if closing { &trimmed[1..] } else { trimmed };
            let name_end = body
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(body.len());
            let name = body[..name_end].to_ascii_lowercase();

            if let Some(st) = skip_tag {
                if closing && name == st {
                    skip_tag = None;
                }
                continue;
            }
            if !closing
                && matches!(
                    name.as_str(),
                    "script" | "style" | "noscript" | "svg" | "template"
                )
            {
                skip_tag = Some(match name.as_str() {
                    "script" => "script",
                    "style" => "style",
                    "noscript" => "noscript",
                    "svg" => "svg",
                    _ => "template",
                });
                continue;
            }
            if name == "title" {
                in_title = !closing;
                continue;
            }
            if name == "a" {
                if !closing {
                    if let Some(href) = attr_value(body, "href") {
                        let resolved = if let Some(b) = base_url {
                            b.join(&href).map(|u| u.to_string()).unwrap_or(href)
                        } else {
                            href
                        };
                        if resolved.starts_with("http://") || resolved.starts_with("https://") {
                            link_href = Some(resolved);
                            link_text.clear();
                        }
                    }
                } else if let Some(href) = link_href.take() {
                    let lt = link_text.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !lt.is_empty() && links.len() < 40 {
                        links.push(json!({"text": lt, "href": href}));
                    }
                    link_text.clear();
                }
                continue;
            }
            if matches!(
                name.as_str(),
                "br" | "p"
                    | "div"
                    | "section"
                    | "article"
                    | "li"
                    | "tr"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "pre"
                    | "blockquote"
                    | "header"
                    | "footer"
            ) {
                if !text.ends_with('\n') && !text.is_empty() {
                    text.push('\n');
                }
                if !closing && matches!(name.as_str(), "h1" | "h2" | "h3") {
                    text.push_str(match name.as_str() {
                        "h1" => "# ",
                        "h2" => "## ",
                        _ => "### ",
                    });
                } else if !closing && name == "li" {
                    text.push_str("- ");
                }
            }
        } else {
            let next_lt = html[i..].find('<').map(|p| i + p).unwrap_or(html.len());
            let chunk = &html[i..next_lt];
            i = next_lt;
            if skip_tag.is_some() {
                continue;
            }
            let decoded = decode_entities(chunk);
            if in_title {
                title.push_str(&decoded);
                continue;
            }
            if link_href.is_some() {
                link_text.push_str(&decoded);
            }
            let collapsed = decoded.replace(['\r', '\t'], " ");
            text.push_str(&collapsed);
        }
    }

    let clean_title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut clean_lines = Vec::new();
    let mut blanks = 0usize;
    for line in text.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blanks += 1;
            if blanks <= 1 && !clean_lines.is_empty() {
                clean_lines.push(String::new());
            }
        } else {
            blanks = 0;
            clean_lines.push(l);
        }
    }
    (clean_title, clean_lines.join("\n").trim().to_owned(), links)
}

async fn read_body_capped(mut resp: reqwest::Response) -> Res<Vec<u8>> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed to read web response: {e}"))?
    {
        if buf.len() + chunk.len() > MAX_BODY_BYTES {
            let keep = MAX_BODY_BYTES - buf.len();
            buf.extend_from_slice(&chunk[..keep]);
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

pub async fn fetch(
    client: &Client,
    raw_url: &str,
    max_chars: usize,
    allow_local: bool,
) -> Res<Value> {
    let mut current = validate_url(raw_url, allow_local).await?;
    let mut hops = 0usize;
    let resp = loop {
        let r = client
            .get(current.clone())
            .timeout(Duration::from_secs(20))
            .header(
                "Accept",
                "text/html,application/xhtml+xml,text/plain,application/json;q=0.9,*/*;q=0.5",
            )
            .header("Accept-Language", "en,vi;q=0.9")
            .send()
            .await
            .map_err(|e| format!("Failed to load web page: {e}"))?;
        if r.status().is_redirection() && hops < MAX_REDIRECTS {
            let Some(loc) = r.headers().get("location").and_then(|v| v.to_str().ok()) else {
                break r;
            };
            let next = current.join(loc).map_err(|_| "Invalid redirect URL.")?;
            current = validate_url(next.as_str(), allow_local).await?;
            hops += 1;
            continue;
        }
        break r;
    };
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = read_body_capped(resp).await?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    let cap = max_chars.clamp(500, 40_000);
    let (title, full_text, links) =
        if content_type.contains("html") || body.trim_start().starts_with('<') {
            extract_html(&body, Some(&current))
        } else {
            (String::new(), body, Vec::new())
        };
    let truncated = full_text.len() > cap;
    let clipped = if truncated {
        format!("{}…", &full_text[..full_text.floor_char_boundary(cap)])
    } else {
        full_text
    };
    Ok(json!({
        "url": current.as_str(),
        "status": status,
        "content_type": content_type,
        "title": title,
        "text": clipped,
        "links": links,
        "truncated": truncated,
    }))
}

fn unwrap_ddg_url(href: &str) -> String {
    if let Some(pos) = href.find("uddg=") {
        let rest = &href[pos + 5..];
        let enc = rest.split('&').next().unwrap_or(rest);
        let decoded = percent_decode(enc);
        if decoded.starts_with("http://") || decoded.starts_with("https://") {
            return decoded;
        }
    }
    if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href.to_owned()
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(val) = u8::from_str_radix(hex, 16)
            {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_ddg_html(html: &str, max_results: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find("result__a") {
        let after = &rest[pos..];
        // Backtrack slightly to locate href on the <a> tag
        let win_start = pos.saturating_sub(240);
        let open_slice = &rest[win_start..pos + after.find('>').unwrap_or(0)];
        let href = attr_value(open_slice, "href")
            .map(|h| unwrap_ddg_url(&h))
            .unwrap_or_default();
        let Some(gt) = after.find('>') else {
            break;
        };
        let title_area = &after[gt + 1..];
        let Some(end_a) = title_area.find("</a>") else {
            break;
        };
        let (_, title_text, _) = extract_html(&title_area[..end_a], None);
        rest = &title_area[end_a + 4..];

        let mut snippet = String::new();
        if let Some(sp) = rest.find("result__snippet")
            && sp < 1200
        {
            let sa = &rest[sp..];
            if let Some(sgt) = sa.find('>') {
                let sbody = &sa[sgt + 1..];
                if let Some(send) = sbody.find("</a>").or_else(|| sbody.find("</div>")) {
                    let (_, st, _) = extract_html(&sbody[..send], None);
                    snippet = st;
                }
            }
        }
        if !href.is_empty() && !title_text.is_empty() {
            out.push(json!({
                "title": title_text,
                "url": href,
                "snippet": snippet,
            }));
            if out.len() >= max_results {
                break;
            }
        }
    }
    out
}

pub async fn search(
    client: &Client,
    raw_query: &str,
    max_results: usize,
    site: &str,
    custom_endpoint: &str,
) -> Res<Value> {
    let q = raw_query.trim();
    if q.is_empty() || q.len() > 400 {
        return Err("Search query must be between 1–400 characters.".into());
    }
    let full_query = if site.trim().is_empty() {
        q.to_owned()
    } else {
        format!("site:{} {q}", site.trim())
    };
    let cap = max_results.clamp(1, 15);

    // 1. Optional custom SearXNG endpoint
    if !custom_endpoint.trim().is_empty() {
        let base = validate_url(custom_endpoint, true).await?;
        let resp = client
            .get(base)
            .query(&[("q", full_query.as_str()), ("format", "json")])
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| format!("SearXNG request failed: {e}"))?;
        let body: Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid SearXNG response: {e}"))?;
        let results: Vec<Value> = body["results"]
            .as_array()
            .into_iter()
            .flatten()
            .take(cap)
            .map(|r| {
                json!({
                    "title": field(r, "title"),
                    "url": field(r, "url"),
                    "snippet": field(r, "content"),
                })
            })
            .collect();
        return Ok(json!({"query": full_query, "engine": "searxng", "results": results}));
    }

    // 2. Default zero-key DuckDuckGo HTML search
    if let Ok(resp) = client
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", full_query.as_str())])
        .timeout(Duration::from_secs(15))
        .header("Accept", "text/html")
        .send()
        .await
        && resp.status().is_success()
        && let Ok(bytes) = read_body_capped(resp).await
    {
        let html = String::from_utf8_lossy(&bytes);
        let parsed = parse_ddg_html(&html, cap);
        if !parsed.is_empty() {
            return Ok(json!({"query": full_query, "engine": "duckduckgo", "results": parsed}));
        }
    }

    // 3. Fallback: DuckDuckGo Instant Answer JSON API
    let resp = client
        .get("https://api.duckduckgo.com/")
        .query(&[
            ("q", full_query.as_str()),
            ("format", "json"),
            ("no_html", "1"),
            ("skip_disambig", "1"),
        ])
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| format!("Web search failed: {e}"))?;
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to read search results: {e}"))?;
    let mut results = Vec::new();
    let abs = field(&body, "AbstractText");
    let abs_url = field(&body, "AbstractURL");
    if !abs.is_empty() && !abs_url.is_empty() {
        results.push(json!({
            "title": field(&body, "Heading"),
            "url": abs_url,
            "snippet": abs,
        }));
    }
    for topic in body["RelatedTopics"].as_array().into_iter().flatten() {
        if let (Some(text), Some(url)) = (topic["Text"].as_str(), topic["FirstURL"].as_str()) {
            results.push(json!({"title": text.split(" - ").next().unwrap_or(text), "url": url, "snippet": text}));
            if results.len() >= cap {
                break;
            }
        }
    }
    Ok(json!({"query": full_query, "engine": "duckduckgo-api", "results": results}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_blocks_private_and_loopback() {
        assert!(is_blocked_ip("127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("10.0.0.5".parse().unwrap()));
        assert!(is_blocked_ip("192.168.1.1".parse().unwrap()));
        assert!(is_blocked_ip("169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip("::1".parse().unwrap()));
        assert!(!is_blocked_ip("93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn html_extractor_strips_scripts_and_keeps_links() {
        let html = "<html><head><title>Demo &amp; Docs</title><style>body{color:red}</style></head><body><script>alert(1)</script><h1>Hello</h1><p>Visit <a href=\"/guide\">Guide</a> now.</p></body></html>";
        let base = Url::parse("https://example.com/start").unwrap();
        let (title, text, links) = extract_html(html, Some(&base));
        assert_eq!(title, "Demo & Docs");
        assert!(text.contains("# Hello"));
        assert!(!text.contains("alert(1)"));
        assert!(!text.contains("color:red"));
        assert_eq!(links[0]["href"], "https://example.com/guide");
    }

    #[test]
    fn ddg_parser_extracts_results() {
        let html = r#"<div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F">Rust Lang</a><a class="result__snippet">Fast and safe.</a></div>"#;
        let res = parse_ddg_html(html, 5);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["url"], "https://rust-lang.org/");
        assert_eq!(res[0]["title"], "Rust Lang");
    }
}
