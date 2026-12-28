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
use pearl_sandbox::{ConfinedChild, Network, Policy};
use pearl_tools::{EditTool, ReadTool, Scope, SearchTool, Tool, ToolOutput, Workspace, WriteTool};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => {
            #[cfg(windows)]
            {
                let key = |p: &Path| {
                    crate::paths::plain(&p.to_string_lossy())
                        .replace('/', "\\")
                        .trim_end_matches('\\')
                        .to_lowercase()
                };
                key(a) == key(b)
            }
            #[cfg(not(windows))]
            {
                a == b
            }
        }
    }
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

/// A fresh scratch file one shell call's output lands in.
///
/// It must never be a fixed name in the workspace: a command (or the model)
/// that creates a directory called `.pearl-out` would otherwise make every
/// later shell call fail with `Is a directory` before the shell could start.
/// Each call takes the next name and opens it with `create_new`, so an
/// existing file or directory at one name is skipped rather than reused.
///
/// On Unix the capture lives in the OS temp directory and the child only
/// inherits its open handle. On Windows `cmd` needs a real path for its
/// redirection and parses the command line itself, so the capture is a unique
/// `.pearl-out-<pid>-<n>` in the workspace root -- already ignored by
/// `.pearl-*` -- and never the fixed `.pearl-out`. The file is removed when
/// this guard drops, on every exit path including a timeout.
struct Capture {
    path: PathBuf,
    script: Option<PathBuf>,
}

impl Capture {
    fn new(root: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = {
            #[cfg(target_os = "windows")]
            {
                root.to_path_buf()
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = root;
                std::env::temp_dir()
            }
        };
        for _ in 0..256 {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!(".pearl-out-{}-{n}", std::process::id()));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(_) => return Ok(Self { path, script: None }),
                Err(e)
                    if e.kind() == std::io::ErrorKind::AlreadyExists
                        || e.kind() == std::io::ErrorKind::IsADirectory =>
                {
                    continue;
                }
                Err(e) => {
                    return Err(std::io::Error::new(
                        e.kind(),
                        format!("{}: {e}", path.display()),
                    ));
                }
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("no unused capture name was available in {}", dir.display()),
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// On Windows the command goes into a batch file because `cmd` parses the
    /// raw command line and does not undo the C runtime's quoting (ADR 19).
    /// The script shares the capture's unique stem, so neither is ever the
    /// fixed `.pearl-out` name a model can collide with.
    #[cfg(target_os = "windows")]
    fn write_script(&mut self, command: &str) -> std::io::Result<PathBuf> {
        use std::io::Write as _;
        let script = self.path.with_extension("cmd");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&script)?;
        // `cmd` reads a batch file in the active code page while the command
        // arrives as UTF-8. Switch the interpreter to UTF-8 before the command
        // line, or a Chinese Windows reads every non-ASCII byte as CP936.
        // A model writes the command with the newlines it saw in its own
        // context. `cmd` reads a batch file line by line and expects CRLF, so
        // every embedded newline is folded to the batch file's own ending.
        let command = command.replace("\r\n", "\n").replace('\n', "\r\n");
        file.write_all(format!("@echo off\r\nchcp 65001 >NUL 2>NUL\r\n{command}\r\n").as_bytes())?;
        self.script = Some(script.clone());
        Ok(script)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(script) = &self.script {
            let _ = std::fs::remove_file(script);
        }
    }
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
    /// The longest a command may run, from the human's settings. `None` is a
    /// launch that asked for no bound.
    limit: Option<Duration>,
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
    /// The conversation log, so `read {"seq": N}` can resolve a folded
    /// output's entry number (ADR 79). It is the same log for every line in
    /// this conversation and never follows a worktree root.
    store: Option<pearl_log::Store>,
}

