//! CreateProcessW installs all three attributes before any child code runs.
//! Grant a fresh package SID access only for the life of this job.
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::ExitStatus,
    ptr::{null, null_mut},
    sync::Mutex,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    Storage::FileSystem::*,
    System::{JobObjects::*, Threading::*},
};

fn wide(s: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut w: Vec<_> = s.as_ref().encode_wide().collect();
    if w.contains(&0) {
        return Err(io::Error::other("Invalid NUL in process parameter"));
    }
    w.push(0);
    Ok(w)
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn status(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
struct Local(HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

struct Sid(PSID, Vec<u16>);
// The allocation is exclusively owned, immutable, and freed by FreeSid on any thread.
unsafe impl Send for Sid {}
unsafe impl Sync for Sid {}
impl Drop for Sid {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.0);
            DeleteAppContainerProfile(self.1.as_ptr());
        }
    }
}
impl Sid {
    fn new() -> io::Result<Self> {
        let name = wide(format!("Codey.{}", uuid::Uuid::new_v4().simple()))?;
        let mut sid = null_mut();
        let result = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(Self(sid, name))
    }
}

struct Grant {
    dir: File,
    sid: std::sync::Arc<Sid>,
    rights: u32,
}
impl Grant {
    fn new(root: &Path, sid: std::sync::Arc<Sid>, writable: bool) -> io::Result<Self> {
        if root.parent().is_none() {
            return Err(io::Error::other("Select a project subdirectory."));
        }
        let dir = OpenOptions::new()
            .access_mode(READ_CONTROL | WRITE_DAC)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root)?;
        let rights = FILE_GENERIC_READ
            | FILE_GENERIC_EXECUTE
            | if writable {
                FILE_GENERIC_WRITE | FILE_DELETE_CHILD
            } else {
                0
            };
        let grant = Self { dir, sid, rights };
        grant.update(GRANT_ACCESS)?;
        Ok(grant)
    }
    fn update(&self, mode: ACCESS_MODE) -> io::Result<()> {
        // Re-read the current DACL on removal. Never restore an old snapshot over
        // concurrent changes, or follow a path replaced by the child process.
        static ACL_LOCK: Mutex<()> = Mutex::new(());
        let _lock = ACL_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let handle = self.dir.as_raw_handle();
        let mut descriptor = null_mut();
        let mut old = null_mut();
        let mut new = null_mut();
        unsafe {
            status(GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut old,
                null_mut(),
                &mut descriptor,
            ))?;
            let _sd = Local(descriptor);
            if old.is_null() {
                return Err(io::Error::other("Workspace needs a Windows ACL."));
            }
            let entry = EXPLICIT_ACCESS_W {
                grfAccessPermissions: self.rights,
                grfAccessMode: mode,
                grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                Trustee: TRUSTEE_W {
                    TrusteeForm: TRUSTEE_IS_SID,
                    ptstrName: self.sid.0.cast(),
                    ..Default::default()
                },
            };
            status(SetEntriesInAclW(1, &entry, old, &mut new))?;
            let _acl = Local(new.cast());
            status(SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                new,
                null(),
            ))?;
        }
        Ok(())
    }
}
impl Drop for Grant {
    fn drop(&mut self) {
        if let Err(e) = self.update(REVOKE_ACCESS) {
            eprintln!("Codey sandbox ACL cleanup: {e}");
        }
    }
}

struct Attributes(Vec<usize>);
impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut bytes);
        }
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        unsafe {
            check(InitializeProcThreadAttributeList(
                buf.as_mut_ptr().cast(),
                3,
                0,
                &mut bytes,
            ))?;
        }
        Ok(Self(buf))
    }
    fn add<T>(&mut self, key: u32, value: &T) -> io::Result<()> {
        unsafe {
            check(UpdateProcThreadAttribute(
                self.0.as_mut_ptr().cast(),
                0,
                key as usize,
                std::ptr::from_ref(value).cast(),
                size_of::<T>(),
                null_mut(),
                null(),
            ))
            .map_err(|e| io::Error::other(format!("Process attribute {key}: {e}")))
        }
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

pub type Output = tokio::fs::File;
pub struct Child {
    pub stdin: Option<Output>,
    pub stdout: Option<Output>,
    pub stderr: Option<Output>,
    process: OwnedHandle,
    job: OwnedHandle,
    _grants: Vec<Grant>,
    _profile: std::sync::Arc<Sid>,
}
impl Child {
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        let process = self.process.try_clone()?;
        tokio::task::spawn_blocking(move || unsafe {
            let h = process.as_raw_handle();
            if WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 {
                return Err(io::Error::last_os_error());
            }
            let mut code = 0;
            check(GetExitCodeProcess(h, &mut code))?;
            Ok(ExitStatus::from_raw(code))
        })
        .await?
    }
    pub async fn kill(&mut self) -> io::Result<()> {
        unsafe { check(TerminateJobObject(self.job.as_raw_handle(), 1)) }
    }
}

