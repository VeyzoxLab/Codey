//! Retry only the in-flight HTTP turn. Completed tool results remain in history.
use super::*;

fn transient(error: &str) -> bool {
    matches!(error, CONNECT | STALLED | TIMEOUT | INTERRUPTED)
        || matches!(
            error.strip_prefix("HTTP ").and_then(|s| s
                .split_whitespace()
                .next()?
                .parse::<u16>()
                .ok()),
            Some(408 | 429 | 500..=599)
        )
}

fn retry_after_ms(error: &str) -> Option<u64> {
    error
        .split("retry-after=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.trim_end_matches('s').parse::<u64>().ok())
        .map(|secs| secs.saturating_mul(1_000).min(60_000))
}

// Some adapters replay the whole answer, split across arbitrary UTF-8 chunks.
#[derive(Default)]
struct Resume {
    text: String,
    prefix: usize,
    pending: String,
}
impl Resume {
    fn delta(&mut self, s: &str, emit: &mut impl FnMut(&str)) {
        if self.prefix > 0 {
            self.pending.push_str(s);
            let prefix = &self.text[..self.prefix];
            if self.pending.len() < prefix.len() && prefix.starts_with(&self.pending) {
                return;
            }
            let pending = std::mem::take(&mut self.pending);
            let novel = pending.strip_prefix(prefix).unwrap_or(&pending);
            self.prefix = 0;
            if !novel.is_empty() {
                self.text.push_str(novel);
                emit(novel);
            }
        } else {
            self.text.push_str(s);
            emit(s);
        }
    }
}

fn merge_resumed(reply: &mut Reply, resume: &mut Resume) {
    resume.pending.clear();
    reply.text = resume.text.clone();
    reply.message["content"] = json!(reply.text);
    if let Some(object) = reply.message.as_object_mut() {
        object.remove("_responses");
        object.remove("_gemini");
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn complete_with_retry(
    client: &Client,
    mut notify: impl FnMut(u8) + Send,
    provider: &str,
    base_url: &str,
    key: &str,
    model: &str,
    system: &str,
    history: &mut Vec<Value>,
    tools: &[Value],
    prefs: &Value,
    mut emit: impl FnMut(&str) + Send,
    mut thinking: impl FnMut(&str) + Send,
) -> Result<Reply> {
    let original = history.len();
    let mut resume = Resume::default();
    let mut retries = 0;
    loop {
        let result = complete(
            client,
            provider,
            base_url,
            key,
            model,
            system,
            history,
            tools,
            prefs,
            |s| resume.delta(s, &mut emit),
            &mut thinking,
        )
        .await;
        match result {
            Ok(mut reply) => {
                if history.len() > original {
                    merge_resumed(&mut reply, &mut resume);
                    history.truncate(original);
                }
                return Ok(reply);
            }
            Err(error) if retries < 2 && transient(&error) => {
                retries += 1;
                notify(retries);
                if !resume.text.is_empty() {
                    history.truncate(original);
                    history.push(json!({"role":"assistant","content":resume.text}));
                    history.push(json!({"role":"user","content":"The connection dropped. Continue exactly after the partial answer without repeating it or re-running completed tools. Reissue any unfinished tool call in full."}));
                    resume.pending.clear();
                    resume.prefix = resume.text.len();
                }
                let delay = retry_after_ms(&error)
                    .unwrap_or(if retries == 1 { 500 } else { 1500 })
                    .min(60_000);
                if delay > 0 {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
            }
            Err(error) => {
                history.truncate(original);
                return Err(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_retry_transport_and_temporary_service_errors() {
        for e in [
            CONNECT,
            TIMEOUT,
            STALLED,
            INTERRUPTED,
            "HTTP 503 - x",
            "HTTP 408",
            "HTTP 429 · model · Quota exceeded",
        ] {
            assert!(transient(e));
        }
        for e in [
            TRUNCATED,
            BAD_RESPONSE,
            BAD_CALL,
            "HTTP 401",
            "HTTP 400 - HTTP 500",
        ] {
            assert!(!transient(e));
        }
        assert_eq!(
            retry_after_ms("HTTP 429 · model · Quota exceeded · retry-after=3"),
            Some(3_000)
        );
        assert_eq!(retry_after_ms("HTTP 429 · model · Quota exceeded"), None);
        assert_eq!(
            retry_after_ms("HTTP 429 · model · retry-after=9999"),
            Some(60_000)
        );
    }
    #[test]
    fn replay_does_not_duplicate_unicode() {
        let mut r = Resume::default();
        let mut visible = String::new();
        let mut emit = |s: &str| visible.push_str(s);
        r.delta("Xin chào", &mut emit);
        r.prefix = r.text.len();
        r.delta("Xin ", &mut emit);
        r.delta("chào bạn", &mut emit);
        assert_eq!(visible, "Xin chào bạn");
        assert_eq!(visible, r.text);
    }

    #[test]
    fn resumed_success_keeps_prefix_without_duplicating_pending() {
        let mut r = Resume::default();
        let mut visible = String::new();
        let mut emit = |s: &str| visible.push_str(s);
        r.delta("Xin chào", &mut emit);
        r.prefix = r.text.len();
        r.delta("Xin", &mut emit);
        assert_eq!(visible, "Xin chào");
        assert_eq!(r.pending, "Xin");
        let mut reply = Reply {
            text: "Xin".into(),
            thinking: String::new(),
            calls: Vec::new(),
            message: json!({
                "role": "assistant",
                "content": "Xin",
                "_gemini": [{"text": "Xin"}]
            }),
            usage: Default::default(),
            truncated: false,
        };
        merge_resumed(&mut reply, &mut r);
        assert_eq!(reply.text, "Xin chào");
        assert_eq!(reply.message["content"], "Xin chào");
        assert!(reply.message.get("_gemini").is_none());
        assert_eq!(visible, "Xin chào");
        assert!(r.pending.is_empty());
    }
}
