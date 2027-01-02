//! Process boundary for commands, background jobs and stdio MCP.
use std::{io, path::Path};

#[cfg(windows)]
mod windows;
#[cfg(not(windows))]
pub use tokio::process::{Child, ChildStdout as Output};
#[cfg(windows)]
pub use windows::{Child, Output, spawn};

// AppContainer processes cannot rely on the host's module discovery paths.
// Use only the Windows PowerShell installation for the startup cmdlets.
#[cfg(windows)]
pub(crate) const POWERSHELL_MODULES: &str = r#"
Import-Module -Name "$PSHOME\Modules\Microsoft.PowerShell.Management\Microsoft.PowerShell.Management.psd1" -ErrorAction Stop
Import-Module -Name "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1" -ErrorAction Stop
"#;

#[cfg(not(windows))]
pub fn spawn(
    exe: &str,
    args: &[&str],
    root: Option<&Path>,
    interactive: bool,
) -> io::Result<Child> {
    posix_spawn(exe, args, root, interactive, interactive, &[]).spawn()
}

/// Pure wrapper planner for non-Windows sandboxes so the argument building and
/// escaping can be unit-tested on every platform.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn wrapper_plan(
    os: &str,
    exe: &str,
    args: &[String],
    root: Option<&Path>,
    network: bool,
) -> Option<(String, Vec<String>)> {
    match os {
        "linux" => {
            let mut out = vec![
                "--die-with-parent".to_string(),
                "--new-session".to_string(),
                "--unshare-pid".to_string(),
            ];
            if !network {
                out.push("--unshare-net".into());
            }
            for dir in ["/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/run"] {
                out.push("--ro-bind-try".into());
                out.push(dir.into());
                out.push(dir.into());
            }
            out.extend([
                "--proc".into(),
                "/proc".into(),
                "--dev".into(),
                "/dev".into(),
                "--tmpfs".into(),
                "/tmp".into(),
            ]);
            if let Some(root) = root {
                let path = root.to_string_lossy().into_owned();
                out.push("--bind".into());
                out.push(path.clone());
                out.push(path.clone());
                out.push("--chdir".into());
                out.push(path);
            } else {
                out.push("--chdir".into());
                out.push("/tmp".into());
            }
            out.push("--".into());
            out.push(exe.to_owned());
            out.extend(args.iter().cloned());
            Some(("bwrap".into(), out))
        }
        "macos" => {
            let escaped = root
                .map(|root| {
                    root.to_string_lossy()
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                })
                .unwrap_or_default();
            let mut profile = String::from("(version 1)(allow default)");
            if !network {
                profile.push_str("(deny network*)");
            }
            profile.push_str(
                "(deny file-write*)(allow file-write* (literal \"/dev/null\") (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"/private/var/folders\")",
            );
            if !escaped.is_empty() {
                profile.push_str(&format!(" (subpath \"{escaped}\")"));
            }
            profile.push(')');
            let mut out = vec!["-p".to_string(), profile, exe.to_owned()];
            out.extend(args.iter().cloned());
            Some(("/usr/bin/sandbox-exec".into(), out))
        }
        _ => None,
    }
}

fn executable_in_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

#[cfg_attr(windows, allow(dead_code))]
fn posix_spawn(
    exe: &str,
    args: &[&str],
    root: Option<&Path>,
    interactive: bool,
    network: bool,
    extra_env: &[(String, String)],
) -> tokio::process::Command {
    use std::process::Stdio;
    let owned: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    };
    let available = match os {
        "macos" => Path::new("/usr/bin/sandbox-exec").is_file(),
        "linux" => executable_in_path("bwrap"),
        _ => false,
    };
    let plan = if available && root.is_some() {
        wrapper_plan(os, exe, &owned, root, network)
    } else {
        None
    };
    let (program, argv) = match plan {
        Some((program, argv)) => (program, argv),
        None => (exe.to_owned(), owned),
    };
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(argv);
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
    for (name, value) in extra_env {
        cmd.env(name, value);
    }
    cmd.kill_on_drop(true)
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
        });
    if available {
        cmd.env(
            "CODEY_SANDBOX",
            if os == "macos" { "seatbelt" } else { "bwrap" },
        );
    }
    cmd
}

