//! windows --- an AppContainer profile inside a Job Object.
//!
//! Windows has no Seatbelt and no Landlock, but it has two primitives that
//! together make a sandbox: an AppContainer profile gives the process a unique
//! low-privilege SID that touches nothing it was not granted, and a Job Object
//! with kill-on-close takes the whole process tree down when the handle closes.
//! The approach follows Microsoft's MIT-licensed MXC `job_object.rs`; the FFI
//! ours, against `windows-sys`.

use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, NO_INHERITANCE,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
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

    /// Kill the process and every descendant the Job Object holds.
    ///
    /// `TerminateProcess` stops one process and leaves its children running.
    /// The whole tree lives in the job, so ending the job is what makes a
    /// timeout or a cancelled row actually stop the work.
    pub fn kill(&mut self) -> io::Result<()> {
        unsafe {
            if TerminateJobObject(self.job, 1) == 0 && TerminateProcess(self.process, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// The exit code, once the process has exited.
    ///
    /// `GetExitCodeProcess` reserves 259 for "still running", which is also a
    /// perfectly good exit code; asking the wait first tells the two apart.
    pub fn exit_code(&self) -> io::Result<Option<u32>> {
        unsafe {
            let rc = WaitForSingleObject(self.process, 0);
            if rc == WAIT_TIMEOUT {
                return Ok(None);
            }
            if rc != WAIT_OBJECT_0 {
                return Err(io::Error::other(format!("WaitForSingleObject: {rc}")));
            }
            let mut code: u32 = 0;
            if GetExitCodeProcess(self.process, &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(code))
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

/// A cache key for a Windows path: case-folded, with `/` folded to `\` and
/// trailing separators dropped, so two spellings of one directory share one
/// AppContainer profile and one ACL entry.
fn path_key(path: &str) -> String {
    let mut stripped = path.trim_start_matches("./").to_string();
    if let Some(rest) = stripped.strip_prefix(r"\\?\UNC\") {
        stripped = format!(r"\\{rest}");
    } else if let Some(rest) = stripped.strip_prefix(r"\\?\") {
        stripped = rest.to_string();
    }
    let mut key = stripped.replace('/', "\\").to_lowercase();
    while key.len() > 3 && key.ends_with('\\') {
        key.pop();
    }
    key
}

/// A Job Object handle closed on every early return, and handed to the child
/// only once the spawn has fully succeeded.
struct Job(HANDLE);

impl Job {
    /// Hand the handle to the caller that will own it.
    fn into_raw(self) -> HANDLE {
        let this = std::mem::ManuallyDrop::new(self);
        this.0
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The attribute list `CreateProcessW` reads, deleted when it is done.
///
/// `InitializeProcThreadAttributeList` allocates internal state that only
/// `DeleteProcThreadAttributeList` frees; dropping the buffer alone leaks it
/// on every spawn.
struct AttrList {
    buf: Vec<u8>,
}

impl AttrList {
    fn new() -> io::Result<Self> {
        unsafe {
            let mut size: usize = 0;
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
            if size == 0 {
                return Err(last_error());
            }
            let mut buf = vec![0u8; size];
            if InitializeProcThreadAttributeList(buf.as_mut_ptr() as *mut _, 1, 0, &mut size) == 0 {
                return Err(last_error());
            }
            Ok(Self { buf })
        }
    }

    fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.buf.as_mut_ptr() as *mut _
    }
}

impl Drop for AttrList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.buf.as_mut_ptr() as *mut _) };
    }
}

/// The directory entries granted once per program directory, so a launch does
/// not re-walk every toolchain `bin` on PATH.
fn dir_children(dir: &str) -> Vec<String> {
    static CHILDREN: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    let cache = CHILDREN.get_or_init(|| Mutex::new(HashMap::new()));
    let key = path_key(dir);
    if let Some(found) = cache.lock().unwrap().get(&key) {
        return found.clone();
    }
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            out.push(entry.path().to_string_lossy().into_owned());
        }
    }
    cache.lock().unwrap().insert(key, out.clone());
    out
}

