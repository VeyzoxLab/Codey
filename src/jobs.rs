//! Background job execution manager and persistent SQLite scheduler.

use crate::{Res, field, id, server::App};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const MAX_TAIL_BYTES: usize = 24 * 1024;
const MAX_JOBS_KEPT: usize = 40;
const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, required: &[&str]| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "required": required, "additionalProperties": false
        }})
    };
    vec![
        tool(
            "start_background_job",
            "Start a long-running shell command in the background and return its job ID immediately. Logs stream to a persistent file.",
            json!({
                "command": {"type": "string"},
                "label": {"type": "string"},
                "timeout_secs": {"type": "integer", "minimum": 10, "maximum": 3600}
            }),
            &["command"],
        ),
        tool(
            "list_background_jobs",
            "List active and recent background jobs with status, elapsed time, and exit code.",
            json!({}),
            &[],
        ),
        tool(
            "read_background_job",
            "Read status and recent log tail lines for a background job by ID.",
            json!({
                "id": {"type": "string"},
                "tail_lines": {"type": "integer", "minimum": 10, "maximum": 500}
            }),
            &["id"],
        ),
        tool(
            "stop_background_job",
            "Cancel and terminate a running background job by ID.",
            json!({
                "id": {"type": "string"}
            }),
            &["id"],
        ),
        tool(
            "schedule_create",
            "Create a persistent recurring or one-shot scheduled task (command, verify, or agent_prompt).",
            json!({
                "name": {"type": "string"},
                "kind": {"type": "string", "enum": ["command", "verify", "agent_prompt"]},
                "target": {"type": "string", "description": "Shell command or prompt to run."},
                "interval_minutes": {"type": "integer", "minimum": 1, "maximum": 10080},
                "run_at": {"type": "string", "description": "Optional ISO timestamp for one-shot schedule."}
            }),
            &["name", "kind", "target"],
        ),
        tool(
            "schedule_list",
            "List all persistent scheduled jobs.",
            json!({}),
            &[],
        ),
        tool(
            "schedule_toggle",
            "Enable or disable a scheduled job by ID.",
            json!({
                "id": {"type": "string"},
                "enabled": {"type": "boolean"}
            }),
            &["id", "enabled"],
        ),
        tool(
            "schedule_delete",
            "Delete a scheduled job by ID.",
            json!({
                "id": {"type": "string"}
            }),
            &["id"],
        ),
    ]
}

struct JobEntry {
    id: String,
    label: String,
    command: String,
    project: String,
    root: String,
    status: String,
    exit_code: Option<i32>,
    started_at: i64,
    finished_at: Option<i64>,
    log_path: PathBuf,
    tail: String,
    cancel: CancellationToken,
}

impl JobEntry {
    fn snapshot(&self, include_tail: bool) -> Value {
        let now = self
            .finished_at
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        let mut obj = json!({
            "id": self.id,
            "label": self.label,
            "command": self.command,
            "projectId":self.project,
            "root": self.root,
            "status": self.status,
            "exitCode": self.exit_code,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "elapsedMs": (now - self.started_at).max(0),
            "logPath": self.log_path.to_string_lossy(),
        });
        if include_tail {
            obj["tail"] = json!(self.tail);
        }
        obj
    }
}

#[derive(Default, Clone)]
pub struct JobManager {
    inner: Arc<Mutex<HashMap<String, JobEntry>>>,
}

fn append_tail(buf: &mut String, chunk: &str) {
    buf.push_str(chunk);
    if buf.len() > MAX_TAIL_BYTES {
        let drop = buf.len() - MAX_TAIL_BYTES;
        let idx = buf.ceil_char_boundary(drop);
        buf.drain(..idx);
    }
}

fn decode_stream(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                let bad = error.error_len();
                if valid > 0 {
                    out.push_str(&String::from_utf8_lossy(&pending[..valid]));
                    pending.drain(..valid);
                }
                match bad {
                    Some(len) => {
                        let len = len.clamp(1, pending.len());
                        out.push('\u{fffd}');
                        pending.drain(..len);
                    }
                    None => break,
                }
            }
        }
    }
    out
}

