use crate::{Res, field};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Mutex};

// Treat effort as an opaque identifier, not an enum of today's model levels.
// This is also used in a quoted Codex CLI setting. No TOML syntax is allowed.
pub fn valid_effort(value: &str) -> bool {
    value.len() <= 48
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub is_default: bool,
    pub efforts_known: bool,
    pub manual_effort: bool,
    pub mandatory: bool,
}

impl Model {
    pub fn from_metadata(id: &str, item: &Value) -> Self {
        let reasoning = &item["reasoning"];
        let mandatory = reasoning["mandatory"] == true;
        let capability = &item["capabilities"]["effort"];
        let advertised = [
            &item["supportedReasoningEfforts"],
            &item["supported_reasoning_efforts"],
            &item["reasoning_efforts"],
            &item["supportedThinkingLevels"],
            &item["supported_thinking_levels"],
            &item["reasoning_effort"]["enum"],
            &reasoning["supported_efforts"],
        ]
        .into_iter()
        .find_map(Value::as_array);
        let mut efforts = Vec::new();
        let allowed = |s: &str| valid_effort(s) && !(mandatory && s.eq_ignore_ascii_case("none"));
        let mut add = |s: &str| {
            if allowed(s) && efforts.len() < 64 && !efforts.iter().any(|v| v == s) {
                efforts.push(s.to_owned());
            }
        };
        // OpenRouter distinguishes null (any accepted gateway level) from an
        // omitted field. Do not invent a list from a generic reasoning flag.
        let manual_effort = reasoning.get("supported_efforts") == Some(&Value::Null)
            && advertised.is_none()
            && !capability.is_object();
        let efforts_known = advertised.is_some()
            || capability.is_object()
            || (reasoning.is_object() && !manual_effort);
        if let Some(list) = advertised {
            for entry in list {
                if let Some(level) = entry
                    .as_str()
                    .or_else(|| entry["reasoningEffort"].as_str())
                    .or_else(|| entry["reasoning_effort"].as_str())
                    .or_else(|| entry["effort"].as_str())
                {
                    add(level);
                }
            }
        } else if let Some(flags) = capability.as_object()
            && capability["supported"] != false
        {
            for (level, flag) in flags {
                if level != "supported" && flag["supported"] == true {
                    add(level);
                }
            }
        }
        let default_effort = [
            &item["defaultReasoningEffort"],
            &item["default_reasoning_effort"],
            &item["defaultThinkingLevel"],
            &item["default_thinking_level"],
            &reasoning["default_effort"],
            &item["reasoning_effort"]["default"],
        ]
        .into_iter()
        .find_map(Value::as_str)
        .filter(|s| allowed(s) && (!efforts_known || efforts.iter().any(|v| v == s)))
        .map(str::to_owned);
        Self {
            id: id.to_owned(),
            efforts,
            default_effort,
            is_default: item["isDefault"] == true || item["is_default"] == true,
            efforts_known,
            manual_effort,
            mandatory,
        }
    }

    fn permits(&self, effort: &str) -> bool {
        (!self.mandatory || !effort.eq_ignore_ascii_case("none"))
            && (!self.efforts_known || self.efforts.iter().any(|v| v == effort))
    }

    // OpenRouter exposes Persistent as a separate mode. The Codex CLI, by
    // contrast, can advertise this exact name as an ordinary model effort.
    pub fn openrouter_options(&mut self) {
        self.efforts_known = !self.manual_effort;
        self.efforts
            .retain(|s| !s.eq_ignore_ascii_case("persistent"));
        if self
            .default_effort
            .as_ref()
            .is_some_and(|v| v.eq_ignore_ascii_case("persistent"))
        {
            self.default_effort = None;
        }
    }
}

// Keep the latest capabilities local to this account. Never cache API keys,
// raw model responses or data fetched while testing unsaved credentials.
#[derive(Default)]
pub struct Catalogs(Mutex<HashMap<String, HashMap<String, Model>>>);

impl Catalogs {
    pub fn remember(&self, account: &Value, models: &[Model]) {
        let mut limits: HashMap<_, _> = models
            .iter()
            .filter(|m| m.efforts_known || m.mandatory)
            .map(|m| (m.id.clone(), m.clone()))
            .collect();
        if field(account, "provider") == "codex"
            && let Some(default) = models.iter().find(|m| m.is_default)
        {
            limits.insert("auto".to_owned(), default.clone());
        }
        self.0
            .lock()
            .unwrap()
            .insert(field(account, "id").to_owned(), limits);
    }

    pub fn forget(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }

