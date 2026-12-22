//! windows --- an AppContainer profile inside a Job Object.
//!
//! Windows has no Seatbelt and no Landlock, but it has two primitives that
//! together make a sandbox: an AppContainer profile gives the process a unique
//! low-privilege SID that touches nothing it was not granted, and a Job Object
//! with kill-on-close takes the whole process tree down when the handle closes.
//! The approach follows Microsoft's MIT-licensed MXC `job_object.rs`; the FFI
//! ours, against `windows-sys`.

use std::io;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_CAPABILITIES,
    SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Network, Policy};

/// The capability that lets an AppContainer reach past this machine.
///
/// An AppContainer's default is no network at all, the loopback included,
/// which is why ADR 55's promise was never true here (ADR 87). Opening the
/// network is naming this one capability and nothing else: a container that
/// carries it may connect anywhere this machine can, and its writes are still
/// the ones the grants on disk allow.
const INTERNET_CLIENT: &str = "S-1-15-3-1";

/// `SE_GROUP_ENABLED`, which `windows-sys` keeps in a feature this crate does
/// not ask for; the value is the one the header names.
const SE_GROUP_ENABLED: u32 = 0x0000_0004;

/// The capabilities a launch confined to `network` carries.
///
/// This is the decision this platform makes about the network, in words a
/// story can read: an empty list is the AppContainer's own default, and the
/// one name that opens the network comes from the flag alone.
pub fn capabilities(network: Network) -> &'static [&'static str] {
    match network {
        Network::Loopback => &[],
        Network::Any => &[INTERNET_CLIENT],
    }
}

/// Capability SIDs made for one launch, freed when it is done with them.
///
/// `ConvertStringSidToSidW` allocates, and every way out of a spawn -- the
/// refusals included -- has to give it back. The profile's own SID is cached
/// for the process and is not one of these.
struct CapabilitySids(Vec<PSID>);

impl Drop for CapabilitySids {
    fn drop(&mut self) {
        for sid in self.0.drain(..) {
            unsafe { LocalFree(sid as HLOCAL) };
        }
    }
}

/// A confined process: its handle and the Job Object that owns its tree.
pub struct WinChild {
    process: HANDLE,
    job: HANDLE,
    pid: u32,
}

unsafe impl Send for WinChild {}

impl WinChild {
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Wait for the process to exit.
    pub fn wait(&mut self) -> io::Result<()> {
        unsafe {
            let rc = WaitForSingleObject(self.process, INFINITE);
            if rc != WAIT_OBJECT_0 {
                return Err(io::Error::other(format!("WaitForSingleObject: {rc}")));
            }
        }
        Ok(())
    }

