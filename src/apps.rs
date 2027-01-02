use crate::{Res, field};
use reqwest::{Client, RequestBuilder};
use serde_json::{Map, Value, json};

fn github_repo(app: &Value) -> Res<String> {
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
    Ok(repo.to_owned())
}

fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.chars().any(|c| c.is_control() || c.is_whitespace())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c))
}

fn issue_number(args: &Value) -> Res<u64> {
    let number = args["number"].as_u64().or_else(|| {
        args["number"]
            .as_str()
            .map(|value| value.trim().trim_start_matches('#'))
            .and_then(|value| value.parse::<u64>().ok())
    });
    number
        .filter(|value| (1..=1_000_000_000).contains(value))
        .ok_or_else(|| "Provide a positive issue number.".into())
}

fn text_arg(args: &Value, key: &str, max: usize, required: bool) -> Res<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) if !required => Ok(None),
        Some(Value::String(value)) => {
            let value = value.trim();
            if (required && value.is_empty()) || value.len() > max || value.contains('\0') {
                return Err(format!("Invalid {key}."));
            }
            Ok(Some(value.to_owned()))
        }
        _ => Err(format!("Invalid {key}.")),
    }
}

fn linear_identifier(args: &Value) -> Res<String> {
    let identifier = args["issue"]
        .as_str()
        .or_else(|| args["identifier"].as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .filter(|value| {
            !value.chars().any(char::is_control)
                && value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        })
        .ok_or("Provide a Linear issue identifier such as ENG-123.")?;
    Ok(identifier.to_owned())
}

async fn read_json_limited(mut res: reqwest::Response, limit: usize) -> Res<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| "Invalid app response")? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err("App response exceeded the size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid app response".into())
}

async fn send_json(req: RequestBuilder, context: &str) -> Res<Value> {
    let res = req
        .timeout(std::time::Duration::from_secs(25))
        .send()
        .await
        .map_err(|_| "Could not connect to app")?;
    if !res.status().is_success() {
        return Err(format!("HTTP {} · {}", res.status(), context));
    }
    read_json_limited(res, 4 * 1024 * 1024).await
}

