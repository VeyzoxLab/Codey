//! Optional local veto after Rattle + approval. No project configuration is read.
use crate::{Res, err, sandbox};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};
use tokio::io::AsyncWriteExt;

#[derive(Default)]
pub struct PreToolUse(Option<Res<String>>);
impl PreToolUse {
    pub fn enabled(&self) -> bool {
        self.0.is_some()
    }
    pub fn load() -> Self {
        Self(std::env::var_os("CODEY_PRE_TOOL_USE").map(|path| {
            let path = PathBuf::from(path);
            if !path.is_absolute() || !path.is_file() || path.metadata().map_err(err)?.len() > 8192
            {
                return Err("PreToolUse requires an absolute script path (max 8 KiB).".into());
            }
            let script = std::fs::read_to_string(path).map_err(err)?;
            if script.trim().is_empty() {
                return Err("Empty PreToolUse script.".into());
            }
            Ok(script)
        }))
    }
    pub async fn check(&self, event: Value) -> Res<()> {
        let Some(config) = &self.0 else { return Ok(()) };
        let script = config.as_ref().map_err(Clone::clone)?.clone();
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut child = tokio::task::spawn_blocking(move || {
                #[cfg(windows)]
                {
                    let system = std::env::var("SystemRoot").map_err(std::io::Error::other)?;
                    let modules = sandbox::POWERSHELL_MODULES;
                    let command = format!(
                        r#"$ErrorActionPreference='Stop'
[Console]::InputEncoding=[Text.Encoding]::UTF8
{modules}
$eventData=[Console]::In.ReadToEnd() | ConvertFrom-Json
{script}"#
                    );
                    sandbox::spawn(
                        &format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"),
                        &[
                            "-NoLogo",
                            "-NoProfile",
                            "-NonInteractive",
                            "-Command",
                            &command,
                        ],
                        None,
                        true,
                    )
                }
                #[cfg(not(windows))]
                sandbox::spawn("/bin/sh", &["-c", &script], None, true)
            })
            .await
            .map_err(err)?
            .map_err(|e| format!("PreToolUse failed to start: {e}"))?;
            let mut stdin = child.stdin.take().ok_or("Missing hook input")?;
            let mut stdout = child.stdout.take().ok_or("Missing hook output")?;
            let mut stderr = child.stderr.take();
            let payload = event.to_string();
            let _writer = tokio::spawn(async move {
                let _ = stdin.write_all(payload.as_bytes()).await;
                let _ = stdin.flush().await;
            });
            let drain = async move { tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await };
            let errors = async move {
                if let Some(ref mut stream) = stderr {
                    tokio::io::copy(stream, &mut tokio::io::sink()).await?;
                }
                Ok(())
            };
            let (status, _, _) = tokio::try_join!(child.wait(), drain, errors)
                .map_err(|e| format!("PreToolUse failed: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err("Blocked by local PreToolUse hook.".into())
            }
        })
        .await
        .map_err(|_| "PreToolUse timed out. Tool blocked.")?
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn veto_receives_data_not_source() {
        let hook = PreToolUse(Some(Ok(
            "if ($eventData.tool -eq 'write_file') {exit 2}".into()
        )));
        for (name, allowed) in [("read_file", true), ("write_file", false)] {
            let result = hook
                .check(serde_json::json!({"tool":name,"args":{"path":"'; exit 1; #"}}))
                .await;
            assert_eq!(result.is_ok(), allowed, "{result:?}");
            if !allowed {
                assert!(result.unwrap_err().contains("Blocked by local"));
            }
        }
    }
}
