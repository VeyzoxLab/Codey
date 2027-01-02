use crate::{Res, db::Store, field};
use serde_json::Value;
use std::sync::Arc;

const MIN_VALUE: usize = 4;
const MAX_VALUE: usize = 16 * 1024;
const MAX_NAME: usize = 64;
const MAX_INJECT: usize = 16;

const RESERVED: &[&str] = &[
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "TEMP",
    "TMP",
    "TMPDIR",
    "HOME",
    "USER",
    "SHELL",
    "LANG",
    "LC_ALL",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "NODE_OPTIONS",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "GOPATH",
    "GOMODCACHE",
    "JAVA_HOME",
    "PSMODULEPATH",
];

pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_NAME {
        return false;
    }
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return false;
    }
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("CODEY_") || upper.starts_with("DYLD_") {
        return false;
    }
    !RESERVED.contains(&upper.as_str())
}

pub fn validate_value(value: &str) -> Res<()> {
    if value.len() < MIN_VALUE || value.len() > MAX_VALUE || value.contains('\0') {
        return Err(
            "Vault secret value must be 4 bytes to 16 KiB of UTF-8 text without NUL.".into(),
        );
    }
    if value.trim().is_empty() {
        return Err("Vault secret value cannot be blank.".into());
    }
    Ok(())
}

