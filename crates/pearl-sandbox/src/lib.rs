//! sandbox --- confinement for the shell, native on every platform we ship.
//!
//! The boundary is a copy, not a cage: a policy confines what a command may
//! touch, but the command still runs as a process the user can see and kill.
//! macOS has Seatbelt (`sandbox-exec`); Linux has Landlock; Windows has an
//! AppContainer profile inside a Job Object. Each is the OS's own primitive,
//! not a container we reinvent.

use std::io;
use std::path::Path;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::net_access;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::capabilities;

/// A git call aimed at the directory pearl was given.
///
/// An inherited `GIT_DIR` or worktree override would name the repository of
/// whoever launched pearl rather than the tree pearl is working in. Every
/// call here passes its own `-C` or directory, so those overrides are dropped.
fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars() {
        if key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_") {
            command.env_remove(key);
        }
    }
    command
}

/// What a command is allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Read anything, write nothing.
    ReadOnly,
    /// Read anything, write only in this line's private scratch root. A
    /// line that needs the trunk asks for the write lane first.
    ScratchOnly,
    /// Read anything, write only under the workspace root.
    WorkspaceWrite,
    /// No confinement; the command runs as the user.
    Full,
}

/// Where a command may reach on the network.
///
/// `Policy` answers where a command may write; this answers where it may
/// connect. They are two axes on purpose: a launch that opens the network
/// still writes only inside the tree, and a policy that is about files says
/// nothing about a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    /// This machine only: what a project's own tests need to bind a port.
    /// Every launch nobody told otherwise.
    #[default]
    Loopback,
    /// Anywhere this machine can reach. Only a human's `--allow-network`
    /// chooses it, and only for the launch that carried the flag.
    Any,
}

/// Whether this platform confines a command natively.
pub fn native_available() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    ))
}

/// A spawned child, whether the OS gave us a `std` handle or our own.
pub enum ConfinedChild {
    Std(std::process::Child),
    #[cfg(target_os = "windows")]
    Win(windows::WinChild),
}

impl ConfinedChild {
    /// The process id.
    pub fn id(&self) -> u32 {
        match self {
            Self::Std(c) => c.id(),
            #[cfg(target_os = "windows")]
            Self::Win(c) => c.id(),
        }
    }

    /// Wait for the process to exit.
    pub fn wait(&mut self) -> io::Result<()> {
        match self {
            Self::Std(c) => c.wait().map(|_| ()),
            #[cfg(target_os = "windows")]
            Self::Win(c) => c.wait(),
        }
    }

    /// Kill the process and, where the OS supports it, its tree.
    pub fn kill(&mut self) -> io::Result<()> {
        match self {
            Self::Std(c) => c.kill(),
            #[cfg(target_os = "windows")]
            Self::Win(c) => c.kill(),
        }
    }

    /// The exit code if the program has ended, and `None` while it runs.
    ///
    /// Asking is what makes a wait interruptible: the only other way to know
    /// is to block until the program decides, which a program that never
    /// decides never does.
    pub fn poll_code(&mut self) -> io::Result<Option<Option<i32>>> {
        match self {
            Self::Std(c) => c.try_wait().map(|ended| ended.map(|s| s.code())),
            #[cfg(target_os = "windows")]
            Self::Win(c) => c.exit_code().map(|code| code.map(|c| Some(c as i32))),
        }
    }

    /// Wait for exit and return the exit code, where the OS reports one.
    pub fn wait_code(&mut self) -> io::Result<Option<i32>> {
        match self {
            Self::Std(c) => c.wait().map(|s| s.code()),
            #[cfg(target_os = "windows")]
            Self::Win(c) => {
                c.wait()?;
                c.exit_code().map(|code| code.map(|c| c as i32))
            }
        }
    }
}

