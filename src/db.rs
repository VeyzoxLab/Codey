use crate::{Res, err, field, id};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{path::Path, sync::Mutex};

#[cfg(windows)]
fn protect(data: &[u8], seal: bool) -> Res<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI allocates the output. The input is read-only for the duration of the call.
    unsafe {
        let success = if seal {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if success == 0 {
            return Err("Could not open the Windows credential store for this account".into());
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}
#[cfg(not(windows))]
fn protect(data: &[u8], seal: bool) -> Res<Vec<u8>> {
    if seal {
        if data.len() > 64 * 1024 {
            return Err("Secret exceeds the 64 KiB keychain limit.".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        keychain::store(&id, data)?;
        Ok(format!("kc:{id}").into_bytes())
    } else {
        let value = std::str::from_utf8(data).map_err(|_| "Invalid secret store reference.")?;
        let id = value
            .strip_prefix("kc:")
            .ok_or("Invalid secret store reference.")?;
        if uuid::Uuid::parse_str(id).is_err() {
            return Err("Invalid secret store reference.".into());
        }
        keychain::load(id)
    }
}

#[cfg_attr(windows, allow(dead_code))]
mod keychain {
    use crate::Res;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    fn current_os() -> &'static str {
        if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            "other"
        }
    }

    pub(super) fn plan(
        os: &str,
        action: &str,
        id: &str,
        secret: Option<&[u8]>,
    ) -> Res<(String, Vec<String>, Option<Vec<u8>>)> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_{}".contains(&b))
        {
            return Err("Invalid keychain entry id.".into());
        }
        match (os, action) {
            ("macos", "store") => {
                let secret = secret.ok_or("Missing secret value.")?;
                if secret.len() > 64 * 1024 || secret.contains(&0) {
                    return Err("Invalid secret value.".into());
                }
                let text = std::str::from_utf8(secret).map_err(|_| "Secret must be UTF-8.")?;
                Ok((
                    "/usr/bin/security".into(),
                    vec![
                        "add-generic-password".into(),
                        "-U".into(),
                        "-a".into(),
                        id.into(),
                        "-s".into(),
                        "Codey".into(),
                        "-w".into(),
                        text.into(),
                    ],
                    None,
                ))
            }
            ("macos", "load") => Ok((
                "/usr/bin/security".into(),
                vec![
                    "find-generic-password".into(),
                    "-a".into(),
                    id.into(),
                    "-s".into(),
                    "Codey".into(),
                    "-w".into(),
                ],
                None,
            )),
            ("macos", "delete") => Ok((
                "/usr/bin/security".into(),
                vec![
                    "delete-generic-password".into(),
                    "-a".into(),
                    id.into(),
                    "-s".into(),
                    "Codey".into(),
                ],
                None,
            )),
            ("linux", "store") => {
                let secret = secret.ok_or("Missing secret value.")?;
                if secret.len() > 64 * 1024 || secret.contains(&0) {
                    return Err("Invalid secret value.".into());
                }
                Ok((
                    "secret-tool".into(),
                    vec![
                        "store".into(),
                        "--label=Codey".into(),
                        "codey".into(),
                        id.into(),
                    ],
                    Some(secret.to_vec()),
                ))
            }
            ("linux", "load") => Ok((
                "secret-tool".into(),
                vec!["lookup".into(), "codey".into(), id.into()],
                None,
            )),
            ("linux", "delete") => Ok((
                "secret-tool".into(),
                vec!["clear".into(), "codey".into(), id.into()],
                None,
            )),
            _ => Err(
                "No OS keychain is available on this platform. Use Ollama without a key.".into(),
            ),
        }
    }

    fn run(plan: (String, Vec<String>, Option<Vec<u8>>)) -> Res<Vec<u8>> {
        let (program, args, input) = plan;
        let mut child = Command::new(program)
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(
                |_| "OS keychain tool was not found. Install secret-tool or use macOS Keychain.",
            )?;
        if let Some(data) = input {
            let mut pipe = child.stdin.take().ok_or("Missing keychain stdin.")?;
            pipe.write_all(&data)
                .map_err(|_| "Could not send secret to the OS keychain.")?;
        }
        let output = child
            .wait_with_output()
            .map_err(|_| "Could not access the OS keychain.")?;
        if !output.status.success() {
            return Err("Could not access the OS keychain for this account.".into());
        }
        if output.stdout.len() > 1024 * 1024 {
            return Err("OS keychain returned an oversized secret.".into());
        }
        let mut value = output.stdout;
        while matches!(value.last(), Some(b'\n' | b'\r')) {
            value.pop();
        }
        Ok(value)
    }

    pub(super) fn store(id: &str, secret: &[u8]) -> Res<()> {
        let plan = plan(current_os(), "store", id, Some(secret))?;
        run(plan)?;
        Ok(())
    }

    pub(super) fn load(id: &str) -> Res<Vec<u8>> {
        let plan = plan(current_os(), "load", id, None)?;
        run(plan)
    }

    pub(super) fn remove(id: &str) -> Res<()> {
        let plan = plan(current_os(), "delete", id, None)?;
        run(plan)?;
        Ok(())
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn release(secret: Option<&[u8]>) {
    #[cfg(not(windows))]
    if let Some(bytes) = secret
        && let Ok(text) = std::str::from_utf8(bytes)
        && let Some(id) = text.strip_prefix("kc:")
        && uuid::Uuid::parse_str(id).is_ok()
    {
        let _ = keychain::remove(id);
    }
    #[cfg(windows)]
    let _ = secret;
}

/// A profile is held only for one SQLite transaction. Its login identifier
/// changes every time the user signs in, even on the same account.
pub struct Profile<'a> {
    db: &'a Connection,
    pub session: Value,
}

pub struct Store {
    db: Mutex<Connection>,
    cloud: Option<crate::supabase::Config>,
    pub sync_gate: tokio::sync::Mutex<()>,
}
const CHANGED: &str = "Account or sync settings changed.";

fn read(db: &Connection, kind: &str, key: &str) -> Res<Option<Value>> {
    let s: Option<String> = db
        .query_row(
            "SELECT data FROM items WHERE kind=? AND id=?",
            params![kind, key],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    s.map(|v| serde_json::from_str(&v).map_err(err)).transpose()
}

impl Store {
    #[cfg(test)]
    pub fn open(path: &Path) -> Res<Self> {
        Self::open_with_cloud(path, None)
    }
    pub fn cloud_config(&self) -> Res<&crate::supabase::Config> {
        self.cloud.as_ref().ok_or_else(|| {
            "Cloud sync is not configured. Set CODEY_SUPABASE_URL and CODEY_SUPABASE_KEY and restart Codey.".to_owned()
        })
    }
    pub fn open_with_cloud(path: &Path, cloud: Option<crate::supabase::Config>) -> Res<Self> {
        let db = Connection::open(path).map_err(err)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;
        CREATE TABLE IF NOT EXISTS items(kind TEXT, id TEXT, data TEXT NOT NULL, secret BLOB, seq INTEGER, PRIMARY KEY(kind,id));
        CREATE TABLE IF NOT EXISTS init(k TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS thread_headers(
            id TEXT PRIMARY KEY, summary TEXT NOT NULL, seq INTEGER, position INTEGER
        );
        CREATE TRIGGER IF NOT EXISTS thread_header_insert AFTER INSERT ON items
        WHEN NEW.kind='threads' BEGIN
            INSERT INTO thread_headers VALUES(
                NEW.id,json_remove(NEW.data,'$.messages'),NEW.seq,NEW.rowid)
                ON CONFLICT(id) DO UPDATE SET summary=excluded.summary,
                    seq=excluded.seq, position=excluded.position;
        END;
        CREATE TRIGGER IF NOT EXISTS thread_header_update AFTER UPDATE OF data ON items
        WHEN NEW.kind='threads' BEGIN
            INSERT INTO thread_headers VALUES(
                NEW.id,json_remove(NEW.data,'$.messages'),NEW.seq,NEW.rowid)
                ON CONFLICT(id) DO UPDATE SET summary=excluded.summary,
                    seq=excluded.seq, position=excluded.position;
        END;
        CREATE TRIGGER IF NOT EXISTS thread_header_delete AFTER DELETE ON items
        WHEN OLD.kind='threads' BEGIN
            DELETE FROM thread_headers WHERE id=OLD.id;
        END;
        INSERT OR IGNORE INTO thread_headers
            SELECT id,json_remove(data,'$.messages'),seq,rowid FROM items
            WHERE kind='threads' AND NOT EXISTS (SELECT 1 FROM init WHERE k='thread_headers_v1');
        INSERT OR IGNORE INTO init(k) VALUES('thread_headers_v1');
        CREATE TABLE IF NOT EXISTS usage_log(
            id TEXT PRIMARY KEY,
            ts INTEGER NOT NULL,
            thread_id TEXT,
            subagent_id TEXT,
            orchestrator_id TEXT,
            provider TEXT,
            account_id TEXT,
            model TEXT,
            input_tokens INTEGER,
            output_tokens INTEGER,
            cached_tokens INTEGER,
            reasoning_tokens INTEGER,
            estimated INTEGER,
            est_cost_usd REAL,
            latency_ms INTEGER,
            rounds INTEGER,
            ok INTEGER,
            tokens_saved INTEGER DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_usage_ts ON usage_log(ts DESC);
        CREATE TABLE IF NOT EXISTS tool_audit(
            id TEXT PRIMARY KEY,
            ts INTEGER NOT NULL,
            thread_id TEXT,
            subagent_id TEXT,
            tool TEXT,
            args_preview TEXT,
            duration_ms INTEGER,
            ok INTEGER,
            bytes_in INTEGER,
            bytes_out INTEGER,
            approval TEXT,
            artifact_id TEXT,
            error TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_tool_audit_ts ON tool_audit(ts DESC);
        CREATE INDEX IF NOT EXISTS idx_tool_audit_thread ON tool_audit(thread_id, ts DESC);").map_err(err)?;
        // Old releases kept no project binding. Discard the old login only,
        // never the offline tasks, drafts or settings, and require a fresh login.
        db.execute(
            "DELETE FROM items WHERE kind='cloud' AND id='session'
             AND (COALESCE(json_extract(data,'$.project'),'')='' OR json_extract(data,'$.scope') IS NULL)",
            [],
        )
        .map_err(err)?;
        Ok(Self {
            db: Mutex::new(db),
            cloud,
            sync_gate: tokio::sync::Mutex::new(()),
        })
    }
    /// Never hold this transaction over HTTP. For a sync we re-check the
    /// original login and revision in each transaction, including the commit.
    pub fn with_scope<T>(
        &self,
        expected: Option<&str>,
        op: impl FnOnce(&Profile<'_>) -> Res<T>,
    ) -> Res<T> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        // Missing or different project: work offline without deleting the saved login.
        let session = read(&tx, "cloud", "session")?
            .filter(|s| {
                self.cloud
                    .as_ref()
                    .is_some_and(|c| field(s, "project") == c.project_id())
            })
            .unwrap_or_default();
        if expected.is_some_and(|id| id != field(&session, "scope")) {
            return Err(CHANGED.into());
        }
        let profile = Profile { db: &tx, session };
        let result = op(&profile)?;
        tx.commit().map_err(err)?;
        Ok(result)
    }
    pub fn with_cloud<T>(&self, req: &Value, op: impl FnOnce(&Profile<'_>) -> Res<T>) -> Res<T> {
        self.with_scope(req["scope"].as_str(), |p| {
            if p.session.is_null() {
                return Err("You are not signed in to Codey.".into());
            }
            if req
                .get("revision")
                .is_some_and(|r| r != &p.session["revision"])
            {
                return Err(CHANGED.into());
            }
            op(p)
        })
    }
    pub fn profile(&self) -> Res<Value> {
        self.with_scope(None, |p| p.snapshot())
    }
    pub fn scope(&self) -> Res<String> {
        self.with_scope(None, |p| Ok(field(&p.session, "scope").to_owned()))
    }
    pub fn list(&self, kind: &str) -> Res<Vec<Value>> {
        self.with_scope(None, |p| p.list(kind))
    }
    pub fn list_in(&self, scope: &str, kind: &str) -> Res<Vec<Value>> {
        self.with_scope(Some(scope), |p| p.list(kind))
    }
    pub fn get(&self, kind: &str, key: &str) -> Res<Value> {
        self.with_scope(None, |p| p.get(kind, key))
    }
    pub fn find(&self, kind: &str, key: &str) -> Res<Option<Value>> {
        self.with_scope(None, |p| p.find(kind, key))
    }
    pub fn get_in(&self, scope: &str, kind: &str, key: &str) -> Res<Value> {
        self.with_scope(Some(scope), |p| p.get(kind, key))
    }
    pub fn key(&self, kind: &str, key: &str) -> Res<String> {
        self.with_scope(None, |p| p.key(kind, key))
    }
    /// Replace only the protected secret while keeping metadata and `updated` intact.
    pub fn update_key(&self, kind: &str, key: &str, secret: &str) -> Res<()> {
        self.with_scope(None, |p| {
            let previous: Option<Vec<u8>> =
                p.db.query_row(
                    "SELECT secret FROM items WHERE kind=? AND id=?",
                    params![p.bucket(kind), key],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?
                .flatten();
            let bytes = protect(secret.as_bytes(), true)?;
            let changed =
                p.db.execute(
                    "UPDATE items SET secret=? WHERE kind=? AND id=?",
                    params![bytes, p.bucket(kind), key],
                )
                .map_err(err)?;
            if changed == 0 {
                return Err("Connection not found.".into());
            }
            release(previous.as_deref());
            Ok(())
        })
    }
    pub fn save(&self, kind: &str, item: Value) -> Res<Value> {
        self.with_scope(None, |p| p.save(kind, item, None))
    }
    pub fn save_in(&self, scope: &str, kind: &str, item: Value) -> Res<Value> {
        self.with_scope(Some(scope), |p| p.save(kind, item, None))
    }
    pub fn delete(&self, kind: &str, key: &str) -> Res<Value> {
        self.with_scope(None, |p| p.delete(kind, key, kind == "tasks"))
    }
    pub fn delete_in(&self, scope: &str, kind: &str, key: &str) -> Res<Value> {
        self.with_scope(Some(scope), |p| p.delete(kind, key, kind == "tasks"))
    }
    pub fn log_usage(&self, entry: &Value) -> Res<()> {
        let db = self.db.lock().unwrap();
        let key = if field(entry, "id").is_empty() {
            id()
        } else {
            field(entry, "id").to_owned()
        };
        let ts = entry["ts"]
            .as_i64()
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        db.execute(
            "INSERT INTO usage_log(
                id, ts, thread_id, subagent_id, orchestrator_id, provider, account_id, model,
                input_tokens, output_tokens, cached_tokens, reasoning_tokens,
                estimated, est_cost_usd, latency_ms, rounds, ok, tokens_saved
            ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
            params![
                key,
                ts,
                field(entry, "thread_id"),
                field(entry, "subagent_id"),
                field(entry, "orchestrator_id"),
                field(entry, "provider"),
                field(entry, "account_id"),
                field(entry, "model"),
                entry["input_tokens"].as_i64().unwrap_or(0),
                entry["output_tokens"].as_i64().unwrap_or(0),
                entry["cached_tokens"].as_i64().unwrap_or(0),
                entry["reasoning_tokens"].as_i64().unwrap_or(0),
                i64::from(entry["estimated"] == true),
                entry["est_cost_usd"].as_f64().unwrap_or(0.0),
                entry["latency_ms"].as_i64().unwrap_or(0),
                entry["rounds"].as_i64().unwrap_or(1),
                i64::from(entry["ok"] != false),
                entry["tokens_saved"].as_i64().unwrap_or(0),
            ],
        )
        .map_err(err)?;
        Ok(())
    }
    pub fn log_tool(&self, entry: &Value) -> Res<()> {
        let db = self.db.lock().unwrap();
        let key = if field(entry, "id").is_empty() {
            id()
        } else {
            field(entry, "id").to_owned()
        };
        let ts = entry["ts"]
            .as_i64()
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        db.execute(
            "INSERT INTO tool_audit(
                id, ts, thread_id, subagent_id, tool, args_preview,
                duration_ms, ok, bytes_in, bytes_out, approval, artifact_id, error
            ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                key,
                ts,
                field(entry, "thread_id"),
                field(entry, "subagent_id"),
                field(entry, "tool"),
                field(entry, "args_preview"),
                entry["duration_ms"].as_i64().unwrap_or(0),
                i64::from(entry["ok"] == true),
                entry["bytes_in"].as_i64().unwrap_or(0),
                entry["bytes_out"].as_i64().unwrap_or(0),
                field(entry, "approval"),
                field(entry, "artifact_id"),
                field(entry, "error"),
            ],
        )
        .map_err(err)?;
        Ok(())
    }
    pub fn recent_rpm(&self, window_ms: i64) -> Res<u64> {
        let db = self.db.lock().unwrap();
        let cutoff = chrono::Utc::now().timestamp_millis() - window_ms.max(1000);
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM usage_log WHERE ts >= ?1 AND model <> ''",
                [cutoff],
                |r| r.get(0),
            )
            .map_err(err)?;
        Ok(count.max(0) as u64)
    }
    pub fn thread_index(&self) -> Res<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db
            .prepare("SELECT summary FROM thread_headers ORDER BY seq DESC,position DESC")
            .map_err(err)?;
        stmt.query_map([], |row| row.get::<_, String>(0))
            .map_err(err)?
            .map(|row| {
                let mut item: Value = serde_json::from_str(&row.map_err(err)?).map_err(err)?;
                item["unloaded"] = json!(true);
                item["messages"] = json!([]);
                Ok(item)
            })
            .collect()
    }

    pub fn search_threads(&self, query: &str) -> Res<Vec<String>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.db.lock().unwrap();
        let mut stmt = db
            .prepare(
                "SELECT items.id, json_extract(m.value,'$.content') FROM items,
             json_each(items.data,'$.messages') m WHERE items.kind='threads'
             AND m.type='object' ORDER BY items.id",
            )
            .map_err(err)?;
        let mut rows = stmt.query([]).map_err(err)?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            let id: String = row.get(0).map_err(err)?;
            if ids.last() != Some(&id)
                && row
                    .get::<_, Option<String>>(1)
                    .map_err(err)?
                    .is_some_and(|s| s.to_lowercase().contains(&needle))
            {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn usage_for_thread(&self, thread: &str) -> Res<(u64, f64)> {
        if thread.is_empty() {
            return Ok((0, 0.0));
        }
        let db = self.db.lock().unwrap();
        let (tokens, cost): (i64, f64) = db
            .query_row(
                "SELECT COALESCE(SUM(input_tokens + output_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0)
                 FROM usage_log WHERE thread_id=?1",
                [thread],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        Ok((tokens.max(0) as u64, cost.max(0.0)))
    }
    pub fn usage_for_project(&self, project: &str) -> Res<(u64, f64)> {
        if project.is_empty() {
            return Ok((0, 0.0));
        }
        let db = self.db.lock().unwrap();
        let (tokens, cost): (i64, f64) = db
            .query_row(
                "SELECT COALESCE(SUM(input_tokens + output_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0)
                 FROM usage_log
                 WHERE thread_id=?1 OR thread_id IN (
                    SELECT id FROM items
                    WHERE kind='threads' AND json_extract(data,'$.projectId')=?1
                 )",
                [project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        Ok((tokens.max(0) as u64, cost.max(0.0)))
    }
    pub fn query_usage(&self, since_ms: i64) -> Res<Value> {
        let db = self.db.lock().unwrap();
        let (
            calls,
            input_tokens,
            output_tokens,
            cached_tokens,
            reasoning_tokens,
            est_cost_usd,
            tokens_saved,
            ok_calls,
            total_latency,
            estimated_calls,
        ): (i64, i64, i64, i64, i64, f64, i64, i64, i64, i64) = db
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(input_tokens),0),
                    COALESCE(SUM(output_tokens),0),
                    COALESCE(SUM(cached_tokens),0),
                    COALESCE(SUM(reasoning_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0),
                    COALESCE(SUM(tokens_saved),0),
                    COALESCE(SUM(CASE WHEN ok=1 THEN 1 ELSE 0 END),0),
                    COALESCE(SUM(latency_ms),0),
                    COALESCE(SUM(CASE WHEN estimated=1 THEN 1 ELSE 0 END),0)
                 FROM usage_log WHERE ts >= ?1",
                [since_ms],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                    ))
                },
            )
            .map_err(err)?;

        let (tool_calls, tool_ok, tool_bytes_in, tool_bytes_out, tool_ms): (
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = db
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN ok=1 THEN 1 ELSE 0 END),0),
                    COALESCE(SUM(bytes_in),0),
                    COALESCE(SUM(bytes_out),0),
                    COALESCE(SUM(duration_ms),0)
                 FROM tool_audit WHERE ts >= ?1",
                [since_ms],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(err)?;

        let mut stmt = db
            .prepare(
                "SELECT COALESCE(NULLIF(provider,''),'local'), COALESCE(NULLIF(model,''),'graphify'),
                    COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
                    COALESCE(SUM(cached_tokens),0), COALESCE(SUM(reasoning_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0), COALESCE(SUM(latency_ms),0)
                 FROM usage_log
                 WHERE ts >= ?1 AND model <> ''
                 GROUP BY 1, 2
                 ORDER BY SUM(input_tokens + output_tokens) DESC
                 LIMIT 40",
            )
            .map_err(err)?;
        let by_model: Vec<Value> = stmt
            .query_map([since_ms], |r| {
                Ok(json!({
                    "provider": r.get::<_, String>(0)?,
                    "model": r.get::<_, String>(1)?,
                    "calls": r.get::<_, i64>(2)?,
                    "inputTokens": r.get::<_, i64>(3)?,
                    "outputTokens": r.get::<_, i64>(4)?,
                    "cachedTokens": r.get::<_, i64>(5)?,
                    "reasoningTokens": r.get::<_, i64>(6)?,
                    "estCostUsd": r.get::<_, f64>(7)?,
                    "latencyMs": r.get::<_, i64>(8)?,
                }))
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;

        let mut tstmt = db
            .prepare(
                "SELECT tool, COUNT(*), COALESCE(SUM(CASE WHEN ok=1 THEN 1 ELSE 0 END),0),
                    COALESCE(SUM(duration_ms),0), COALESCE(SUM(bytes_out),0)
                 FROM tool_audit
                 WHERE ts >= ?1
                 GROUP BY tool
                 ORDER BY COUNT(*) DESC
                 LIMIT 40",
            )
            .map_err(err)?;
        let by_tool: Vec<Value> = tstmt
            .query_map([since_ms], |r| {
                Ok(json!({
                    "tool": r.get::<_, String>(0)?,
                    "calls": r.get::<_, i64>(1)?,
                    "ok": r.get::<_, i64>(2)?,
                    "durationMs": r.get::<_, i64>(3)?,
                    "bytesOut": r.get::<_, i64>(4)?,
                }))
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;

        let mut thstmt = db
            .prepare(
                "SELECT thread_id, COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0), MAX(ts)
                 FROM usage_log
                 WHERE ts >= ?1 AND thread_id <> ''
                 GROUP BY thread_id
                 ORDER BY SUM(input_tokens + output_tokens) DESC
                 LIMIT 25",
            )
            .map_err(err)?;
        let by_thread: Vec<Value> = thstmt
            .query_map([since_ms], |r| {
                Ok(json!({
                    "threadId": r.get::<_, String>(0)?,
                    "calls": r.get::<_, i64>(1)?,
                    "inputTokens": r.get::<_, i64>(2)?,
                    "outputTokens": r.get::<_, i64>(3)?,
                    "estCostUsd": r.get::<_, f64>(4)?,
                    "lastTs": r.get::<_, i64>(5)?,
                }))
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;

        let mut dstmt = db
            .prepare(
                "SELECT strftime('%Y-%m-%d', ts/1000, 'unixepoch', 'localtime') AS day,
                    COALESCE(SUM(input_tokens + output_tokens),0),
                    COALESCE(SUM(est_cost_usd),0.0),
                    COALESCE(SUM(tokens_saved),0),
                    COUNT(*)
                 FROM usage_log
                 WHERE ts >= ?1
                 GROUP BY day
                 ORDER BY day ASC",
            )
            .map_err(err)?;
        let daily: Vec<Value> = dstmt
            .query_map([since_ms], |r| {
                Ok(json!({
                    "day": r.get::<_, String>(0)?,
                    "tokens": r.get::<_, i64>(1)?,
                    "estCostUsd": r.get::<_, f64>(2)?,
                    "tokensSaved": r.get::<_, i64>(3)?,
                    "calls": r.get::<_, i64>(4)?,
                }))
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;

        let mut rstmt = db
            .prepare(
                "SELECT id, ts, thread_id, subagent_id, tool, args_preview, duration_ms,
                    ok, bytes_in, bytes_out, approval, artifact_id, error
                 FROM tool_audit
                 WHERE ts >= ?1
                 ORDER BY ts DESC
                 LIMIT 120",
            )
            .map_err(err)?;
        let recent_tools: Vec<Value> = rstmt
            .query_map([since_ms], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "ts": r.get::<_, i64>(1)?,
                    "threadId": r.get::<_, String>(2)?,
                    "subagentId": r.get::<_, String>(3)?,
                    "tool": r.get::<_, String>(4)?,
                    "argsPreview": r.get::<_, String>(5)?,
                    "durationMs": r.get::<_, i64>(6)?,
                    "ok": r.get::<_, i64>(7)? == 1,
                    "bytesIn": r.get::<_, i64>(8)?,
                    "bytesOut": r.get::<_, i64>(9)?,
                    "approval": r.get::<_, String>(10)?,
                    "artifactId": r.get::<_, String>(11)?,
                    "error": r.get::<_, String>(12)?,
                }))
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;

        Ok(json!({
            "totals": {
                "calls": calls,
                "okCalls": ok_calls,
                "inputTokens": input_tokens,
                "outputTokens": output_tokens,
                "cachedTokens": cached_tokens,
                "reasoningTokens": reasoning_tokens,
                "totalTokens": input_tokens + output_tokens,
                "estimatedCalls": estimated_calls,
                "estCostUsd": est_cost_usd,
                "latencyMs": total_latency,
                "tokensSaved": tokens_saved,
                "toolCalls": tool_calls,
                "toolOk": tool_ok,
                "toolBytesIn": tool_bytes_in,
                "toolBytesOut": tool_bytes_out,
                "toolDurationMs": tool_ms,
            },
            "byModel": by_model,
            "byTool": by_tool,
            "byThread": by_thread,
            "daily": daily,
            "recentTools": recent_tools,
        }))
    }
    pub fn clear_usage(&self) -> Res<()> {
        let db = self.db.lock().unwrap();
        db.execute_batch("DELETE FROM usage_log; DELETE FROM tool_audit;")
            .map_err(err)?;
        Ok(())
    }
}

impl Profile<'_> {
    pub fn for_session(&self, session: Value) -> Profile<'_> {
        Profile {
            db: self.db,
            session,
        }
    }
    pub fn local(&self) -> Profile<'_> {
        Profile {
            db: self.db,
            session: Value::Null,
        }
    }
    /// Keep existing unscoped rows as the private offline profile. A login
    /// never guesses which remote account should own an older local record.
    fn bucket(&self, kind: &str) -> String {
        if !self.session.is_null()
            && matches!(kind, "tasks" | "deleted_tasks" | "settings" | "cloud_prefs")
        {
            format!(
                "{}:{}:{}",
                kind,
                field(&self.session, "project"),
                field(&self.session, "userId")
            )
        } else {
            kind.to_owned()
        }
    }
    pub fn snapshot(&self) -> Res<Value> {
        Ok(
            json!({"cloud": self.session, "settings": self.settings()?, "tasks":self.list("tasks")?}),
        )
    }
    pub fn list(&self, kind: &str) -> Res<Vec<Value>> {
        let mut q = self
            .db
            .prepare("SELECT data FROM items WHERE kind=?1 ORDER BY seq DESC,rowid DESC")
            .map_err(err)?;
        q.query_map([self.bucket(kind)], |r| r.get::<_, String>(0))
            .map_err(err)?
            .map(|v| serde_json::from_str(&v.map_err(err)?).map_err(err))
            .collect()
    }
    pub fn find(&self, kind: &str, key: &str) -> Res<Option<Value>> {
        read(self.db, &self.bucket(kind), key)
    }
    pub fn get(&self, kind: &str, key: &str) -> Res<Value> {
        if kind == "settings" && key == "main" {
            return self.settings();
        }
        self.find(kind, key)?
            .ok_or_else(|| "Selected item not found".to_owned())
    }
    fn settings(&self) -> Res<Value> {
        let mut value = read(self.db, "settings", "main")?
            .unwrap_or_else(|| json!({"id":"main","root":"","disabled":[]}));
        if !self.session.is_null() {
            let personal = self.find("settings", "main")?.unwrap_or_default();
            strip_personal(&mut value);
            value
                .as_object_mut()
                .unwrap()
                .extend(crate::supabase::filter_syncable_settings(&personal));
            value["updated"] = json!(personal["updated"].as_i64().unwrap_or_default());
        }
        Ok(value)
    }
    // Machine preferences are kept on the device. Only the personalized
    // fields live in the account bucket and advance its sync timestamp.
    fn save_settings(&self, mut item: Value, updated: Option<i64>) -> Res<Value> {
        use crate::supabase::filter_syncable_settings as personal;
        let previous = self.local().settings()?;
        let mut values = Value::Object(personal(&item));
        strip_personal(&mut item);
        item.as_object_mut().unwrap().extend(personal(&previous));
        self.local()
            .write("settings", item, previous["updated"].as_i64())?;
        let old = self.find("settings", "main")?.unwrap_or_default();
        if updated.is_some() || values != Value::Object(personal(&old)) {
            values["id"] = json!("main");
            self.write("settings", values, updated)?;
        }
        self.settings()
    }
    pub fn key(&self, kind: &str, key: &str) -> Res<String> {
        let bytes: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT secret FROM items WHERE kind=? AND id=?",
                params![self.bucket(kind), key],
                |r| r.get(0),
            )
            .map_err(err)?;
        match bytes {
            Some(b) => String::from_utf8(protect(&b, false)?).map_err(err),
            None => Ok(String::new()),
        }
    }
    pub fn save(&self, kind: &str, item: Value, updated: Option<i64>) -> Res<Value> {
        if kind == "settings" {
            if field(&item, "id") != "main" {
                return Err("Invalid settings".into());
            }
            if !self.session.is_null() {
                return self.save_settings(item, updated);
            }
        }
        let mut item = item;
        let project = field(&item, "projectId").to_owned();
        match kind {
            "projects" => {
                let name = field(&item, "name").trim();
                if name.is_empty() || name.chars().count() > 80 {
                    return Err("Enter a project name (1–80 characters).".into());
                }
                item["name"] = json!(name);
                let root = field(&item, "root");
                if !root.is_empty() {
                    crate::workspace::workspace(std::path::Path::new(root))?;
                }
                if self.find("threads", field(&item, "id"))?.is_some() {
                    return Err("Project ID already used.".into());
                }
            }
            "threads" => {
                if item["unloaded"] == true {
                    return Err("Load the conversation before saving it.".into());
                }
                if self.find("projects", field(&item, "id"))?.is_some() {
                    return Err("Thread ID already used.".into());
                }
                if !project.is_empty() {
                    self.get("projects", &project)?;
                    // Store one authoritative folder per project, never stale copies.
                    item["root"] = json!("");
                }
            }
            "projectTasks" => {
                self.get("projects", &project)?;
                if let Some(old) = self.find(kind, field(&item, "id"))?
                    && field(&old, "projectId") != project
                {
                    return Err("Task belongs to another project.".into());
                }
                for dependency in item["dependsOn"].as_array().into_iter().flatten() {
                    if field(
                        &self.get(kind, dependency.as_str().unwrap_or_default())?,
                        "projectId",
                    ) != project
                    {
                        return Err("Invalid project dependency.".into());
                    }
                }
            }
            "tasks" if !project.is_empty() => return Err("Use the project task list.".into()),
            "vault" => {
                if !crate::vault::valid_name(field(&item, "name")) {
                    return Err("Invalid vault variable name.".into());
                }
                let scope = field(&item, "scope");
                if match scope {
                    "thread" => field(&item, "threadId").is_empty(),
                    "project" => field(&item, "projectId").is_empty(),
                    _ => true,
                } {
                    return Err("Vault entries need a thread or project owner.".into());
                }
                if let Some(secret) = item
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    crate::vault::validate_value(secret)?;
                }
            }
            _ => {}
        }
        self.write(kind, item, updated)
    }
    fn write(&self, kind: &str, mut item: Value, forced_updated: Option<i64>) -> Res<Value> {
        if !item.is_object() {
            return Err("Invalid data".into());
        }
        if field(&item, "id").is_empty() {
            item["id"] = json!(id());
        }
        let key = field(&item, "id").to_string();
        if !matches!(kind, "settings" | "cloud" | "scratchpads")
            && uuid::Uuid::parse_str(&key).is_err()
        {
            return Err("Invalid ID".into());
        }
        if matches!(kind, "tasks" | "projectTasks")
            && (field(&item, "title").trim().is_empty() || field(&item, "title").len() > 2048)
        {
            return Err("Task title is empty or too long".into());
        }
        let credential = matches!(kind, "accounts" | "apps" | "cloud" | "vault");
        let secret = if credential {
            item.as_object_mut()
                .unwrap()
                .remove("key")
                .and_then(|s| {
                    s.as_str().map(|s| {
                        if kind == "vault" {
                            s.to_owned()
                        } else {
                            s.trim().to_owned()
                        }
                    })
                })
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        let tx = self.db;
        // Disabling persistence pauses future saves. It must never erase
        // previously queued messages or drafts as a settings side effect.
        if kind == "drafts" {
            let config: Option<String> = tx
                .query_row(
                    "SELECT data FROM items WHERE kind='settings' AND id='main'",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if config
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .is_some_and(|v| v["rememberDrafts"] == false)
            {
                return Ok(json!(false));
            }
        }
        let old: Option<(String, Option<Vec<u8>>)> = tx
            .query_row(
                "SELECT data,secret FROM items WHERE kind=? AND id=?",
                params![self.bucket(kind), key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if let Some((s, Some(_))) = &old {
            let old: Value = serde_json::from_str(s).map_err(err)?;
            if secret.is_none()
                && ["base", "provider", "url", "type"]
                    .iter()
                    .any(|k| field(&item, k) != field(&old, k))
            {
                return Err("Re-enter the API key when changing the service URL".into());
            }
        }
        let bytes = secret
            .as_ref()
            .map(|k| protect(k.as_bytes(), true))
            .transpose()?;
        if matches!(kind, "accounts" | "apps" | "cloud") {
            item["hasKey"] = json!(bytes.is_some() || old.as_ref().is_some_and(|x| x.1.is_some()));
        }
        let now = forced_updated.unwrap_or_else(|| {
            let utc = chrono::Utc::now().timestamp_millis();
            if matches!(kind, "settings" | "tasks") {
                let previous = old
                    .as_ref()
                    .and_then(|(s, _)| serde_json::from_str::<Value>(s).ok())
                    .and_then(|v| v["updated"].as_i64())
                    .unwrap_or_default();
                utc.max(previous.saturating_add(1))
            } else {
                utc
            }
        });
        item["updated"] = json!(now);
        let replaced = bytes.is_some();
        tx.execute("INSERT INTO items(kind,id,data,secret,seq) VALUES(?,?,?,?,?) ON CONFLICT(kind,id) DO UPDATE SET data=excluded.data,secret=COALESCE(excluded.secret,items.secret),seq=excluded.seq",
            params![self.bucket(kind),key,item.to_string(),bytes,now]).map_err(err)?;
        if replaced {
            release(old.as_ref().and_then(|x| x.1.as_deref()));
        }
        if kind == "tasks" {
            tx.execute(
                "DELETE FROM items WHERE kind=? AND id=?",
                params![self.bucket("deleted_tasks"), key],
            )
            .map_err(err)?;
        }
        Ok(item)
    }
    fn purge_vault(&self, field_name: &str, owner: &str) -> Res<()> {
        let path = format!("$.{field_name}");
        let mut stmt = self
            .db
            .prepare(&format!(
                "SELECT secret FROM items WHERE kind='vault' AND json_extract(data,'{path}')=?1"
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map(params![owner], |row| row.get::<_, Option<Vec<u8>>>(0))
            .map_err(err)?;
        let mut secrets = Vec::new();
        for secret in rows.flatten() {
            secrets.push(secret);
        }
        drop(stmt);
        self.db
            .execute(
                &format!("DELETE FROM items WHERE kind='vault' AND json_extract(data,'{path}')=?1"),
                params![owner],
            )
            .map_err(err)?;
        for secret in secrets {
            release(secret.as_deref());
        }
        Ok(())
    }
    pub fn delete(&self, kind: &str, key: &str, tombstone: bool) -> Res<Value> {
        if kind == "projects" {
            self.get(kind, key)?;
            // Keep chat history, detach it without retaining filesystem access.
            self.db.execute("UPDATE items SET data=json_set(data,'$.projectId','','$.root','') WHERE kind='threads' AND json_extract(data,'$.projectId')=?1", [key]).map_err(err)?;
            self.db.execute("DELETE FROM items WHERE kind='projectTasks' AND json_extract(data,'$.projectId')=?1", [key]).map_err(err)?;
            self.db.execute("DELETE FROM items WHERE kind='schedules' AND json_extract(data,'$.projectId')=?1", [key]).map_err(err)?;
            self.delete("drafts", key, false)?;
            self.purge_vault("projectId", key)?;
        }
        if kind == "threads" {
            self.purge_vault("threadId", key)?;
        }
        let previous = if tombstone {
            self.find(kind, key)?
                .and_then(|v| v["updated"].as_i64())
                .unwrap_or_default()
        } else {
            0
        };
        let previous_secret: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT secret FROM items WHERE kind=? AND id=?",
                params![self.bucket(kind), key],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .flatten();
        let changed = self
            .db
            .execute(
                "DELETE FROM items WHERE kind=? AND id=?",
                params![self.bucket(kind), key],
            )
            .map_err(err)?;
        if changed > 0 {
            release(previous_secret.as_deref());
        }
        if tombstone && changed > 0 {
            let now = chrono::Utc::now()
                .timestamp_millis()
                .max(previous.saturating_add(1));
            self.write("deleted_tasks", json!({"id": key}), Some(now))?;
        }
        Ok(json!(true))
    }
}
fn strip_personal(value: &mut Value) {
    if let Some(obj) = value.as_object_mut() {
        for &key in crate::supabase::SYNC_SETTINGS_KEYS {
            obj.remove(key);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistence() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let item = db.save("tasks", json!({"title":"Đọc thử"})).unwrap();
        assert_eq!(db.list("tasks").unwrap().len(), 1);
        db.delete("tasks", field(&item, "id")).unwrap();
        assert!(db.list("tasks").unwrap().is_empty());
        let memory = db
            .save("memories", json!({"key":"test_cmd","content":"cargo test"}))
            .unwrap();
        assert_eq!(field(&memory, "key"), "test_cmd");
        let stored = db.list("memories").unwrap();
        assert_eq!(field(&stored[0], "key"), "test_cmd");
    }
    #[test]
    fn matching_user_ids_do_not_share_profiles_across_projects() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let user = id();
        db.save(
            "settings",
            json!({"id":"main","instructions":"local","approvalPolicy":"strict"}),
        )
        .unwrap();
        db.with_scope(None, |local| {
            let a = local.for_session(json!({"project":"one","userId":user}));
            let b = local.for_session(json!({"project":"two","userId":user}));
            let todo = a.save("tasks", json!({"title":"A"}), None)?;
            a.save(
                "settings",
                json!({"id":"main","instructions":"A","approvalPolicy":"strict"}),
                None,
            )?;
            a.save("cloud_prefs", json!({"id":user,"syncTasks":true}), None)?;
            assert!(b.list("tasks")?.is_empty());
            assert!(b.find("cloud_prefs", &user)?.is_none());
            assert!(b.settings()?["instructions"].is_null());
            assert_eq!(b.settings()?["approvalPolicy"], "strict");
            assert_eq!(local.settings()?["instructions"], "local");
            a.delete("tasks", field(&todo, "id"), true)?;
            assert_eq!(a.list("deleted_tasks")?.len(), 1);
            assert!(b.list("deleted_tasks")?.is_empty());
            Ok(())
        })
        .unwrap()
    }
    #[test]
    fn disabling_draft_writes_keeps_saved_queue() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let draft = db
            .save(
                "drafts",
                json!({"text":"unsent","queue":[{"input":"pending"}]}),
            )
            .unwrap();
        db.save("settings", json!({"id":"main","rememberDrafts":false}))
            .unwrap();
        db.save("drafts", json!({"id":draft["id"],"text":"memory only"}))
            .unwrap();
        assert_eq!(db.list("drafts").unwrap(), vec![draft]);
    }
    #[test]
    fn keychain_plans_are_platform_scoped() {
        let (program, args, stdin) =
            keychain::plan("linux", "store", "id1", Some(b"secret")).unwrap();
        assert_eq!(program, "secret-tool");
        assert_eq!(args[0], "store");
        assert_eq!(stdin.as_deref(), Some(b"secret".as_slice()));
        let (program, args, stdin) = keychain::plan("linux", "load", "id1", None).unwrap();
        assert_eq!(program, "secret-tool");
        assert_eq!(args, vec!["lookup", "codey", "id1"]);
        assert!(stdin.is_none());
        let (program, args, _) = keychain::plan("macos", "store", "id1", Some(b"secret")).unwrap();
        assert_eq!(program, "/usr/bin/security");
        assert_eq!(args.last().map(String::as_str), Some("secret"));
        let (program, args, _) = keychain::plan("macos", "delete", "id1", None).unwrap();
        assert_eq!(program, "/usr/bin/security");
        assert_eq!(args[0], "delete-generic-password");
        let (program, args, _) = keychain::plan("linux", "delete", "id1", None).unwrap();
        assert_eq!(program, "secret-tool");
        assert_eq!(args, vec!["clear", "codey", "id1"]);
        assert!(keychain::plan("other", "store", "id1", Some(b"x")).is_err());
        assert!(keychain::plan("linux", "store", "bad id", Some(b"x")).is_err());
        assert!(keychain::plan("linux", "store", "id1", Some(b"a\0b")).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn vault() {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let mut item = db
            .save(
                "accounts",
                json!({"key":"example-secret","base":"https://one.example"}),
            )
            .unwrap();
        assert!(!item.to_string().contains("example-secret"));
        assert_eq!(
            db.key("accounts", field(&item, "id")).unwrap(),
            "example-secret"
        );
        item["base"] = json!("https://two.example");
        assert!(db.save("accounts", item).is_err());
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn summary_preserves_history_and_unicode_search() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let row = store.save("threads",json!({"id":"fb3ec419-1750-4aaf-9fb1-c76dc18056fc","title":"Chat","messages":[{"content":"ĐIỆN","logs":["private"]}]})).unwrap();
        let summary = store.thread_index().unwrap().pop().unwrap();
        assert_eq!(summary["messages"], json!([]));
        assert!(!summary.to_string().contains("private"));
        assert!(store.save("threads", summary).is_err());
        assert_eq!(
            store.search_threads("điện").unwrap(),
            vec!["fb3ec419-1750-4aaf-9fb1-c76dc18056fc"]
        );
        assert!(store.search_threads("private").unwrap().is_empty());
        assert_eq!(
            store
                .get("threads", "fb3ec419-1750-4aaf-9fb1-c76dc18056fc")
                .unwrap(),
            row
        );
    }

    #[test]
    fn header_index_backfills_and_tracks_updates_and_deletion() {
        let path = std::env::temp_dir().join(format!("codey-{}.sqlite", id()));
        let key = id();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE items(kind TEXT, id TEXT, data TEXT NOT NULL, secret BLOB, seq INTEGER, PRIMARY KEY(kind,id));").unwrap();
            db.execute(
                "INSERT INTO items(kind,id,data,seq) VALUES('threads',?1,?2,1)",
                params![
                    key,
                    json!({"id":key,"title":"old","messages":[{"content":"retain"}]}).to_string()
                ],
            )
            .unwrap();
        }
        {
            let db = Store::open(&path).unwrap();
            assert_eq!(db.thread_index().unwrap()[0]["title"], "old");
            let mut item = db.get("threads", &key).unwrap();
            item["title"] = json!("new");
            db.save("threads", item).unwrap();
            assert_eq!(db.thread_index().unwrap()[0]["title"], "new");
            db.delete("threads", &key).unwrap();
            assert!(db.thread_index().unwrap().is_empty());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn daily_usage_includes_more_than_sixty_days() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for day in 1_i64..=90 {
            store
                .log_usage(&json!({"ts":day*86_400_000,"input_tokens":day}))
                .unwrap();
        }
        let stats = store.query_usage(0).unwrap();
        assert_eq!(stats["daily"].as_array().unwrap().len(), 90);
        assert_eq!(stats["daily"][89]["tokens"], 90);
        assert_eq!(
            store.query_usage(90 * 86_400_000).unwrap()["daily"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