fn write_job_text(
    file: &mut Option<std::fs::File>,
    written: &mut usize,
    manager: &Arc<Mutex<HashMap<String, JobEntry>>>,
    job_id: &str,
    prefix: &'static str,
    text: &str,
) {
    if let Some(f) = file.as_mut()
        && *written < MAX_LOG_BYTES
    {
        let _ = f.write_all(prefix.as_bytes());
        let _ = f.write_all(text.as_bytes());
        *written += prefix.len() + text.len();
    }
    let mut map = manager.lock().unwrap();
    if let Some(job) = map.get_mut(job_id) {
        append_tail(&mut job.tail, text);
    }
}

async fn pump<R: AsyncRead + Unpin + Send + 'static>(
    mut reader: R,
    manager: Arc<Mutex<HashMap<String, JobEntry>>>,
    job_id: String,
    log_path: PathBuf,
    prefix: &'static str,
    redact: Vec<(String, String)>,
) {
    let mut tmp = [0u8; 4096];
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let mut written = file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len() as usize)
        .unwrap_or(0);
    let mut pending = Vec::new();
    let mut redactor = crate::vault::StreamRedactor::new(&redact);
    while let Ok(n) = reader.read(&mut tmp).await {
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&tmp[..n]);
        let text = decode_stream(&mut pending);
        if !text.is_empty() {
            let safe = redactor.push(&text);
            if !safe.is_empty() {
                write_job_text(&mut file, &mut written, &manager, &job_id, prefix, &safe);
            }
        }
    }
    if !pending.is_empty() {
        let text = String::from_utf8_lossy(&pending).into_owned();
        let safe = redactor.push(&text);
        if !safe.is_empty() {
            write_job_text(&mut file, &mut written, &manager, &job_id, prefix, &safe);
        }
    }
    let tail = redactor.finish();
    if !tail.is_empty() {
        write_job_text(&mut file, &mut written, &manager, &job_id, prefix, &tail);
    }
}

