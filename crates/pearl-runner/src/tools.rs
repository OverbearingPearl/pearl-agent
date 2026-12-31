//! tools --- the agent's hands: read, edit, write, bash, under one policy.
//!
//! A registry binds a workspace root and a sandbox policy (so bash is
//! confined). A line's registry is rooted in its own git worktree, so its
//! writes never contend with another line's. The loop calls `call` with a tool
//! name and JSON arguments; the result is text the model reads on the next
//! round. What a row touched is read from git, never from a private ledger.

use pearl_core::{NodeId, NodeState, Queue};
use pearl_provider::ToolSpec;
use pearl_sandbox as sandbox;
use pearl_sandbox::{ConfinedChild, Network, Policy, SpawnOptions};
use pearl_tools::{EditTool, ReadTool, Scope, SearchTool, Tool, ToolOutput, Workspace, WriteTool};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why a wait on a command ended. A command the wait killed is not the same
/// news as one that ended, and the model reads a different sentence for each.
///
/// `still_running` is there because a kill can be refused -- a restricted
/// machine refuses the signal itself -- and a run that says it stopped a
/// command that is still going is telling the model something untrue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// It ended, with this code where the OS reports one.
    Code(Option<i32>),
    /// It ran past the time the human allowed, and was told to stop.
    OutOfTime { still_running: bool },
    /// The human took the row away, and it was told to stop.
    Stopped { still_running: bool },
}

/// A file's size and modification time, enough to tell whether a path that was
/// dirty before the row started moved while the row ran.
type Stamp = (u64, u128);

fn same_path(a: &Path, b: &Path) -> bool {
    pearl_core::paths::same(a, b)
}

fn stamp(path: &Path) -> Stamp {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            (meta.len(), mtime)
        }
        Err(_) => (0, 0),
    }
}

/// The normal-row shell output bound. The full output remains on disk, so this
/// keeps one result from filling a large share of the context window.
const TOOL_OUTPUT_MAX_CHARS: usize = 10_000;
/// The normal-row shell reads at most this much of an output file: all of it
/// is no larger, otherwise the first and last 2 MB around an omission marker.
const OUTPUT_HEAD_TAIL_BYTES: u64 = 4_000_000;
const OUTPUT_EDGE_BYTES: usize = 2_000_000;
/// The normal-row bash timeout default and ceiling, currently FreeHand's.
const BASH_DEFAULT_SECS: u64 = 120;
const BASH_MAX_SECS: u64 = 86_400;

/// The normal-row middle truncation, currently following FreeHand's
/// `truncate_middle`: keep the head and tail and say what was cut.
fn truncate_middle(text: &str, limit: usize, full_path: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if limit == 0 || chars.len() <= limit {
        return text.to_string();
    }
    let head = limit / 2;
    let tail = limit - head;
    let removed = chars.len() - head - tail;
    let where_ = if full_path.is_empty() {
        String::new()
    } else {
        format!("; full output: {full_path}")
    };
    let head: String = chars[..head].iter().collect();
    let tail: String = chars[chars.len() - tail..].iter().collect();
    format!("{head}\n…[{removed} chars truncated{where_}]…\n{tail}")
}

/// Read a shell output file the normal row does: the whole file when it is
/// no larger than 4 MB, otherwise its first and last 2 MB with a note in the
/// middle naming the file the full output is in.
fn read_output_file(path: &Path, size: u64) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    if size <= OUTPUT_HEAD_TAIL_BYTES {
        let mut raw = Vec::new();
        let _ = file.read_to_end(&mut raw);
        return raw;
    }
    let mut raw = vec![0u8; OUTPUT_EDGE_BYTES];
    if file.read_exact(&mut raw).is_err() {
        raw.clear();
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.read_to_end(&mut raw);
        return raw;
    }
    raw.extend_from_slice(
        format!(
            "\n…[{} bytes omitted here; full output: {}]…\n",
            size - OUTPUT_HEAD_TAIL_BYTES,
            path.display()
        )
        .as_bytes(),
    );
    let _ = file.seek(SeekFrom::Start(size - OUTPUT_EDGE_BYTES as u64));
    let mut tail = vec![0u8; OUTPUT_EDGE_BYTES];
    let read = file.read(&mut tail).unwrap_or(0);
    tail.truncate(read);
    raw.extend_from_slice(&tail);
    raw
}

/// Decode shell output as UTF-8 with replacement, as both harness profiles do.
///
/// Windows `cmd` writes its own words in the OEM code page, so a Chinese or
/// Japanese console produces bytes UTF-8 cannot read; only that platform asks
/// its code page first and falls back to the lossy UTF-8 the Unix branch uses.
fn decode_output(bytes: &[u8]) -> String {
    #[cfg(target_os = "windows")]
    {
        if let Ok(text) = std::str::from_utf8(bytes) {
            return normalize_capture(text);
        }
        if let Some(text) = decode_oem(bytes) {
            return normalize_capture(&text);
        }
    }
    normalize_capture(&String::from_utf8_lossy(bytes))
}

/// Turn OEM code-page bytes into text with the machine's own table.
#[cfg(target_os = "windows")]
fn decode_oem(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    let len = bytes.len().min(i32::MAX as usize) as i32;
    if len == 0 {
        return None;
    }
    let needed =
        unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0) };
    if needed <= 0 {
        return None;
    }
    let mut wide = vec![0u16; needed as usize];
    let wrote =
        unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), needed) };
    (wrote > 0).then(|| String::from_utf16_lossy(&wide[..wrote as usize]))
}

/// Windows shells end a line with CRLF; the model reads LF everywhere.
fn normalize_capture(text: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        text.replace("\r\n", "\n")
    }
    #[cfg(not(target_os = "windows"))]
    {
        text.to_string()
    }
}

/// Python's `int(float(raw_timeout))`, currently as FreeHand's `tool_bash`
/// accepts it.
fn parse_timeout(raw: &Value) -> Result<i64, ()> {
    match raw {
        Value::Number(number) => {
            if let Some(seconds) = number.as_i64() {
                Ok(seconds)
            } else {
                let seconds = number.as_f64().ok_or(())?;
                Ok(seconds.trunc() as i64)
            }
        }
        Value::String(text) => {
            let seconds: f64 = text.trim().parse().map_err(|_| ())?;
            Ok(seconds.trunc() as i64)
        }
        Value::Bool(flag) => Ok(i64::from(*flag)),
        _ => Err(()),
    }
}

/// Find a shell: bash, else sh, on POSIX. Windows runs the platform's own
/// `cmd` (ADR 19), so it asks for no shell at all.
#[cfg(not(target_os = "windows"))]
fn find_bash() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for wanted in ["bash", "sh"] {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(wanted);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// The shell a Windows command line is handed to: `cmd`, the one the platform
/// ships (ADR 19). No shell has to be installed, and no MSYS program is asked
/// to start inside the AppContainer, where it cannot.
#[cfg(target_os = "windows")]
fn windows_shell() -> &'static str {
    "cmd"
}

