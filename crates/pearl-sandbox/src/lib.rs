//! sandbox --- confinement for the shell, native on every platform we ship.
//!
//! The boundary is a copy, not a cage: a policy confines what a command may
//! touch, but the command still runs as a process the user can see and kill.
//! macOS has Seatbelt (`sandbox-exec`); Linux has Landlock; Windows has an
//! AppContainer profile inside a Job Object. Each is the OS's own primitive,
//! not a container we reinvent.

use std::io;
use std::path::Path;

mod paths;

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
/// An inherited override would name someone else's repository, config or
/// pathspecs rather than the tree the caller names: a `GIT_DIR` from a hook
/// names the hook's repository, and a `GIT_LITERAL_PATHSPECS` exported by an
/// editor's git (Magit's `--literal-pathspecs`) makes `check-ignore` reject
/// its own pathspec magic. Every call passes its own `-C`, so these are
/// dropped before git starts.
pub fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    // Windows-only: git quotes non-ASCII paths as octal escapes in every path
    // listing unless told otherwise, which turns a real file name into a
    // string no tool call can open. `core.quotepath=false` leaves the names as
    // the filesystem spells them. Unix keeps git's own default, byte for byte.
    #[cfg(target_os = "windows")]
    {
        command.args(["-c", "core.quotepath=false"]);
        // Windows worktree paths can exceed the old MAX_PATH; let git use the
        // long-path form there. Unix has no such ceiling.
        command.args(["-c", "core.longpaths=true"]);
    }
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_PREFIX",
        "GIT_LITERAL_PATHSPECS",
        "GIT_GLOB_PATHSPECS",
        "GIT_NOGLOB_PATHSPECS",
        "GIT_ICASE_PATHSPECS",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars() {
        if key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_") {
            command.env_remove(key);
        }
    }
    quiet(&mut command);
    command
}

/// Keep a Windows program from opening a console window of its own.
///
/// Git and the shell are console programs. When pearl has no console to lend
/// them -- a GUI launch, a redirected build -- Windows gives each spawn a
/// window that flashes over the frame and reads as a stall. `CREATE_NO_WINDOW`
/// tells Windows there is no console to make; the other platforms have no such
/// flag and leave the command untouched.
fn quiet(command: &mut std::process::Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = command;
}

