//! Model context-window accounting and deterministic auto-compaction.
//!
//! Leading coding harnesses compact long agent turns before the provider
//! rejects the request. Codey keeps the original goal and the most recent
//! turns, replaces older complete turns with a compact summary, and shrinks
//! oversized historical tool outputs. Assistant tool-call / tool-result pairs
//! are never split. The full dropped transcript is returned so callers can
//! save it as an artifact for audit and recovery.

use crate::{field, usage};
use serde_json::{Value, json};

const MIN_WINDOW: u64 = 4_096;
const MAX_WINDOW: u64 = 4_000_000;
const DEFAULT_WINDOW: u64 = 128_000;
const DEFAULT_COMPACT_PERCENT: u64 = 80;
const KEEP_TAIL_PERCENT: u64 = 35;
const MAX_KEPT_TOOL_CHARS: usize = 8_000;
const MIN_PRUNE_CHARS: usize = 1_500;
const SUMMARY_PREFIX: &str = "[Context compacted";

#[derive(Debug)]
pub struct Compaction {
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub dropped_messages: usize,
    pub dropped_segments: usize,
    pub summary: String,
    pub removed: Vec<Value>,
}

/// Resolve the effective input context window for a provider/model pair.
/// Explicit `settings.contextWindow` always wins (0 or absent means auto).
pub fn context_window(provider: &str, model: &str, config: &Value) -> u64 {
    if let Some(explicit) = config["contextWindow"]
        .as_u64()
        .filter(|n| *n >= MIN_WINDOW)
    {
        return explicit.min(MAX_WINDOW);
    }
    let m = model.to_ascii_lowercase();
    let heuristic = if m.contains("claude") {
        200_000
    } else if m.contains("gemini") {
        1_048_576
    } else if m.contains("gpt-5") {
        400_000
    } else if m.contains("gpt-4.1") {
        1_047_576
    } else if m.contains("gpt-4o") {
        128_000
    } else if m.contains("o3") || m.contains("o4") || m.contains("gpt-oss") {
        200_000
    } else if m.contains("grok") || m.contains("deepseek") || m.contains("qwen") {
        131_072
    } else {
        match provider {
            "gemini" | "google" => 1_048_576,
            "codex" => 400_000,
            "anthropic" | "claude" => 200_000,
            _ => DEFAULT_WINDOW,
        }
    };
    heuristic.clamp(MIN_WINDOW, MAX_WINDOW)
}

pub fn compact_percent(config: &Value) -> u64 {
    config["contextCompactPercent"]
        .as_u64()
        .map(|n| n.clamp(50, 95))
        .unwrap_or(DEFAULT_COMPACT_PERCENT)
}

pub fn trigger_tokens(limit: u64, config: &Value) -> u64 {
    limit
        .saturating_mul(compact_percent(config))
        .saturating_div(100)
        .max(MIN_WINDOW / 2)
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        format!("{}…", &s[..s.floor_char_boundary(max)])
    }
}

fn message_tokens(m: &Value) -> u64 {
    let mut bytes = m["content"].to_string().len() as u64 + 24;
    if let Some(calls) = m["tool_calls"].as_array() {
        for c in calls {
            bytes = bytes.saturating_add(c.to_string().len() as u64);
        }
    }
    if let Some(images) = m["images"].as_array() {
        // Provider APIs price an image near 1k tokens regardless of base64 size.
        bytes = bytes.saturating_add(images.len() as u64 * 4_000);
    }
    bytes.div_ceil(4)
}

pub fn estimate_history_tokens(messages: &[Value]) -> u64 {
    messages.iter().map(message_tokens).sum()
}

fn estimate_request_tokens(system: &str, tool_tokens: u64, messages: &[Value]) -> u64 {
    usage::estimate_tokens(system)
        .saturating_add(tool_tokens)
        .saturating_add(estimate_history_tokens(messages))
}

/// Split history into complete turns: a leading non-tool message and all tool
/// results that immediately follow it stay together.
fn segment_ranges(history: &[Value]) -> Vec<(usize, usize)> {
    let mut segments = Vec::new();
    let mut i = 0;
    while i < history.len() {
        let start = i;
        i += 1;
        while i < history.len() && history[i]["role"] == "tool" {
            i += 1;
        }
        segments.push((start, i));
    }
    segments
}