/// Only Session::dispatch may turn tool arguments into a one-command grant.
/// Direct workspace calls, scheduled runs, stdio MCP and hooks use the default.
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

pub async fn shell_with_env(
    root: &Path,
    script: &str,
    access: Access,
    env: Vec<(String, String)>,
) -> io::Result<Child> {
    let root = root.to_owned();
    let script = script.to_owned();
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            let system = std::env::var("SystemRoot").map_err(io::Error::other)?;
            let command = format!(
                r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
[Environment]::CurrentDirectory = $env:CODEY_WORKSPACE
{POWERSHELL_MODULES}
New-PSDrive -Name Codey -PSProvider FileSystem -Root $env:CODEY_WORKSPACE -ErrorAction Stop | Out-Null
Set-Location -LiteralPath 'Codey:\' -ErrorAction Stop
if ($PWD.Drive.Name -ne 'Codey') {{ exit 91 }}
{script}"#
            );
            windows::spawn_with_access(
                &format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"),
                &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &command],
                Some(&root),
                false,
                &access,
                &env,
            )
        }
        #[cfg(not(windows))]
        {
            posix_spawn(
                "/bin/sh",
                &["-c", &script],
                Some(&root),
                false,
                access.network,
                &env,
            )
            .spawn()
        }
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[cfg(windows)]
    #[tokio::test]
    async fn shell_and_hook_cmdlets_load_without_module_discovery() {
        use tokio::io::AsyncReadExt;

        let system = std::env::var("SystemRoot").unwrap();
        let command = format!(
            r#"$ErrorActionPreference = 'Stop'
$PSModuleAutoLoadingPreference = 'None'
{POWERSHELL_MODULES}
Get-Command New-PSDrive,Set-Location,Get-Content,Set-Content,New-Object | Out-Null
if (('{{"tool":"read_file"}}' | ConvertFrom-Json).tool -ne 'read_file') {{ exit 1 }}"#
        );
        let mut child = spawn(
            &format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"),
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &command,
            ],
            None,
            false,
        )
        .unwrap();
        let mut errors = String::new();
        let mut stderr = child.stderr.take().unwrap();
        let (status, _) =
            tokio::try_join!(child.wait(), stderr.read_to_string(&mut errors)).unwrap();
        assert!(status.success(), "{errors}");
    }

    #[test]
    fn wrapper_plans_scope_files_and_network() {
        let args = vec!["-c".to_string(), "echo hi".to_string()];
        let root = Path::new("/work/app");
        let (program, argv) = wrapper_plan("linux", "/bin/sh", &args, Some(root), false).unwrap();
        assert_eq!(program, "bwrap");
        assert!(argv.contains(&"--unshare-net".into()));
        assert!(argv.contains(&"--unshare-pid".into()));
        assert_eq!(argv.first().map(String::as_str), Some("--die-with-parent"));
        assert_eq!(argv.last().map(String::as_str), Some("echo hi"));
        let root_text = root.to_string_lossy();
        assert!(
            argv.windows(3)
                .any(|w| w == ["--bind", root_text.as_ref(), root_text.as_ref()])
        );
        assert!(argv.windows(2).any(|w| w == ["--dev", "/dev"]));
        let (_, online) = wrapper_plan("linux", "/bin/sh", &args, Some(root), true).unwrap();
        assert!(!online.contains(&"--unshare-net".into()));

        let (program, mac) = wrapper_plan(
            "macos",
            "/bin/sh",
            &args,
            Some(Path::new("/work/a\"b")),
            false,
        )
        .unwrap();
        assert_eq!(program, "/usr/bin/sandbox-exec");
        assert_eq!(mac[0], "-p");
        assert!(mac[1].contains("(deny network*)"));
        assert!(mac[1].contains("(deny file-write*)"));
        assert!(mac[1].contains("(subpath \"/work/a\\\"b\")"), "{}", mac[1]);
        assert_eq!(mac.last().map(String::as_str), Some("echo hi"));
        let (_, mac_online) = wrapper_plan("macos", "/bin/sh", &args, Some(root), true).unwrap();
        assert!(!mac_online[1].contains("(deny network*)"));
        assert!(wrapper_plan("other", "/bin/sh", &args, Some(root), false).is_none());
    }
}