/// The environment a confined child inherits, carrying the mark that it is
/// already inside a boundary (ADR 128). Windows wants the block sorted by name
/// ignoring case and terminated by an extra NUL, and UTF-16 needs the
/// `CREATE_UNICODE_ENVIRONMENT` flag on the spawn.
fn environment_block(extra: &[(&str, &str)]) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    let mut vars: Vec<(Vec<u16>, Vec<u16>)> = std::env::vars_os()
        .filter(|(name, _)| {
            !name
                .to_string_lossy()
                .eq_ignore_ascii_case(crate::CONFINED_ENV)
        })
        .map(|(name, value)| {
            (
                name.encode_wide().collect::<Vec<u16>>(),
                value.encode_wide().collect::<Vec<u16>>(),
            )
        })
        .collect();
    for (key, value) in extra {
        vars.retain(|(name, _)| !String::from_utf16_lossy(name).eq_ignore_ascii_case(key));
        vars.push((key.encode_utf16().collect(), value.encode_utf16().collect()));
    }
    // The mark is a variable like any other, so it has to be sorted with the
    // rest: Windows documents the whole block as sorted by name ignoring case,
    // and appending it after the sort breaks that promise. It is pushed last
    // so a caller cannot replace it through the extra list.
    vars.push((
        crate::CONFINED_ENV.encode_utf16().collect(),
        "1".encode_utf16().collect(),
    ));
    let fold = |c: u16| {
        if (u16::from(b'a')..=u16::from(b'z')).contains(&c) {
            c - 32
        } else {
            c
        }
    };
    vars.sort_by(|a, b| {
        a.0.iter()
            .map(|&c| fold(c))
            .cmp(b.0.iter().map(|&c| fold(c)))
    });
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name);
        block.push(u16::from(b'='));
        block.extend(value);
        block.push(0);
    }
    block.push(0);
    block
}

/// Spawn `program` confined to an AppContainer profile and a Job Object.