/// Where a child's output goes.
///
/// A program that draws on the terminal owns every byte on it, because the
/// console's model of the screen is what it last drew there. Anything else
/// that writes to the terminal writes over that model, and the next frame
/// leaves it alone: half a line from a shell's complaint, a neighbour's
/// numbers, a border that will not come back until the screen is cleared. So a
/// child never gets the terminal. It writes to the capture the tool reads, or
/// nowhere.
#[derive(Debug, Clone, Copy)]
pub enum Sink<'a> {
    /// A file the caller reads afterwards. Opened before the shell parses, so
    /// a command the shell cannot read has its complaint land there too,
    /// instead of on the frame.
    File(&'a Path),
    /// Nothing: the caller wants the exit code and no words.
    None,
}

/// Give the child its stdio, and never the terminal.
fn stdio(cmd: &mut std::process::Command, sink: Sink<'_>) -> io::Result<()> {
    cmd.stdin(std::process::Stdio::null());
    match sink {
        Sink::None => {
            cmd.stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
        }
        Sink::File(path) => {
            let said = std::fs::File::create(path)?;
            let complained = said.try_clone()?;
            cmd.stdout(said).stderr(complained);
        }
    }
    Ok(())
}

/// Make the op's own two files writable under every policy.
///
/// A report the sandbox can refuse is no report: the human would read an exit
/// code and nothing else. Where the child inherits a handle this is already
/// true and there is nothing to do.
pub fn permit_report(root: &str, paths: &[&std::path::Path]) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    return windows::permit_report(root, paths);
    #[allow(unreachable_code)]
    {
        let _ = (root, paths);
        Ok(())
    }
}

/// The environment variable a confined child inherits, naming that it is
/// inside a boundary already.
///
/// Seatbelt, Landlock and an AppContainer token have no nesting: a second
/// boundary cannot be applied from inside the first, so a program that runs
/// another pearl command -- a test that spawns a shell, a hook that drives the
/// build -- dies with `sandbox_apply: Operation not permitted` before its own
/// code runs (ADR 128). The outer boundary is still the one in force, so the
/// inner call runs its command unconfined rather than refusing it: nothing is
/// granted that the outermost launch did not already grant.
pub const CONFINED_ENV: &str = "PEARL_CONFINED";

/// Whether this process is a confined child already: the innermost boundary is
/// the one that holds, and applying a second one is an error rather than a
/// tightening.
pub fn already_confined() -> bool {
    std::env::var_os(CONFINED_ENV).is_some_and(|v| !v.is_empty())
}

/// Spawn `program` under `policy`, confined to writes under `root` where the
/// policy allows them and to `network` for anything it opens. Returns the
/// running child the caller can wait on.
pub fn spawn(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    sink: Sink<'_>,
) -> io::Result<ConfinedChild> {
    spawn_with_scratch(program, args, policy, network, root, None, sink)
}

/// The same spawn, with a private scratch root for a line that has not been
/// handed the write lane. `scratch` is ignored by every other policy.
pub fn spawn_with_scratch(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&Path>,
    sink: Sink<'_>,
) -> io::Result<ConfinedChild> {
    // No confinement when the policy asks for none, and none when this
    // process is already inside one: a boundary cannot be applied twice, and
    // the outer one bounds the child regardless of what this call would add.
    if policy == Policy::Full || already_confined() {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).current_dir(root);
        cmd.env(CONFINED_ENV, "1");
        stdio(&mut cmd, sink)?;
        return cmd.spawn().map(ConfinedChild::Std);
    }
    #[cfg(target_os = "macos")]
    {
        // Seatbelt matches resolved paths (/var -> /private/var); the profile
        // must name the canonical root or the subpath will not match.
        let resolved = std::fs::canonicalize(root).unwrap_or_else(|_| root.into());
        let profile = seatbelt_profile_with_scratch(policy, network, &resolved, scratch);
        let mut cmd = std::process::Command::new("sandbox-exec");
        cmd.arg("-p")
            .arg(profile)
            .arg(program)
            .args(args)
            .current_dir(&resolved)
            .env(CONFINED_ENV, "1");
        stdio(&mut cmd, sink)?;
        return cmd.spawn().map(ConfinedChild::Std);
    }
    #[cfg(target_os = "windows")]
    {
        // CreateProcessW is called with bInheritHandles = 0 and no
        // STARTF_USESTDHANDLES, so an AppContainer child inherits no std
        // handle at all and cannot reach the glass. Its capture is the batch
        // file's own redirect, made inside the caller -- so the capture is
        // ours to make writable, whatever the policy says about the tree.
        if let Sink::File(path) = sink {
            let _ = std::fs::File::create(path);
            let _ = windows::permit_report(root, &[path]);
        }
        return windows::spawn_confined(program, args, policy, network, root, scratch, sink)
            .map(ConfinedChild::Win);
    }
    #[cfg(target_os = "linux")]
    {
        return linux::spawn_confined(program, args, policy, network, root, scratch, sink)
            .map(ConfinedChild::Std);
    }
    #[allow(unreachable_code)]
    {
        let _ = (policy, root);
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).current_dir(root);
        stdio(&mut cmd, sink)?;
        cmd.spawn().map(ConfinedChild::Std)
    }
}

