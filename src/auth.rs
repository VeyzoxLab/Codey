//! Browser and device sign-in. Only safe account metadata crosses the stream.
//! No credentials or sign-in links go through the chat or model providers.
use crate::{Res, codex, field, id, openrouter, server::App};
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
const BAD_GRANT: &str =
    "Google rejected the request. Check your Desktop OAuth client, project, and sign in again.";
const MISSING_GOOGLE: &str = "Google profile is missing details. Reconnect it.";
const PROJECT_CHANGED: &str = "Sign in to Google again to change projects.";

// Changing displayed metadata must never move billing to another project.
// Only the OAuth exchange below can save a new project and credentials together.
pub fn validate_account_edit(previous: &Value, next: &Value) -> Res<()> {
    if field(previous, "provider") == "google" && previous["project"] != next["project"] {
        return Err(PROJECT_CHANGED.into());
    }
    if field(previous, "auth") != "oauth" && field(next, "auth") == "oauth" {
        return Err("Sign in to use OAuth.".into());
    }
    Ok(())
}

fn google_profile<'a>(account: &Value, secret: &'a Value) -> Res<(&'a str, &'a str, &'a str)> {
    let fields = google_client(secret)?;
    // Legacy builds allowed edits to the public project without refreshing its credential.
    if fields.2 != field(account, "project").trim() {
        return Err(PROJECT_CHANGED.into());
    }
    Ok(fields)
}

pub fn external(url: &str) -> Res<Value> {
    let ok = matches!(
        url,
        "https://developers.openai.com/codex/cli/"
            | "https://ai.google.dev/gemini-api/docs/oauth"
            | "https://openrouter.ai/settings/keys"
            | "https://myaccount.google.com/connections"
            | "https://console.cloud.google.com/auth/clients"
    ) || codex::valid_login_url(url);
    if !ok {
        return Err("Invalid sign-in link.".into());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let url: Vec<_> = url.encode_utf16().chain([0]).collect();
        let open: Vec<_> = "open".encode_utf16().chain([0]).collect();
        // Both UTF-16 buffers are NUL-terminated and live until ShellExecuteW returns.
        let status = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                open.as_ptr(),
                url.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if status as isize > 32 {
            return Ok(json!(true));
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        if Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(json!(true));
        }
    }
    Err("Could not open the default browser.".into())
}