pub fn spawn_confined(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&std::path::Path>,
    env: &[(&str, &str)],
    sink: super::Sink<'_>,
) -> io::Result<WinChild> {
    let capture = match sink {
        super::Sink::File(path) => Some(std::fs::File::create(path)?),
        super::Sink::Append(path) => Some(std::fs::OpenOptions::new().append(true).open(path)?),
        _ => None,
    };
    // The child is never handed the parent's terminal. Every child gets a
    // NUL stdin; without a capture file its stdout and stderr go to NUL too,
    // so a program that ignores its redirect cannot draw over the frame.
    let input = std::fs::OpenOptions::new().read(true).open("NUL")?;
    let nowhere = match &capture {
        Some(_) => None,
        None => Some(std::fs::OpenOptions::new().write(true).open("NUL")?),
    };
    unsafe {
        let raw_job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw_job.is_null() {
            return Err(last_error());
        }
        let job = Job(raw_job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return Err(last_error());
        }

        // A `Full` policy confines nothing, but the Job Object stays: it is
        // what makes a timeout stop the whole tree, and without it a shell's
        // children outlive the kill. No AppContainer, no grants.
        let confined = policy != Policy::Full;
        let mut made = CapabilitySids(Vec::new());
        let mut attributes: Vec<SID_AND_ATTRIBUTES> = Vec::new();
        // Lives until the spawn returns, because the attribute list holds a
        // pointer to it while `CreateProcessW` reads it.
        #[allow(unused_assignments)]
        let mut caps: Option<SECURITY_CAPABILITIES> = None;
        let mut attr_list = if confined {
            let sid = sid_for(root)?;

            // Reads are not open on Windows the way they are on macOS and
            // Linux: an AppContainer touches nothing it was not granted. A
            // drive root is deliberately not granted -- writing a descriptor
            // there walks the whole volume (ADR 47), and the system's own
            // trees are already readable through ALL APPLICATION PACKAGES. What
            // is granted instead is the workspace, the scratch and cache roots,
            // the directory the named program stands in, and the directories
            // above it so a runtime can resolve its own root.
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
                for child in dir_children(&dir) {
                    let _ = granted_path(sid, &child, false, false);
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
            // A policy that grants no write in the tree still reads it: the
            // policy says where a command may write, never where it may read.
            // An AppContainer reaches nothing it was not granted, so without
            // this an ordinary read-only row cannot open its own workspace --
            // the read parity ADR 18 promises for the other two platforms.
            if policy != Policy::WorkspaceWrite {
                let _ = granted_path(sid, root, false, true);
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

            for name in capabilities(network) {
                let name = wide(name);
                let mut capability: PSID = std::ptr::null_mut();
                if ConvertStringSidToSidW(name.as_ptr(), &mut capability) == 0
                    || capability.is_null()
                {
                    return Err(last_error());
                }
                made.0.push(capability);
                attributes.push(SID_AND_ATTRIBUTES {
                    Sid: capability,
                    Attributes: SE_GROUP_ENABLED,
                });
            }

            caps = Some(SECURITY_CAPABILITIES {
                AppContainerSid: sid,
                Capabilities: if attributes.is_empty() {
                    std::ptr::null_mut()
                } else {
                    attributes.as_mut_ptr()
                },
                CapabilityCount: attributes.len() as u32,
                Reserved: 0,
            });

            let mut attr_list = AttrList::new()?;
            let held = caps.as_mut().expect("capabilities just set");
            if UpdateProcThreadAttribute(
                attr_list.as_mut_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                held as *mut _ as *const _,
                std::mem::size_of::<SECURITY_CAPABILITIES>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            ) == 0
            {
                return Err(last_error());
            }
            Some(attr_list)
        } else {
            None
        };

        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = if attr_list.is_some() {
            std::mem::size_of::<STARTUPINFOEXW>() as u32
        } else {
            std::mem::size_of::<windows_sys::Win32::System::Threading::STARTUPINFOW>() as u32
        };
        if let Some(list) = attr_list.as_mut() {
            si.lpAttributeList = list.as_mut_ptr();
        }
        use std::os::windows::io::AsRawHandle;
        let input_handle = input.as_raw_handle() as HANDLE;
        let output_handle = match &capture {
            Some(file) => file.as_raw_handle() as HANDLE,
            None => nowhere.as_ref().expect("NUL sink").as_raw_handle() as HANDLE,
        };
        for handle in [input_handle, output_handle] {
            if SetHandleInformation(handle, HANDLE_FLAG_INHERIT as u32, HANDLE_FLAG_INHERIT) == 0 {
                return Err(last_error());
            }
        }
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = input_handle;
        si.StartupInfo.hStdOutput = output_handle;
        si.StartupInfo.hStdError = output_handle;
        let inherit = 1;

        let mut command_line = wide(&build_command_line(program, args));
        let cwd = wide(root);
        let environment = environment_block(env);
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            std::ptr::null(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            inherit,
            // Suspended, because a process that starts running before its Job
            // Object holds it can fork a child that the job never sees, and a
            // timeout then kills the shell while its work lives on. Create,
            // attach, resume.
            (if confined {
                EXTENDED_STARTUPINFO_PRESENT
            } else {
                0
            }) | CREATE_NO_WINDOW
                | CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr() as *const core::ffi::c_void,
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        );
        if ok == 0 {
            return Err(last_error());
        }
        if AssignProcessToJobObject(job.0, pi.hProcess) == 0 {
            let said = last_error();
            // The child never ran; do not leave it behind when its job could
            // not take it.
            TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            return Err(said);
        }
        if ResumeThread(pi.hThread) == u32::MAX {
            let said = last_error();
            TerminateJobObject(job.0, 1);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            return Err(said);
        }
        CloseHandle(pi.hThread);
        Ok(WinChild {
            process: pi.hProcess,
            job: job.into_raw(),
            pid: pi.dwProcessId,
        })
    }
}

/// What has already been granted, so the ACL is written once per path.
fn granted() -> &'static Mutex<std::collections::HashSet<String>> {
    static GRANTED: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    GRANTED.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

/// The AppContainer SID for `root`, made or derived once per process.
///
/// Creating a profile writes to the registry and every ACL write is a system
/// call: doing either on every command made a Windows run of the suite take
/// minutes longer than the work it measured.
fn sid_for(root: &str) -> io::Result<*mut core::ffi::c_void> {
    static SIDS: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    let cache = SIDS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = path_key(root);
    if let Some(found) = cache.lock().unwrap().get(&key) {
        return Ok(*found as *mut core::ffi::c_void);
    }
    unsafe {
        let name = wide(&profile_name(&key));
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
        cache.lock().unwrap().insert(key, sid as usize);
        Ok(sid)
    }
}

/// Let the confined child write the two files its own report needs.
///
/// On macOS and Linux the parent opens the capture and hands the child the
/// handle, so a read-only workspace still produces a report. An AppContainer
/// child inherits no handle and redirects for itself: under a policy that
/// grants no write, the redirect is itself refused and every command comes
/// back as a bare exit code with no words at all. The op's script and its
/// capture are ours and not the human's tree, so they are writable under
/// every policy, for the same reason the null device is.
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
    let key = format!("{sid:p}:{write}:{inherit}:{}", path_key(path));
    static WRITING: Mutex<()> = Mutex::new(());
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
            if EqualSid(held, sid) != 0 && (*ace).Mask & wanted == wanted && travels == inherit {
                found = true;
                break;
            }
        }
        LocalFree(sd);
        found
    }
}