/// The words the OS uses when it refuses a write on the sandbox's behalf.
/// A refusal is text on stderr and nothing else -- no exit code is reserved
/// for it -- so the recogniser reads the words the OS itself uses.
const REFUSALS: &[&str] = &[
    // Seatbelt on macOS, and the same errno through a POSIX shell on Linux.
    "Operation not permitted",
    // Landlock on Linux, and a read-only mount.
    "Permission denied",
    "Read-only file system",
    // AppContainer on Windows.
    "Access is denied",
];

/// The phrase that shows the OS refused a write, when `policy` could have
/// refused one. `Full` confines nothing, so a refusal there came from the
/// filesystem and is the command's own business.
///
/// Words alone are not evidence: a file that talks about refusals, read out
/// by a command, prints the same words. The caller passes only a command that
/// failed, and even then the words count only in the shape the shell prints
/// them in -- `sh: /etc/x: Operation not permitted`, or `sh: x.txt: ...` for a
/// relative name -- a program, a path, and the phrase closing the line. Prose
/// that mentions a refusal does not end a line that way, and a line with no
/// path in it is a sentence about refusals rather than one.
///
/// This is a reading of the command's output, not a syscall audit: Seatbelt
/// and Landlock do not hand back the rule that said no, and `(debug deny)`
/// prints nothing on current macOS. The notice says what was refused and what
/// the policy allows, which is true of the denial the line names.
pub fn refusal(policy: Policy, output: &str) -> Option<&'static str> {
    if policy == Policy::Full {
        return None;
    }
    output.lines().find_map(diagnostic)
}

/// The words for a program that died before it said anything.
///
/// Windows does not refuse a program with a sentence: the loader ends the
/// process with an NTSTATUS and the capture stays empty, so the human reads
/// `exit -1073741502` and nothing else. The codes below are the ones a
/// confined command meets, and each is named with what to do instead.
pub fn startup_refusal(code: i32) -> Option<&'static str> {
    match code as u32 {
        0xC000_0142 => Some(
            "the program never started: Windows refused to initialise it              (0xC0000142). Programs built against MSYS -- cat, grep, sed --              cannot start inside the sandbox; use the shell's own commands              (type, findstr, dir) or the read and search tools",
        ),
        0xC000_0135 => Some(
            "the program never started: a library it needs could not be read              (0xC0000135)",
        ),
        0xC000_0022 => Some(
            "the program never started: the machine refused it access              (0xC0000022)",
        ),
        _ => None,
    }
}

/// Whether a tool's own error carries a refusal.
///
/// The file tools fail inside this process, so their words come from our own
/// call and never from a file the task read: no shape is needed to tell them
/// from prose.
pub fn refused(policy: Policy, words: &str) -> Option<&'static str> {
    if policy == Policy::Full {
        return None;
    }
    REFUSALS.iter().copied().find(|said| words.contains(said))
}