fn quote(arg: &str) -> String {
    // MS CRT parsing doubles backslashes before quotes and the closing delimiter.
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        out.extend(std::iter::repeat_n(
            '\\',
            if c == '"' { 2 * slashes + 1 } else { slashes },
        ));
        out.push(c);
        slashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', 2 * slashes));
    out.push('"');
    out
}

fn executable(exe: &str) -> io::Result<PathBuf> {
    let mut path = PathBuf::from(exe);
    if path.extension().is_none() {
        path.set_extension("exe");
    }
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err(io::Error::other(
            "Use an .exe, e.g. node.exe with a script argument.",
        ));
    }
    if path.is_absolute() {
        return Ok(path);
    }
    if path.components().count() == 1 {
        for base in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            if base.is_absolute() && base.join(&path).is_file() {
                return Ok(base.join(path));
            }
        }
    }
    Err(io::Error::other("Executable not found in PATH."))
}

fn pipe_file(pipe: impl Into<OwnedHandle>) -> Output {
    Output::from_std(File::from(pipe.into()))
}
pub fn spawn(
    exe: &str,
    args: &[&str],
    root: Option<&Path>,
    interactive: bool,
) -> io::Result<Child> {
    spawn_with_access(exe, args, root, interactive, &super::Access::default())
}