/// A stable profile name derived from the workspace root.
fn profile_name(root: &str) -> String {
    let hash = path_key(root)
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

/// Grant the AppContainer SID access to one path: read for the directories a
/// program runs from and the files beside it, write for the workspace and the
/// scratch roots. `inherit` makes the ACE travel to children; without it the
/// object alone is granted, which keeps a directory grant from walking the
/// tree it holds.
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
        // Both calls below allocate with the process heap and hand the caller
        // the only pointer to the block: `GetNamedSecurityInfoW` owns `sd` and
        // `SetEntriesInAclW` owns `new_dacl`. A grant runs once per path per
        // session, but a long-lived window that walks a PATH of dozens of
        // directories would still leak one block per directory.
        let mut access: EXPLICIT_ACCESS_W = std::mem::zeroed();
        access.grfAccessPermissions = if write { 0x001F_01FF } else { 0x0012_0089 };
        access.grfAccessMode = GRANT_ACCESS;
        // `inherit` decides whether this ACE reaches children. The DACL itself
        // is never protected: marking it protected would strip every inherited
        // ACE the object already had, and the ACE flag is what governs
        // propagation. A non-inheriting ACE on a directory therefore grants
        // that directory alone, which is what traversal and file-by-file
        // program grants need.
        access.grfInheritance = if inherit {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            NO_INHERITANCE
        };
        access.Trustee = trustee;
        let mut new_dacl = std::ptr::null_mut();
        let rc = SetEntriesInAclW(1, &access, dacl, &mut new_dacl);
        if rc != 0 {
            LocalFree(sd);
            return Err(io::Error::other(format!("SetEntriesInAcl: {rc}")));
        }
        let rc = SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl,
            std::ptr::null_mut(),
        );
        // The write is done with both blocks: give them back on every path.
        LocalFree(new_dacl as HLOCAL);
        LocalFree(sd);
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
    static CACHE: OnceLock<Mutex<HashMap<(String, String), Vec<String>>>> = OnceLock::new();
    let path = std::env::var("PATH").unwrap_or_default();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (program.to_lowercase(), path);
    if let Some(found) = cache.lock().unwrap().get(&key) {
        return found.clone();
    }
    let out = program_dir_uncached(program);
    cache.lock().unwrap().insert(key, out.clone());
    out
}

fn program_dir_uncached(program: &str) -> Vec<String> {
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
            // Git for Windows keeps bash.exe in `bin` but its runtime and
            // helper programs in `usr\bin` and `mingw64\bin`, with profile
            // files under `etc`. An AppContainer child cannot read siblings
            // of the program's own directory unless they are named here.
            let under_bin = parent
                .file_name()
                .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("bin"));
            if under_bin && let Some(root) = parent.parent() {
                for extra in [
                    root.join("usr").join("bin"),
                    root.join("mingw64").join("bin"),
                    root.join("etc"),
                ] {
                    push(extra.to_string_lossy().into_owned());
                }
            }
        }
        return out;
    }
    let extensions = ["exe", "cmd", "bat", ""];
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(';') {
            let dir = dir.trim().trim_matches('"');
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_two_spellings_of_one_root_when_they_are_keyed_then_they_are_one_profile() {
        assert_eq!(path_key("C:\\Work\\Tree\\"), path_key("c:/work/tree"));
        assert_eq!(path_key(r"\\?\C:\Work\Tree\"), path_key("c:/work/tree"));
        assert_eq!(
            path_key(r"\\?\UNC\server\share\tree\"),
            path_key(r"\\SERVER\Share\tree")
        );
        assert_eq!(
            profile_name("C:\\Work\\Tree\\"),
            profile_name("c:/work/tree")
        );
        assert_ne!(path_key("C:\\Work\\Tree"), path_key("C:\\Work\\Other"));
    }

    #[test]
    fn given_a_confined_environment_when_it_is_built_then_the_block_is_sorted() {
        let block = environment_block(&[]);
        assert!(block.ends_with(&[0u16, 0u16]));
        let body = &block[..block.len() - 2];
        let mut names: Vec<Vec<u16>> = Vec::new();
        let mut mark = 0;
        for entry in body.split(|&c| c == 0).filter(|e| !e.is_empty()) {
            let eq = entry.iter().position(|&c| c == u16::from(b'=')).unwrap();
            let name = &entry[..eq];
            if String::from_utf16_lossy(name).eq_ignore_ascii_case(crate::CONFINED_ENV) {
                assert_eq!(String::from_utf16_lossy(&entry[eq + 1..]), "1");
                mark += 1;
            }
            names.push(name.to_vec());
        }
        assert_eq!(mark, 1);
        let fold = |c: u16| {
            if (u16::from(b'a')..=u16::from(b'z')).contains(&c) {
                c - 32
            } else {
                c
            }
        };
        assert!(names.windows(2).all(|pair| {
            pair[0]
                .iter()
                .map(|&c| fold(c))
                .cmp(pair[1].iter().map(|&c| fold(c)))
                != std::cmp::Ordering::Greater
        }));
    }

    #[test]
    fn given_a_program_and_arguments_when_the_command_line_is_built_then_blanks_are_quoted() {
        assert_eq!(
            build_command_line("git", &["commit".into(), "-m".into(), "a b".into()]),
            "git commit -m \"a b\""
        );
    }
}