/// The shell's report of one denial: a program's name, the path it was told
/// to write, and the OS's phrase at the end. `None` for any other line.
fn diagnostic(line: &str) -> Option<&'static str> {
    // `cmd` reports a denial as the phrase alone -- no program, no path -- so
    // on Windows a line that is nothing but the phrase is the report itself.
    // It is read only for a command that failed, which is what keeps a file
    // about the sandbox from being mistaken for one.
    #[cfg(windows)]
    if let Some(said) = REFUSALS
        .iter()
        .copied()
        .find(|said| line.trim().trim_end_matches('.') == said.trim_end_matches('.'))
    {
        return Some(said);
    }
    // A shell may close its sentence with a period or a quote; the phrase is
    // still the OS's, and the reader should not care which.
    let line = line.trim_end().trim_end_matches(['.', '\'', '"']);
    let said = REFUSALS
        .iter()
        .copied()
        .find(|said| line.ends_with(&format!(": {said}")))?;
    let head = line[..line.len() - said.len()]
        .trim_end()
        .strip_suffix(':')?;
    // The path is the last word the program named: every shell writes the
    // phrase after it, and what comes before can be a line number
    // (`sh: 1: cannot create inside.txt: Read-only file system`). A word is a
    // path when it carries a dot or a slash, which is what separates the
    // shell's report from a sentence about one.
    let path = head.split_whitespace().next_back()?;
    if !(path.contains('.') || path.contains('/')) {
        return None;
    }
    Some(said)
}

/// The program the machine refused to start, when the refusal was about
/// starting it rather than about what it would write.
///
/// Some doors no policy opens: a confined process is never handed a setuid
/// program -- `/bin/ps` on macOS is one, which is why a run cannot read the
/// process table -- never a second sandbox (`sandbox_apply` fails), and never
/// a terminal, because the helper that opens one is setuid too. All three
/// print the same `Operation not permitted` a refused write prints, so the
/// difference is read from the thing refused: an existing file the machine
/// would let anyone run is a program, and a name that is not there is a write
/// refused before it happened.
pub fn denied_program(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let line = line.trim_end().trim_end_matches(['.', '\'', '"']);
        let said = REFUSALS
            .iter()
            .copied()
            .find(|said| line.ends_with(&format!(": {said}")))?;
        let head = line[..line.len() - said.len()]
            .trim_end()
            .strip_suffix(':')?;
        let path = head.split_whitespace().next_back()?;
        let named = std::path::Path::new(path);
        if !named.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(named).ok()?.permissions().mode();
            if mode & 0o111 == 0 {
                return None;
            }
        }
        Some(path.to_string())
    })
}

/// The directories a confined child may always write to, besides the
/// workspace. An agent that cannot write a scratch file cannot use the shell
/// for more than one-liners: a script, a log, a compiler's intermediate all
/// need somewhere to go that is not the human's tree.
///
/// Both spellings are named on macOS, where `/tmp` and `/var` are symlinks into
/// `/private`: a rule matches the path the process actually names, so granting
/// only one spelling leaves the other denied.
pub fn scratch_dirs() -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let mut push = |p: std::path::PathBuf| {
        if let Ok(real) = std::fs::canonicalize(&p) {
            if !out.contains(&real) {
                out.push(real);
            }
        }
        if p.is_dir() && !out.contains(&p) {
            out.push(p);
        }
    };
    push(std::env::temp_dir());
    #[cfg(unix)]
    {
        push(std::path::PathBuf::from("/tmp"));
        // Not all of /var/folders: TMPDIR is the per-user, per-login leaf
        // under it, and granting the whole tree would hand over every other
        // application's scratch as well.
    }
    out.into_iter().filter(|p| p.is_dir()).collect()
}