fn github_request(
    client: &Client,
    base: &str,
    method: reqwest::Method,
    path: &str,
    key: &str,
    body: Option<&Value>,
) -> RequestBuilder {
    let url = format!("{base}/repos/{path}");
    let mut builder = client
        .request(method, url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if !key.is_empty() {
        builder = builder.bearer_auth(key);
    }
    if let Some(body) = body {
        builder = builder.json(body);
    }
    builder
}

async fn create_pull_request_at(
    client: &Client,
    base: &str,
    app: &Value,
    key: &str,
    args: &Value,
) -> Res<Value> {
    if field(app, "type") != "github" {
        return Err("This app does not support creating pull requests".into());
    }
    let repo = github_repo(app)?;
    let title = text_arg(args, "title", 256, true)?.unwrap_or_default();
    let body = text_arg(args, "body", 20_000, false)?.unwrap_or_default();
    let head = args["head"].as_str().unwrap_or_default().trim();
    if !valid_branch(head) {
        return Err("Provide a valid source branch name in head.".into());
    }
    let base_branch = args["base"].as_str().map(str::trim).unwrap_or("main");
    if !valid_branch(base_branch) {
        return Err("Provide a valid base branch name.".into());
    }
    let payload = json!({
        "title": title,
        "body": body,
        "head": head,
        "base": base_branch,
        "draft": args["draft"] == true,
    });
    let req = github_request(
        client,
        base,
        reqwest::Method::POST,
        &format!("{repo}/pulls"),
        key,
        Some(&payload),
    );
    let data = send_json(
        req,
        "Check branch names, repository permissions, and key scopes.",
    )
    .await?;
    Ok(json!({
        "for_merge": false,
        "pullRequest": {
            "number": data["number"],
            "title": data["title"],
            "url": data["html_url"],
            "state": data["state"],
            "head": data["head"]["ref"],
            "base": data["base"]["ref"],
        }
    }))
}

pub async fn create_pull_request(
    client: &Client,
    app: &Value,
    key: &str,
    args: &Value,
) -> Res<Value> {
    create_pull_request_at(client, "https://api.github.com", app, key, args).await
}

async fn linear_graphql_at(
    client: &Client,
    base: &str,
    key: &str,
    query: &str,
    variables: Value,
) -> Res<Value> {
    let res = client
        .post(format!("{base}/graphql"))
        .header("Authorization", key)
        .json(&json!({"query": query, "variables": variables}))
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
    let body: Value = read_json_limited(res, 4 * 1024 * 1024).await?;
    if body["errors"]
        .as_array()
        .is_some_and(|errors| !errors.is_empty())
    {
        return Err("Linear rejected the action. Check the issue and key permissions.".into());
    }
    Ok(body["data"].clone())
}

async fn linear_issue_id_at(
    client: &Client,
    base: &str,
    key: &str,
    identifier: &str,
) -> Res<String> {
    let data = linear_graphql_at(
        client,
        base,
        key,
        "query($id:String!){ issue(id:$id){ id } }",
        json!({"id": identifier}),
    )
    .await?;
    data["issue"]["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "Linear issue not found.".into())
}

async fn comment_issue_at(
    client: &Client,
    base: &str,
    app: &Value,
    key: &str,
    args: &Value,
) -> Res<Value> {
    let body = text_arg(args, "body", 20_000, true)?.unwrap_or_default();
    match field(app, "type") {
        "github" => {
            let repo = github_repo(app)?;
            let number = issue_number(args)?;
            let req = github_request(
                client,
                base,
                reqwest::Method::POST,
                &format!("{repo}/issues/{number}/comments"),
                key,
                Some(&json!({"body": body})),
            );
            let data = send_json(req, "Check the issue number and key permissions.").await?;
            Ok(json!({
                "issue": format!("#{number}"),
                "comment": {
                    "id": data["id"],
                    "url": data["html_url"],
                    "body": data["body"],
                }
            }))
        }
        "linear" => {
            let identifier = linear_identifier(args)?;
            let id = linear_issue_id_at(client, base, key, &identifier).await?;
            let data = linear_graphql_at(
                client,
                base,
                key,
                "mutation($id:String!,$body:String!){ commentCreate(input:{issueId:$id, body:$body}){ success comment { id url body } } }",
                json!({"id": id, "body": body}),
            )
            .await?;
            if data["commentCreate"]["success"] != true {
                return Err("Linear did not create the comment.".into());
            }
            Ok(json!({
                "issue": identifier,
                "comment": data["commentCreate"]["comment"],
            }))
        }
        _ => Err("This app does not support commenting on issues".into()),
    }
}

pub async fn comment_issue(client: &Client, app: &Value, key: &str, args: &Value) -> Res<Value> {
    let base = if field(app, "type") == "linear" {
        "https://api.linear.app"
    } else {
        "https://api.github.com"
    };
    comment_issue_at(client, base, app, key, args).await
}

async fn update_issue_at(
    client: &Client,
    base: &str,
    app: &Value,
    key: &str,
    args: &Value,
) -> Res<Value> {
    match field(app, "type") {
        "github" => {
            let repo = github_repo(app)?;
            let number = issue_number(args)?;
            let mut update = Map::new();
            if let Some(title) = text_arg(args, "title", 256, false)? {
                update.insert("title".into(), json!(title));
            }
            if let Some(body) = text_arg(args, "body", 20_000, false)? {
                update.insert("body".into(), json!(body));
            }
            if let Some(state) = args["state"].as_str() {
                if !matches!(state, "open" | "closed") {
                    return Err("Issue state must be open or closed.".into());
                }
                update.insert("state".into(), json!(state));
            }
            if let Some(labels) = args.get("labels") {
                let items = labels
                    .as_array()
                    .ok_or("Invalid labels.")?
                    .iter()
                    .take(20)
                    .map(|label| {
                        label
                            .as_str()
                            .map(str::trim)
                            .filter(|label| {
                                !label.is_empty()
                                    && label.len() <= 64
                                    && !label.chars().any(char::is_control)
                            })
                            .map(str::to_owned)
                            .ok_or("Invalid labels.".into())
                    })
                    .collect::<Res<Vec<String>>>()?;
                update.insert("labels".into(), json!(items));
            }
            if update.is_empty() {
                return Err("Provide title, body, state, or labels to update.".into());
            }
            let req = github_request(
                client,
                base,
                reqwest::Method::PATCH,
                &format!("{repo}/issues/{number}"),
                key,
                Some(&Value::Object(update)),
            );
            let data = send_json(req, "Check the issue number and key permissions.").await?;
            Ok(json!({
                "issue": {
                    "number": data["number"],
                    "title": data["title"],
                    "url": data["html_url"],
                    "state": data["state"],
                }
            }))
        }
        "linear" => {
            let identifier = linear_identifier(args)?;
            let mut update = Map::new();
            if let Some(title) = text_arg(args, "title", 256, false)? {
                update.insert("title".into(), json!(title));
            }
            if let Some(description) = text_arg(args, "description", 20_000, false)? {
                update.insert("description".into(), json!(description));
            }
            if update.is_empty() {
                return Err("Provide title or description to update.".into());
            }
            let id = linear_issue_id_at(client, base, key, &identifier).await?;
            let data = linear_graphql_at(
                client,
                base,
                key,
                "mutation($id:String!,$input:IssueUpdateInput!){ issueUpdate(id:$id, input:$input){ success issue { id identifier title url } } }",
                json!({"id": id, "input": Value::Object(update)}),
            )
            .await?;
            if data["issueUpdate"]["success"] != true {
                return Err("Linear did not update the issue.".into());
            }
            Ok(json!({
                "issue": data["issueUpdate"]["issue"],
            }))
        }
        _ => Err("This app does not support updating issues".into()),
    }
}

pub async fn update_issue(client: &Client, app: &Value, key: &str, args: &Value) -> Res<Value> {
    let base = if field(app, "type") == "linear" {
        "https://api.linear.app"
    } else {
        "https://api.github.com"
    };
    update_issue_at(client, base, app, key, args).await
}

pub async fn issues(client: &Client, app: &Value, key: &str) -> Res<Value> {
    let github = field(app, "type") == "github";
    let req = if github {
        let repo = github_repo(app)?;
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
    let body: Value = read_json_limited(res, 4 * 1024 * 1024).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

    async fn mock_server() -> (Client, String, Seen) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let router = Router::new()
            .route(
                "/repos/owner/repo/pulls",
                post(
                    |State(seen): State<Seen>, h: HeaderMap, Json(body): Json<Value>| async move {
                        seen.lock().unwrap().push((
                            "POST /pulls".into(),
                            h["authorization"].to_str().unwrap_or("").into(),
                            body,
                        ));
                        Json(json!({
                            "number": 7,
                            "title": "Feature",
                            "html_url": "https://github.com/owner/repo/pull/7",
                            "state": "open",
                            "head": {"ref": "feature"},
                            "base": {"ref": "main"}
                        }))
                    },
                ),
            )
            .route(
                "/repos/owner/repo/issues/7/comments",
                post(
                    |State(seen): State<Seen>, h: HeaderMap, Json(body): Json<Value>| async move {
                        assert_eq!(h["x-github-api-version"], "2022-11-28");
                        seen.lock().unwrap().push((
                            "POST /comments".into(),
                            h["authorization"].to_str().unwrap_or("").into(),
                            body,
                        ));
                        Json(json!({
                            "id": 99,
                            "html_url": "https://github.com/owner/repo/issues/7#issuecomment-99",
                            "body": "nice"
                        }))
                    },
                ),
            )
            .route(
                "/repos/owner/repo/issues/7",
                axum::routing::patch(
                    |State(seen): State<Seen>, Json(body): Json<Value>| async move {
                        seen.lock().unwrap().push((
                            "PATCH /issues/7".into(),
                            String::new(),
                            body,
                        ));
                        Json(json!({
                            "number": 7,
                            "title": "Updated",
                            "html_url": "https://github.com/owner/repo/issues/7",
                            "state": "closed"
                        }))
                    },
                ),
            )
            .route(
                "/graphql",
                post(
                    |State(seen): State<Seen>, h: HeaderMap, Json(body): Json<Value>| async move {
                        assert_eq!(h["authorization"], "linear-key");
                        let query = body["query"].as_str().unwrap_or("");
                        let response = if query.contains("commentCreate") {
                            seen.lock().unwrap().push((
                                "linear comment".into(),
                                String::new(),
                                body.clone(),
                            ));
                            json!({"data":{"commentCreate":{"success":true,"comment":{
                                "id":"c1","url":"https://linear.app/comment/c1","body":"hello"
                            }}}})
                        } else if query.contains("issueUpdate") {
                            seen.lock().unwrap().push((
                                "linear update".into(),
                                String::new(),
                                body.clone(),
                            ));
                            json!({"data":{"issueUpdate":{"success":true,"issue":{
                                "id":"i1","identifier":"ENG-1","title":"New","url":"https://linear.app/issue/1"
                            }}}})
                        } else {
                            assert!(query.contains("issue(id:$id)"));
                            json!({"data":{"issue":{"id":"i1"}}})
                        };
                        Json(response)
                    },
                ),
            )
            .with_state(seen.clone());
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        (client, base, seen)
    }

    #[tokio::test]
    async fn github_writes_validate_and_authenticate() {
        let (client, base, seen) = mock_server().await;
        let app = json!({"type":"github","repo":"owner/repo"});
        assert!(
            create_pull_request_at(
                &client,
                &base,
                &app,
                "tok",
                &json!({"head":"../bad","title":"x"})
            )
            .await
            .is_err()
        );
        let pr = create_pull_request_at(
            &client,
            &base,
            &app,
            "tok",
            &json!({"title":"Feature","body":"Desc","head":"feature","base":"main"}),
        )
        .await
        .unwrap();
        assert_eq!(pr["pullRequest"]["number"], 7);
        assert_eq!(pr["pullRequest"]["head"], "feature");
        let comment = comment_issue_at(
            &client,
            &base,
            &app,
            "tok",
            &json!({"number":"#7","body":"nice"}),
        )
        .await
        .unwrap();
        assert_eq!(comment["comment"]["id"], 99);
        let updated = update_issue_at(
            &client,
            &base,
            &app,
            "tok",
            &json!({"number":7,"title":"Updated","state":"closed"}),
        )
        .await
        .unwrap();
        assert_eq!(updated["issue"]["state"], "closed");
        assert!(
            update_issue_at(&client, &base, &app, "tok", &json!({"number":7}))
                .await
                .is_err()
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[0].1, "Bearer tok");
        assert_eq!(seen[0].2["head"], "feature");
        assert_eq!(seen[1].2["body"], "nice");
        assert_eq!(seen[2].2["state"], "closed");
    }

    #[tokio::test]
    async fn linear_writes_resolve_issue_and_call_mutations() {
        let (client, base, seen) = mock_server().await;
        let app = json!({"type":"linear"});
        assert!(
            comment_issue_at(
                &client,
                &base,
                &app,
                "linear-key",
                &json!({"issue":"ENG-1"})
            )
            .await
            .is_err()
        );
        let comment = comment_issue_at(
            &client,
            &base,
            &app,
            "linear-key",
            &json!({"issue":"ENG-1","body":"hello"}),
        )
        .await
        .unwrap();
        assert_eq!(comment["comment"]["id"], "c1");
        let updated = update_issue_at(
            &client,
            &base,
            &app,
            "linear-key",
            &json!({"issue":"ENG-1","title":"New"}),
        )
        .await
        .unwrap();
        assert_eq!(updated["issue"]["title"], "New");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1].2["variables"]["input"]["title"], "New");
    }
}