/// A batch file holding one command, plus the redirection that makes its words
/// land in the capture file.
///
/// `cmd.exe` parses the raw command line itself and does not undo the C
/// runtime's quoting, so a command containing a quote, `&` or `^` would arrive
/// mangled if it were passed in argv. The command goes to a script beside the
/// capture and the command line carries only the script name and the redirect
/// (ADR 19). The script switches the interpreter to UTF-8 first, or a Chinese
/// Windows reads the bytes as CP936, and it carries CRLF because `cmd` reads a
/// batch file line by line.
#[cfg(target_os = "windows")]
fn write_windows_script(script: &Path, command: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let body = command.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut file = std::fs::File::create(script)?;
    file.write_all(format!("@echo off\r\nchcp 65001 >NUL 2>NUL\r\n{body}\r\n").as_bytes())
}

/// The shell argv: POSIX `bash -lc command`.
#[cfg(not(target_os = "windows"))]
fn bash_argv(shell: &str, command: &str, env: &mut Vec<(String, String)>) -> Vec<String> {
    let _ = env;
    vec![shell.to_string(), String::from("-lc"), command.to_string()]
}

/// What the oneshot local environment returns for one bash call (currently
/// following mini-swe-agent's local environment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OneshotBash {
    pub output: String,
    pub returncode: i32,
    pub exception_info: String,
}

/// The tools one runner may call, bound to a workspace and a policy.
pub struct ToolRegistry {
    workspace: Workspace,
    policy: Policy,
    /// Where the shell may reach. The human's flag for this launch, never a
    /// setting and never the model's to ask for.
    net: Network,
    /// The task whose calls these are, so a file report can be per row. Empty
    /// when the caller does not say, which is every caller that is not the
    /// runner.
    task: String,
    /// Paths this row wrote, gathered from git as the row goes.
    touched: Vec<String>,
    /// Paths already dirty when this row began, with the stamp they had then;
    /// a path whose stamp moves was changed by the row after all. Read on the
    /// first shell call so a row that only reads never asks git.
    base_dirty: HashMap<String, Stamp>,
    base_dirty_ready: bool,
    /// The dirty paths git reported after the row's last shell call, when no
    /// file or commit call has changed the tree since. Lets the row settle
    /// without asking git the same question again.
    dirty_snapshot: Option<Vec<String>>,
    /// The paths the row's last commit landed, while nothing has written
    /// since. `Some` answers "not dirty" for those paths without a git status.
    committed: Option<Vec<String>>,
    /// Whether a shell command ran during this row, so the runner knows a
    /// commit count from the tool cannot be the whole story.
    ran_shell: bool,
    /// The rejection git printed when a shell push did not land during this
    /// row, kept so `after_row` can queue one retry row. Cleared by a later
    /// push that lands or when the next row starts.
    push_rejected: Option<String>,
    /// Commits this row made through the commit tool.
    commits: u32,
    /// The row whose calls these are, when a row is running them. A shell
    /// command is the one thing in a round that cannot be walked away from
    /// between calls, so the wait asks the row whether it is still wanted.
    row: Option<(Queue, NodeId)>,
    /// The row session directory (`<store-dir>`): shell output files live
    /// under `log/outputs` and the shell sees it as `PEARL_SESSION`.
    session: Option<PathBuf>,
    /// The current model turn, named in the output file (`t001_c1.txt`).
    turn: u32,
    /// How many bash calls have run in this turn, named in the output file.
    bash_call: u32,
    /// Whether this registry is acting for a oneshot row.
    oneshot: bool,
    /// The root the launch was given, and the discovery scope that belongs
    /// to it, so a row can be pointed at a topic's worktree and back again.
    /// `home_scope` is the object the surface edits; `scope` is the scope of
    /// the root the tools are pointed at now.
    home: PathBuf,
    home_key: PathBuf,
    home_scope: Scope,
    scope: Scope,
    /// Discovery scopes for worktree roots, shared by every forked registry
    /// so two lanes on one line do not build two scopes for the same root.
    /// Each entry remembers the launch scope's exception generation it was
    /// built from, so a row only copies exceptions when the human added one.
    scopes: Arc<Mutex<HashMap<PathBuf, (Scope, u64)>>>,
    /// PEARL's own runtime files (the log, its lease, index and journal):
    /// they change while a row runs but are never the row's work.
    ignored: Vec<PathBuf>,
    /// Gitlink paths (submodule roots) per workspace root, read once and
    /// shared by every fork: a line on the superproject may not write into
    /// another repository.
    gitlinks_cache: Arc<Mutex<HashMap<PathBuf, Arc<Vec<String>>>>>,
    gitlinks: Arc<Vec<String>>,
    /// The conversation log, so `read {"seq": N}` can resolve a log entry's
    /// number (ADR 79). It is the same log for every line in this conversation
    /// and never follows a worktree root.
    store: Option<pearl_log::Store>,
}

impl ToolRegistry {
    pub fn new(root: impl AsRef<std::path::Path>, policy: Policy) -> Self {
        let root = root.as_ref();
        let home_scope = Scope::new(root);
        let home_key = pearl_core::paths::real(root);
        Self {
            workspace: Workspace::new(root),
            policy,
            net: Network::Loopback,
            task: String::new(),
            touched: Vec::new(),
            base_dirty: HashMap::new(),
            base_dirty_ready: false,
            dirty_snapshot: None,
            committed: None,
            ran_shell: false,
            push_rejected: None,
            commits: 0,
            row: None,
            session: None,
            turn: 0,
            bash_call: 0,
            oneshot: false,
            home: root.to_path_buf(),
            home_key,
            scope: home_scope.clone(),
            home_scope,
            scopes: Arc::new(Mutex::new(HashMap::new())),
            ignored: Vec::new(),
            gitlinks_cache: Arc::new(Mutex::new(HashMap::new())),
            gitlinks: Arc::new(Vec::new()),
            store: None,
        }
    }

    /// Point this registry at another tree: the launch root for the default
    /// line, or the directory a topic's worktree maps the launch root to.
    /// The workspace and its discovery scope follow the line.
    pub fn for_root(&mut self, root: impl AsRef<Path>) {
        let root = root.as_ref();
        let key = pearl_core::paths::real(root);
        // The launch scope is the surface's own object and must survive every
        // trip through a line's worktree. A worktree gets a scope rooted at
        // its own checkout, with the human's exceptions copied in.
        let scope = if key == self.home_key {
            self.home_scope.clone()
        } else {
            let generation = self.home_scope.exceptions_generation();
            let mut cache = self
                .scopes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ignored = self.ignored.clone();
            let entry = cache.entry(key.clone()).or_insert_with(|| {
                let scope = Scope::new(root);
                for path in &ignored {
                    scope.hide(path);
                }
                (scope, u64::MAX)
            });
            if entry.1 != generation {
                entry.0.mirror_exceptions(&self.home_scope);
                entry.1 = generation;
            }
            entry.0.clone()
        };
        self.scope = scope;
        self.workspace = Workspace::new(root);
        self.gitlinks = self.gitlinks_for(&key, root);
        self.task.clear();
        self.touched.clear();
        self.base_dirty.clear();
        self.base_dirty_ready = false;
        self.dirty_snapshot = None;
        self.committed = None;
        self.ran_shell = false;
        self.push_rejected = None;
        self.commits = 0;
    }