    /// Kill the process; the Job Object takes its children with it.
    pub fn kill(&mut self) -> io::Result<()> {
        unsafe {
            if TerminateProcess(self.process, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// The exit code, once the process has exited.
    pub fn exit_code(&self) -> io::Result<Option<u32>> {
        unsafe {
            let mut code: u32 = 0;
            if GetExitCodeProcess(self.process, &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            if code == 259 {
                Ok(None)
            } else {
                Ok(Some(code))
            }
        }
    }
}

impl Drop for WinChild {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.job);
            CloseHandle(self.process);
        }
    }
}

/// A wide, null-terminated string for the Win32 W APIs.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

/// Spawn `program` confined to an AppContainer profile and a Job Object.

pub fn spawn_confined(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&std::path::Path>,
    sink: super::Sink<'_>,
) -> io::Result<WinChild> {
    let capture = match sink {
        super::Sink::File(path) => Some(std::fs::File::create(path)?),
        _ => None,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(last_error());
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            CloseHandle(job);
            return Err(last_error());
        }

        let sid = match sid_for(root) {
            Ok(sid) => sid,
            Err(e) => {
                CloseHandle(job);
                return Err(e);
            }
        };

        for drive in read_roots(root) {
            if std::path::Path::new(&drive).parent().is_some() {
                let _ = granted_path(sid, &drive, false, false);
            }
        }
        for dir in program_dir(program) {
            let mut parent = std::path::Path::new(&dir).parent();
            while let Some(step) = parent {
                if step.as_os_str().is_empty() {
                    break;
                }
                let _ = granted_path(sid, &step.to_string_lossy(), false, false);
                parent = step.parent();
            }
            let _ = granted_path(sid, &dir, false, false);
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let _ = granted_path(sid, &entry.path().to_string_lossy(), false, false);
                }
            }
        }
        for null in ["\\\\.\\NUL", "NUL"] {
            let _ = granted_path(sid, null, true, false);
        }
        if policy == Policy::ScratchOnly {
            if let Some(dir) = scratch {
                let _ = granted_path(sid, &dir.to_string_lossy(), true, true);
            }
        }
        if policy == Policy::WorkspaceWrite {
            let _ = granted_path(sid, root, true, true);
            for dir in crate::repository_dirs(std::path::Path::new(root)) {
                let _ = granted_path(sid, &dir.to_string_lossy(), true, true);
            }
            for dir in crate::scratch_dirs() {
                let _ = granted_path(sid, &dir.to_string_lossy(), true, true);
            }
            for dir in crate::cache_dirs() {
                let _ = granted_path(sid, &dir.to_string_lossy(), true, true);
            }
        }

        let mut made = CapabilitySids(Vec::new());
        let mut attributes: Vec<SID_AND_ATTRIBUTES> = Vec::new();
        for name in capabilities(network) {
            let name = wide(name);
            let mut capability: PSID = std::ptr::null_mut();
            if ConvertStringSidToSidW(name.as_ptr(), &mut capability) == 0 || capability.is_null() {
                CloseHandle(job);
                return Err(last_error());
            }
            made.0.push(capability);
            attributes.push(SID_AND_ATTRIBUTES {
                Sid: capability,
                Attributes: SE_GROUP_ENABLED,
            });
        }

        let mut caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid,
            Capabilities: if attributes.is_empty() {
                std::ptr::null_mut()
            } else {
                attributes.as_mut_ptr()
            },
            CapabilityCount: attributes.len() as u32,
            Reserved: 0,
        };

        let mut size: usize = 0;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
        let mut buf = vec![0u8; size];
        let attr_list = buf.as_mut_ptr() as *mut _;
        if InitializeProcThreadAttributeList(attr_list, 1, 0, &mut size) == 0 {
            CloseHandle(job);
            return Err(last_error());
        }
        if UpdateProcThreadAttribute(
            attr_list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            &mut caps as *mut _ as *const _,
            std::mem::size_of::<SECURITY_CAPABILITIES>(),
            std::ptr::null_mut(),
            std::ptr::null(),
        ) == 0
        {
            CloseHandle(job);
            return Err(last_error());
        }

        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = attr_list;
        let mut inherit = 0;
        if let Some(file) = &capture {
            use std::os::windows::io::AsRawHandle;
            let handle = file.as_raw_handle() as HANDLE;
            let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT as u32, HANDLE_FLAG_INHERIT);
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si.StartupInfo.hStdOutput = handle;
            si.StartupInfo.hStdError = handle;
            inherit = 1;
        }

        let mut command_line = wide(&build_command_line(program, args));
        let cwd = wide(root);
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            std::ptr::null(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            inherit,
            EXTENDED_STARTUPINFO_PRESENT,
            std::ptr::null(),
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        );
        if ok == 0 {
            CloseHandle(job);
            return Err(last_error());
        }
        if AssignProcessToJobObject(job, pi.hProcess) == 0 {
            let said = last_error();
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            CloseHandle(job);
            return Err(said);
        }
        CloseHandle(pi.hThread);
        Ok(WinChild {
            process: pi.hProcess,
            job,
            pid: pi.dwProcessId,
        })
    }
}