pub fn requested_names(args: &Value) -> Res<Vec<String>> {
    let raw = match args.get("vault") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(value) => value,
    };
    let items = raw
        .as_array()
        .ok_or("vault must be an array of variable names.")?;
    if items.len() > MAX_INJECT {
        return Err("Specify at most 16 vault variables per call.".into());
    }
    let mut names: Vec<String> = Vec::new();
    for item in items {
        let name = item
            .as_str()
            .ok_or("vault must contain variable names as strings.")?
            .trim();
        if !valid_name(name) {
            return Err(format!("Invalid vault variable name: {name}."));
        }
        if !names
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(name))
        {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

#[derive(Clone, Debug)]
pub struct Secret {
    pub name: String,
    pub value: String,
    pub scope: String,
}

fn owned(row: &Value, thread: &str, project: &str) -> bool {
    match field(row, "scope") {
        "thread" => !thread.is_empty() && field(row, "threadId") == thread,
        "project" => !project.is_empty() && field(row, "projectId") == project,
        _ => false,
    }
}

pub fn metadata(db: &Store, thread: &str, project: &str) -> Res<Vec<Value>> {
    let mut out: Vec<Value> = db
        .list("vault")?
        .into_iter()
        .filter(|row| owned(row, thread, project))
        .map(|row| {
            serde_json::json!({
                "id": field(&row, "id"),
                "name": field(&row, "name"),
                "scope": field(&row, "scope"),
                "threadId": field(&row, "threadId"),
                "projectId": field(&row, "projectId"),
                "note": field(&row, "note"),
                "updated": row["updated"].as_i64().unwrap_or(0),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        field(a, "name")
            .to_ascii_uppercase()
            .cmp(&field(b, "name").to_ascii_uppercase())
    });
    Ok(out)
}

pub fn visible(db: &Store, thread: &str, project: &str) -> Res<Vec<Secret>> {
    let mut out = Vec::new();
    for row in db.list("vault")? {
        if !owned(&row, thread, project) {
            continue;
        }
        let Ok(value) = db.key("vault", field(&row, "id")) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        out.push(Secret {
            name: field(&row, "name").to_owned(),
            value,
            scope: field(&row, "scope").to_owned(),
        });
    }
    Ok(out)
}

pub fn resolve(
    db: &Store,
    thread: &str,
    project: &str,
    names: &[String],
) -> Res<Vec<(String, String)>> {
    let secrets = visible(db, thread, project)?;
    let mut out: Vec<(String, String)> = Vec::new();
    for name in names {
        let found = secrets
            .iter()
            .find(|secret| secret.scope == "thread" && secret.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                secrets
                    .iter()
                    .find(|secret| secret.name.eq_ignore_ascii_case(name))
            })
            .ok_or_else(|| {
                format!(
                    "Vault variable {name} is not available here. Use vault_list to see available names."
                )
            })?;
        if out
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(&found.name))
        {
            continue;
        }
        out.push((found.name.clone(), found.value.clone()));
    }
    Ok(out)
}

pub fn pairs(secrets: &[Secret]) -> Vec<(String, String)> {
    secrets
        .iter()
        .map(|secret| (secret.name.clone(), secret.value.clone()))
        .collect()
}

fn sorted(pairs: &[(String, String)]) -> Vec<&(String, String)> {
    let mut list: Vec<&(String, String)> = pairs
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
    list.sort_by_key(|pair| std::cmp::Reverse(pair.1.len()));
    list
}

pub fn redact_text(text: &str, pairs: &[(String, String)]) -> String {
    let list = sorted(pairs);
    if list.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let mut best: Option<(usize, &(String, String))> = None;
        for pair in &list {
            if let Some(position) = rest.find(pair.1.as_str()) {
                let better = match best {
                    None => true,
                    Some((best_position, best_pair)) => {
                        position < best_position
                            || (position == best_position && pair.1.len() > best_pair.1.len())
                    }
                };
                if better {
                    best = Some((position, pair));
                }
            }
        }
        if let Some((position, (name, value))) = best {
            out.push_str(&rest[..position]);
            out.push_str(&format!("[vault:{name}]"));
            rest = &rest[position + value.len()..];
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

pub fn redact_value(value: &mut Value, pairs: &[(String, String)]) {
    if pairs.iter().all(|(_, value)| value.is_empty()) {
        return;
    }
    match value {
        Value::String(text) => {
            if pairs
                .iter()
                .any(|(_, secret)| !secret.is_empty() && text.contains(secret.as_str()))
            {
                *text = redact_text(text, pairs);
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_value(item, pairs);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                redact_value(item, pairs);
            }
        }
        _ => {}
    }
}

pub struct StreamRedactor {
    pairs: Vec<(String, String)>,
    max_len: usize,
    pending: String,
}

impl StreamRedactor {
    pub fn new(pairs: &[(String, String)]) -> Self {
        let list: Vec<(String, String)> = pairs
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .cloned()
            .collect();
        let sorted = sorted(&list);
        let max_len = sorted.first().map(|(_, value)| value.len()).unwrap_or(0);
        let pairs = sorted.into_iter().cloned().collect();
        Self {
            pairs,
            max_len,
            pending: String::new(),
        }
    }

    pub fn push(&mut self, text: &str) -> String {
        if self.pairs.is_empty() {
            return text.to_owned();
        }
        self.pending.push_str(text);
        let mut out = String::new();
        loop {
            let mut found: Option<(usize, usize)> = None;
            for (index, (_, value)) in self.pairs.iter().enumerate() {
                if let Some(position) = self.pending.find(value.as_str()) {
                    let better = match found {
                        None => true,
                        Some((best_position, best_index)) => {
                            position < best_position
                                || (position == best_position
                                    && value.len() > self.pairs[best_index].1.len())
                        }
                    };
                    if better {
                        found = Some((position, index));
                    }
                }
            }
            if let Some((position, index)) = found {
                out.push_str(&self.pending[..position]);
                out.push_str(&format!("[vault:{}]", self.pairs[index].0));
                let end = position + self.pairs[index].1.len();
                self.pending.drain(..end);
                continue;
            }
            let keep = self.max_len.saturating_sub(1);
            if self.pending.len() > keep {
                let cut = self.pending.floor_char_boundary(self.pending.len() - keep);
                if cut == 0 {
                    break;
                }
                out.push_str(&self.pending[..cut]);
                self.pending.drain(..cut);
            }
            break;
        }
        out
    }

    pub fn finish(&mut self) -> String {
        let pending = std::mem::take(&mut self.pending);
        redact_text(&pending, &self.pairs)
    }
}

pub type VaultCache = Arc<Vec<Secret>>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_and_values_are_validated() {
        for name in ["API_KEY", "api_key", "_TOKEN", "DB2_URL"] {
            assert!(valid_name(name), "{name}");
        }
        for name in [
            "",
            "1KEY",
            "bad-name",
            "A B",
            "PATH",
            "path",
            "NODE_OPTIONS",
            "CODEY_HOME",
            "DYLD_INSERT_LIBRARIES",
            &"A".repeat(65),
        ] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(validate_value("s3cr3t").is_ok());
        assert!(validate_value("abc").is_err());
        assert!(validate_value("     ").is_err());
        assert!(validate_value("a\0bc").is_err());
        assert!(validate_value(&"x".repeat(MAX_VALUE + 1)).is_err());
    }

    #[test]
    fn requested_names_parse_and_deduplicate() {
        assert!(requested_names(&json!({})).unwrap().is_empty());
        assert!(requested_names(&json!({"vault": null})).unwrap().is_empty());
        let names = requested_names(&json!({"vault": ["API_KEY", "api_key", "DB_URL"]})).unwrap();
        assert_eq!(names, vec!["API_KEY".to_owned(), "DB_URL".to_owned()]);
        assert!(requested_names(&json!({"vault": "API_KEY"})).is_err());
        assert!(requested_names(&json!({"vault": ["PATH"]})).is_err());
        let many: Vec<String> = (0..17).map(|n| format!("K{n}")).collect();
        assert!(requested_names(&json!({"vault": many})).is_err());
    }

    #[test]
    fn redacts_values_from_text_and_nested_json() {
        let secrets = vec![
            ("API_KEY".into(), "s3cr3t-value".into()),
            ("SHORT".into(), "token".into()),
        ];
        let text = "key=s3cr3t-value and token here";
        let redacted = redact_text(text, &secrets);
        assert_eq!(redacted, "key=[vault:API_KEY] and [vault:SHORT] here");
        assert_eq!(redact_text("plain", &secrets), "plain");
        let marker_like = vec![
            ("API_KEY".into(), "s3cr3t-value".into()),
            ("OTHER".into(), "API_KEY".into()),
        ];
        assert_eq!(
            redact_text("API_KEY s3cr3t-value", &marker_like),
            "[vault:OTHER] [vault:API_KEY]"
        );
        let mut value = json!({
            "stdout": "out s3cr3t-value",
            "nested": [{"text": "token"}, 1, null, "ok"]
        });
        redact_value(&mut value, &secrets);
        assert_eq!(value["stdout"], "out [vault:API_KEY]");
        assert_eq!(value["nested"][0]["text"], "[vault:SHORT]");
        assert_eq!(value["nested"][3], "ok");
    }

    #[test]
    fn streaming_redactor_handles_split_secrets_and_unicode() {
        let secrets = vec![("API_KEY".into(), "s3cr3t-value".into())];
        let mut redactor = StreamRedactor::new(&secrets);
        assert_eq!(redactor.push("start s3cr3"), "");
        assert_eq!(redactor.push("t-value mid s3c"), "start [vault:API_KEY]");
        assert_eq!(redactor.push("r3t-value end"), " mid [vault:API_KEY]");
        assert_eq!(redactor.finish(), " end");
        let mut unicode = StreamRedactor::new(&[("MẬT".into(), "mã-bí-mật-123".into())]);
        assert_eq!(unicode.push("a mã-bí-"), "");
        assert_eq!(unicode.push("mật-123 b"), "a [vault:MẬT]");
        assert_eq!(unicode.finish(), " b");
    }

    #[cfg(windows)]
    #[test]
    fn metadata_hides_values_and_thread_shadows_project() {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let project_id = crate::id();
        let thread_id = crate::id();
        db.save(
            "vault",
            json!({"name":"API_KEY","scope":"project","projectId":project_id,"threadId":"","note":"prod","key":"project-secret"}),
        )
        .unwrap();
        db.save(
            "vault",
            json!({"name":"api_key","scope":"thread","threadId":thread_id,"projectId":"","note":"","key":"thread-secret-1"}),
        )
        .unwrap();
        db.save(
            "vault",
            json!({"name":"OTHER","scope":"thread","threadId":crate::id(),"projectId":"","note":"other thread","key":"other-secret-1"}),
        )
        .unwrap();
        let entries = metadata(&db, &thread_id, &project_id).unwrap();
        assert_eq!(entries.len(), 2);
        let rendered = Value::Array(entries.clone()).to_string();
        assert!(!rendered.contains("secret"), "{rendered}");
        assert!(
            entries
                .iter()
                .all(|entry| field(entry, "name").eq_ignore_ascii_case("API_KEY"))
        );
        let scopes: Vec<&str> = entries.iter().map(|entry| field(entry, "scope")).collect();
        assert!(scopes.contains(&"project") && scopes.contains(&"thread"));
        let names = vec!["api_key".to_owned(), "OTHER".to_owned()];
        let err = resolve(&db, &thread_id, &project_id, &names).unwrap_err();
        assert!(err.contains("OTHER"), "{err}");
        let env = resolve(&db, &thread_id, &project_id, &["api_key".to_owned()]).unwrap();
        assert_eq!(env.len(), 1);
        assert!(env[0].0.eq_ignore_ascii_case("api_key"));
        assert_eq!(env[0].1, "thread-secret-1");
        let project_env = resolve(&db, &crate::id(), &project_id, &["API_KEY".to_owned()]).unwrap();
        assert_eq!(project_env[0].1, "project-secret");
    }

    #[cfg(windows)]
    #[test]
    fn metadata_update_keeps_secret_and_owner_delete_purges_entries() {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let project = db
            .save("projects", json!({"name":"Vault Project","root":""}))
            .unwrap();
        let thread = db
            .save("threads", json!({"title":"Vault Thread","messages":[]}))
            .unwrap();
        let project_id = field(&project, "id").to_owned();
        let thread_id = field(&thread, "id").to_owned();
        db.save(
            "vault",
            json!({"name":"API_KEY","scope":"thread","threadId":thread_id,"projectId":"","note":"first","key":"thread-secret-1"}),
        )
        .unwrap();
        db.save(
            "vault",
            json!({"name":"PROJECT_KEY","scope":"project","projectId":project_id,"threadId":"","note":"","key":"project-secret-1"}),
        )
        .unwrap();
        let thread_entry = db
            .list("vault")
            .unwrap()
            .into_iter()
            .find(|row| field(row, "scope") == "thread")
            .unwrap();
        let id = field(&thread_entry, "id").to_owned();
        db.save(
            "vault",
            json!({"id":id,"name":"API_KEY","scope":"thread","threadId":thread_id,"projectId":"","note":"updated"}),
        )
        .unwrap();
        let resolved = resolve(&db, &thread_id, &project_id, &["API_KEY".to_owned()]).unwrap();
        assert_eq!(resolved[0].1, "thread-secret-1");
        let updated = metadata(&db, &thread_id, &project_id).unwrap();
        assert!(
            updated.iter().any(
                |entry| field(entry, "name") == "API_KEY" && field(entry, "note") == "updated"
            )
        );
        db.delete("threads", &thread_id).unwrap();
        let left = metadata(&db, &thread_id, &project_id).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(field(&left[0], "name"), "PROJECT_KEY");
        db.delete("projects", &project_id).unwrap();
        assert!(db.list("vault").unwrap().is_empty());
    }
}