/// What a command is allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Read anything, write nothing.
    ReadOnly,
    /// Read anything, write only in a caller-supplied private directory.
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
    ///
    /// A shell started in its own process group is killed by signalling the
    /// group, so background children do not outlive a timeout. If the child
    /// was not a group leader (the signal finds no such group), the direct
    /// child is killed instead.
    pub fn kill(&mut self) -> io::Result<()> {
        match self {
            Self::Std(c) => {
                #[cfg(unix)]
                {
                    let group = -(c.id() as i32);
                    if unsafe { libc::kill(group, libc::SIGKILL) } == 0 {
                        return Ok(());
                    }
                }
                c.kill()
            }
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
    /// A file the caller has already written to and wants the child's output
    /// appended to. The command line is written before the spawn so the first
    /// thing in the file is the command, exactly as if a terminal echoed it.
    Append(&'a Path),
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
        Sink::Append(path) => {
            let said = std::fs::OpenOptions::new().append(true).open(path)?;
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

/// Extra choices for a confined spawn: a private scratch root, environment
/// overrides applied after the confinement mark, and whether Unix should put
/// the child in its own process group so a timeout can kill its whole tree.
#[derive(Debug, Clone, Copy, Default)]
pub struct SpawnOptions<'a> {
    pub scratch: Option<&'a Path>,
    pub env: &'a [(&'a str, &'a str)],
    pub new_session: bool,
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

/// The same spawn, with a private scratch root for a caller that wants one.
/// `scratch` is ignored by every other policy.
pub fn spawn_with_scratch(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&Path>,
    sink: Sink<'_>,
) -> io::Result<ConfinedChild> {
    spawn_with_options(
        program,
        args,
        policy,
        network,
        root,
        SpawnOptions {
            scratch,
            env: &[],
            new_session: false,
        },
        sink,
    )
}

/// Spawn `program` under `policy` with explicit spawn options. Environment
/// overrides are applied after the confinement mark, so a caller can replace
/// or add variables without losing the mark.
pub fn spawn_with_options(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    options: SpawnOptions<'_>,
    sink: Sink<'_>,
) -> io::Result<ConfinedChild> {
    let apply = |cmd: &mut std::process::Command| {
        for (key, value) in options.env {
            cmd.env(key, value);
        }
        #[cfg(unix)]
        if options.new_session {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
    };
    // On Windows a `Full` policy still goes through the Job Object in
    // `windows::spawn_confined`: it confines nothing, but it is what makes a
    // timeout end the whole process tree instead of the shell alone. Every
    // other platform leaves `Full` as a plain spawn, exactly as before.
    let plain = if cfg!(target_os = "windows") {
        already_confined()
    } else {
        policy == Policy::Full || already_confined()
    };
    if plain {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).current_dir(root);
        cmd.env(CONFINED_ENV, "1");
        apply(&mut cmd);
        stdio(&mut cmd, sink)?;
        quiet(&mut cmd);
        return cmd.spawn().map(ConfinedChild::Std);
    }
    #[cfg(target_os = "macos")]
    {
        let resolved = paths::real(Path::new(root));
        let profile = seatbelt_profile_with_scratch(policy, network, &resolved, options.scratch);
        let mut cmd = std::process::Command::new("sandbox-exec");
        cmd.arg("-p")
            .arg(profile)
            .arg(program)
            .args(args)
            .current_dir(&resolved)
            .env(CONFINED_ENV, "1");
        apply(&mut cmd);
        stdio(&mut cmd, sink)?;
        return cmd.spawn().map(ConfinedChild::Std);
    }
    #[cfg(target_os = "windows")]
    {
        if let Sink::File(path) | Sink::Append(path) = sink {
            if matches!(sink, Sink::File(_)) {
                let _ = std::fs::File::create(path);
            }
            let _ = windows::permit_report(root, &[path]);
        }
        return windows::spawn_confined(
            program,
            args,
            policy,
            network,
            root,
            options.scratch,
            options.env,
            sink,
        )
        .map(ConfinedChild::Win);
    }
    #[cfg(target_os = "linux")]
    {
        return linux::spawn_confined(
            program,
            args,
            policy,
            network,
            root,
            options.scratch,
            options.env,
            options.new_session,
            sink,
        )
        .map(ConfinedChild::Std);
    }
    #[allow(unreachable_code)]
    {
        let _ = (policy, root);
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).current_dir(root);
        cmd.env(CONFINED_ENV, "1");
        apply(&mut cmd);
        stdio(&mut cmd, sink)?;
        cmd.spawn().map(ConfinedChild::Std)
    }
}

/// The words the OS uses when it refuses a write on the sandbox's behalf.
/// A refusal is text on stderr and nothing else -- no exit code is reserved
/// for it -- so the recogniser reads the words the OS itself uses.
const REFUSALS: &[&str] = &[
    "Operation not permitted",
    "Permission denied",
    "Read-only file system",
    "Access is denied",
];

/// Windows localizes its system error text. `cmd` and `std::io::Error` print
/// these words in the machine's UI language, so an English-only matcher leaves
/// a Chinese or Japanese Windows user with a bare exit code and no notice.
#[cfg(windows)]
const WINDOWS_REFUSALS: &[&str] = &[
    "拒绝访问",                 // Chinese (Simplified)
    "存取被拒",                 // Chinese (Traditional)
    "アクセスが拒否されました", // Japanese
    "Zugriff verweigert",       // German
    "Accès refusé",             // French
    "Acceso denegado",          // Spanish
    "액세스가 거부되었습니다",  // Korean
    "Отказано в доступе",       // Russian
];

/// Every refusal phrase this platform prints.
fn refusals() -> impl Iterator<Item = &'static str> {
    #[cfg(windows)]
    let extra = WINDOWS_REFUSALS.iter().copied();
    #[cfg(not(windows))]
    let extra = std::iter::empty::<&'static str>();
    REFUSALS.iter().copied().chain(extra)
}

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
            "the program never started: Windows refused to initialise it (0xC0000142). Programs built against MSYS -- cat, grep, sed -- cannot start inside the sandbox; use the shell's own commands (type, findstr, dir) or the read and search tools",
        ),
        0xC000_0135 => {
            Some("the program never started: a library it needs could not be read (0xC0000135)")
        }
        0xC000_0022 => {
            Some("the program never started: the machine refused it access (0xC0000022)")
        }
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
    refusals().find(|said| words.contains(said))
}