/// A stable profile name derived from the workspace root.
/// Let the confined child write the two files its own report needs.
///
/// On macOS and Linux the parent opens the capture and hands the child the
/// handle, so a read-only workspace still produces a report. An AppContainer
/// child inherits no handle and redirects for itself: under a policy that
/// grants no write, the redirect is itself refused and every command comes
/// back as a bare exit code with no words at all. The op's script and its
/// capture are ours and not the human's tree, so they are writable under
/// every policy, for the same reason the null device is.
/// What has already been granted, so the ACL is written once per path.
fn granted() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static GRANTED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    GRANTED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// The AppContainer SID for `root`, made or derived once per process.
///
/// Creating a profile writes to the registry and every ACL write is a system
/// call: doing either on every command made a Windows run of the suite take
/// minutes longer than the work it measured.
fn sid_for(root: &str) -> io::Result<*mut core::ffi::c_void> {
    static SIDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
        std::sync::OnceLock::new();
    let cache = SIDS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(found) = cache.lock().unwrap().get(root) {
        return Ok(*found as *mut core::ffi::c_void);
    }
    unsafe {
        let name = wide(&profile_name(root));
        let mut sid = std::ptr::null_mut();
        let hr = CreateAppContainerProfile(
            name.as_ptr(),
            name.as_ptr(),
            name.as_ptr(),
            std::ptr::null(),
            0,
            &mut sid,
        );
        if hr < 0 || sid.is_null() {
            let hr = DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid);
            if hr < 0 || sid.is_null() {
                return Err(io::Error::other(format!(
                    "AppContainer sid failed: {hr:#x}"
                )));
            }
        }
        cache.lock().unwrap().insert(root.to_string(), sid as usize);
        Ok(sid)
    }
}

pub fn permit_report(root: &str, paths: &[&std::path::Path]) -> io::Result<()> {
    let sid = sid_for(root)?;
    let _ = granted_path(sid, root, false, false);
    for path in paths {
        let _ = granted_path(sid, &path.to_string_lossy(), false, false);
        let _ = granted_path(sid, &path.to_string_lossy(), true, false);
    }
    Ok(())
}

/// Grant once per path: a second identical ACL write changes nothing and
/// costs a system call per command.
fn granted_path(
    sid: *mut core::ffi::c_void,
    path: &str,
    write: bool,
    inherit: bool,
) -> io::Result<()> {
    let key = format!("{sid:p}:{write}:{inherit}:{path}");
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = WRITING.lock().unwrap();
    if granted().lock().unwrap().contains(&key) {
        return Ok(());
    }
    let written = grant_path(sid, path, write, inherit);
    if written.is_ok() {
        granted().lock().unwrap().insert(key);
    }
    written
}

/// Whether the object's own DACL already holds the ACE `grant_path` would
/// write: the same trustee, every wanted bit, and travels down when it has to.
fn already_granted(sid: *mut core::ffi::c_void, path: &str, write: bool, inherit: bool) -> bool {
    const ALLOWED: u8 = 0;
    let wanted: u32 = if write { 0x001F_01FF } else { 0x0012_0089 };
    unsafe {
        let path = wide(path);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let rc = GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        if rc != 0 || dacl.is_null() {
            return false;
        }
        let mut found = false;
        for index in 0..(*dacl).AceCount {
            let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
            if windows_sys::Win32::Security::GetAce(dacl, index as u32, &mut ace) == 0 {
                continue;
            }
            let ace = ace as *mut ACCESS_ALLOWED_ACE;
            if (*ace).Header.AceType != ALLOWED {
                continue;
            }
            let travels = (*ace).Header.AceFlags as u32 & SUB_CONTAINERS_AND_OBJECTS_INHERIT != 0;
            let held = std::ptr::addr_of_mut!((*ace).SidStart).cast::<core::ffi::c_void>();
            if EqualSid(held, sid) != 0 && (*ace).Mask & wanted == wanted && (!inherit || travels) {
                found = true;
                break;
            }
        }
        LocalFree(sd);
        found
    }
}

fn profile_name(root: &str) -> String {
    let hash = root
        .bytes()
        .fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
    format!("pearl.sandbox.{hash:016x}")
}

/// Build a command line for CreateProcessW (argv[0] plus arguments).
fn build_command_line(program: &str, args: &[String]) -> String {
    let mut out = quote(program);
    for a in args {
        out.push(' ');
        out.push_str(&quote(a));
    }
    out
}

/// Quote one argument the way `CommandLineToArgvW` parses it: wrap in quotes
/// when it is empty or holds a blank, double the backslashes that sit before a
/// quote, and double trailing backslashes so they cannot escape the closer.
fn quote(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in s.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..=backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push('"');
            }
            _ => {
                backslashes = 0;
                out.push(c);
            }
        }
    }
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Grant the AppContainer SID change access to a path (best effort).
/// The drive roots a confined child may read: the workspace's own drive and
/// the system drive, which is where the toolchain lives.
fn read_roots(root: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |p: String| {
        if p.len() >= 2 && p.as_bytes()[1] == b':' {
            let drive = format!("{}\\", &p[..2]);
            if !out.contains(&drive) {
                out.push(drive);
            }
        }
    };
    push(root.to_string());
    if let Ok(sys) = std::env::var("SystemDrive") {
        push(sys);
    }
    out
}