/// The per-user caches a project's own tools write, without which a commit's
/// hooks cannot run.
///
/// A hook is the project's own program and the tools it drives keep state in
/// the user's home: pre-commit stashes the staged diff and writes its log under
/// `$PRE_COMMIT_HOME` (default `~/.cache/pre-commit`), and cargo opens the
/// package lock and writes the registry under `$CARGO_HOME` (default
/// `~/.cargo`). None of that is the tree, so a commit the policy allows fails
/// inside its own hook with `Operation not permitted` -- which reads as the
/// sandbox refusing the commit rather than as a cache it never named.
///
/// These directories are named rather than the home being granted (ADR 128):
/// the two tool caches, resolved, and nothing else.
pub fn cache_dirs() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from);
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let mut push = |p: std::path::PathBuf| {
        if let Ok(real) = std::fs::canonicalize(&p)
            && !out.contains(&real)
        {
            out.push(real);
        }
        if p.exists() && !out.contains(&p) {
            out.push(p);
        }
    };
    // pre-commit: the patch it stashes before a hook and its own log.
    match std::env::var_os("PRE_COMMIT_HOME") {
        Some(dir) => push(std::path::PathBuf::from(dir)),
        None => {
            if let Some(home) = &home {
                push(home.join(".cache").join("pre-commit"));
            }
        }
    }
    // cargo: the package lock a build takes on every invocation, and the two
    // trees a fetch writes into.
    if let Some(cargo) = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".cargo")))
    {
        push(cargo.join(".package-cache"));
        push(cargo.join("registry"));
        push(cargo.join("git"));
    }
    out
}

/// The repository directories a command in this tree commits to.
///
/// A plain checkout keeps `.git` under the tree and needs nothing here. A
/// submodule or a linked worktree keeps it elsewhere, in the superproject's
/// `.git/modules/...`, and a commit writes the index, the message, the
/// objects, the refs and the reflog there. A sandbox that names only the tree
/// therefore hands a row a repository it can read and cannot commit to, which
/// is the one thing a repository is for.
///
/// The tree's own repository comes first, then the repositories of the
/// submodules it records, twice over: `git ls-files -s` already says which
/// paths are gitlinks, so this costs one `git` per repository and no walk of
/// the tree. A submodule inside a submodule is two levels and is as deep as
/// this goes; past that the answer is to launch pearl in the inner tree.
///
/// Cached per root: the answer costs processes, and this sits on the spawn
/// path where the policy was measured in milliseconds.
pub fn repository_dirs(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    static ASKED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Vec<std::path::PathBuf>>>,
    > = std::sync::OnceLock::new();
    let asked = ASKED.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if let Some(found) = asked.lock().ok().and_then(|seen| seen.get(&key).cloned()) {
        return found;
    }
    let found = repositories_of(&key);
    if let Ok(mut seen) = asked.lock() {
        seen.insert(key, found.clone());
    }
    found
}

/// The repositories of `tree` and of the submodules it records, skipping any
/// that already live under `tree` because the tree's own rule covers them.
fn repositories_of(tree: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    let mut todo = vec![(tree.to_path_buf(), 0usize)];
    while let Some((tree, depth)) = todo.pop() {
        for dir in git_dirs_of(&tree) {
            if !dir.starts_with(tree.as_path()) && !found.contains(&dir) {
                found.push(dir);
            }
        }
        if depth < 2 {
            for link in gitlinks_of(&tree) {
                todo.push((link, depth + 1));
            }
        }
    }
    found.sort();
    found
}

/// `git rev-parse` answering with absolute paths: the working tree's own git
/// directory and the directory the objects are actually in, which differ for a
/// linked worktree. A tree that is not a checkout answers nothing.
fn git_dirs_of(tree: &std::path::Path) -> Vec<std::path::PathBuf> {
    let out = crate::git_command()
        .arg("-C")
        .arg(tree)
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--absolute-git-dir",
            "--git-common-dir",
        ])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(real) = std::fs::canonicalize(line) else {
            continue;
        };
        if real.starts_with(tree) || dirs.contains(&real) {
            continue;
        }
        dirs.push(real);
    }
    dirs
}

