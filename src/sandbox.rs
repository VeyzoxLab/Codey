//! Process boundary for commands, background jobs and stdio MCP.
use std::{io, path::Path};

#[cfg(windows)]
mod windows;
#[cfg(not(windows))]
pub use tokio::process::{Child, ChildStdout as Output};
#[cfg(windows)]
pub use windows::{Child, Output, spawn};

#[cfg(not(windows))]
pub fn spawn(
    exe: &str,
    args: &[&str],
    root: Option<&Path>,
    interactive: bool,
) -> io::Result<Child> {
    use std::process::Stdio;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.env_clear();
    for name in [
        "PATH",
        "HOME",
        "USER",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "SHELL",
        "CARGO_HOME",
        "RUSTUP_HOME",
    ] {
        if let Some(v) = std::env::var_os(name) {
            cmd.env(name, v);
        }
    }
    if let Some(root) = root {
        cmd.current_dir(root);
    }
    cmd.args(args)
        .kill_on_drop(true)
        .stdin(if interactive {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(if interactive {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .spawn()
}

/// Only Session::dispatch may turn tool arguments into a one-command grant.
/// Direct workspace calls, scheduled runs, stdio MCP and hooks use the default.
#[cfg_attr(not(windows), allow(dead_code))] // grants are consumed only by AppContainer
#[derive(Default, Debug)]
pub struct Access {
    pub network: bool,
    pub sdk: Option<std::path::PathBuf>,
}
impl Access {
    pub fn requested(args: &serde_json::Value) -> crate::Res<bool> {
        if args.get("network").is_some_and(|v| !v.is_boolean())
            || args.get("sdk_path").is_some_and(|v| !v.is_string())
        {
            return Err("Expected network (boolean) or sdk_path (absolute directory).".into());
        }
        let extra = args["network"] == true || !crate::field(args, "sdk_path").is_empty();
        if extra && !cfg!(windows) {
            return Err("One-command sandbox grants require Windows.".into());
        }
        if extra && crate::field(args, "justification").trim().is_empty() {
            return Err("Explain why this command needs extra access in justification.".into());
        }
        Ok(extra)
    }

    pub fn approved(args: &serde_json::Value, root: &Path, home: &Path) -> crate::Res<Self> {
        let raw = crate::field(args, "sdk_path");
        let sdk = if raw.is_empty() {
            None
        } else {
            let path = Path::new(raw);
            if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
                || !path.is_absolute()
                || raw.contains([';', '\n', '\r'])
                || path.parent().is_none()
            {
                return Err("Choose a specific local SDK directory, not a drive or share.".into());
            }
            let dir = crate::workspace::workspace(path)?;
            let err = "Choose a dedicated SDK directory outside the workspace and Codey profile.";
            let key = |p: &Path| std::path::PathBuf::from(p.to_string_lossy().to_lowercase());
            let sdk = key(&dir);
            let ws = key(&root.canonicalize().map_err(crate::err)?);
            let profile = key(&home.canonicalize().map_err(crate::err)?);
            if sdk.starts_with(&ws)
                || ws.starts_with(&sdk)
                || sdk.starts_with(&profile)
                || profile.starts_with(&sdk)
                || [
                    "USERPROFILE",
                    "ProgramFiles",
                    "ProgramFiles(x86)",
                    "SystemRoot",
                    "LOCALAPPDATA",
                    "APPDATA",
                    "ProgramData",
                ]
                .into_iter()
                .filter_map(std::env::var_os)
                .filter_map(|p| std::fs::canonicalize(p).ok())
                .any(|p| key(&p).starts_with(&sdk))
                || dir
                    .to_string_lossy()
                    .strip_prefix(r"\\?\")
                    .is_none_or(|v| key(Path::new(v)) != key(path))
            {
                return Err(err.into());
            }
            Some(dir)
        };
        Ok(Self {
            network: args["network"] == true,
            sdk,
        })
    }
}

pub async fn shell(root: &Path, script: &str, access: Access) -> io::Result<Child> {
    let root = root.to_owned();
    let script = script.to_owned();
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            let system = std::env::var("SystemRoot").map_err(io::Error::other)?;
            windows::spawn_with_access(&format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"),
                &["-NoLogo","-NoProfile","-NonInteractive","-Command",
                    &format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Environment]::CurrentDirectory = $env:CODEY_WORKSPACE; New-PSDrive -Name Codey -PSProvider FileSystem -Root $env:CODEY_WORKSPACE -ErrorAction Stop | Out-Null; Set-Location -LiteralPath 'Codey:\\' -ErrorAction Stop; if ($PWD.Drive.Name -ne 'Codey') {{ exit 91 }}; {script}")],Some(&root),false,&access)
        }
        #[cfg(not(windows))]
        {let _=access; spawn("/bin/sh", &["-c", &script], Some(&root),false)}
    }).await?
}