    /// The gitlinks already read for `root`, without asking git again.
    pub fn cached_gitlinks(&self, root: &Path) -> Option<Arc<Vec<String>>> {
        let key = pearl_core::paths::real(root);
        let cache = self
            .gitlinks_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.get(&key).cloned()
    }

    /// The submodule gitlinks of `root`, read once and cached for every fork.
    fn gitlinks_for(&self, key: &Path, root: &Path) -> Arc<Vec<String>> {
        let mut cache = self
            .gitlinks_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache
            .entry(key.to_path_buf())
            .or_insert_with(|| Arc::new(pearl_git::submodule::gitlink_paths(root)))
            .clone()
    }

    /// A second registry for another line, sharing the workspace root and the
    /// policy. Its task, row and activity are its own.
    pub fn fork(&self) -> Self {
        Self {
            workspace: self.workspace.clone(),
            policy: self.policy.clone(),
            net: self.net,
            task: String::new(),
            touched: Vec::new(),
            base_dirty: HashMap::new(),
            base_dirty_ready: false,
            dirty_snapshot: None,
            committed: None,
            ran_shell: false,
            push_rejected: None,
            commits: 0,
            row: None,
            session: self.session.clone(),
            turn: self.turn,
            bash_call: self.bash_call,
            oneshot: self.oneshot,
            home: self.home.clone(),
            home_key: self.home_key.clone(),
            home_scope: self.home_scope.clone(),
            scope: self.scope.clone(),
            scopes: Arc::clone(&self.scopes),
            ignored: self.ignored.clone(),
            gitlinks_cache: Arc::clone(&self.gitlinks_cache),
            gitlinks: Arc::clone(&self.gitlinks),
            store: self.store.clone(),
        }
    }

    /// Name files PEARL writes for itself, never workspace work. They are
    /// hidden from discovery whatever git says, so a search cannot land in
    /// the running conversation log.
    pub fn with_ignored(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        self.ignored = paths.into_iter().collect();
        for path in &self.ignored {
            self.home_scope.hide(path);
            self.scope.hide(path);
        }
        self
    }

    /// Say where this launch's shell may reach. A launch nobody told keeps
    /// the loopback.
    pub fn with_net(mut self, net: Network) -> Self {
        self.net = net;
        self
    }

    /// Attach the conversation log this launch reads entries from, so an
    /// entry number is a real handle the model can call `read` on.
    pub fn with_store(mut self, store: pearl_log::Store) -> Self {
        self.store = Some(store);
        self
    }