fn google_client(v: &Value) -> Res<(&str, &str, &str)> {
    let (client, secret, project) = (
        field(v, "clientId").trim(),
        field(v, "clientSecret").trim(),
        field(v, "project").trim(),
    );
    if !client.ends_with(".apps.googleusercontent.com")
        || client.len() > 250
        || !client
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        || secret.is_empty()
        || secret.len() > 512
        || project.is_empty()
        || project.len() > 100
        || !project
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b))
    {
        return Err("Desktop Google Client ID, Client Secret, and project ID are required.".into());
    }
    Ok((client, secret, project))
}
async fn google_token(client: &Client, fields: &[(&str, &str)]) -> Res<Value> {
    let mut body = reqwest::Url::parse(GOOGLE_TOKEN).unwrap();
    body.query_pairs_mut().extend_pairs(fields.iter().copied());
    let response = client
        .post(GOOGLE_TOKEN)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body.query().unwrap_or_default().to_owned())
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| "Could not connect to Google sign-in service.")?;
    if !response.status().is_success() {
        return Err(BAD_GRANT.into());
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| BAD_GRANT.to_owned())? {
        if bytes.len().saturating_add(chunk.len()) > 1024 * 1024 {
            return Err("Google token response is too large.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| BAD_GRANT.into())
}
async fn google_login(client: &Client, req: &Value, cancel: CancellationToken) -> Res<String> {
    let (cid, secret, project) = google_client(req)?;
    let (code, verifier, redirect) = openrouter::authorize_google(cid, cancel).await?;
    let response = google_token(
        client,
        &[
            ("client_id", cid),
            ("client_secret", secret),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
            ("grant_type", "authorization_code"),
        ],
    )
    .await?;
    let refresh = field(&response, "refresh_token");
    if refresh.is_empty() {
        return Err("Google did not grant offline access. Please reconnect.".into());
    }
    Ok(
        json!({"clientId":cid,"clientSecret":secret,"project":project,"refresh":refresh})
            .to_string(),
    )
}
pub async fn credential(s: &App, a: &Value) -> Res<String> {
    let raw = s.db.key("accounts", field(a, "id"))?;
    if field(a, "provider") != "google" {
        return Ok(raw);
    }
    if !field(a, "base").is_empty() {
        return Err(MISSING_GOOGLE.into());
    }
    let v: Value = serde_json::from_str(&raw).map_err(|_| MISSING_GOOGLE)?;
    let (cid, secret, project) = google_profile(a, &v)?;
    let refresh = field(&v, "refresh");
    if refresh.is_empty() {
        return Err(MISSING_GOOGLE.into());
    }
    let result = google_token(
        &s.client,
        &[
            ("client_id", cid),
            ("client_secret", secret),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token"),
        ],
    )
    .await?;
    let token = field(&result, "access_token");
    if token.is_empty() {
        return Err(BAD_GRANT.into());
    }
    Ok(json!({"project":project,"token":token}).to_string())
}

pub async fn authorize(
    s: &App,
    req: &Value,
    mut emit: impl FnMut(Value) + Send,
    cancel: CancellationToken,
) -> Res<Value> {
    let _lock = s
        .signin
        .try_lock()
        .map_err(|_| "Another sign-in flow is already running.")?;
    let item = &req["item"];
    let provider = field(item, "provider");
    let name = field(item, "name").trim();
    let model = field(item, "model").trim();
    crate::agent::validate_model(provider, model)?;
    crate::catalog::validate_preferences(item)?;
    if name.is_empty() || name.len() > 256 {
        return Err("Check the profile name and model.".into());
    }
    let account_id = if field(item, "id").is_empty() {
        id()
    } else {
        let old = s.db.get("accounts", field(item, "id"))?;
        if field(&old, "provider") != provider {
            return Err("Account does not match the provider.".into());
        }
        field(&old, "id").to_owned()
    };
    // Explicit allow-list prevents form fields, device codes, client secrets and
    // private redirect links from accidentally being persisted in clear text.
    let mut a = json!({"id":account_id,"provider":provider,"name":name,"model":model,"base":"","auth":"oauth","effort":field(item,"effort"),"maxTokens":item["maxTokens"]});
    if let Some(preferences) = item.get("effortByModel") {
        a["effortByModel"] = preferences.clone();
    }
    match provider {
        "codex" => {
            let home = s.profile(&a)?;
            codex::login_with(&home, req["device"] == true, &mut emit).await?;
        }
        "openrouter" => {
            emit(json!({"event":"auth","stage":"browser"}));
            a["key"] = json!(openrouter::login(&s.client, cancel.clone()).await?);
        }
        "google" => {
            emit(json!({"event":"auth","stage":"browser"}));
            a["key"] = json!(google_login(&s.client, &req["google"], cancel.clone()).await?);
            a["project"] = json!(field(&req["google"], "project").trim());
        }
        _ => return Err("This provider does not support sign-in through Codey.".into()),
    }
    if cancel.is_cancelled() {
        return Err("Sign-in cancelled.".into());
    }
    s.catalogs.forget(&account_id);
    s.db.save("accounts", a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn google_project_and_credential_must_match() {
        let original = json!({"provider":"google","auth":"oauth","project":"project-one"});
        let secret = json!({"clientId":"sample.apps.googleusercontent.com","clientSecret":"secret","project":"project-one"});
        let mut changed = original.clone();
        changed["name"] = json!("new name");
        assert!(validate_account_edit(&original, &changed).is_ok());
        assert!(google_profile(&changed, &secret).is_ok());
        for value in [json!("project-two"), json!(""), json!(null)] {
            changed["project"] = value;
            assert!(validate_account_edit(&original, &changed).is_err());
            assert!(google_profile(&changed, &secret).is_err());
        }
    }
    #[test]
    fn deny_untrusted_links_and_invalid_client_data() {
        for url in [
            "file:///etc/hosts",
            "https://auth.openai.com.invalid/",
            "https://example.org/",
            "https://developers.openai.com/codex/cli/?redirect=https://example.org",
        ] {
            assert!(external(url).is_err())
        }
        let mut item = json!({"clientId":"sample.apps.googleusercontent.com","clientSecret":"secret","project":"local-test-abc"});
        assert!(google_client(&item).is_ok());
        item["project"] = json!("bad\r\nvalue");
        assert!(google_client(&item).is_err());
    }
}
