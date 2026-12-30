use crate::{Res, field};
use serde_json::{Value, json};

pub async fn issues(client: &reqwest::Client, app: &Value, key: &str) -> Res<Value> {
    let github = field(app, "type") == "github";
    let req = if github {
        let repo = field(app, "repo");
        if repo.split('/').count() != 2
            || repo.split('/').any(|s| {
                s.is_empty()
                    || s == "."
                    || s == ".."
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        {
            return Err("Enter repository as owner/repository".into());
        }
        let req = client
            .get(format!(
                "https://api.github.com/repos/{repo}/issues?state=open&per_page=40"
            ))
            .header("Accept", "application/vnd.github+json");
        if key.is_empty() {
            req
        } else {
            req.bearer_auth(key)
        }
    } else if field(app, "type") == "linear" {
        client.post("https://api.linear.app/graphql").header("Authorization",key).json(&json!({"query":"query { viewer { assignedIssues(first: 40) { nodes { identifier title url state { name } } } } }"}))
    } else {
        return Err("This app does not support reading issues".into());
    };
    let res = req
        .timeout(std::time::Duration::from_secs(25))
        .send()
        .await
        .map_err(|_| "Could not connect to app")?;
    if !res.status().is_success() {
        return Err(format!(
            "HTTP {} · Check the key and app permissions.",
            res.status()
        ));
    }
    let body: Value = res.json().await.map_err(|_| "Invalid app response")?;
    let rows = if github {
        &body
    } else {
        &body["data"]["viewer"]["assignedIssues"]["nodes"]
    };
    let rows = rows
        .as_array()
        .ok_or("App does not have permission to read issues")?;
    Ok(Value::Array(rows.iter().filter(|v|v.get("pull_request").is_none()).map(|v| {
        if github {json!({"title":v["title"],"url":v["html_url"],"ref":format!("#{}",v["number"]),"state":v["state"]})}
        else {json!({"title":v["title"],"url":v["url"],"ref":v["identifier"],"state":v["state"]["name"]})}
    }).collect()))
}