/// The paths this checkout records as submodules: a gitlink is mode 160000 in
/// the index, and nothing else in it is a directory that lives in another
/// repository.
fn gitlinks_of(tree: &std::path::Path) -> Vec<std::path::PathBuf> {
    let out = crate::git_command()
        .arg("-C")
        .arg(tree)
        .args(["ls-files", "-s", "-z"])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.trim_start().split_once('\t')?;
            let mut fields = meta.split_whitespace();
            let mode = fields.next()?;
            (mode == "160000").then(|| tree.join(path))
        })
        .filter(|path| path.is_dir())
        .collect()
}

/// A Seatbelt profile for the policy and the network this launch may reach.
/// Deny by default; allow reads broadly and writes only under the root for
/// `WorkspaceWrite`.
///
/// The profile is public because what a launch may reach is a decision a story
/// reads: the rules are written before any command runs, so the string is the
/// whole of what this platform was asked to do.
#[cfg(target_os = "macos")]
pub fn seatbelt_profile(policy: Policy, network: Network, root: &std::path::Path) -> String {
    seatbelt_profile_with_scratch(policy, network, root, None)
}

/// The same profile, with one line's private scratch root named for
/// `ScratchOnly`. Seatbelt matches resolved paths, so the scratch root is
/// canonicalised the same way the workspace root is at spawn.
#[cfg(target_os = "macos")]
pub fn seatbelt_profile_with_scratch(
    policy: Policy,
    network: Network,
    root: &std::path::Path,
    scratch: Option<&Path>,
) -> String {
    let mut profile = String::from("(version 1)(deny default)(allow process*)(allow file-read*)");
    if policy == Policy::ScratchOnly {
        if let Some(dir) = scratch {
            let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            profile.push_str(&format!(
                "(allow file-write* (subpath \"{}\"))",
                real.to_string_lossy()
            ));
        }
    }
    if policy == Policy::WorkspaceWrite {
        profile.push_str(&format!(
            "(allow file-write* (subpath \"{}\"))",
            root.to_string_lossy()
        ));
        // A repository that lives outside the tree -- a submodule or a linked
        // worktree -- is where a commit writes.
        for dir in repository_dirs(root) {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
        for dir in scratch_dirs() {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
        // The caches a hook's own tools write: pre-commit's patch and log,
        // cargo's lock and registry.
        for dir in cache_dirs() {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
    }
    // The null device writes nothing, and `2>/dev/null` is the commonest
    // redirect a shell command carries: refusing it fails work that could not
    // have damaged anything, and does so with a message about /dev/null rather
    // than about the command. The same goes for the descriptors a shell opens
    // for process substitution. This is a write the policy allows on purpose,
    // for every policy, because there is nothing on the other end of it.
    profile.push_str(
        "(allow file-write* (literal \"/dev/null\")(literal \"/dev/zero\") \
         (literal \"/dev/stdout\")(literal \"/dev/stderr\")(subpath \"/dev/fd\"))",
    );
    // A run is often asked to make the project's own tests pass, and a test
    // that brings a server up binds a port. The sandbox was never about the
    // network: it bounds what a command writes. Loopback only -- the machine's
    // own ears, not the world's -- until a human opens the launch, and then
    // the same three operations with no address on them. The write rules
    // above are not touched by either: this flag is the network axis and
    // nothing else.
    match network {
        Network::Loopback => profile.push_str(
            "(allow network-bind (local ip \"localhost:*\"))\
             (allow network-inbound (local ip \"localhost:*\"))\
             (allow network-outbound (remote ip \"localhost:*\"))",
        ),
        Network::Any => {
            profile.push_str("(allow network-bind)(allow network-inbound)(allow network-outbound)")
        }
    }
    profile.push_str("(allow sysctl-read)(allow mach-lookup)");
    profile
}