impl JobManager {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &self,
        home: &Path,
        root: &Path,
        project: &str,
        command: &str,
        label: &str,
        timeout_secs: u64,
        access: crate::sandbox::Access,
        env: Vec<(String, String)>,
        redact: Vec<(String, String)>,
    ) -> Res<Value> {
        if command.trim().is_empty() || command.len() > 16 * 1024 {
            return Err("Background command must be between 1–16384 characters.".into());
        }
        let work_dir = crate::workspace::workspace(root)?;
        let log_dir = home.join("artifacts");
        let _ = fs::create_dir_all(&log_dir);
        let job_id = id();
        let log_path = log_dir.join(format!("job-{job_id}.log"));
        let cancel = CancellationToken::new();
        let started_at = chrono::Utc::now().timestamp_millis();
        let clean_label = if label.trim().is_empty() {
            let s = command.trim();
            s[..s.floor_char_boundary(s.len().min(60))].to_owned()
        } else {
            label.trim().to_owned()
        };
        let clean_label = crate::vault::redact_text(&clean_label, &redact);
        let displayed_command = crate::vault::redact_text(command, &redact);

        let entry = JobEntry {
            id: job_id.clone(),
            label: clean_label.clone(),
            command: displayed_command,
            project: project.to_owned(),
            root: work_dir.to_string_lossy().into_owned(),
            status: "running".into(),
            exit_code: None,
            started_at,
            finished_at: None,
            log_path: log_path.clone(),
            tail: String::new(),
            cancel: cancel.clone(),
        };
        let initial_snap = entry.snapshot(false);
        {
            let mut map = self.inner.lock().unwrap();
            map.insert(job_id.clone(), entry);
            // Prune oldest completed jobs beyond MAX_JOBS_KEPT
            if map.len() > MAX_JOBS_KEPT {
                let mut done: Vec<(String, i64)> = map
                    .iter()
                    .filter(|(_, j)| j.status != "running")
                    .map(|(k, j)| (k.clone(), j.started_at))
                    .collect();
                done.sort_by_key(|(_, ts)| *ts);
                let excess = map.len().saturating_sub(MAX_JOBS_KEPT);
                for (k, _) in done.into_iter().take(excess) {
                    if let Some(old) = map.remove(&k) {
                        let _ = fs::remove_file(&old.log_path);
                    }
                }
            }
        }

        let manager = self.inner.clone();
        let cmd_str = command.to_owned();
        let limit = Duration::from_secs(timeout_secs.clamp(10, 3600));
        tokio::spawn(async move {
            let mut child = match crate::sandbox::shell_with_env(&work_dir, &cmd_str, access, env)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    let mut map = manager.lock().unwrap();
                    if let Some(j) = map.get_mut(&job_id) {
                        j.status = "failed".into();
                        j.finished_at = Some(chrono::Utc::now().timestamp_millis());
                        let message =
                            crate::vault::redact_text(&format!("Failed to start: {e}\n"), &redact);
                        append_tail(&mut j.tail, &message);
                    }
                    return;
                }
            };
            if let Some(out) = child.stdout.take() {
                tokio::spawn(pump(
                    out,
                    manager.clone(),
                    job_id.clone(),
                    log_path.clone(),
                    "",
                    redact.clone(),
                ));
            }
            if let Some(err) = child.stderr.take() {
                tokio::spawn(pump(
                    err,
                    manager.clone(),
                    job_id.clone(),
                    log_path.clone(),
                    "",
                    redact.clone(),
                ));
            }
            let outcome = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = child.kill().await;
                    ("stopped", None)
                }
                res = timeout(limit, child.wait()) => match res {
                    Ok(Ok(status)) => {
                        let code = status.code();
                        (if status.success() { "done" } else { "failed" }, code)
                    }
                    Ok(Err(_)) => ("failed", None),
                    Err(_) => {
                        let _ = child.kill().await;
                        ("timed_out", None)
                    }
                }
            };
            let mut map = manager.lock().unwrap();
            if let Some(j) = map.get_mut(&job_id) {
                j.status = outcome.0.into();
                j.exit_code = outcome.1;
                j.finished_at = Some(chrono::Utc::now().timestamp_millis());
            }
        });
        Ok(initial_snap)
    }

    pub fn list(&self) -> Vec<Value> {
        let map = self.inner.lock().unwrap();
        let mut rows: Vec<(&JobEntry, i64)> = map.values().map(|j| (j, j.started_at)).collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.1));
        rows.into_iter().map(|(j, _)| j.snapshot(true)).collect()
    }

    pub fn read(&self, job_id: &str, tail_lines: usize) -> Res<Value> {
        let map = self.inner.lock().unwrap();
        let job = map.get(job_id).ok_or("Background job not found.")?;
        let mut snap = job.snapshot(false);
        let lines: Vec<&str> = job.tail.lines().collect();
        let take = tail_lines.clamp(10, 500);
        let start = lines.len().saturating_sub(take);
        snap["tail"] = json!(lines[start..].join("\n"));
        snap["totalTailLines"] = json!(lines.len());
        Ok(snap)
    }

    pub fn stop(&self, job_id: &str) -> Res<Value> {
        let map = self.inner.lock().unwrap();
        let job = map.get(job_id).ok_or("Background job not found.")?;
        if job.status == "running" {
            job.cancel.cancel();
        }
        Ok(json!({"id": job_id, "stopping": true}))
    }
}

pub fn create_schedule(app: &App, root: &Path, project: &str, args: &Value) -> Res<Value> {
    let name = field(args, "name").trim();
    let kind = match field(args, "kind") {
        k @ ("command" | "verify" | "agent_prompt") => k,
        _ => return Err("Invalid schedule kind (command | verify | agent_prompt).".into()),
    };
    if kind != "agent_prompt" {
        crate::workspace::workspace(root)?;
    }
    let target = field(args, "target").trim();
    if name.is_empty() || target.is_empty() {
        return Err("Schedule name and payload are required.".into());
    }
    if name.chars().count() > 200 || target.len() > 16 * 1024 {
        return Err("Schedule name is limited to 200 characters and the payload to 16 KiB.".into());
    }
    let now = chrono::Utc::now().timestamp_millis();
    let interval_min = args["interval_minutes"]
        .as_u64()
        .filter(|&m| m >= 1)
        .map(|m| m.min(10080));
    let run_at = field(args, "run_at").trim().to_owned();
    let next_run = if let Some(m) = interval_min {
        now + (m as i64) * 60_000
    } else if !run_at.is_empty() {
        chrono::DateTime::parse_from_rfc3339(&run_at)
            .map(|dt| dt.timestamp_millis())
            .map_err(|_| "run_at must be in ISO-8601 (RFC3339) format.")?
    } else {
        now + 60 * 60_000
    };
    let item = json!({
        "id":id(),
        "projectId":project,
        "name": name,
        "kind": kind,
        "target": target,
        "root": root.to_string_lossy(),
        "intervalMinutes": interval_min.unwrap_or(0),
        "runAt": run_at,
        "enabled": args["enabled"] != false,
        "lastRun": 0,
        "nextRun": next_run,
        "lastStatus": "idle",
        "lastOutput": "",
        "runCount": 0,
    });
    app.db.save("schedules", item)
}