    pub fn checked(&self, mut run: Value) -> Value {
        let effort = field(&run, "effort");
        if !effort.is_empty()
            && self
                .0
                .lock()
                .unwrap()
                .get(field(&run, "id"))
                .and_then(|models| models.get(field(&run, "model")))
                .is_some_and(|model| !model.permits(effort))
        {
            run["effort"] = json!("");
        }
        run
    }
}

pub fn validate_preferences(item: &Value) -> Res<()> {
    let invalid = "Invalid reasoning effort.";
    if let Some(map) = item.get("effortByModel") {
        let map = map.as_object().ok_or(invalid)?;
        if map.len() > 2048 {
            return Err("Too many reasoning options.".into());
        }
        for (model, level) in map {
            crate::agent::validate_model(field(item, "provider"), model)?;
            if model != model.trim() || !level.as_str().is_some_and(valid_effort) {
                return Err(invalid.into());
            }
        }
    }
    let legacy = field(item, "effort");
    if !legacy.is_empty() && !valid_effort(legacy) {
        return Err(invalid.into());
    }
    Ok(())
}

pub fn effort_for<'a>(account: &'a Value, model: &str) -> &'a str {
    // Pre-0.4.2 accounts used a single setting for the account's default model.
    let value = if let Some(preferences) = account.get("effortByModel") {
        field(preferences, model)
    } else if model == field(account, "model").trim() {
        field(account, "effort")
    } else {
        ""
    };
    if valid_effort(value) { value } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_provider_namespaces() {
        let mut m = Model::from_metadata(
            "one",
            &json!({"supportedReasoningEfforts":[
                {"reasoningEffort":"ultra"}, {"reasoningEffort":"persistent"}
            ]}),
        );
        assert_eq!(m.efforts, ["ultra", "persistent"]);
        m.openrouter_options();
        assert_eq!(m.efforts, ["ultra"]);
        let mut plain = Model::from_metadata("plain", &json!({}));
        plain.openrouter_options();
        assert!(!plain.permits("low"));
    }

    #[test]
    fn only_named_levels_are_exposed() {
        let m = Model::from_metadata(
            "a",
            &json!({
                "supported_reasoning_efforts": ["minimal", "other_4", "minimal", "--invalid", "bad\nvalue", 30, "x\""],
                "default_reasoning_effort":"missing"
            }),
        );
        assert_eq!(m.efforts, ["minimal", "other_4"]);
        assert_eq!(m.default_effort, None);
        assert!(!Model::from_metadata("b", &json!({"thinking":true})).efforts_known);
        assert!(
            !Model::from_metadata("b", &json!({"supportedReasoningEfforts":[]})).permits("high")
        );
    }

    #[test]
    fn handles_provider_capabilities_and_mandatory_reasoning() {
        let claude = Model::from_metadata(
            "a",
            &json!({"capabilities":{"effort":{
                "supported":true,"xhigh":{"supported":true},"low":{"supported":false},"max":{"supported":true}
            }}}),
        );
        assert_eq!(claude.efforts, ["max", "xhigh"]);
        let router = Model::from_metadata(
            "gateway",
            &json!({"reasoning":{
                "supported_efforts":["future","none","minimal"], "mandatory":true, "default_effort":"minimal"
            }}),
        );
        assert_eq!(router.efforts, ["future", "minimal"]);
        assert_eq!(router.default_effort.as_deref(), Some("minimal"));
        let open = Model::from_metadata(
            "gateway",
            &json!({"reasoning":{"supported_efforts":null,"mandatory":true}}),
        );
        assert!(open.manual_effort && open.permits("future") && !open.permits("none"));
        assert!(
            !Model::from_metadata("gateway", &json!({"reasoning":{"mandatory":false}}))
                .permits("low")
        );
    }

    #[test]
    fn preferences_do_not_leak_between_models_or_accounts() {
        let mut a = json!({"id":"a","provider":"codex","model":"auto","effort":"high"});
        assert_eq!(effort_for(&a, "different"), "");
        assert_eq!(effort_for(&a, "auto"), "high");
        a["effortByModel"] = json!({"another":"ultra"});
        assert_eq!(effort_for(&a, "auto"), "");
        assert_eq!(effort_for(&a, "another"), "ultra");
        assert!(validate_preferences(&a).is_ok());
        a["effortByModel"]["another"] = json!("invalid level");
        assert!(validate_preferences(&a).is_err());
        let cache = Catalogs::default();
        cache.remember(
            &a,
            &[Model::from_metadata(
                "m",
                &json!({"supportedReasoningEfforts":["future"],"isDefault":true}),
            )],
        );
        assert_eq!(cache.checked(a.clone())["effort"], "");
        let mut b = a.clone();
        b["id"] = json!("b");
        assert_eq!(cache.checked(b)["effort"], "high");
        cache.forget("a");
        assert_eq!(cache.checked(a)["effort"], "high");
    }
}