/// The directories the programs a command may name stand in: every entry on
/// PATH, the three Git directories that hold an executable or the library
/// beside it, Node, and the Rust toolchain's own `bin` directories. Leaves,
/// not trees: an inheritable ACE is written to every object under the path it
/// is set on, and granting `Git` or `.rustup` whole cost minutes per launch.

fn grant_path(
    sid: *mut core::ffi::c_void,
    root: &str,
    write: bool,
    inherit: bool,
) -> io::Result<()> {
    if already_granted(sid, root, write, inherit) {
        return Ok(());
    }
    unsafe {
        let path = wide(root);
        let mut dacl = std::ptr::null_mut();
        let mut sd = std::ptr::null_mut();
        let rc = GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        if rc != 0 {
            return Err(io::Error::other(format!("GetNamedSecurityInfo: {rc}")));
        }
        let mut trustee: TRUSTEE_W = std::mem::zeroed();
        trustee.TrusteeForm = TRUSTEE_IS_SID;
        trustee.TrusteeType = TRUSTEE_IS_UNKNOWN;
        trustee.ptstrName = sid as *mut u16;
        let mut access: EXPLICIT_ACCESS_W = std::mem::zeroed();
        access.grfAccessPermissions = if write { 0x001F_01FF } else { 0x0012_0089 };
        access.grfAccessMode = GRANT_ACCESS;
        access.grfInheritance = SUB_CONTAINERS_AND_OBJECTS_INHERIT;
        access.Trustee = trustee;
        let mut new_dacl = std::ptr::null_mut();
        let rc = SetEntriesInAclW(1, &access, dacl, &mut new_dacl);
        if rc != 0 {
            return Err(io::Error::other(format!("SetEntriesInAcl: {rc}")));
        }
        let info = if inherit {
            DACL_SECURITY_INFORMATION
        } else {
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION
        };
        let rc = SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            info,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl,
            std::ptr::null_mut(),
        );
        if rc != 0 {
            return Err(io::Error::other(format!("SetNamedSecurityInfo: {rc}")));
        }
        Ok(())
    }
}

/// The directory the program a command names stands in: the loader opens a
/// program's own libraries from beside it, and MSYS computes its root from the
/// path it was loaded from.
///
/// The command names the program, so this is one directory rather than every
/// tree on PATH: granting a tree costs the objects it already holds, and the
/// only tree that matters is the one the program is in. A program Git ships
/// also reads its siblings -- `git.exe` in `cmd` loads `mingw64\\bin` and
/// `usr\\bin` beside it -- so those are named when they exist.
fn program_dir(program: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let system = std::env::var("SystemRoot")
        .unwrap_or_default()
        .to_lowercase();
    let mut push = |dir: String| {
        if dir.is_empty() || dir.to_lowercase().starts_with(&system) {
            return;
        }
        if std::path::Path::new(&dir).is_dir() && !out.contains(&dir) {
            out.push(dir);
        }
    };
    let named = std::path::Path::new(program);
    if named.components().count() > 1 {
        if let Some(parent) = named.parent() {
            push(parent.to_string_lossy().into_owned());
        }
        return out;
    }
    let extensions = ["exe", "cmd", "bat", ""];
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(';') {
            for extension in extensions {
                let candidate = if extension.is_empty() {
                    std::path::Path::new(dir).join(program)
                } else {
                    std::path::Path::new(dir).join(format!("{program}.{extension}"))
                };
                if candidate.is_file() {
                    let base = dir.trim().to_string();
                    let beside = std::path::Path::new(&base);
                    if let Some(parent) = beside.parent() {
                        push(parent.join("mingw64\\bin").to_string_lossy().into_owned());
                        push(parent.join("usr\\bin").to_string_lossy().into_owned());
                    }
                    push(base);
                    return out;
                }
            }
        }
    }
    out
}