pub fn run_schedule_now(app: &App, sched_id: &str) -> Res<Value> {
    let mut item = app.db.get("schedules", sched_id)?;
    let root = PathBuf::from(field(&item, "root"));
    let project = field(&item, "projectId");
    let kind = field(&item, "kind");
    if !project.is_empty()
        && kind != "agent_prompt"
        && Path::new(field(&app.db.get("projects", project)?, "root")) != root
    {
        return Err("Scheduled workspace changed. Create a new schedule.".into());
    }
    let target = field(&item, "target");
    let now = chrono::Utc::now().timestamp_millis();
    let (status, output) = match kind {
        "command" | "verify" => {
            let cmd = if target.is_empty() && kind == "verify" {
                let env = crate::harness::gather_environment(&root);
                field(&env, "detected_verify_command").to_owned()
            } else {
                target.to_owned()
            };
            match app.jobs.start(
                &app.home,
                &root,
                project,
                &cmd,
                &format!("Schedule: {}", field(&item, "name")),
                300,
                Default::default(),
                Vec::new(),
                Vec::new(),
            ) {
                Ok(job) => ("started", format!("Job {}", field(&job, "id"))),
                Err(e) => ("error", e),
            }
        }
        "agent_prompt" => {
            app.db.save(
                if project.is_empty() {
                    "tasks"
                } else {
                    "projectTasks"
                },
                json!({
                    "projectId":project,
                    "title": format!("[Schedule] {}", field(&item, "name")),
                    "note": target,
                    "priority": 1,
                    "status": "todo",
                    "done": false,
                    "date": chrono::Local::now().format("%Y-%m-%d").to_string(),
                }),
            )?;
            (
                "queued_task",
                "Created task from recurring schedule.".into(),
            )
        }
        _ => ("error", "Unsupported schedule kind.".into()),
    };
    item["lastRun"] = json!(now);
    item["lastStatus"] = json!(status);
    item["lastOutput"] = json!(output);
    item["runCount"] = json!(item["runCount"].as_u64().unwrap_or(0) + 1);
    let interval = item["intervalMinutes"].as_u64().unwrap_or(0);
    if interval > 0 {
        item["nextRun"] = json!(now + (interval as i64) * 60_000);
    } else {
        item["enabled"] = json!(false);
    }
    app.db.save("schedules", item)
}

pub fn spawn_scheduler(app: Arc<App>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        loop {
            tick.tick().await;
            let now = chrono::Utc::now().timestamp_millis();
            let Ok(list) = app.db.list("schedules") else {
                continue;
            };
            for sched in list {
                if sched["enabled"] != true {
                    continue;
                }
                let next_run = sched["nextRun"].as_i64().unwrap_or(0);
                if next_run > 0
                    && next_run <= now
                    && let Err(error) = run_schedule_now(&app, field(&sched, "id"))
                {
                    let id = field(&sched, "id");
                    let mut item = app.db.get("schedules", id).unwrap_or(sched);
                    item["lastRun"] = json!(now);
                    item["lastStatus"] = json!("error");
                    item["lastOutput"] = json!(error);
                    let interval = item["intervalMinutes"].as_u64().unwrap_or(0);
                    if interval > 0 {
                        item["nextRun"] = json!(now + (interval as i64) * 60_000);
                    } else {
                        item["enabled"] = json!(false);
                    }
                    let _ = app.db.save("schedules", item);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_decode_preserves_split_utf8() {
        let mut pending = Vec::new();
        let bytes = "Xin chào ☕".as_bytes();
        let (a, b) = bytes.split_at(7);
        pending.extend_from_slice(a);
        let first = decode_stream(&mut pending);
        assert_eq!(first, "Xin ch");
        assert!(!pending.is_empty());
        pending.extend_from_slice(b);
        let second = decode_stream(&mut pending);
        assert_eq!(format!("{first}{second}"), "Xin chào ☕");
        assert!(pending.is_empty());
        pending.extend_from_slice(b"ok\xffdone");
        assert_eq!(decode_stream(&mut pending), "ok\u{fffd}done");
        assert!(pending.is_empty());
    }
}