impl ToolRegistry {
    pub fn new(root: impl AsRef<std::path::Path>, policy: Policy) -> Self {
        let root = root.as_ref();
        let home_scope = Scope::new(root);
        let home_key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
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
            limit: None,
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
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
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
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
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
            .or_insert_with(|| Arc::new(pearl_git::worktree::gitlink_paths(root)))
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
            limit: self.limit,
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

    /// Attach the conversation log this launch reads entries from, so a fold
    /// line's `[seq N]` is a real handle the model can call `read` on.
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

    /// The longest a shell command may run. A bound is not this tool's
    /// opinion about a build: it is the human's setting, read here because
    /// the wait is where a command that never ends has to be given up on.
    pub fn with_limit(mut self, limit: Option<Duration>) -> Self {
        self.limit = limit;
        self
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
        let key = relative_key(&path);
        if !self.touched.iter().any(|seen| relative_key(seen) == key) {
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

    /// The tool specs offered to the model: read, search, and the writers
    /// when the policy allows a write. A read-only launch is not offered a
    /// tool that would only refuse it.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = vec![
            ToolSpec::new(
                "read",
                "Read text files under the workspace root as numbered lines. Pass `paths` to read several in one call. Pass `seq` to read one entry from this directory's log by its number instead of a file path.",
                json!({"type":"object","properties":{"path":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}},"seq":{"type":"integer"},"offset":{"type":"integer"},"limit":{"type":"integer"}}}),
            ),
            ToolSpec::new(
                "look",
                "Look again at a picture this row carries; pass its `label` or `name`.",
                json!({"type":"object","properties":{"label":{"type":"string"},"name":{"type":"string"}}}),
            ),
            ToolSpec::new(
                "search",
                "Find literal text across the workspace as path:line:text; optional `path`, `glob` (`*.rs` by file name; `crates/**/*.rs` by path), `ignore_case`. Honors .gitignore and skips ignored directories.",
                json!({"type":"object","properties":{"text":{"type":"string"},"path":{"type":"string"},"glob":{"type":"string"},"ignore_case":{"type":"boolean"}},"required":["text"]}),
            ),
        ];
        if self.policy != Policy::ReadOnly {
            specs.push(ToolSpec::new(
                "edit",
                "Replace unique anchors in a file, atomically; pass `edits` to batch changes.",
                json!({"type":"object","properties":{"path":{"type":"string"},"anchor":{"type":"string"},"replacement":{"type":"string"},"edits":{"type":"array","items":{"type":"object","properties":{"anchor":{"type":"string"},"replacement":{"type":"string"}},"required":["anchor","replacement"]}}},"required":["path"]}),
            ));
            specs.push(ToolSpec::new(
                "write",
                "Write a whole file at a path from the workspace root (a relative name, or an absolute path inside the root).",
                json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
            ));
        }
        specs.push(ToolSpec::new(
            "bash",
            BASH_ABOUT,
            json!({"type":"object","properties":{"command":{"type":"string"},"timeout_s":{"type":"integer","description":"seconds before the command is killed (default 120, max 600)"}},"required":["command"]}),
        ));
        if self.policy != Policy::ReadOnly {
            specs.push(ToolSpec::new(
                "commit",
                &commit_about(&self.workspace.root()),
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

    /// Run a shell command confined by the policy, capturing its output so the
    /// model can read it. What changed is asked of git afterwards.
    async fn bash(&mut self, args: Value) -> ToolOutput {
        let Some(command) = args.get("command").and_then(|v| v.as_str()) else {
            return ToolOutput::err("bash needs a command");
        };
        let cap = self
            .limit
            .unwrap_or_else(|| Duration::from_secs(BASH_MAX_SECS));
        let asked = args.get("timeout_s").and_then(Value::as_u64);
        let seconds = asked
            .map(|s| s.clamp(1, BASH_MAX_SECS))
            .unwrap_or(BASH_DEFAULT_SECS);
        let limit = Some(Duration::from_secs(seconds).min(cap));
        let policy = self.policy;
        self.ran_shell = true;
        self.committed = None;
        self.ensure_base_dirty();

        let mut capture = match Capture::new(self.workspace.root()) {
            Ok(capture) => capture,
            Err(e) => return ToolOutput::err(format!("cannot create the shell capture: {e}")),
        };
        let mut output = self
            .run_capturing(command, &mut capture, policy, limit)
            .await;
        let bytes = std::fs::read(capture.path()).unwrap_or_default();
        let text = decode_output(&bytes);
        // A push the remote refused is git's own fact, read off its words
        // rather than off the command the shell was handed: the row that
        // pushed and lost the race left its commits here, and `after_row`
        // queues one retry row for them.
        if output.is_error {
            if let Some(said) = push_rejection(&text) {
                self.push_rejected = Some(said);
            }
        } else if push_landed(&text) {
            self.push_rejected = None;
        }
        drop(capture);
        self.scope.invalidate();
        self.touch_dirty();

        const LIMIT: usize = 8000;
        const EDGE: usize = 3200;
        // A failed command keeps its whole capture before the middle is
        // dropped for the model: the capture file is removed above, so once
        // the middle is cut no copy of it is left for the failures log. A
        // command that worked pays nothing for this.
        let whole = output.is_error.then(|| text.clone());
        let head = output.content.clone();
        let text = if text.len() > LIMIT {
            let head = floor(&text, EDGE);
            let tail = ceil(&text, text.len() - EDGE);
            format!(
                "{}\n… {} bytes omitted …\n{}",
                &text[..head],
                tail.saturating_sub(head),
                &text[tail..]
            )
        } else {
            text
        };
        output.content = if text.trim().is_empty() {
            head.clone()
        } else {
            format!("{head}\n{}", text.trim_end())
        };
        if let Some(whole) = whole {
            output.raw = Some(if whole.trim().is_empty() {
                head
            } else {
                format!("{head}\n{}", whole.trim_end())
            });
        }
        if output.is_error {
            if let Some(program) = sandbox::denied_program(&output.content) {
                output.notice = Some(self.startup_notice(&program));
            } else if let Some(said) = sandbox::refusal(policy, &output.content) {
                let notice = self.refusal_notice(said);
                output.content = format!("{}\n{notice}", output.content.trim());
                output.notice = Some(notice);
            }
        }
        output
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
                crate::paths::display(self.workspace.root())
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

    /// Run the command with its output captured to `capture`.
    async fn run_capturing(
        &self,
        command: &str,
        capture: &mut Capture,
        policy: Policy,
        limit: Option<Duration>,
    ) -> ToolOutput {
        #[cfg(target_os = "windows")]
        {
            let script = match capture.write_script(command) {
                Ok(script) => script,
                Err(e) => return ToolOutput::err(format!("cannot write the op script: {e}")),
            };
            if policy != Policy::WorkspaceWrite {
                let _ = sandbox::permit_report(
                    &self.workspace.root().to_string_lossy(),
                    &[&script, capture.path()],
                );
            }
            let named = |p: &std::path::Path| {
                if p.parent()
                    .is_some_and(|parent| same_path(parent, self.workspace.root()))
                {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string_lossy().into_owned())
                } else {
                    format!("\"{}\"", p.display())
                }
            };
            let ran = format!("{} > {} 2>&1", named(&script), named(capture.path()));
            return self
                .bash_into(&ran, sandbox::Sink::None, policy, limit)
                .await;
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.bash_into(command, sandbox::Sink::File(capture.path()), policy, limit)
                .await
        }
    }

    /// The platform's shell, run in the workspace, its words going to `sink`
    /// and never to the terminal the human is reading.
    async fn bash_into(
        &self,
        command: &str,
        sink: sandbox::Sink<'_>,
        policy: Policy,
        limit: Option<Duration>,
    ) -> ToolOutput {
        let root = self.workspace.root().to_string_lossy().into_owned();
        #[cfg(target_os = "windows")]
        let (program, argv) = ("cmd", vec!["/C".to_string(), command.to_string()]);
        #[cfg(not(target_os = "windows"))]
        let (program, argv) = ("sh", vec!["-c".to_string(), command.to_string()]);
        let spawned =
            sandbox::spawn_with_scratch(program, &argv, policy, self.net, &root, None, sink);
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => return ToolOutput::err(format!("could not spawn: {e}")),
        };
        let ended = self.weigh(&mut child, limit).await;
        match ended {
            Ok(Ending::Code(code)) => {
                let code = code.unwrap_or(0);
                let words = match sandbox::startup_refusal(code) {
                    Some(said) => format!("exit {code}: {said}"),
                    None => format!("exit {code}"),
                };
                ToolOutput {
                    content: words,
                    is_error: code != 0,
                    notice: None,
                    raw: None,
                }
            }
            Ok(Ending::OutOfTime { still_running }) => {
                let bound = match limit {
                    Some(limit) => format!("{}s", limit.as_secs()),
                    None => String::from("its bound"),
                };
                ToolOutput::err(format!(
                    "stopped: the command ran past {bound}{}",
                    if still_running {
                        ", and this machine refused to stop it -- it is still running"
                    } else {
                        ""
                    }
                ))
            }
            Ok(Ending::Stopped { .. }) => {
                ToolOutput::err(String::from("stopped: the human took this task away"))
            }
            Err(e) => ToolOutput::err(format!("wait failed: {e}")),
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

/// Default and hard per-command bounds.
const BASH_DEFAULT_SECS: u64 = 120;
const BASH_MAX_SECS: u64 = 600;

/// What the shell tool tells the model about the shell it is talking to.
///
/// The platform's own utilities are named because the others cannot start:
/// an MSYS program is ended by the loader inside the sandbox before it prints
/// a word, and a model that reaches for `cat` three times learns nothing from
/// three empty captures.
#[cfg(windows)]
const BASH_ABOUT: &str = "Run a shell command in the workspace (cmd.exe on Windows), confined by the sandbox policy; use cmd and git.";
#[cfg(not(windows))]
const BASH_ABOUT: &str = "Run a shell command in the workspace (sh on Unix), confined by the sandbox policy. Returns its exit code and output.";

/// What the commit tool tells the model about writing a message. The full
/// house prompt stays on disk and is read only when a commit is actually
/// written, so its bytes are not resent in every request's tool schemas.
fn commit_about(root: &Path) -> String {
    let mut base = String::from(
        "Commit the paths this row changed in its worktree; unrelated dirty or staged files are left alone. Pass the commit `message`, written in the repository's style.",
    );
    if root.join("ci").join("commit-message-prompt.md").is_file() {
        base.push_str(" The style lives in ci/commit-message-prompt.md.");
    }
    base
}

/// The spelling two workspace-relative names share: forward slashes, and on
/// Windows the case the filesystem folds.
fn relative_key(value: &str) -> String {
    let value = value.trim_start_matches("./");
    #[cfg(windows)]
    {
        crate::paths::plain(value).replace('\\', "/").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        value.to_string()
    }
}

/// Whether `path` names `base` or lies below it, on the platform's spelling.
fn is_or_under(path: &str, base: &str) -> bool {
    let path = relative_key(path);
    let base = relative_key(base);
    path == base
        || path
            .strip_prefix(&base)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a path a row naming (relative, or absolute under a root) is the
/// repository-relative path git reported: equal, or a trailing path segment.
pub(crate) fn path_matches(own: &str, path: &str) -> bool {
    let own = relative_key(own);
    let path = relative_key(path);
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

/// Decode a shell capture as text.
///
/// The bytes are usually UTF-8. Windows `cmd` writes its own messages and
/// builtin output in the OEM code page, so a Chinese Windows produces GBK
/// bytes that `read_to_string` rejects; trying UTF-8 first and then the OEM
/// code page keeps the words instead of returning an empty capture.
fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return normalize_capture(text);
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
        let len = bytes.len().min(i32::MAX as usize) as i32;
        let needed = unsafe {
            MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0)
        };
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let wrote = unsafe {
                MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), needed)
            };
            if wrote > 0 {
                return normalize_capture(&String::from_utf16_lossy(&wide[..wrote as usize]));
            }
        }
    }
    normalize_capture(&String::from_utf8_lossy(bytes))
}

/// Shells on Windows end their lines with CRLF; the model reads LF.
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

fn err(e: pearl_tools::ToolError) -> ToolOutput {
    ToolOutput::err(e.to_string())
}

/// The largest whole-character boundary at or below `at`.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The smallest whole-character boundary at or above `at`.
fn ceil(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at < text.len() && !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shell_capture_gets_a_fresh_name_and_cleans_up() {
        let root = tempfile::tempdir().unwrap();
        let first = Capture::new(root.path()).unwrap();
        let second = Capture::new(root.path()).unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().is_file());
        assert!(second.path().is_file());
        let first_path = first.path().to_path_buf();
        let second_path = second.path().to_path_buf();
        drop(first);
        drop(second);
        assert!(
            !first_path.exists(),
            "the guard left its capture behind: {}",
            first_path.display()
        );
        assert!(
            !second_path.exists(),
            "the guard left its capture behind: {}",
            second_path.display()
        );
    }