/// The shell's report of one denial: a program's name, the path it was told
/// to write, and the OS's phrase at the end. `None` for any other line.
fn diagnostic(line: &str) -> Option<&'static str> {
    #[cfg(windows)]
    if let Some(said) = refusals().find(|said| {
        line.trim().trim_end_matches(['.', '。']) == said.trim_end_matches(['.', '。'])
    }) {
        return Some(said);
    }
    let line = line.trim_end().trim_end_matches(['.', '\'', '"', '。']);
    let said = refusals().find(|said| line.ends_with(&format!(": {said}")))?;
    let head = line[..line.len() - said.len()]
        .trim_end()
        .strip_suffix(':')?;
    let path = head.split_whitespace().next_back()?;
    if !(path.contains('.') || path.contains('/') || (cfg!(windows) && path.contains('\\'))) {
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
        let said = refusals().find(|said| line.ends_with(&format!(": {said}")))?;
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
            if !out.iter().any(|known| paths::same(known, &real)) {
                out.push(real);
            }
        }
        if p.is_dir() && !out.iter().any(|known| paths::same(known, &p)) {
            out.push(p);
        }
    };
    push(std::env::temp_dir());
    #[cfg(unix)]
    {
        push(std::path::PathBuf::from("/tmp"));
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
    // On Windows `HOME` is often a Git Bash spelling such as `/c/Users/Ada`;
    // `USERPROFILE` is the native path the filesystem and the ACL calls use.
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from);
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    fn add(out: &mut Vec<std::path::PathBuf>, p: std::path::PathBuf, keep_missing: bool) {
        if let Ok(real) = std::fs::canonicalize(&p)
            && !out.iter().any(|known| paths::same(known, &real))
        {
            out.push(real);
        }
        if (keep_missing || p.exists()) && !out.iter().any(|known| paths::same(known, &p)) {
            out.push(p);
        }
    }
    match std::env::var_os("PRE_COMMIT_HOME") {
        Some(dir) => add(&mut out, std::path::PathBuf::from(dir), true),
        None => {
            if let Some(home) = &home {
                add(&mut out, home.join(".cache").join("pre-commit"), true);
            }
        }
    }
    if let Some(cargo) = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".cargo")))
    {
        add(&mut out, cargo.join(".package-cache"), false);
        add(&mut out, cargo.join("registry"), false);
        add(&mut out, cargo.join("git"), false);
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
    let key = paths::real(root);
    if let Some(found) = asked.lock().ok().and_then(|seen| {
        seen.iter()
            .find(|(known, _)| paths::same(known, &key))
            .map(|(_, found)| found.clone())
    }) {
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
///
/// A linked worktree also brings its main working tree: a line runs in its own
/// worktree and its end is a merge back into the branch the human has checked
/// out, which is a write into that other directory. Only the main worktree of
/// the same repository — the first entry of `git worktree list` — is named, so
/// an unrelated checkout next door stays out of reach.
fn repositories_of(tree: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    let mut todo = vec![(tree.to_path_buf(), 0usize)];
    while let Some((tree, depth)) = todo.pop() {
        for dir in git_dirs_of(&tree) {
            if !paths::is_under(&dir, &tree) && !found.iter().any(|known| paths::same(known, &dir))
            {
                found.push(dir);
            }
        }
        if depth == 0 {
            if let Some(main) = main_worktree_of(&tree) {
                if !paths::is_under(&main, &tree)
                    && !found.iter().any(|known| paths::same(known, &main))
                {
                    found.push(main);
                }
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

/// The main working tree of the repository `tree` belongs to, when `tree` is a
/// linked worktree and that directory lies elsewhere.
///
/// `git worktree list --porcelain` names the main working tree first; the rest
/// are the linked ones. A plain checkout is its own main working tree and
/// answers nothing here, because the tree's own rule already covers it.
///
/// The first entry is only a name for the checkout: for a submodule the
/// superproject keeps the repository in its own `modules/` directory, and
/// that is what git prints. A grant on that path names no file a merge
/// writes, so the entry is resolved to the directory it is checked out in.
fn main_worktree_of(tree: &std::path::Path) -> Option<std::path::PathBuf> {
    let out = crate::git_command()
        .arg("-C")
        .arg(tree)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| {
            line.strip_prefix("worktree ")
                .map(|path| path.trim().to_string())
        })?;
    let real = checkout_of(std::path::Path::new(&first))?;
    (!paths::same(&real, tree)).then_some(real)
}

/// The directory a worktree entry is checked out in, as `--show-toplevel`
/// answers it: `core.worktree` for a submodule, the entry itself otherwise.
///
/// The two differ exactly when the repository lives away from its checkout --
/// a submodule under the superproject's `.git/modules/...` -- and only the
/// checkout is a directory a merge writes into.
fn checkout_of(entry: &std::path::Path) -> Option<std::path::PathBuf> {
    let out = crate::git_command()
        .arg("-C")
        .arg(entry)
        .args(["rev-parse", "--path-format=absolute", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    std::fs::canonicalize(said).ok()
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
        if paths::is_under(&real, tree) || dirs.iter().any(|known| paths::same(known, &real)) {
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
            let real = paths::real(dir);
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
        for dir in repository_dirs(root) {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
        for dir in scratch_dirs() {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
        for dir in cache_dirs() {
            let d = dir.to_string_lossy();
            profile.push_str(&format!("(allow file-write* (subpath \"{d}\"))"));
        }
    }
    profile.push_str(
        "(allow file-write* (literal \"/dev/null\")(literal \"/dev/zero\") \
         (literal \"/dev/stdout\")(literal \"/dev/stderr\")(subpath \"/dev/fd\"))",
    );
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