fn segment_tokens(history: &[Value], (start, end): (usize, usize)) -> u64 {
    history[start..end].iter().map(message_tokens).sum()
}

fn shrink_content(s: &str, cap: usize) -> String {
    if s.len() <= cap {
        return s.to_owned();
    }
    // Reserve room for the marker so the replaced text is always shorter.
    let budget = cap.saturating_sub(64);
    if budget < 24 {
        return s[..s.floor_char_boundary(cap)].to_owned();
    }
    let head_len = (budget * 3 / 5).max(8);
    let tail_len = (budget * 2 / 5).max(8);
    let head = &s[..s.floor_char_boundary(head_len)];
    let tail = &s[s.floor_char_boundary(s.len().saturating_sub(tail_len))..];
    let omitted = s.len().saturating_sub(head.len() + tail.len());
    let marker = format!("\n…[tool output compacted: {omitted} chars omitted]…\n");
    if head.len() + marker.len() + tail.len() >= s.len() {
        return s[..s.floor_char_boundary(cap)].to_owned();
    }
    format!("{head}{marker}{tail}")
}

fn bump(counts: &mut Vec<(String, usize)>, name: &str) {
    if name.is_empty() {
        return;
    }
    if let Some(entry) = counts.iter_mut().find(|(n, _)| n == name) {
        entry.1 += 1;
    } else if counts.len() < 24 {
        counts.push((name.to_owned(), 1));
    }
}

fn parse_tool_args(raw: &Value) -> Value {
    match raw {
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| json!({})),
        other => other.clone(),
    }
}

fn build_summary(removed: &[Value], first_goal: &str) -> String {
    let mut goal = clip(first_goal.trim(), 500);
    let mut previous = String::new();
    let mut files: Vec<String> = Vec::new();
    let mut tools: Vec<(String, usize)> = Vec::new();
    let mut assistant_note = String::new();
    let mut verification = String::new();
    let mut notes: Vec<String> = Vec::new();
    for m in removed {
        let role = field(m, "role");
        let content = m["content"].as_str().unwrap_or("").trim();
        if role == "user" {
            if content.starts_with(SUMMARY_PREFIX) {
                previous = clip(content, 1500);
            } else if goal.is_empty() && !content.is_empty() {
                goal = clip(content, 500);
            } else if !content.is_empty()
                && (content.contains("Harness ") || content.starts_with("User granted"))
                && notes.len() < 3
            {
                notes.push(clip(content, 200));
            }
        }
        if role == "assistant" && !content.is_empty() {
            assistant_note = clip(content, 500);
        }
        if let Some(calls) = m["tool_calls"].as_array() {
            for call in calls {
                let name = field(&call["function"], "name");
                bump(&mut tools, name);
                if matches!(name, "write_file" | "edit_file") {
                    let args = parse_tool_args(&call["function"]["arguments"]);
                    let path = clip(field(&args, "path"), 160);
                    if !path.is_empty() && !files.contains(&path) && files.len() < 12 {
                        files.push(path);
                    }
                }
            }
        }
        if role == "tool" {
            let name = field(m, "name");
            bump(&mut tools, name);
            if name == "verify_changes" {
                if content.contains("\"passed\":true") {
                    verification = "passed".into();
                } else if content.contains("\"passed\":false") {
                    verification = "failed".into();
                }
            }
        }
    }
    let mut out = String::from(
        "[Context compacted — older turns were summarized by the harness to fit the model context window]\n",
    );
    if !goal.is_empty() {
        out.push_str(&format!("- Original goal: {goal}\n"));
    }
    if !previous.is_empty() {
        out.push_str(&format!("- Earlier summary: {previous}\n"));
    }
    if !files.is_empty() {
        out.push_str(&format!("- Files modified so far: {}\n", files.join(", ")));
    }
    let tool_line = tools
        .iter()
        .take(16)
        .map(|(name, count)| format!("{name}×{count}"))
        .collect::<Vec<_>>()
        .join(", ");
    if !tool_line.is_empty() {
        out.push_str(&format!("- Tools used: {tool_line}\n"));
    }
    if !verification.is_empty() {
        out.push_str(&format!("- Last verification: {verification}\n"));
    }
    if !assistant_note.is_empty() {
        out.push_str(&format!("- Last assistant note: {assistant_note}\n"));
    }
    for note in notes {
        out.push_str(&format!("- Harness note: {note}\n"));
    }
    out.push_str(
        "- Continue from the current state; call tools again if omitted details are needed. The dropped transcript is saved as an artifact when listed in the context_compacted event.\n",
    );
    clip(&out, 4000)
}