pub(super) fn spawn_with_access(
    exe: &str,
    args: &[&str],
    root: Option<&Path>,
    interactive: bool,
    access: &super::Access,
) -> io::Result<Child> {
    let path = executable(exe)?;
    let application = wide(&path)?;
    let mut line = quote(&path.to_string_lossy());
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    let mut cmd = wide(line)?;
    let system = PathBuf::from(
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("Missing SystemRoot"))?,
    )
    .join("System32");
    let cwd = root.unwrap_or(&system).to_string_lossy();
    let cwd = wide(cwd.strip_prefix(r"\\?\").unwrap_or(&cwd))?;
    let mut env = Vec::new();
    for name in [
        "APPDATA",
        "CODEY_SDK",
        "CODEY_WORKSPACE",
        "COMSPEC",
        "LANG",
        "LOCALAPPDATA",
        "NODE_OPTIONS",
        "NUMBER_OF_PROCESSORS",
        "OS",
        "PATH",
        "PATHEXT",
        "PROCESSOR_ARCHITECTURE",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "PSModulePath",
        "SystemDrive",
        "SystemRoot",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "WINDIR",
    ] {
        // Node's realpath walk needs stat() access to every ancestor, including
        // the drive root. Keep module paths lexical instead of granting those ACLs.
        match name {
            // The desktop environment may contain user-writable module paths.
            // Only look up inbox modules inside the Windows PowerShell install.
            "PSModulePath" => env.extend(wide(format!(
                "PSModulePath={}",
                system.join(r"WindowsPowerShell\v1.0\Modules").display()
            ))?),
            "CODEY_SDK" => {
                if let Some(dir) = &access.sdk {
                    env.extend(wide(format!(
                        "{name}={}",
                        dir.to_string_lossy().trim_start_matches(r"\\?\")
                    ))?);
                }
            }
            "CODEY_WORKSPACE" => {
                if root.is_some() {
                    env.extend(wide(format!(
                        "{name}={}",
                        String::from_utf16_lossy(&cwd[..cwd.len() - 1])
                    ))?);
                }
            }
            "NODE_OPTIONS" => env.extend(wide(
                "NODE_OPTIONS=--preserve-symlinks --preserve-symlinks-main",
            )?),
            _ => {
                if let Ok(v) = std::env::var(name) {
                    env.extend(wide(format!("{name}={v}"))?);
                }
            }
        }
    }
    env.push(0);
    let sid = Sid::new().map_err(|e| io::Error::other(format!("AppContainer SID: {e}")))?;
    let profile = std::sync::Arc::new(sid);
    let mut caps = SECURITY_CAPABILITIES {
        AppContainerSid: profile.0,
        ..Default::default()
    };
    // Backing storage must remain live through CreateProcessW. Internet client
    // only, never private-network, loopback exemption or inbound server.
    let mut bytes = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
    let mut entry = SID_AND_ATTRIBUTES::default();
    if access.network {
        let mut len = SECURITY_MAX_SID_SIZE;
        entry.Sid = bytes.as_mut_ptr().cast();
        unsafe {
            check(CreateWellKnownSid(
                WinCapabilityInternetClientSid,
                null_mut(),
                entry.Sid,
                &mut len,
            ))?;
        }
        entry.Attributes = 4; // SE_GROUP_ENABLED
        caps.Capabilities = &mut entry;
        caps.CapabilityCount = 1;
    }
    let mut grants = Vec::new();
    if let Some(root) = root {
        grants.push(
            Grant::new(root, profile.clone(), true)
                .map_err(|e| io::Error::other(format!("Workspace ACL: {e}")))?,
        );
    }
    if let Some(sdk) = &access.sdk {
        match Grant::new(sdk, profile.clone(), false) {
            Ok(grant) => grants.push(grant),
            // Many system-installed SDKs already allow package reads but are
            // owned by an administrator. Leave their existing ACLs intact.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
            Err(e) => return Err(io::Error::other(format!("SDK read permission: {e}"))),
        }
    }
    let (input, write) = io::pipe()?;
    let (read, output) = io::pipe()?;
    let (errors, error) = io::pipe()?;
    let handles = [
        input.as_raw_handle(),
        output.as_raw_handle(),
        error.as_raw_handle(),
    ];
    // Only the child's ends of the three pipes may cross this boundary.
    unsafe {
        for handle in handles {
            check(SetHandleInformation(
                handle,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
        }
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            size_of_val(&info) as u32,
        ))?;
        let mut attrs = Attributes::new()?;
        attrs.add(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attrs.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &raw)?;
        attrs.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [
            si.StartupInfo.hStdInput,
            si.StartupInfo.hStdOutput,
            si.StartupInfo.hStdError,
        ] = handles;
        si.lpAttributeList = attrs.0.as_mut_ptr().cast();
        let mut pi = PROCESS_INFORMATION::default();
        check(CreateProcessW(
            application.as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        ))
        .map_err(|e| io::Error::other(format!("AppContainer CreateProcessW: {e}")))?;
        CloseHandle(pi.hThread);
        let process = OwnedHandle::from_raw_handle(pi.hProcess);
        Ok(Child {
            process,
            job,
            _grants: grants,
            _profile: profile,
            stdin: interactive.then(|| pipe_file(write)),
            stdout: Some(pipe_file(read)),
            stderr: Some(pipe_file(errors)),
        })
    }
}

#[cfg(test)]
#[tokio::test]
async fn internet_capability_only_on_selected_child() {
    for network in [false, true, false] {
        let mut child = spawn_with_access(
            "powershell.exe",
            &["-NoProfile", "-Command", "Start-Sleep -Seconds 15"],
            None,
            false,
            &super::Access { network, sdk: None },
        )
        .unwrap();
        unsafe {
            let mut token = null_mut();
            check(OpenProcessToken(
                child.process.as_raw_handle(),
                TOKEN_QUERY,
                &mut token,
            ))
            .unwrap();
            let token = OwnedHandle::from_raw_handle(token);
            let mut size = 0;
            GetTokenInformation(
                token.as_raw_handle(),
                TokenCapabilities,
                null_mut(),
                0,
                &mut size,
            );
            assert!(size > 0);
            let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>()).max(4)];
            let groups = buffer.as_mut_ptr().cast::<TOKEN_GROUPS>();
            check(GetTokenInformation(
                token.as_raw_handle(),
                TokenCapabilities,
                groups.cast(),
                size,
                &mut size,
            ))
            .unwrap();
            let entries = std::slice::from_raw_parts(
                (*groups).Groups.as_ptr(),
                (*groups).GroupCount as usize,
            );
            let internet = entries.iter().any(|g| {
                IsWellKnownSid(g.Sid, WinCapabilityInternetClientSid) != 0 && g.Attributes & 4 != 0
            });
            assert_eq!(network, internet);
        }
        child.kill().await.unwrap();
    }
}