    #[test]
    fn given_invalid_utf8_when_a_capture_is_decoded_then_the_words_are_kept() {
        let text = decode_output(b"hello \xff world\n");
        assert!(text.contains("hello"), "{text:?}");
        assert!(text.contains("world"), "{text:?}");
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
        assert_eq!(relative_key("Vendor\\Sub\\x.rs"), "vendor/sub/x.rs");
        assert_eq!(relative_key("./a/b"), "a/b");
        assert_eq!(
            relative_key(r"\\?\C:\Work\Src\Main.rs"),
            "c:/work/src/main.rs"
        );
        assert!(same_path(
            Path::new(r"\\?\C:\Work\Repo"),
            Path::new(r"c:/work/repo/")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn embedded_newlines_in_a_windows_script_become_crlf() {
        let root = tempfile::tempdir().unwrap();
        let mut capture = Capture::new(root.path()).unwrap();
        let script = capture.write_script("echo one\necho two").unwrap();
        let written = std::fs::read_to_string(script).unwrap();
        assert!(written.contains("echo one\r\necho two\r\n"), "{written:?}");
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn unix_keys_keep_case_and_backslashes_distinct() {
        assert_ne!(relative_key("Crates/A"), relative_key("crates/a"));
        assert_ne!(relative_key("a\\b"), relative_key("a/b"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn a_unix_capture_does_not_live_in_the_workspace() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".pearl-out")).unwrap();
        let capture = Capture::new(root.path()).unwrap();
        assert!(
            !capture.path().starts_with(root.path()),
            "the capture landed in the worktree: {}",
            capture.path().display()
        );
        assert!(capture.path().is_file());
    }
}