/// Shrink the largest tool outputs until the request fits `target`, never
/// below `floor` characters. Returns true when anything changed.
fn prune_to_fit(history: &mut [Value], base_tokens: u64, target: u64, floor: usize) -> bool {
    let mut changed = false;
    loop {
        let current = base_tokens.saturating_add(estimate_history_tokens(history));
        if current <= target {
            break;
        }
        let mut best: Option<(usize, usize)> = None;
        for (i, m) in history.iter().enumerate() {
            if m["role"] != "tool" {
                continue;
            }
            let len = m["content"].as_str().map(str::len).unwrap_or(0);
            if len > floor && best.is_none_or(|(_, bl)| len > bl) {
                best = Some((i, len));
            }
        }
        let Some((index, len)) = best else {
            break;
        };
        let cap = (len * 2 / 3).max(floor).min(len.saturating_sub(1));
        let Some(content) = history[index]["content"].as_str() else {
            break;
        };
        let next = shrink_content(content, cap);
        if next.len() >= len {
            break;
        }
        history[index]["content"] = Value::String(next);
        changed = true;
    }
    changed
}

/// Compact `history` when the estimated request crosses the configured
/// fraction of the context window. Returns `None` when no work is needed.
pub fn maybe_compact(
    system: &str,
    tool_tokens: u64,
    history: &mut Vec<Value>,
    limit: u64,
    config: &Value,
) -> Option<Compaction> {
    let limit = limit.clamp(MIN_WINDOW, MAX_WINDOW);
    let base_tokens = usage::estimate_tokens(system).saturating_add(tool_tokens);
    let before_tokens = estimate_request_tokens(system, tool_tokens, history);
    let trigger = trigger_tokens(limit, config);
    if before_tokens <= trigger {
        return None;
    }
    // Keep recent turns within the headroom left after system prompt + tools.
    let available = limit.saturating_sub(base_tokens);
    let keep_budget = (available.saturating_mul(55) / 100)
        .max(600)
        .min(limit.saturating_mul(KEEP_TAIL_PERCENT) / 100)
        .max(600);
    let segments = segment_ranges(history);
    if segments.len() < 2 {
        return None;
    }
    // Pick the smallest suffix of complete turns that fits the tail budget.
    let mut tail_start = segments.len() - 1;
    let mut tail_tokens = segment_tokens(history, segments[tail_start]);
    while tail_start > 1 {
        let candidate = segments[tail_start - 1];
        let tokens = segment_tokens(history, candidate);
        if tail_tokens.saturating_add(tokens) > keep_budget {
            break;
        }
        tail_tokens = tail_tokens.saturating_add(tokens);
        tail_start -= 1;
    }
    let mut removed = Vec::new();
    let mut summary = String::new();
    let mut dropped_segments = 0;
    if tail_start >= 2 {
        let from = segments[1].0;
        let to = segments[tail_start].0;
        removed.extend(history[from..to].iter().cloned());
        dropped_segments = tail_start - 1;
        let first_goal = history
            .first()
            .map(|m| field(m, "content"))
            .unwrap_or_default();
        summary = build_summary(&removed, first_goal);
        let mut next = Vec::with_capacity(history.len() - removed.len() + 1);
        next.extend(history[..from].iter().cloned());
        next.push(json!({"role": "user", "content": summary.clone()}));
        next.extend(history[to..].iter().cloned());
        *history = next;
    }
    // Trim retained historical tool outputs; never drop the latest turn.
    let post_segments = segment_ranges(history);
    let last_start = post_segments.last().map(|s| s.0).unwrap_or(history.len());
    let mut changed = !removed.is_empty();
    for m in history[..last_start].iter_mut() {
        if m["role"] == "tool"
            && let Some(content) = m["content"].as_str()
            && content.len() > MAX_KEPT_TOOL_CHARS
        {
            m["content"] = Value::String(shrink_content(content, MAX_KEPT_TOOL_CHARS));
            changed = true;
        }
    }
    let fit_target = limit
        .saturating_mul(55)
        .saturating_div(100)
        .max(MIN_WINDOW / 2)
        .min(trigger.saturating_sub(1).max(1));
    if prune_to_fit(history, base_tokens, fit_target, MIN_PRUNE_CHARS) {
        changed = true;
    }
    if !changed && removed.is_empty() {
        return None;
    }
    let after_tokens = base_tokens.saturating_add(estimate_history_tokens(history));
    if after_tokens >= before_tokens && removed.is_empty() {
        return None;
    }
    Some(Compaction {
        before_tokens,
        after_tokens,
        dropped_messages: removed.len(),
        dropped_segments,
        summary,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(args: &[(&str, &str, &str)]) -> Vec<Value> {
        let mut history =
            vec![json!({"role": "user", "content": "Build the feature for the project"})];
        for (id, name, path) in args {
            let arguments = json!({"path": path, "content": "x".repeat(1200)}).to_string();
            history.push(json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{"id": id, "type": "function", "function": {"name": name, "arguments": arguments}}],
            }));
            history.push(json!({
                "role": "tool",
                "tool_call_id": id,
                "name": name,
                "content": json!({"success": true, "path": path, "output": "y".repeat(1800)}).to_string(),
            }));
        }
        history
    }

    #[test]
    fn context_window_prefers_explicit_config_and_model_heuristics() {
        assert_eq!(context_window("compatible", "unknown", &json!({})), 128_000);
        assert_eq!(
            context_window("anthropic", "claude-sonnet-4-6", &json!({})),
            200_000
        );
        assert_eq!(
            context_window("gemini", "gemini-2.5-pro", &json!({})),
            1_048_576
        );
        assert_eq!(context_window("openai", "gpt-5.4", &json!({})), 400_000);
        assert_eq!(
            context_window("compatible", "anything", &json!({"contextWindow": 9000})),
            9000
        );
        assert_eq!(
            context_window("compatible", "anything", &json!({"contextWindow": 0})),
            128_000
        );
        assert_eq!(trigger_tokens(10_000, &json!({})), 8000);
        assert_eq!(
            trigger_tokens(10_000, &json!({"contextCompactPercent": 50})),
            5000
        );
        assert_eq!(
            trigger_tokens(10_000, &json!({"contextCompactPercent": 99})),
            9500
        );
    }

    #[test]
    fn compaction_drops_middle_turns_and_keeps_goal_and_recent_pairing() {
        let config = json!({"contextWindow": 4096, "contextCompactPercent": 50});
        let mut history = calls(&[
            ("c1", "write_file", "src/one.rs"),
            ("c2", "edit_file", "src/two.rs"),
            ("c3", "read_file", "src/three.rs"),
            ("c4", "read_file", "src/four.rs"),
            ("c5", "read_file", "src/five.rs"),
            ("c6", "read_file", "src/six.rs"),
        ]);
        let before_len = history.len();
        let result = maybe_compact("system prompt", 0, &mut history, 4096, &config)
            .expect("long history must compact");
        assert!(result.dropped_messages >= 2, "{result:?}");
        assert!(result.dropped_segments >= 1);
        assert!(result.after_tokens < result.before_tokens);
        assert_eq!(
            result.before_tokens,
            estimate_request_tokens(
                "system prompt",
                0,
                &calls(&[
                    ("c1", "write_file", "src/one.rs"),
                    ("c2", "edit_file", "src/two.rs"),
                    ("c3", "read_file", "src/three.rs"),
                    ("c4", "read_file", "src/four.rs"),
                    ("c5", "read_file", "src/five.rs"),
                    ("c6", "read_file", "src/six.rs"),
                ])
            )
        );
        assert!(history.len() < before_len);
        assert_eq!(history[0]["content"], "Build the feature for the project");
        let summary = history
            .iter()
            .find(|m| {
                m["content"]
                    .as_str()
                    .is_some_and(|s| s.starts_with(SUMMARY_PREFIX))
            })
            .expect("summary message");
        let text = summary["content"].as_str().unwrap();
        assert!(text.contains("Original goal: Build the feature"));
        assert!(text.contains("Files modified so far"));
        assert!(text.contains("src/one.rs") || text.contains("src/two.rs"));
        assert!(text.contains("write_file"));
        // Every retained tool result still follows its assistant tool call.
        let mut open: std::collections::BTreeSet<String> = Default::default();
        for m in history.iter() {
            if m["role"] == "assistant"
                && let Some(list) = m["tool_calls"].as_array()
            {
                for call in list {
                    if let Some(id) = call["id"].as_str() {
                        open.insert(id.to_owned());
                    }
                }
            }
            if m["role"] == "tool" {
                let id = field(m, "tool_call_id").to_owned();
                assert!(open.contains(&id), "orphan tool result {id}");
            }
        }
        // The newest turn is kept intact.
        let last = history.last().unwrap();
        assert_eq!(last["role"], "tool");
        assert_eq!(last["tool_call_id"], "c6");
    }

    #[test]
    fn compaction_carries_forward_previous_summary_and_shotgun_tool_results() {
        let config = json!({"contextWindow": 4096, "contextCompactPercent": 50});
        let mut history = vec![
            json!({"role": "user", "content": "Original task"}),
            json!({"role": "assistant", "content": "working"}),
            json!({"role": "tool", "tool_call_id": "a", "name": "verify_changes", "content": json!({"command":"cargo check","passed":false}).to_string()}),
            json!({"role": "user", "content": "[Context compacted — earlier summary]\n- Previous detail"}),
            json!({"role": "user", "content": "Harness budget note: continue"}),
            json!({"role": "assistant", "content": "", "tool_calls":[{"id":"b","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"src/x.rs\"}"}}]}),
            json!({"role": "tool", "tool_call_id":"b","name":"read_file","content":"z".repeat(20000)}),
        ];
        let result = maybe_compact("sys", 0, &mut history, 4096, &config)
            .expect("must compact oversized history");
        assert!(history.len() < 8);
        let joined = history
            .iter()
            .filter_map(|m| m["content"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("Previous detail"), "{joined}");
        if !result.summary.is_empty() {
            assert!(result.summary.contains("Earlier summary"));
        }
        // Huge single tool output is shrunk to fit the window.
        assert!(result.after_tokens <= trigger_tokens(4096, &config));
    }

    #[test]
    fn short_history_is_left_alone_until_it_crosses_the_threshold() {
        let config = json!({"contextWindow": 128_000});
        let mut history = calls(&[("c1", "read_file", "src/a.rs")]);
        let before = history.clone();
        assert!(
            maybe_compact("system", 0, &mut history, 128_000, &config).is_none(),
            "small history must not compact"
        );
        assert_eq!(history, before);
    }

    #[test]
    fn compaction_still_drops_old_turns_when_tools_exceed_window() {
        let config = json!({"contextWindow": 4096, "contextCompactPercent": 50});
        let mut history = calls(&[
            ("c1", "read_file", "src/one.rs"),
            ("c2", "read_file", "src/two.rs"),
            ("c3", "read_file", "src/three.rs"),
            ("c4", "read_file", "src/four.rs"),
        ]);
        let before_len = history.len();
        let result = maybe_compact("system prompt", 20_000, &mut history, 4096, &config)
            .expect("history must compact even with a large tool catalog");
        assert!(result.dropped_messages >= 2, "{result:?}");
        assert!(result.dropped_segments >= 1);
        assert!(history.len() < before_len);
        assert_eq!(history[0]["content"], "Build the feature for the project");
        assert!(history.iter().any(|m| {
            m["content"]
                .as_str()
                .is_some_and(|s| s.starts_with(SUMMARY_PREFIX))
        }));
        // Every retained tool call still has its result and the request estimate terminates.
        assert!(result.after_tokens >= result.before_tokens.saturating_sub(4096));
    }
}