    /// Share one discovery scope with the surface. Every tool that walks
    /// the tree reads the same object the human edits with a key.
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.home_scope = scope.clone();
        self.scope = scope;
        for path in &self.ignored {
            self.home_scope.hide(path);
            self.scope.hide(path);
        }
        self.scopes = Arc::new(Mutex::new(HashMap::new()));
        self
    }

    /// Point shell output files and `PEARL_SESSION` at the session directory
    /// for this row.
    pub fn with_session(mut self, session: impl Into<PathBuf>) -> Self {
        self.session = Some(session.into());
        self
    }

    /// The same session directory on a registry owned by the runner.
    pub fn set_session(&mut self, session: impl Into<PathBuf>) {
        self.session = Some(session.into());
    }

    /// Start a new model turn: output files are `t{turn:03d}_c{k}.txt`.
    pub fn set_turn(&mut self, turn: u32) {
        self.turn = turn;
        self.bash_call = 0;
    }

    /// Use the oneshot bash tool and execution rules (currently following
    /// mini-swe-agent) for this row.
    pub fn set_oneshot(&mut self, oneshot: bool) {
        self.oneshot = oneshot;
    }

    fn session_dir(&self) -> PathBuf {
        self.session.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("pearl-session-{}", std::process::id()))
        })
    }

    /// Name the row whose calls these are, so a shell command running inside
    /// it can be taken away the same way a round can: by the human pressing
    /// on the row.
    pub fn for_row(&mut self, queue: Queue, id: NodeId) {
        self.row = Some((queue, id));
    }

    /// Whether the row these calls belong to is still the human's. True when
    /// the registry belongs to no row at all, which is every caller that is
    /// not the runner -- there is nothing there for a key to press.
    fn still_wanted(&self) -> bool {
        match &self.row {
            Some((queue, id)) => queue.with_task(*id, |node| {
                matches!(node.map(|n| n.state), Some(NodeState::Running))
            }),
            None => true,
        }
    }

    /// Commit this row's own paths in its worktree, never the human's or
    /// another line's dirty or staged files. The runner writes the message
    /// through the active model when the call omits one; an explicit message
    /// still wins, and a missing one that reaches this point is refused.
    async fn commit_own(&mut self, args: Value) -> ToolOutput {
        self.dirty_snapshot = None;
        self.committed = None;
        let root = self.workspace.root().to_path_buf();
        let asked = self.paths_of(&self.task);
        // A merge or rebase in progress is committed whole: the row may have
        // resolved conflicts with a shell command and touched no path of its
        // own, and the commit is what records the merge.
        if asked.is_empty() && !pearl_git::worktree::in_merge(&root) {
            return ToolOutput::ok(String::from(
                "nothing to commit: this row has not changed any path",
            ));
        }
        let Some(message) = args
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .map(str::to_string)
        else {
            return ToolOutput::err("commit needs a message; say what changed");
        };
        // A commit repeating the subject of the one under it is almost always
        // one change split across two calls, and two commits reading the same
        // in the log is a thing no reader can tell apart. The row is told
        // before it lands; a merge in progress is exempt because its message
        // is the one the merge itself asks for.
        if !pearl_git::worktree::in_merge(&root) {
            let subject = message.lines().next().unwrap_or_default().trim();
            if let Some(top) = pearl_git::worktree::commit_subject(&root, "HEAD")
                && top.trim() == subject
            {
                return ToolOutput::err(format!(
                    "the commit on top already says \"{subject}\"; this one needs its own \
                     message saying what it adds, or the work belongs in one commit"
                ));
            }
        }
        match pearl_git::worktree::commit_paths_with_links(
            &root,
            &message,
            &asked,
            Some(self.gitlinks.as_slice()),
        ) {
            Ok(pearl_git::worktree::CommitOutcome::Empty) => {
                ToolOutput::ok(String::from("nothing to commit: the tree matches HEAD"))
            }
            Ok(pearl_git::worktree::CommitOutcome::Committed { head, paths }) => {
                self.commits += 1;
                for path in &paths {
                    self.touch(path.clone());
                }
                self.committed = Some(paths.clone());
                // A path git ignores is not work it will keep: the commit goes
                // through with the rest, and the row is told what stayed out
                // rather than left to believe it was saved.
                let skipped: Vec<&String> = asked
                    .iter()
                    .filter(|path| !paths.iter().any(|landed| path_matches(path, landed)))
                    .collect();
                let left = if skipped.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\nignored by git, not committed: {}",
                        skipped
                            .iter()
                            .map(|p| p.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                ToolOutput::ok(format!(
                    "committed {} path(s) as {}: {}{left}",
                    paths.len(),
                    head,
                    paths.join(", ")
                ))
            }
            Ok(pearl_git::worktree::CommitOutcome::Conflicts(paths)) => ToolOutput::err(format!(
                "cannot commit while these paths are unmerged: {}",
                paths.join(", ")
            )),
            Err(e) => ToolOutput::err(format!("cannot commit: {e}")),
        }
    }

    /// The workspace the file tools act on.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Name a path this row touched once.
    fn touch(&mut self, path: String) {
        if path.is_empty() {
            return;
        }
        let key = pearl_core::paths::relative(&path);
        if !self
            .touched
            .iter()
            .any(|seen| pearl_core::paths::relative(seen) == key)
        {
            self.touched.push(path);
        }
    }

    /// Everything git reports as changed under the registry's root.
    fn touch_dirty(&mut self) {
        self.ensure_base_dirty();
        let root = self.workspace.root().to_path_buf();
        let mut dirty = Vec::new();
        for path in pearl_git::worktree::dirty_paths(&root) {
            let full = root.join(&path);
            if self.ignored.iter().any(|ignored| same_path(&full, ignored)) {
                continue;
            }
            let moved = self
                .base_dirty
                .get(&path)
                .is_none_or(|before| *before != stamp(&full));
            if moved {
                self.touch(path.clone());
            }
            dirty.push(path);
        }
        self.dirty_snapshot = Some(dirty);
    }

    /// The dirty path list git last reported, when the workspace has not been
    /// written or committed since.
    pub fn dirty_snapshot(&self) -> Option<&[String]> {
        self.dirty_snapshot.as_deref()
    }

    /// Whether the row's last write was a commit that landed every path in
    /// `paths` and nothing has written since, so settling needs no git status
    /// to know those paths are clean.
    pub fn committed_clean(&self, paths: &[String]) -> bool {
        let Some(landed) = self.committed.as_deref() else {
            return false;
        };
        paths
            .iter()
            .all(|own| landed.iter().any(|path| path_matches(own, path)))
    }

    /// An edit or a write, with the file's two sides recorded so `z` reaches
    /// it. A file tool that failed changed nothing, and recording it would
    /// leave an undo that does nothing.
    async fn file_tool(&mut self, name: &str, args: Value, policy: Policy) -> ToolOutput {
        self.dirty_snapshot = None;
        self.committed = None;
        if policy == Policy::ReadOnly {
            let notice = self.refusal_notice("the policy is read-only");
            return ToolOutput {
                content: format!("read-only: this launch does not write files\n{notice}"),
                is_error: true,
                notice: Some(notice),
                raw: None,
            };
        }
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let label = self.workspace.label(&rel);
        let full = self.workspace.root().join(&label);
        let reserved = Path::new(&label)
            .components()
            .filter_map(|part| part.as_os_str().to_str())
            .any(pearl_tools::scope::pearl_runtime)
            || self.ignored.iter().any(|ignored| same_path(&full, ignored));
        if reserved {
            let said = format!(
                "{label} is in Pearl's own `.pearl-*` scratch and runtime namespace; choose another path"
            );
            return ToolOutput {
                content: said.clone(),
                is_error: true,
                notice: Some(said),
                raw: None,
            };
        }
        if let Some(link) = self.gitlinks.iter().find(|link| is_or_under(&label, link)) {
            let said = format!(
                "{link} is a submodule; a superproject line cannot write into it -- use a line targeting it (L, then `name @ {name}`)",
                name = link.rsplit('/').next().unwrap_or(link)
            );
            return ToolOutput {
                content: said.clone(),
                is_error: true,
                notice: Some(said),
                raw: None,
            };
        }
        let output = match name {
            "edit" => EditTool {
                workspace: &mut self.workspace,
            }
            .call(args)
            .await
            .unwrap_or_else(err),
            _ => WriteTool {
                workspace: &mut self.workspace,
            }
            .call(args)
            .await
            .unwrap_or_else(err),
        };
        if output.is_error {
            let said = if output.content.contains("escapes the root") {
                Some("outside the workspace")
            } else if policy == Policy::ReadOnly {
                Some("the policy is read-only")
            } else {
                sandbox::refused(policy, &output.content)
            };
            if let Some(said) = said {
                let notice = self.refusal_notice(said);
                let mut output = output;
                output.content = format!("{}\n{notice}", output.content.trim());
                output.notice = Some(notice);
                return output;
            }
        }
        if !output.is_error {
            self.scope.invalidate();
            self.touch(label);
        }
        output
    }

    /// The workspace root the tools act inside, for callers that copy it.
    pub fn root(&self) -> &std::path::Path {
        self.workspace.root()
    }

    /// The discovery scope of the root the tools are pointed at now.
    pub fn scope(&self) -> Scope {
        self.scope.clone()
    }

    /// The sandbox policy its bash calls run under.
    pub fn policy(&self) -> Policy {
        self.policy
    }

    /// The network its bash calls run under.
    pub fn net(&self) -> Network {
        self.net
    }

    /// Say which task the next calls belong to, so the file report names what
    /// one row touched rather than everything the run did.
    pub fn for_task(&mut self, task: impl Into<String>) {
        let task = task.into();
        self.task = task;
        self.touched.clear();
        self.base_dirty.clear();
        self.base_dirty_ready = false;
        self.dirty_snapshot = None;
        self.committed = None;
        self.ran_shell = false;
        self.push_rejected = None;
        self.commits = 0;
    }

    /// Remember which paths were already dirty before this row's first shell
    /// call. Rows that never run a shell never need it.
    fn ensure_base_dirty(&mut self) {
        if self.base_dirty_ready {
            return;
        }
        let root = self.workspace.root().to_path_buf();
        self.base_dirty = pearl_git::worktree::dirty_paths(&root)
            .into_iter()
            .map(|path| {
                let at = stamp(&root.join(&path));
                (path, at)
            })
            .collect();
        self.base_dirty_ready = true;
    }

    /// The tool specs offered to the model. A oneshot row gets the single
    /// bash tool; a normal row keeps Pearl's rich tools, with the bash spec
    /// currently following FreeHand's.
    pub fn specs(&self) -> Vec<ToolSpec> {
        if self.oneshot {
            return vec![crate::oneshot::bash_spec()];
        }
        let mut specs = vec![
            ToolSpec::new(
                "read",
                crate::prompts::READ_ABOUT,
                json!({"type":"object","properties":{"path":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}},"seq":{"type":"integer"},"offset":{"type":"integer"},"limit":{"type":"integer"}}}),
            ),
            ToolSpec::new(
                "look",
                crate::prompts::LOOK_ABOUT,
                json!({"type":"object","properties":{"label":{"type":"string"},"name":{"type":"string"}}}),
            ),
            ToolSpec::new(
                "search",
                crate::prompts::SEARCH_ABOUT,
                json!({
                    "type": "object",
                    "properties": {
                        "text": {"type": "string", "description": "literal text to find"},
                        "pattern": {"type": "string", "description": "alias for text; with regex true, a regular expression"},
                        "regex": {"type": "boolean", "description": "treat text/pattern as a regular expression"},
                        "path": {"type": "string", "description": "file or directory to search, relative to the workspace root"},
                        "glob": {"type": "string", "description": "limit searched files to a name/path glob"},
                        "name": {"type": "string", "description": "find files by name/path glob when text is omitted"},
                        "ignore_case": {"type": "boolean"},
                        "context": {"type": "integer", "description": "lines before and after each match"},
                        "before": {"type": "integer", "description": "lines before each match"},
                        "after": {"type": "integer", "description": "lines after each match"}
                    }
                }),
            ),
        ];
        if self.policy != Policy::ReadOnly {
            specs.push(ToolSpec::new(
                "edit",
                crate::prompts::EDIT_ABOUT,
                json!({"type":"object","properties":{"path":{"type":"string"},"anchor":{"type":"string"},"replacement":{"type":"string"},"edits":{"type":"array","items":{"type":"object","properties":{"anchor":{"type":"string"},"replacement":{"type":"string"}},"required":["anchor","replacement"]}}},"required":["path"]}),
            ));
            specs.push(ToolSpec::new(
                "write",
                crate::prompts::WRITE_ABOUT,
                json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
            ));
        }
        specs.push(ToolSpec::new(
            "bash",
            crate::prompts::BASH_ABOUT,
            json!({"type":"object","properties":{"command":{"type":"string"},"timeout_s":{"type":"integer","description":"seconds before the command is killed"}},"required":["command"],"additionalProperties":false}),
        ));
        if self.policy != Policy::ReadOnly {
            specs.push(ToolSpec::new(
                "commit",
                crate::prompts::COMMIT_ABOUT,
                json!({"type":"object","properties":{"message":{"type":"string","description":"commit message in the repository's style"}},"required":["message"]}),
            ));
        }
        specs
    }

    /// Call a tool by name with JSON arguments. An unknown tool or a failed
    /// call returns an error output the model can read and recover from.
    pub async fn call(&mut self, name: &str, args: Value) -> ToolOutput {
        if let Some(output) = self.inspect(name, args.clone()).await {
            return output;
        }
        match name {
            "edit" | "write" => {
                let policy = self.policy;
                self.file_tool(&name, args, policy).await
            }
            "bash" => self.bash(args).await,
            "commit" => self.commit_own(args).await,
            other => ToolOutput::err(format!("unknown tool: {other}")),
        }
    }

    /// The normal-row bash (currently following FreeHand's `tool_bash`):
    /// run the platform's shell in the workspace -- `bash -lc` on POSIX, and
    /// `cmd /C <script>` with the command in a batch file on Windows, so the
    /// command is never handed to cmd's own argv parser (ADR 19) -- write
    /// combined stdout+stderr to `<session>/log/outputs/tNNN_cK.txt`, and
    /// return the head/tail of that file plus the exit/timeout line.
    async fn bash(&mut self, args: Value) -> ToolOutput {
        let cmd = args.get("command").and_then(Value::as_str).unwrap_or("");
        let raw_timeout = match args.get("timeout_s") {
            Some(Value::Null) | None => Value::from(BASH_DEFAULT_SECS),
            Some(value) => value.clone(),
        };
        let timeout = match parse_timeout(&raw_timeout) {
            Ok(seconds) => seconds,
            Err(()) => {
                let shown = serde_json::to_string(&raw_timeout).unwrap_or_default();
                let shown: String = shown.chars().take(200).collect();
                return ToolOutput::err(format!(
                    "bash: timeout_s must be a number of seconds, got {shown}; the command was not run"
                ));
            }
        };
        if timeout < 1 || timeout > BASH_MAX_SECS as i64 {
            return ToolOutput::err(format!(
                "bash: timeout_s must be between 1 and 86400 seconds, got {timeout}; the command was not run"
            ));
        }
        let timeout = timeout as u64;
        let root = self.workspace.root().to_path_buf();
        let session = self.session_dir();
        let out_dir = session.join("log").join("outputs");
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            return ToolOutput::err(format!("bash: cannot create the output directory: {e}"));
        }
        self.bash_call += 1;
        let outfile = out_dir.join(format!("t{:03}_c{}.txt", self.turn, self.bash_call));
        {
            use std::io::Write as _;
            let mut file = match std::fs::File::create(&outfile) {
                Ok(file) => file,
                Err(e) => {
                    return ToolOutput::err(format!("bash: cannot open the output file: {e}"));
                }
            };
            if let Err(e) = file
                .write_all(format!("$ {cmd}\n").as_bytes())
                .and_then(|_| file.flush())
            {
                return ToolOutput::err(format!("bash: cannot write the output file: {e}"));
            }
        }

        let mut env: Vec<(String, String)> = vec![(
            String::from("PEARL_SESSION"),
            session.to_string_lossy().into_owned(),
        )];
        #[cfg(target_os = "windows")]
        let (program, args): (String, Vec<String>) = {
            let script = outfile.with_extension("cmd");
            if let Err(e) = write_windows_script(&script, cmd) {
                return ToolOutput::err(format!("bash: cannot write the op script: {e}"));
            }
            // The script and the capture are ours, not the human's tree, and a
            // confined child can reach only what was granted: under a policy
            // that grants no write the redirect is refused and the command
            // comes back as a bare exit code with no words at all.
            let _ = sandbox::permit_report(&root.to_string_lossy(), &[&script, &outfile]);
            (
                windows_shell().to_string(),
                vec![String::from("/C"), pearl_core::paths::display_path(&script)],
            )
        };
        #[cfg(not(target_os = "windows"))]
        let (program, args): (String, Vec<String>) = {
            let shell = find_bash().unwrap_or_else(|| String::from("bash"));
            let argv = bash_argv(&shell, cmd, &mut env);
            let program = argv.first().cloned().unwrap_or(shell);
            let args = argv.get(1..).map(<[String]>::to_vec).unwrap_or_default();
            (program, args)
        };
        let env_refs: Vec<(&str, &str)> = env
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();

        let policy = self.policy;
        self.ran_shell = true;
        self.committed = None;
        self.ensure_base_dirty();
        let started = Instant::now();
        let root_text = root.to_string_lossy().into_owned();
        let spawned = sandbox::spawn_with_options(
            &program,
            &args,
            policy,
            self.net,
            &root_text,
            SpawnOptions {
                scratch: None,
                env: &env_refs,
                new_session: true,
            },
            sandbox::Sink::Append(&outfile),
        );
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => return ToolOutput::err(format!("bash: the tool call failed ({e})")),
        };
        let ending = self
            .weigh(&mut child, Some(Duration::from_secs(timeout)))
            .await;
        let dur = started.elapsed();
        let (rc, killed) = match ending {
            Ok(Ending::Code(code)) => (code.unwrap_or(if cfg!(unix) { -9 } else { 1 }), false),
            Ok(Ending::OutOfTime { .. }) => (if cfg!(unix) { -9 } else { 1 }, true),
            Ok(Ending::Stopped { .. }) => {
                self.scope.invalidate();
                self.touch_dirty();
                return ToolOutput::err(String::from("stopped: the human took this task away"));
            }
            Err(e) => {
                self.scope.invalidate();
                self.touch_dirty();
                return ToolOutput::err(format!("wait failed: {e}"));
            }
        };

        let size = std::fs::metadata(&outfile).map(|m| m.len()).unwrap_or(0);
        let raw = read_output_file(&outfile, size);
        let text = decode_output(&raw);
        let prefix = format!("$ {cmd}\n");
        let text = text.strip_prefix(&prefix).unwrap_or(&text).to_string();
        self.scope.invalidate();
        self.touch_dirty();
        if killed || rc != 0 {
            if let Some(said) = push_rejection(&text) {
                self.push_rejected = Some(said);
            }
        } else if push_landed(&text) {
            self.push_rejected = None;
        }

        let shown = truncate_middle(&text, TOOL_OUTPUT_MAX_CHARS, &outfile.to_string_lossy());
        let tail = if killed {
            format!("[killed after {timeout}s timeout]")
        } else {
            format!("[exit {rc}, {:.1}s]", dur.as_secs_f64())
        };
        let body = if shown.trim().is_empty() {
            String::new()
        } else {
            format!("{}\n", shown.trim_end_matches('\n'))
        };
        let mut content = format!("{body}{tail}");
        let is_error = killed || rc != 0;
        let mut notice = None;
        if is_error {
            // Windows kills a program the loader refuses with an NTSTATUS and
            // no words at all, so the exit code is the only evidence. Unix
            // reports a signal instead and never takes this branch.
            if let Some(said) = sandbox::startup_refusal(rc) {
                content = format!("{}\n{said}", content.trim());
                notice = Some(said.to_string());
            } else if let Some(program) = sandbox::denied_program(&text) {
                notice = Some(self.startup_notice(&program));
            } else if let Some(said) = sandbox::refusal(policy, &text) {
                let notice_text = self.refusal_notice(said);
                content = format!("{}\n{notice_text}", content.trim());
                notice = Some(notice_text);
            }
        }
        #[cfg(target_os = "windows")]
        let _ = std::fs::remove_file(outfile.with_extension("cmd"));
        ToolOutput {
            content,
            is_error,
            notice,
            raw: is_error.then_some(text),
        }
    }

    /// The oneshot local environment (currently following mini-swe-agent):
    /// `sh -c` with five environment overrides, a 30 second timeout, the
    /// process group killed on timeout, and raw stdout+stderr for JSON.
    pub(crate) async fn oneshot_bash(&mut self, command: &Value) -> OneshotBash {
        let command = match command {
            Value::String(text) => text.clone(),
            Value::Array(items) => items
                .first()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => serde_json::to_string(other).unwrap_or_default(),
                })
                .unwrap_or_default(),
            Value::Object(map) => map.keys().next().cloned().unwrap_or_default(),
            other => {
                let kind = match other {
                    Value::Null => "NoneType",
                    Value::Bool(_) => "bool",
                    Value::Number(number) if number.is_f64() => "float",
                    Value::Number(_) => "int",
                    _ => "object",
                };
                return OneshotBash {
                    output: String::new(),
                    returncode: -1,
                    exception_info: format!(
                        "An error occurred while executing the command: '{kind}' object is not iterable"
                    ),
                };
            }
        };
        let root = self.workspace.root().to_path_buf();
        let tmp_dir = self.session_dir().join(".state").join("oneshot");
        let _ = std::fs::create_dir_all(&tmp_dir);
        self.bash_call += 1;
        let outfile = tmp_dir.join(format!("t{:03}_c{}.txt", self.turn, self.bash_call));
        let _ = std::fs::File::create(&outfile);
        let env_owned: Vec<(String, String)> = crate::oneshot::ENV
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        let env_refs: Vec<(&str, &str)> = env_owned
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        #[cfg(target_os = "windows")]
        let (program, argv): (String, Vec<String>) = {
            // cmd parses its own command line and does not undo the C runtime's
            // quoting, so the command goes to a batch file (ADR 19).
            let script = outfile.with_extension("cmd");
            if let Err(e) = write_windows_script(&script, &command) {
                return OneshotBash {
                    output: String::new(),
                    returncode: -1,
                    exception_info: format!(
                        "An error occurred while executing the command: cannot write the op script: {e}"
                    ),
                };
            }
            let _ = sandbox::permit_report(&root.to_string_lossy(), &[&script, &outfile]);
            (
                windows_shell().to_string(),
                vec![String::from("/C"), pearl_core::paths::display_path(&script)],
            )
        };
        #[cfg(not(target_os = "windows"))]
        let (program, argv): (String, Vec<String>) = (
            String::from("/bin/sh"),
            vec![String::from("-c"), command.clone()],
        );
        let policy = self.policy;
        self.ran_shell = true;
        self.committed = None;
        self.ensure_base_dirty();
        let root_text = root.to_string_lossy().into_owned();
        let spawned = sandbox::spawn_with_options(
            &program,
            &argv,
            policy,
            self.net,
            &root_text,
            SpawnOptions {
                scratch: None,
                env: &env_refs,
                new_session: true,
            },
            sandbox::Sink::File(&outfile),
        );
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => {
                let _ = std::fs::remove_file(&outfile);
                return OneshotBash {
                    output: String::new(),
                    returncode: -1,
                    exception_info: format!("An error occurred while executing the command: {e}"),
                };
            }
        };
        let limit = Duration::from_secs(crate::oneshot::COMMAND_TIMEOUT_SECS);
        let ending = self.weigh(&mut child, Some(limit)).await;
        let (returncode, exception_info) = match ending {
            Ok(Ending::Code(code)) => (
                code.unwrap_or(if cfg!(unix) { -9 } else { 1 }),
                String::new(),
            ),
            Ok(Ending::OutOfTime { .. }) => (
                -1,
                format!(
                    "An error occurred while executing the command: Command '{command}' timed out after {} seconds",
                    crate::oneshot::COMMAND_TIMEOUT_SECS
                ),
            ),
            Ok(Ending::Stopped { .. }) => (
                -1,
                String::from(
                    "An error occurred while executing the command: the human took this task away",
                ),
            ),
            Err(e) => (
                -1,
                format!("An error occurred while executing the command: {e}"),
            ),
        };
        let size = std::fs::metadata(&outfile).map(|m| m.len()).unwrap_or(0);
        let output = decode_output(&read_output_file(&outfile, size));
        let _ = std::fs::remove_file(&outfile);
        #[cfg(target_os = "windows")]
        let _ = std::fs::remove_file(outfile.with_extension("cmd"));
        // A program the Windows loader refused leaves an NTSTATUS and no
        // words at all: the sentence is the only thing that tells the model
        // what to do instead of trying the same command again.
        let exception_info = match sandbox::startup_refusal(returncode) {
            Some(said) if exception_info.is_empty() => String::from(said),
            _ => exception_info,
        };
        self.scope.invalidate();
        self.touch_dirty();
        if returncode != 0 {
            if let Some(said) = push_rejection(&output) {
                self.push_rejected = Some(said);
            }
        } else if push_landed(&output) {
            self.push_rejected = None;
        }
        OneshotBash {
            output,
            returncode,
            exception_info,
        }
    }

    /// The line the report carries when the OS refused a write: what was said,
    /// and what the policy allows, so the next move is to write where it
    /// permits rather than to try the same place again.
    fn refusal_notice(&self, said: &str) -> String {
        let allows = match self.policy {
            Policy::ReadOnly => String::from("the policy is read-only"),
            Policy::ScratchOnly => String::from("the policy is scratch-only"),
            _ => format!(
                "writes land under {} and the scratch roots",
                pearl_core::paths::display_path(self.workspace.root())
            ),
        };
        if allows == said {
            format!("sandbox: a write was refused; {allows}")
        } else {
            format!("sandbox: a write was refused ({said}); {allows}")
        }
    }

    /// The line the report carries when the machine refused to start a
    /// program at all. No policy opens this door, so the notice does not offer
    /// a place to write: it says whose work the refusal is.
    fn startup_notice(&self, program: &str) -> String {
        format!(
            "sandbox: {program} cannot start inside the sandbox -- a setuid program, a \
             nested sandbox and a terminal are not handed to a confined process; that \
             work is the human's, or CI's"
        )
    }

    /// Adopt paths another row left uncommitted as this row's own, so a
    /// Pearl-opened commit row commits exactly them: the commit tool commits
    /// the paths its own task touched, and a commit row has touched nothing
    /// else yet.
    pub fn adopt_paths(&mut self, paths: impl IntoIterator<Item = String>) {
        for path in paths {
            self.touch(path);
        }
    }

    /// The paths this task wrote, as git reported them. Named by task, so a
    /// report for an older row never picks up a later row's work.
    pub fn paths_of(&self, task: &str) -> Vec<String> {
        if task == self.task {
            self.touched.clone()
        } else {
            Vec::new()
        }
    }

    /// How many commits this task made through the commit tool, when any.
    pub fn commits_of(&self, task: &str) -> Option<u32> {
        (task == self.task && self.commits > 0).then_some(self.commits)
    }

    /// Whether this row's calls included a shell command.
    pub fn ran_shell(&self) -> bool {
        self.ran_shell
    }

    /// The rejection git printed when a push in this row was refused, if the
    /// last push the row attempted did not land.
    pub fn push_rejected(&self) -> Option<&str> {
        self.push_rejected.as_deref()
    }

    /// `read {"seq": N}`: one log entry by number, formatted like a file.
    /// The number is the only handle the model has; there is no path argument
    /// that reaches the log, and scope is not consulted (ADR 79).
    fn read_entry(&self, args: &Value) -> ToolOutput {
        if args.get("path").is_some() || args.get("paths").is_some() {
            return ToolOutput::err(
                "`read` takes either `seq` or `path`/`paths`, not both; say one or the other",
            );
        }
        let Some(seq) = args.get("seq").and_then(Value::as_u64) else {
            return ToolOutput::err("`seq` is an entry number");
        };
        let Some(store) = &self.store else {
            return ToolOutput::err("this launch has no log to read entries from");
        };
        let entry = match store.entry(seq) {
            Ok(Some(entry)) => entry,
            Ok(None) => {
                return ToolOutput::err(format!(
                    "not-found: no entry {seq} in this directory's log"
                ));
            }
            Err(why) => return ToolOutput::err(format!("could not read entry {seq}: {why}")),
        };
        let offset = args
            .get("offset")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        match pearl_tools::log_entry_lines(seq, &entry.content, offset, limit) {
            Ok(text) => ToolOutput::ok(text),
            Err(why) => ToolOutput::err(why.to_string()),
        }
    }

    /// Call a tool that only reads, taking the registry by shared reference so
    /// a round that asks for several of them can run them at once. `None`
    /// means the name is not one of these: a write, a shell command and a
    /// revert change the workspace, and their order is part of what they mean.
    pub async fn inspect(&self, name: &str, args: Value) -> Option<ToolOutput> {
        match name {
            "read" if args.get("seq").is_some() => Some(self.read_entry(&args)),
            "read" => Some(
                ReadTool {
                    workspace: &self.workspace,
                }
                .call(args)
                .await
                .unwrap_or_else(err),
            ),
            "search" => Some(
                SearchTool {
                    workspace: &self.workspace,
                    scope: self.scope.clone(),
                }
                .call(args)
                .await
                .unwrap_or_else(err),
            ),
            _ => None,
        }
    }

    /// Wait for the command, asking as it goes whether it is still wanted and
    /// whether it has run past its bound.
    ///
    /// The wait used to be `Child::wait`: a blocking syscall inside an async
    /// function, so a command that never ended stopped the run and no key
    /// could take it back. Asking instead of blocking is what makes both
    /// questions possible -- and the nap grows from a millisecond to
    /// twenty-five, so a command that answers at once costs one ask and a slow
    /// one costs forty asks a second rather than a thousand.
    async fn weigh(
        &self,
        child: &mut ConfinedChild,
        limit: Option<Duration>,
    ) -> std::io::Result<Ending> {
        let began = Instant::now();
        let mut nap = Duration::from_millis(1);
        loop {
            if let Some(code) = child.poll_code()? {
                return Ok(Ending::Code(code));
            }
            let asked = !self.still_wanted();
            let over = limit.is_some_and(|limit| began.elapsed() >= limit);
            if !asked && !over {
                tokio::time::sleep(nap).await;
                nap = (nap * 2).min(Duration::from_millis(25));
                continue;
            }
            let _ = child.kill();
            let give_up = Instant::now();
            while give_up.elapsed() < Duration::from_secs(2) {
                if child.poll_code()?.is_some() {
                    return Ok(if asked {
                        Ending::Stopped {
                            still_running: false,
                        }
                    } else {
                        Ending::OutOfTime {
                            still_running: false,
                        }
                    });
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            return Ok(if asked {
                Ending::Stopped {
                    still_running: true,
                }
            } else {
                Ending::OutOfTime {
                    still_running: true,
                }
            });
        }
    }
}

/// Whether `path` names `base` or lies below it, on the platform's spelling.
fn is_or_under(path: &str, base: &str) -> bool {
    let path = pearl_core::paths::relative(path);
    let base = pearl_core::paths::relative(base);
    path == base
        || path
            .strip_prefix(&base)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a path a row naming (relative, or absolute under a root) is the
/// repository-relative path git reported: equal, or a trailing path segment.
pub(crate) fn path_matches(own: &str, path: &str) -> bool {
    let own = pearl_core::paths::relative(own);
    let path = pearl_core::paths::relative(path);
    own == path
        || own
            .strip_suffix(&path)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

/// The rejection git printed when a push did not land, if this text is one.
/// Git's own vocabulary -- a `! [rejected]` ref line, or the closing
/// "failed to push some refs" -- not a guess from the command line.
fn push_rejection(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| {
        line.contains("[rejected]")
            || line.contains("failed to push some refs")
            || line.contains("(fetch first)")
            || line.contains("(non-fast-forward)")
            || line.contains("(stale info)")
    })?;
    let said: String = line.chars().take(160).collect();
    Some(if said.is_empty() {
        String::from("the remote refused the push")
    } else {
        said
    })
}

/// Whether a shell capture shows a push that landed, so a rejection earlier
/// in the same row is not carried to `after_row`.
fn push_landed(text: &str) -> bool {
    text.contains("Everything up-to-date")
        || (text
            .lines()
            .any(|line| line.trim_start().starts_with("To "))
            && text.lines().any(|line| line.contains("->")))
}

fn err(e: pearl_tools::ToolError) -> ToolOutput {
    ToolOutput::err(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn find_bash_never_returns_an_msys_unreadable_extended_path() {
        if let Some(found) = find_bash() {
            assert!(
                !found.starts_with(r"\\?\"),
                "MSYS2 cannot execute an extended program path: {found}"
            );
        }
    }

    #[test]
    fn truncate_middle_keeps_head_and_tail() {
        let text = "abcdefghij";
        assert_eq!(truncate_middle(text, 0, "/tmp/out"), text);
        assert_eq!(truncate_middle(text, 20, "/tmp/out"), text);
        assert_eq!(
            truncate_middle(text, 6, "/tmp/out"),
            "abc\n…[4 chars truncated; full output: /tmp/out]…\nhij"
        );
        assert_eq!(
            truncate_middle(text, 6, ""),
            "abc\n…[4 chars truncated]…\nhij"
        );
    }

    #[test]
    fn given_invalid_utf8_when_output_is_decoded_then_the_words_are_kept() {
        let text = decode_output(b"hello \xff world\n");
        assert!(text.contains("hello"), "{text:?}");
        assert!(text.contains("world"), "{text:?}");
    }

    #[test]
    fn parse_timeout_matches_python_int_float() {
        assert_eq!(parse_timeout(&json!(5)), Ok(5));
        assert_eq!(parse_timeout(&json!(5.9)), Ok(5));
        assert_eq!(parse_timeout(&json!(" 7.8 ")), Ok(7));
        assert_eq!(parse_timeout(&json!(true)), Ok(1));
        assert_eq!(parse_timeout(&json!("abc")), Err(()));
        assert_eq!(parse_timeout(&json!(null)), Err(()));
    }

    #[test]
    fn a_large_output_file_keeps_its_head_and_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");
        let mut content = vec![b'a'; 2_000_000];
        content.extend(std::iter::repeat_n(b'b', 2_000_001));
        std::fs::write(&path, &content).unwrap();
        let raw = read_output_file(&path, content.len() as u64);
        let marker = format!(
            "\n…[1 bytes omitted here; full output: {}]…\n",
            path.display()
        );
        assert_eq!(raw.len(), 4_000_000 + marker.len());
        assert!(String::from_utf8_lossy(&raw).contains("bytes omitted here"));
    }

    #[tokio::test]
    async fn normal_bash_writes_its_output_file_and_suffix() {
        let root = tempfile::tempdir().unwrap();
        let session = tempfile::tempdir().unwrap();
        let mut tools =
            ToolRegistry::new(root.path(), Policy::WorkspaceWrite).with_session(session.path());
        tools.set_turn(2);
        let out = tools
            .call("bash", json!({"command": "printf 'hi\\n'"}))
            .await;
        assert!(out.content.starts_with("hi\n"), "{:?}", out.content);
        assert!(out.content.ends_with("s]"), "{:?}", out.content);
        assert!(out.content.contains("[exit 0,"), "{:?}", out.content);
        assert!(session.path().join("log/outputs/t002_c1.txt").is_file());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn normal_bash_bounds_the_shown_output_but_keeps_the_file() {
        let root = tempfile::tempdir().unwrap();
        let session = tempfile::tempdir().unwrap();
        let mut tools =
            ToolRegistry::new(root.path(), Policy::WorkspaceWrite).with_session(session.path());
        let out = tools
            .call("bash", json!({"command": "yes a | head -c 50000"}))
            .await;
        assert!(
            out.content.contains("chars truncated; full output:"),
            "the large output was not truncated: {out:?}"
        );
        assert!(
            out.content.chars().count() < 11_000,
            "the shown output exceeded its 10,000-char bound: {}",
            out.content.chars().count()
        );
        let file = session.path().join("log/outputs/t000_c1.txt");
        assert!(
            file.is_file() && std::fs::metadata(&file).unwrap().len() >= 50_000,
            "the full output file was not kept at {}",
            file.display()
        );
    }

    #[tokio::test]
    async fn normal_bash_validates_timeout() {
        let root = tempfile::tempdir().unwrap();
        let session = tempfile::tempdir().unwrap();
        let mut tools =
            ToolRegistry::new(root.path(), Policy::WorkspaceWrite).with_session(session.path());
        let out = tools
            .call("bash", json!({"command": "true", "timeout_s": 0}))
            .await;
        assert_eq!(
            out.content,
            "bash: timeout_s must be between 1 and 86400 seconds, got 0; the command was not run"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn oneshot_bash_returns_raw_output_and_code() {
        let root = tempfile::tempdir().unwrap();
        let session = tempfile::tempdir().unwrap();
        let mut tools =
            ToolRegistry::new(root.path(), Policy::WorkspaceWrite).with_session(session.path());
        let out = tools.oneshot_bash(&json!("printf 'hi\\n'; exit 3")).await;
        assert_eq!(out.returncode, 3);
        assert_eq!(out.output, "hi\n");
        assert!(out.exception_info.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn given_a_windows_path_when_it_matches_then_separators_and_case_do_not_matter() {
        assert!(path_matches("src\\main.rs", "src/main.rs"));
        assert!(path_matches("C:\\work\\src\\main.rs", "src/main.rs"));
        assert!(!path_matches("src/other.rs", "src/main.rs"));
    }

    #[test]
    fn a_submodule_path_check_respects_directory_boundaries() {
        assert!(is_or_under("vendor/sub", "vendor/sub"));
        assert!(is_or_under("vendor/sub/src/lib.rs", "vendor/sub"));
        assert!(!is_or_under("vendor/submarine/x.rs", "vendor/sub"));
        assert!(!is_or_under("vendor", "vendor/sub"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_submodule_and_touch_keys_fold_case_and_slashes() {
        assert!(is_or_under("Vendor\\Sub\\src\\lib.rs", "vendor/sub"));
        assert!(same_path(
            Path::new(r"\\?\C:\Work\Repo"),
            Path::new(r"c:/work/repo/")
        ));
    }
}
