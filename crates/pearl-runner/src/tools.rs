//! tools --- the agent's hands: read, edit, write, bash, under one policy.
//!
//! A registry binds a workspace (so file edits are revertible from the log),
//! a sandbox policy (so bash is confined), and possibly the launch's write
//! lane (so a line that is not writing the trunk waits its turn).
//! The loop calls `call` with a tool name and JSON arguments; the result is
//! text the model reads on the next round.

use pearl_core::{NodeId, NodeState, Queue};
use pearl_provider::ToolSpec;
use pearl_runtime::{LaneWait, WriteGuard, WriteLane};
use pearl_sandbox as sandbox;
use pearl_sandbox::{ConfinedChild, Network, Policy};
use pearl_tools::{
    EditTool, Ops, Own, ReadTool, Scope, SearchTool, Tool, ToolOutput, Workspace, WriteTool,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often a waiting row says again in its report who holds the write lane.
/// It is not a bound on the wait: a bound here handed the round back to the
/// model as a failed call, and the model's only next move was the same call
/// again, so three rounds were bought to be told the same sentence.
const WRITE_WAIT: Duration = Duration::from_secs(60);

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

/// The tools one runner may call, bound to a workspace and a policy.
pub struct ToolRegistry {
    workspace: Workspace,
    policy: Policy,
    /// Where the shell may reach. The human's flag for this launch, never a
    /// setting and never the model's to ask for.
    net: Network,
    /// The writes that can be taken back. Shared with the surface, so the
    /// human's undo does not wait on the loop or ask the model.
    ops: Ops,
    /// The task whose calls these are, so a file report can be per row. Empty
    /// when the caller does not say, which is every caller that is not the
    /// runner.
    task: String,
    /// Every task in this line of work, so a sibling row's write is not
    /// mistaken for another line's. Empty until a runner binds a topic.
    topic_tasks: Vec<String>,
    /// Pearl's own state inside the workspace: the log and its claim.
    /// A baseline leaves these alone, so an undo of a command cannot rewind
    /// the conversation that recorded it.
    own: Own,
    /// The row whose calls these are, when a row is running them. A shell
    /// command is the one thing in a round that cannot be walked away from
    /// between calls, so the wait asks the row whether it is still wanted.
    row: Option<(Queue, NodeId)>,
    /// The longest a command may run, from the human's settings. `None` is a
    /// launch that asked for no bound.
    limit: Option<Duration>,
    /// This line's own scratch, for commands that do not hold the write lane.
    scratch: Option<PathBuf>,
    /// The launch's one write lane, shared by every forked registry.
    lane: Option<WriteLane>,
}

impl ToolRegistry {
    pub fn new(root: impl AsRef<std::path::Path>, policy: Policy) -> Self {
        let ops = Ops::new();
        // One store for both halves of an undo: a shell op's before-snapshot
        // and a write's are the same bytes, so they wait in the same place.
        let workspace = match ops.snapshots() {
            Some(snapshots) => Workspace::new(root).with_snapshots(snapshots),
            None => Workspace::new(root),
        };
        Self {
            workspace,
            policy,
            net: Network::Loopback,
            ops,
            task: String::new(),
            topic_tasks: Vec::new(),
            own: Own::new(),
            row: None,
            limit: None,
            scratch: None,
            lane: None,
        }
    }

    /// Give this line its own scratch root. A line that does not hold the
    /// write lane may build and test there, and two lines cannot read each
    /// other's captures or intermediate files.
    pub fn with_scratch(mut self, root: impl AsRef<std::path::Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        let _ = std::fs::create_dir_all(&root);
        self.scratch = Some(root);
        self
    }

    pub fn scratch(&self) -> Option<&std::path::Path> {
        self.scratch.as_deref()
    }

    /// Share the launch's write lane. With one, an `edit`, a `write` or a
    /// command that may write waits its turn instead of racing the trunk.
    pub fn with_lane(mut self, lane: WriteLane) -> Self {
        self.lane = Some(lane);
        self
    }

    /// A second registry for another line, sharing the workspace, the ledger
    /// and the write lane. Its task, row and activity are its own.
    pub fn fork(&self) -> Self {
        let mut forked = Self::new(self.workspace.root(), self.policy)
            .with_net(self.net)
            .with_scope(self.scope())
            .with_limit(self.limit);
        forked.own = self.own.clone();
        forked.topic_tasks = self.topic_tasks.clone();
        forked.lane = self.lane.clone();
        forked
    }

    /// A registry for a line that shares this launch but does not own the
    /// trunk yet: scratch-only until a call takes the write lane.
    pub fn fork_line(&self, scratch: impl AsRef<std::path::Path>) -> Self {
        let mut forked = self.fork().with_scratch(scratch);
        forked.policy = Policy::ScratchOnly;
        forked
    }

    /// Say where this launch's shell may reach. A launch nobody told keeps
    /// the loopback.
    pub fn with_net(mut self, net: Network) -> Self {
        self.net = net;
        self
    }

    /// Share one discovery scope with the surface. Every tool that walks
    /// the tree reads the same object the human edits with a key.
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.ops = self.ops.with_scope(scope);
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

    /// The name a wait puts in the row's report: the row's title when there
    /// is one, the task id otherwise. A reader should know who holds the lane.
    fn who(&self) -> String {
        match &self.row {
            Some((queue, id)) => queue
                .get(*id)
                .map(|n| n.title.clone())
                .unwrap_or_else(|| id.to_string()),
            None => self.task.clone(),
        }
    }

    /// Permission to write the trunk. A launch on its own keeps its original
    /// policy; a line in a shared launch starts scratch-only and is handed
    /// `WorkspaceWrite` for the one call that holds the lane.
    async fn write_access(&self) -> Result<(Option<WriteGuard>, Policy), String> {
        let base = self.policy;
        if base != Policy::ScratchOnly {
            return Ok((None, base));
        }
        let Some(lane) = self.lane.as_ref() else {
            return Ok((None, base));
        };
        let (queue, id) = self.row.clone().unwrap_or_else(|| {
            let row = Queue::new();
            let (id, _) = row.append(self.who());
            let _ = row.start(id);
            (row, id)
        });
        match lane.acquire(&queue, id, self.who(), WRITE_WAIT).await {
            Ok(guard) => Ok((Some(guard), Policy::WorkspaceWrite)),
            Err(LaneWait::Cancelled) => Err(String::from("stopped: this row is no longer running")),
            // No clock ends this wait (ADR 130): the lane is held until the
            // writer lets go or the human takes this row away.
            Err(LaneWait::TimedOut(at)) => Err(format!(
                "stopped: waited {at:?} for the write lane; another line is still writing the trunk"
            )),
        }
    }

    /// Commit this line of work, and only this line of work.
    ///
    /// The paths come from the ledger, not from the tree: a line that played
    /// safe by naming its own paths in a `git add` had no commit to make once a
    /// path was shared, so it made none. The commit is built through a scratch
    /// index, so the repository's own index is untouched and no dirty file of
    /// another line can ride along.
    async fn commit_own(&mut self, args: Value) -> ToolOutput {
        let root = self.workspace.root().to_path_buf();
        let own = self.own_tasks();
        let mut paths: Vec<String> = Vec::new();
        for task in &own {
            for path in self.ops.paths_of(task, &root) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        // Pearl's own state is never the human's work to commit.
        paths.retain(|path| !self.is_our_state(std::path::Path::new(path)));
        if paths.is_empty() {
            return ToolOutput::ok(String::from(
                "nothing to commit: this line of work has written no path",
            ));
        }
        let message = args
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| self.commit_message(&paths));
        match pearl_tools::commit::commit_paths(&root, &paths, &message) {
            Ok(done) if done.empty => ToolOutput::ok(format!(
                "nothing to commit: {} path(s) of this line already match HEAD",
                paths.len()
            )),
            Ok(done) => ToolOutput::ok(format!(
                "committed {} path(s) as {}: {}",
                done.paths.len(),
                done.head.unwrap_or_default(),
                done.paths.join(", ")
            )),
            Err(e) => ToolOutput::err(format!("cannot commit this line's paths: {e}")),
        }
    }

    /// The message a commit made without one names the work it belongs to, so
    /// the log says whose commit this is without anyone having to guess.
    fn commit_message(&self, paths: &[String]) -> String {
        let who = if self.task.is_empty() {
            String::from("pearl")
        } else {
            self.task.clone()
        };
        let first = paths.first().map(String::as_str).unwrap_or("nothing");
        let more = paths.len().saturating_sub(1);
        if more == 0 {
            format!("{who}: {first}")
        } else {
            format!("{who}: {first} and {more} more")
        }
    }

    /// The workspace the file tools act on, for revert and snapshots.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// An edit or a write, with the file's two sides recorded so `z` reaches
    /// it. A file tool that failed changed nothing, and recording it would
    /// leave an undo that does nothing.
    async fn file_tool(&mut self, name: &str, args: Value, policy: Policy) -> ToolOutput {
        // The shell is confined by the OS; a file tool writes inside this
        // process, so the same policy has to be kept here by the tool itself.
        // Without this a read-only launch could still write, which makes the
        // policy a promise the screen prints and the code does not keep.
        if policy == Policy::ReadOnly || policy == Policy::ScratchOnly {
            let (said, content) = if policy == Policy::ScratchOnly {
                (
                    "this line may write only in its own scratch",
                    "scratch-only: this line may write only in its own scratch; the shared tree needs the write lane",
                )
            } else {
                (
                    "the policy is read-only",
                    "read-only: this launch does not write files",
                )
            };
            let notice = self.refusal_notice(said);
            return ToolOutput {
                content: format!("{content}\n{notice}"),
                is_error: true,
                notice: Some(notice),
            };
        }
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let path = self.workspace.root().join(&rel);
        // The ledger knows whose write is whose; the filesystem does not.
        // Refuse before reading or writing, so another line's uncommitted
        // work survives untouched, and say what can separate the two lines.
        if self
            .ops
            .written_elsewhere(self.workspace.root(), &path, &self.own_tasks())
        {
            return ToolOutput {
                content: format!("conflict: {rel} is another line's file"),
                is_error: true,
                notice: Some(format!("write refused: another line already wrote {rel}")),
            };
        }
        let before = std::fs::read(&path).ok();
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
        // A refused write comes back as the filesystem's own words rather than
        // the shell's, so it is read here too: the human learns the ground was
        // the limit, not that the tool is broken.
        if output.is_error {
            // The tool that refuses says which of two ways the path was wrong,
            // and the person reading the report is owed the same distinction: a
            // path that climbs out is not a path that was written from the root
            // of the filesystem. Until this was read here, a path outside the
            // workspace was refused in silence -- the model retried, the human
            // was told nothing, and the row simply failed to write.
            let said = if output.content.contains("escapes the root") {
                Some("outside the workspace")
            } else if policy == Policy::ReadOnly {
                Some("the policy is read-only")
            } else if policy == Policy::ScratchOnly {
                Some("this line may write only in its own scratch")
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
            let after = std::fs::read(&path).unwrap_or_default();
            let op = self.ops.next_op();
            self.ops.record_file(
                op,
                self.task.clone(),
                format!("{name} {}", self.workspace.label(&rel)),
                path,
                before,
                after,
            );
        }
        output
    }

    /// The workspace root the tools act inside, for callers that copy it.
    pub fn root(&self) -> &std::path::Path {
        self.workspace.root()
    }

    /// The paths that are pearl's own rather than the human's work. Shared,
    /// so a child's log is named once and every baseline afterwards leaves it
    /// alone -- including the parent's, which shares the directory.
    pub fn own(&self) -> &Own {
        &self.own
    }

    /// The discovery scope shared with the surface.
    pub fn scope(&self) -> Scope {
        self.ops.scope().clone()
    }

    /// The sandbox policy its bash calls run under.
    pub fn policy(&self) -> Policy {
        self.policy
    }

    /// The network its bash calls run under.
    pub fn net(&self) -> Network {
        self.net
    }

    /// Say which task the next calls belong to, so the ledger can report what
    /// one row touched rather than everything the run did.
    pub fn for_task(&mut self, task: impl Into<String>) {
        self.task = task.into();
    }

    /// Say which rows share this line's ledger. A write by a row outside this
    /// set belongs to another line of work, and a file tool must not walk over
    /// it; a sibling row's write is this line's own.
    pub fn for_tasks(&mut self, tasks: Vec<String>) {
        self.topic_tasks = tasks;
    }

    /// The rows whose writes belong to this line. A sibling row's file is
    /// ours to commit; another topic's is not ours to touch.
    fn own_tasks(&self) -> Vec<String> {
        if self.topic_tasks.is_empty() {
            vec![self.task.clone()]
        } else {
            self.topic_tasks.clone()
        }
    }

    /// Pearl's own files are not another line's work. A broad `git add .`
    /// can sweep the log, its lock and a command's output into a commit;
    /// naming those as foreign would bury the path that matters.
    fn is_our_state(&self, path: &std::path::Path) -> bool {
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".pearl-out-"))
        {
            return true;
        }
        let full = self.workspace.root().join(path);
        let full = std::fs::canonicalize(&full).unwrap_or(full);
        self.own.paths().iter().any(|ours| ours == &full)
    }

    /// The tool specs offered to the model: read, search, and the writers
    /// when the policy allows a write. A read-only launch is not offered a
    /// tool that would only refuse it.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = vec![
            ToolSpec::new(
                "read",
                "Read text files under the workspace root as numbered lines. Pass `paths` to read several in one call.",
                json!({"type":"object","properties":{"path":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}},"offset":{"type":"integer"},"limit":{"type":"integer"}}}),
            ),
            ToolSpec::new(
                "look",
                "Look again at a picture this row carries; pass its `label` or `name`.",
                json!({"type":"object","properties":{"label":{"type":"string"},"name":{"type":"string"}}}),
            ),
            ToolSpec::new(
                "search",
                "Find literal text across the workspace as path:line:text; optional `path`, `glob`, `ignore_case`.",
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
                "Write a whole file at a path relative to the workspace root.",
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
                "revert",
                "Take this row's writes back.",
                json!({"type":"object","properties":{}}),
            ));
            specs.push(ToolSpec::new(
                "commit",
                "Commit exactly what this line of work wrote, and nothing else in the tree. The commit is built from the ledger's paths through an index of its own, so another line's staged or dirty file cannot ride along; a line that has nothing new reports that instead of failing. Optional `message`.",
                json!({"type":"object","properties":{"message":{"type":"string"}}}),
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
            "edit" | "write" => match self.write_access().await {
                Ok((_guard, policy)) => self.file_tool(&name, args, policy).await,
                Err(said) => ToolOutput::err(said),
            },
            "bash" => self.bash_revertible(args).await,
            "commit" => match self.write_access().await {
                Ok((_guard, _policy)) => self.commit_own(args).await,
                Err(said) => ToolOutput::err(said),
            },
            "revert" => match self.take_back() {
                Ok(undone) if undone.paths == 0 => {
                    ToolOutput::err(String::from("this row has nothing to restore"))
                }
                Ok(undone) => ToolOutput::ok(format!(
                    "this row taken back: {} path(s) restored{}",
                    undone.paths,
                    undone.note()
                )),
                Err(e) => ToolOutput::err(format!("this row could not be taken back: {e}")),
            },
            other => ToolOutput::err(format!("unknown tool: {other}")),
        }
    }

    /// Run a shell command confined by the policy, capturing the tree on both
    /// sides so the op records only the paths it changed, and its output so
    /// the model can read it. The op id is reported so the human can revert.
    async fn bash_revertible(&mut self, args: Value) -> ToolOutput {
        let Some(command) = args.get("command").and_then(|v| v.as_str()) else {
            return ToolOutput::err("bash needs a command");
        };
        // A command gets a shorter default bound and may ask for more up to
        // the registry's hard ceiling. A network-hung build should not spend
        // ten minutes inside one round before the row can say what happened.
        let cap = self
            .limit
            .unwrap_or_else(|| Duration::from_secs(BASH_MAX_SECS));
        let asked = args.get("timeout_s").and_then(Value::as_u64);
        let seconds = asked
            .map(|s| s.clamp(1, BASH_MAX_SECS))
            .unwrap_or(BASH_DEFAULT_SECS);
        let limit = Some(Duration::from_secs(seconds).min(cap));
        // A command the words say only reads takes the fast path: it stays in
        // this line's scratch-only sandbox. Anything else waits for the lane
        // first. The OS is the boundary -- a whitelist that guessed wrong
        // costs a refused call, not a write to another line's work.
        let (_guard, policy) = if crate::runner::only_reads(command) {
            (None, self.policy)
        } else {
            match self.write_access().await {
                Ok(granted) => granted,
                Err(said) => return ToolOutput::err(said),
            }
        };
        let baseline = match self.ops.capture(self.workspace.root(), &self.own) {
            Ok(b) => b,
            Err(e) => return ToolOutput::err(format!("cannot snapshot workspace: {e}")),
        };
        let op = self.ops.next_op();

        // Redirect the command's output to a per-op file the sandbox can
        // write: the workspace root while holding the lane, this line's
        // scratch otherwise. Both are named relative to the sandbox's working
        // directory, so a relative name needs no quoting on either shell. It
        // is read and removed here; it never reaches the baseline or the model.
        let capture_name = format!(".pearl-out-{op}");
        let capture_root = if policy == Policy::WorkspaceWrite {
            self.workspace.root()
        } else {
            self.scratch
                .as_deref()
                .unwrap_or_else(|| self.workspace.root())
        };
        let capture = capture_root.join(&capture_name);
        let mut output = self
            .run_capturing(command, &capture_name, &capture, policy, limit)
            .await;
        let text = std::fs::read_to_string(&capture).unwrap_or_default();
        let _ = std::fs::remove_file(&capture);
        let after = match self.ops.capture(self.workspace.root(), &self.own) {
            Ok(after) => after,
            // The command already ran. Refuse to promise an undo built from
            // half a footprint rather than record an op that cannot be taken
            // back.
            Err(e) => {
                return ToolOutput::err(format!(
                    "cannot snapshot workspace after the command: {e}"
                ));
            }
        };
        if let Err(e) = self
            .ops
            .record_shell(op, self.task.clone(), command, &baseline, &after)
        {
            return ToolOutput::err(format!("cannot record what the command changed: {e}"));
        }

        // A commit in a shared tree can carry another line's file. The commit
        // has landed, and `z` cannot take it back, so the path is named on the
        // row while the human is still reading it. Git says what HEAD moved
        // through; the ledger says which of those paths this line wrote.
        let carried: Vec<PathBuf> = self
            .ops
            .carried_by_commit(
                self.workspace.root(),
                baseline.head(),
                after.head(),
                &self.own_tasks(),
            )
            .into_iter()
            .filter(|path| !self.is_our_state(path))
            .collect();

        // The output is a budget in bytes, and a byte is not a character:
        // cutting at 8000 landed inside a Chinese character and took the whole
        // window down with the answer the human was waiting for, so each cut
        // moves onto a whole character.
        //
        // Both ends are kept. A head-only cut threw away the last lines, and
        // the last lines are what a command was run for: a build's first
        // error, a test's summary, a compiler's note. A model shown the start
        // of a log and not its end ran the command again with a pipe to tail,
        // which is another round, another workspace baseline and the same
        // bytes a second time.
        const LIMIT: usize = 8000;
        const EDGE: usize = 3200;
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
            format!("[op {op}] {}", output.content)
        } else {
            format!("[op {op}] {}\n{}", output.content, text.trim_end())
        };
        // The OS's refusal is in the output the model reads; the human reading
        // the report needs it named, and named with the ground it was measured
        // against, or "Operation not permitted" is a mystery with a curse in
        // it.
        // Only a failed command can have been refused: `cat` on this very
        // source prints the words and exits 0.
        if output.is_error {
            if let Some(program) = sandbox::denied_program(&output.content) {
                output.notice = Some(self.startup_notice(&program));
            } else if let Some(said) = sandbox::refusal(policy, &output.content) {
                let notice = self.refusal_notice(said);
                output.content = format!("{}\n{notice}", output.content.trim());
                output.notice = Some(notice);
            }
        }
        if output.notice.is_none() && !carried.is_empty() {
            let names: Vec<String> = carried
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            output.notice = Some(format!(
                "this commit also carried {} -- not written by this line; \
                 the commit has landed and cannot be undone",
                names.join(", ")
            ));
        }
        output
    }

    /// The line the report carries when the OS refused a write: what was said,
    /// and what the policy allows, so the next move is to write where it
    /// permits rather than to try the same place again.
    fn refusal_notice(&self, said: &str) -> String {
        let allows = match self.policy {
            Policy::ReadOnly => String::from("the policy is read-only"),
            Policy::ScratchOnly => String::from("writes land only in this line's scratch"),
            _ => format!(
                "writes land under {} and the scratch roots",
                self.workspace.root().display()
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

    /// What other work changed in this workspace since `own` last did.
    pub fn elsewhere(&self, own: &[String]) -> Option<String> {
        self.ops.elsewhere(own)
    }

    /// The paths this task wrote, as the report should name them. The ledger
    /// owns task attribution, so a line reading the trunk cannot be handed a
    /// path another line wrote while it was running.
    pub fn paths_of(&self, task: &str) -> Vec<String> {
        self.ops.paths_of(task, self.workspace.root())
    }

    /// How many commits this task's commands left, when any could be
    /// counted. The row's badge says so, because a `✓` hides both the work
    /// that moved the tree and the work that moved history.
    pub fn commits_of(&self, task: &str) -> Option<u32> {
        self.ops.commits_of(task)
    }

    /// The ledger point to read forward from, and what other work wrote past
    /// it on the last check. One line per write, once, so a long row hears
    /// about a change in the round after it lands.
    pub fn elsewhere_since(&self, own: &[String], after: u64) -> (u64, Option<String>) {
        self.ops.elsewhere_since(own, after)
    }

    /// The ledger's newest op id, to start incremental reads from.
    pub fn high_water(&self) -> u64 {
        self.ops.high_water()
    }

    /// The ops that can still be taken back, oldest first, with what they were.
    pub fn ops(&self) -> Vec<(u64, String)> {
        self.ops.list()
    }

    /// Share the ledger with the surface, so an undo at the keyboard restores
    /// the same before-snapshots the runner recorded.
    pub fn with_ops(mut self, ops: Ops) -> Self {
        // The workspace's snapshots follow the ledger, so an undo of either
        // half reads the store the other half writes.
        if let Some(snapshots) = ops.snapshots() {
            let root = self.workspace.root().to_path_buf();
            self.workspace = std::mem::replace(&mut self.workspace, Workspace::new(&root))
                .with_snapshots(snapshots);
        }
        // The scope belongs to this run, not to whichever ledger handle was
        // handed over: the surface keeps editing it while the runner works.
        let scope = self.scope();
        self.ops = ops.with_scope(scope);
        self
    }

    /// The ledger this registry records into.
    pub fn ledger(&self) -> Ops {
        self.ops.clone()
    }

    /// Take this row's writes back, restoring the workspace to how it was
    /// before the row began. The row is the unit (ADR 66): the ops of one row
    /// write over each other, so undoing one at a time leaves the file holding
    /// the write before it.
    pub fn take_back(&mut self) -> std::io::Result<pearl_tools::ops::Undone> {
        let task = self.task.clone();
        self.ops.take_back(&task)
    }

    /// Call a tool that only reads, taking the registry by shared reference so
    /// a round that asks for several of them can run them at once. `None`
    /// means the name is not one of these: a write, a shell command and a
    /// revert change the workspace, and their order is part of what they mean.
    pub async fn inspect(&self, name: &str, args: Value) -> Option<ToolOutput> {
        match name {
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
                    scope: self.ops.scope().clone(),
                }
                .call(args)
                .await
                .unwrap_or_else(err),
            ),
            _ => None,
        }
    }

    /// Run the command with its output captured to `path`. `_capture` is the
    /// relative name used when the capture lives in the workspace root; a
    /// scratch-only line passes an absolute `path` instead.
    async fn run_capturing(
        &self,
        command: &str,
        _capture: &str,
        path: &std::path::Path,
        policy: Policy,
        limit: Option<Duration>,
    ) -> ToolOutput {
        // Windows has no shell it can rely on being installed: `sh` is a
        // third-party addendum there, and MSYS does not start inside an
        // AppContainer. The platform's own shell is the one every machine
        // has. cmd.exe parses its raw command line and does not unescape the
        // quoting CreateProcessW adds, so a command containing quotes cannot
        // survive argv; the batch file carries it instead of the command line.
        #[cfg(target_os = "windows")]
        {
            let script_name = format!("{_capture}.cmd");
            let script = path
                .parent()
                .unwrap_or_else(|| self.workspace.root())
                .join(&script_name);
            if let Err(e) = std::fs::write(&script, format!("@echo off\r\n{command}\r\n")) {
                return ToolOutput::err(format!("cannot write the op script: {e}"));
            }
            // The redirect is the child's own act, so the two files it needs
            // must be writable even when the workspace is not: a refused
            // redirect would leave the human an exit code and no words.
            let _ = std::fs::File::create(path);
            // A writable workspace already carries an inheritable grant, so
            // the two files made inside it need no ACL of their own. Writing
            // one per op cost every command two security calls it did not
            // need; a read-only workspace is where the grant is the difference
            // between a report and a bare exit code.
            if policy != Policy::WorkspaceWrite {
                let _ = sandbox::permit_report(
                    &self.workspace.root().to_string_lossy(),
                    &[&script, path],
                );
            }
            // A scratch-only line keeps both files outside the workspace, so
            // the command has to name them where they actually are rather
            // than where its working directory is. Quoting is for the spaces
            // a user's temp path may carry.
            let named = |p: &std::path::Path| {
                if p.parent() == Some(self.workspace.root()) {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string_lossy().into_owned())
                } else {
                    format!("\"{}\"", p.display())
                }
            };
            let ran = format!("{} > {} 2>&1", named(&script), named(path));
            // The batch file redirects its own output; the child still gets
            // no std handle, because CreateProcessW inherits none there.
            let output = self
                .bash_into(&ran, sandbox::Sink::None, policy, limit)
                .await;
            let _ = std::fs::remove_file(&script);
            return output;
        }
        #[cfg(not(target_os = "windows"))]
        {
            // The output is redirected by the process, not by the command
            // string: a redirection inside a command the shell cannot parse
            // never happens, so its complaint about the command would have
            // been printed on the frame instead of into the capture.
            let wrapped = format!("{{ {command} ; }}");
            self.bash_into(&wrapped, sandbox::Sink::File(path), policy, limit)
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
        let spawned = sandbox::spawn_with_scratch(
            program,
            &argv,
            policy,
            self.net,
            &root,
            self.scratch.as_deref(),
            sink,
        );
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => return ToolOutput::err(format!("could not spawn: {e}")),
        };
        let ended = self.weigh(&mut child, limit).await;
        match ended {
            Ok(Ending::Code(code)) => {
                let code = code.unwrap_or(0);
                // A program the loader ended leaves an empty capture and a
                // number nobody can read. The number stays -- it is the
                // command's own answer -- and the words say what it means.
                let words = match sandbox::startup_refusal(code) {
                    Some(said) => format!("exit {code}: {said}"),
                    None => format!("exit {code}"),
                };
                ToolOutput {
                    content: words,
                    is_error: code != 0,
                    notice: None,
                }
            }
            // A command that ran past its bound is a fact about the command,
            // not a fault of the run: the words say what the bound was, so the
            // model can ask for less work rather than ask again.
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
            // A kill is asked for, then the exit is waited for -- but only for
            // a moment. A refused signal must not turn a bound into a hang,
            // which is the very thing the bound was added to stop.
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
