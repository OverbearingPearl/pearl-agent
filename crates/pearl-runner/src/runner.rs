//! runner --- the loop that drains the queue through a provider and tools.
//!
//! The loop dispatches the next queued node on its line, asks the model, and
//! either finishes the node or executes the tool calls the model requests and
//! asks again. A launch may fork one runner per work line; each keeps its own
//! conversation state while sharing the queue, log, ledger and write lane.
//! Tool calls run under the node; the log records every result, so a file edit
//! is revertible from the log. The model is chosen per request; the queue is
//! the subject the loop serves.

use crate::facts;
use crate::spawn::{Spawned, SubagentPool, child_copy, child_log, read_base};
use crate::tools::ToolRegistry;
use pearl_context::{
    CacheWatch, Fold, KEEP_RESULTS, Meter, RESULT_STEP, estimate_text, fold_results,
};
use pearl_core::{Event, Form, Gauge, NodeId, NodeState, Queue, Scheduler, Settings};
use pearl_log::{Entry, Role as EntryRole, Store, StoreError};
use pearl_provider::ImagePart;
use pearl_provider::{
    ChatMessage, Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Role,
    ToolCall,
};
use pearl_runtime::{LaneWait, Worker, WorkerError, WriteLane};
use pearl_sandbox::{Network, Policy};
use pearl_tools::{Baseline, FileSnapshot, Scope};
use serde_json::Value;
use std::path::Path;
use tokio::sync::watch;

/// A bound on tool rounds, so a model that never stops calling tools cannot
/// spin forever. The loop finishes the node in error when it trips.
/// The tool the loop performs itself: fan-out needs the queue and the pool.
const FANOUT: &str = "subagent";
/// The tool that lets a task stop and ask the human a question. The loop runs
/// it itself: the answer is the human's next message, not a workspace call.
const ASK: &str = "ask";
/// The tool that asks a human for a picture. Like `ask`, the loop waits on the
/// row; unlike `ask`, it asks for evidence and never reaches for a screen of
/// its own. The human attaches a picture and answers on the same row.
const REQUEST_IMAGE: &str = "request_image";
/// The visible row that lands a topic's worktree. It is a row like any other:
/// the human can hold it, move it, read why it refused (ADR 95).
const WORKTREE_LANDING: &str = "land worktree:";
/// The row a refused worktree landing opens for one conflicted path.
const WORKTREE_RESOLVE: &str = "resolve the worktree landing:";
/// The first line of that row's steering names the topic, so the runner does
/// not have to guess which tree a title belongs to.
const WORKTREE_TARGET: &str = "worktree-topic:";

/// The topic named by a worktree row's steering, when one is there.
fn topic_from_hint(node: &pearl_core::Node) -> Option<NodeId> {
    node.steering.iter().find_map(|hint| {
        hint.text.lines().find_map(|line| {
            line.strip_prefix(WORKTREE_TARGET)?
                .trim()
                .parse::<NodeId>()
                .ok()
        })
    })
}

fn wants_ask(c: &pearl_provider::Completion) -> bool {
    c.tool_calls
        .iter()
        .any(|t| t.function.name == ASK || t.function.name == REQUEST_IMAGE)
}

fn wants_fanout(c: &pearl_provider::Completion) -> bool {
    c.tool_calls.iter().any(|t| t.function.name == FANOUT)
}

/// What became of a child's landing. A refusal carries both versions of every
/// path the trunk moved on, so the report and the resolve rows can say what
/// the child wrote without asking anyone to open a diff (ADR 49).
enum Landing {
    /// The child changed nothing, or had no copy to land.
    None,
    /// The trunk took the files; the note names what landed.
    Landed(String),
    /// The trunk moved on first, or the suite went red. Clean paths crossed
    /// as one op; the copy keeps the rest, and the paths travel with the
    /// refusal so the report and the resolve rows can name them.
    Refused(Refusal),
}

struct Refusal {
    why: String,
    /// Every path the trunk had moved on, with both versions. A red suite
    /// refuses the whole landing and names no path.
    conflicts: Vec<(std::path::PathBuf, String, String)>,
}

/// A file as a report can carry it: text stays readable, binary says what it
/// is, and neither can make a notice a paragraph. A child can write a
/// two-megabyte generated file; the report shows its beginning, not all of it.
fn shown(bytes: &[u8]) -> String {
    const LIMIT: usize = 600;
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => format!("<{} bytes of binary>", bytes.len()),
    };
    let cut = text.chars().take(LIMIT).collect::<String>();
    if text.chars().count() > LIMIT {
        format!("{cut} ...")
    } else {
        cut
    }
}

/// The clock the report reads by: local time, to the minute. A queue has no
/// clock, so every notice carries the time it was written at -- read back
/// after a resume, a list of news is a list of things that happened at
/// different hours, and the round alone cannot tell the human which.
fn clock() -> String {
    jiff::ZonedDateTime::now().strftime("%H:%M").to_string()
}

/// The wall clock a bill is stamped with, in epoch milliseconds. The report's
/// `clock()` is for the eye and local time; a spend window and a discount
/// need an instant that survives a change of time zone.
fn stamped_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The files one tool call touches, as far as the loop can see them: a read
/// or an edit names its path, and a shell command is scanned for tokens that
/// look like paths in this tree. The scan over-matches nothing that matters
/// -- a token without a known ending is not a file the loop speaks of.
fn touched(name: &str, args: &str) -> Vec<String> {
    const ENDS: &[&str] = &[
        ".rs", ".md", ".toml", ".sh", ".lock", ".txt", ".json", ".yml", ".yaml", ".py", ".ts",
        ".js", ".sql", ".html", ".css",
    ];
    let mut paths = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(args) {
        if let Some(p) = v.get("path").and_then(Value::as_str) {
            paths.push(String::from(p));
        }
    }
    if name == "bash" {
        let mut token = String::new();
        for c in args.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-') {
                token.push(c);
            } else {
                if token.contains('.')
                    && ENDS.iter().any(|e| token.ends_with(e))
                    && !paths.contains(&token)
                {
                    paths.push(token.clone());
                }
                token.clear();
            }
        }
    }
    paths
}

/// How many rounds in a row may answer in call markup before the row is
/// failed. One leak is a round to correct; a model that will not stop is not
/// leaking, it is not answering, and the human is paying for the same dump.
const MUTE_LIMIT: usize = 3;

/// How long one shell command may run. This is the one bound left, and it is
/// not about the run: a command that never ends holds a round open forever, and
/// the answer to that is a clock on the command, not a wall on the work.
const COMMAND_LIMIT: u64 = 600;

/// The share of a row's bill that was new: what each round added over what the
/// conversation already carried. A round that adds nothing but its own question
/// is the row reading itself.
fn new_share(bills: &[pearl_core::Bill]) -> f64 {
    let paid: u32 = bills.iter().map(|b| b.cost.up).sum();
    if paid == 0 {
        return 1.0;
    }
    let new: u32 = bills
        .iter()
        .map(|b| b.added.unwrap_or(b.cost.up))
        .sum::<u32>()
        .min(paid);
    new as f64 / paid as f64
}

/// The workspace's work files, by fingerprint, sorted by path. Two readings
/// around one round say whether that round wrote anything; the list is whole
/// so two readings of an unchanged tree compare equal and a re-read costs
/// nothing. This is a round's own before/after, taken with the tools in hand,
/// not a comparison across a whole row -- another line could write into that
/// wider window, which is why the row's report reads the ledger instead.
fn fingerprints(
    tools: &ToolRegistry,
) -> Option<Vec<(std::path::PathBuf, pearl_tools::FileSnapshot)>> {
    let mut said = pearl_tools::Baseline::snapshots_of(tools.root(), tools.own()).ok()?;
    said.sort_by(|a, b| a.0.cmp(&b.0));
    Some(said)
}

/// Whether a tool call only looked: a read or a search by name, or a shell
/// command whose words only read the workspace. A run of such rounds is a
/// survey, and every round of it re-sends the whole conversation to read
/// with -- the one kind of round a child's narrower window does cheaper.
fn a_look(name: &str, args: &str) -> bool {
    match name {
        "read" | "search" => true,
        "bash" => serde_json::from_str::<Value>(args)
            .ok()
            .and_then(|v| v.get("command").and_then(Value::as_str).map(only_reads))
            .unwrap_or(false),
        _ => false,
    }
}

/// Whether a shell command only reads. The reading words are a whitelist,
/// and the writing ones are named outright: a command that redirects or
/// edits in place is work, however innocuous its first word.
pub(crate) fn only_reads(command: &str) -> bool {
    let c = without_the_walk_in(command);
    if c.contains("sed -i") || c.contains(" tee ") || names_a_write(c) {
        return false;
    }
    const READS: &[&str] = &[
        "grep",
        "rg",
        "cat",
        "ls",
        "find",
        "head",
        "tail",
        "wc",
        "awk",
        "sed",
        "diff",
        "echo",
        "sort",
        "uniq",
        "pwd",
        "which",
        "file",
        "stat",
        "env",
        "git log",
        "git show",
        "git diff",
        "git status",
        "git branch",
    ];
    READS.iter().any(|w| c.starts_with(w))
}

/// The command with the `cd <path> && ` in front of it taken off. The shell
/// a row is handed starts at the root of its copy, so a row that names a
/// path absolutely begins every command with one, and reading that word as
/// work is how a hundred rounds of looking came to count as none.
fn without_the_walk_in(command: &str) -> &str {
    let mut c = command.trim_start();
    loop {
        let Some(rest) = c.strip_prefix("cd ") else {
            return c;
        };
        let Some(cut) = rest.find("&&").or_else(|| rest.find(';')) else {
            return c;
        };
        // A lone path is a walk-in; `cd a && b && c` is already chained and
        // is peeled one step at a time by the next turn of the loop.
        if rest[..cut].split_whitespace().count() != 1 {
            return c;
        }
        c = rest[cut..]
            .trim_start_matches("&&")
            .trim_start_matches(';')
            .trim_start();
    }
}

/// Whether the words name a file to write: a redirect outside quotes that is
/// not to the null device and not from one stream to another. A pattern with
/// a `>` in it and a `2>/dev/null` on the end of a read are both reads, and a
/// survey written either way is still a survey.
fn names_a_write(command: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, q @ ('"' | '\'')) => quote = Some(q),
            (None, '>') => {
                let rest: String = chars.clone().collect();
                let rest = rest.trim_start();
                if !(rest.starts_with('&') || rest.starts_with("/dev/null")) {
                    return true;
                }
                // Past the device or the stream this redirect names, so a
                // second redirect in the same words is read as one.
                for c in chars.by_ref() {
                    if c.is_whitespace() || matches!(c, ';' | '|' | '&' | ')') {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// The line a row is given when it reads a range of a workspace file with
/// `sed -n 'A,Bp'` instead of `read`. The read tool takes `offset` and `limit`,
/// so the range is one call; the shell command pays a workspace baseline and
/// names no file to the loop's cache. A stream through sed is not this: read
/// cannot reach a pipe, so the loop says nothing about what it cannot offer.
fn sed_range_nudge(command: &str) -> Option<String> {
    let mut parts = command.trim().splitn(2, char::is_whitespace);
    if parts.next() != Some("sed") {
        return None;
    }
    let rest = parts.next()?;
    if !rest.starts_with("-n") {
        return None;
    }
    let after_flag = rest[2..].trim_start();
    // The expression must be a single `A,Bp` range. A pipe here means the
    // input is a stream, not a file the read tool can open.
    if after_flag.contains('|') {
        return None;
    }
    let (expr, path) = match after_flag.strip_prefix('\'') {
        Some(quoted) => {
            let (inside, tail) = quoted.split_once('\'')?;
            (inside.trim(), tail.trim())
        }
        None => {
            let (inside, tail) = after_flag.split_once(char::is_whitespace)?;
            (inside.trim(), tail.trim())
        }
    };
    if path.is_empty() || path.starts_with('|') || path.contains('|') {
        return None;
    }
    let range = expr.strip_suffix('p')?.split_once(',')?;
    let start: usize = range.0.parse().ok()?;
    let end: usize = range.1.parse().ok()?;
    if start == 0 || end < start {
        return None;
    }
    Some(format!(
        "read this with the read tool: offset {start}, limit {} -- it names the file and skips \
         the baseline every shell command pays",
        end - start + 1
    ))
}

/// How a child's run ended.
enum Ending {
    Answered(String),
}

/// What a child's row says when the human took it away mid-flight. The parent
/// reports it in the same words, and a rebuild of the report reads it back.
const TAKEN_AWAY: &str = "stopped: the human took this task away";

/// Whether nothing more should be spent on a row. A queued row is not started
/// yet and a running one is in hand; anything else has been settled by the
/// human's press or by the loop itself, and a round spent on it buys nothing.
fn stopped(queue: &Queue, id: NodeId) -> bool {
    !matches!(
        queue.get(id).map(|node| node.state),
        Some(NodeState::Running)
    )
}

/// An error from the provider, the log, or the queue.
#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error("provider: {0}")]
    Provider(#[from] ProviderError),
    #[error("log: {0}")]
    Log(#[from] StoreError),
    #[error("queue: {0}")]
    Queue(String),
    #[error("workspace: {0}")]
    Workspace(String),
    #[error("record: {0}")]
    Record(String),
}

impl From<pearl_core::QueueError> for RunnerError {
    fn from(e: pearl_core::QueueError) -> Self {
        Self::Queue(e.to_string())
    }
}

/// The loop: a queue, a provider, a log, and optionally a set of tools.
pub struct Runner<P: Provider> {
    pub queue: Queue,
    provider: P,
    store: Store,
    settings: Settings,
    gauge: Gauge,
    tools: Option<ToolRegistry>,
    /// The launch root and ledger, kept so a topic can go into its worktree
    /// and come back without losing either. A line switches roots, it does
    /// not spawn a second launch (ADR 95).
    launch_root: Option<std::path::PathBuf>,
    launch_tools: Option<ToolRegistry>,
    launch_ops: Option<pearl_tools::Ops>,
    /// One ledger per topic tree. `z` inside that tree takes back only that
    /// tree's writes; the landing is one op in the launch ledger.
    worktree_ops: std::collections::HashMap<NodeId, pearl_tools::Ops>,
    /// The topic whose tree the hands are currently standing in.
    root_for: Option<NodeId>,
    /// The launch's one write lane, shared by every line's tools.
    lane: Option<WriteLane>,
    /// The lines already held by runners in this launch. Without one, a
    /// runner keeps the original one-row-at-a-time behaviour.
    claims: Option<crate::LineClaims>,
    /// Where this launch's shell may reach. Read when the hands are given,
    /// so a `with_net` after `with_tools` still reaches them.
    net: Network,
    meter: Meter,
    /// The topic whose conversation is being written: the task in flight
    /// belongs to it, and every round it asks for is stamped with it.
    topic: Option<String>,
    /// The task in flight. The digest leaves it and its parts out: a task is
    /// not told what it is about to do.
    task: Option<NodeId>,
    /// The request of the task in flight: the task, its sequence in the log,
    /// and the words the human used. The kept tail of a fold is rounds of
    /// answers, so a summary can stand in for the question too -- and a model
    /// shown the answers without it reads the queue digest as the ask. The
    /// wire view puts this message back when the fold took it.
    request: Option<(NodeId, u64, String)>,
    /// How many of the task's rounds the log has been told about. A round's
    /// bill is final only once its tools have run, so it is written after the
    /// round rather than inside it.
    billed: usize,
    /// What the last request of the task in flight was billed for. A request
    /// re-reads the whole conversation and is charged for all of it, so the
    /// part a round added is this round's prompt less the one before it. It is
    /// cleared when a fold rewrites the conversation, because the round after
    /// a fold has read everything in its window afresh.
    read: Option<u32>,
    /// What the view weighed when that request went out, in the meter's own
    /// scale. The bill is a floor for the next round's decision only together
    /// with the reading it was taken against: the view has grown since, and
    /// the growth is the part the endpoint has not seen yet.
    read_view: u32,
    /// The smallest conversation the endpoint has refused for being too long,
    /// in the meter's scale. `None` until one is refused.
    ///
    /// The window is the human's to set, and a number set too large is not a
    /// preference the loop can honour: it is a request that comes back refused,
    /// after the whole prompt has been paid for and none of it answered. The
    /// refusal is the only trustworthy reading of the endpoint's real window,
    /// so it is kept and the fold point is drawn under it.
    ceiling: Option<u32>,
    /// How many older tool outputs the last request carried as a line. The
    /// line moves in steps, and the human is told once each time it moves --
    /// not once per round, which would bury the report in the same sentence.
    stubbed: std::cell::Cell<usize>,
    /// How many whole windows each row has been told it paid. The notice is
    /// a fact about the row's spend, said once per window rather than once
    /// per round, so a long row carries the fact without burying its report.
    spend_told: std::collections::HashMap<NodeId, u32>,
    /// Each row's cache watch: the last cached share and whether the fall
    /// was already named. The rule itself lives in `pearl_context`.
    cache: std::collections::HashMap<NodeId, CacheWatch>,
    /// The question the row in flight is waiting on, while it waits. The human
    /// answers with a number or a name, and a fold can take the round that
    /// offered the list the number counts: on the log this was read from, a row
    /// spent fifty rounds re-deriving which codepoint "17" meant while its own
    /// summary said the list was gone. So the turn the human answers in carries
    /// the question with it -- the human's turn outlives the fold, the
    /// question is what makes it an answer.
    asking: Option<String>,
    /// Whether the last page this row wrote was refused for not saying what is
    /// still owed. Said once, in the facts of the round that follows, so a
    /// refused page costs the row one sentence and not a silent loss: a page
    /// covers every answer before it, and an answer is where the promises are.
    page_refused: bool,
    /// Whether the last page this row wrote covered nothing. A page leaves the
    /// newest rounds readable (ADR 75), so a row young enough that every entry
    /// is still work in hand has nothing for a page to stand in for. The round
    /// is told, because a page that is refused in silence is a model that
    /// writes the same page again.
    page_nothing: bool,
    /// Pictures already put into this row's conversation. They stay on the
    /// row as marks the human can see; only the first human turn after one is
    /// attached carries the pixels, or the next ten rounds pay to see the
    /// same screenshot again.
    images_logged: std::collections::HashMap<NodeId, std::collections::HashSet<(String, u128)>>,
}

impl<P: Provider + Sync> Runner<P> {
    pub fn new(queue: Queue, provider: P, store: Store, model: impl Into<String>) -> Self {
        Self {
            queue,
            provider,
            store,
            settings: Settings::new(model),
            gauge: Gauge::new(),
            tools: None,
            launch_root: None,
            launch_tools: None,
            launch_ops: None,
            worktree_ops: std::collections::HashMap::new(),
            root_for: None,
            lane: None,
            claims: None,
            net: Network::Loopback,
            topic: None,
            task: None,
            request: None,
            billed: 0,
            read: None,
            read_view: 0,
            ceiling: None,
            stubbed: std::cell::Cell::new(0),
            spend_told: std::collections::HashMap::new(),
            cache: std::collections::HashMap::new(),
            asking: None,
            page_refused: false,
            page_nothing: false,
            images_logged: std::collections::HashMap::new(),
            meter: Meter::new(),
        }
    }

    /// Fold history at a different window or different fractions.
    /// Share the live configuration with the surface, so a knob set there
    /// is in force for the next request rather than the next process.
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// Take a row's writes back, restoring the workspace to how it was before
    /// the row began. The row is the unit (ADR 66); `None` when this runner
    /// works without tools and has nothing to take back.
    pub fn take_back(&mut self, id: NodeId) -> Result<Option<String>, RunnerError> {
        let Some(tools) = &mut self.tools else {
            return Ok(None);
        };
        tools.for_task(id.to_string());
        let undone = tools
            .take_back()
            .map_err(|e| RunnerError::Workspace(e.to_string()))?;
        Ok(Some(format!(
            "taken back: {} path(s) restored{}",
            undone.paths,
            undone.note()
        )))
    }

    /// The live configuration this runner reads.
    pub fn settings(&self) -> Settings {
        self.settings.clone()
    }

    /// The meter that decides how full the context is.
    pub fn meter(&self) -> Meter {
        self.meter
    }

    /// Say where this launch's shell may reach. A launch nobody told keeps
    /// the loopback, and the hands already given are told too, so the order
    /// the caller says it in does not matter.
    pub fn with_net(mut self, net: Network) -> Self {
        self.net = net;
        if let Some(tools) = self.tools.take() {
            self.tools = Some(tools.with_net(net));
        }
        self
    }

    /// Give every line of this launch the same write lane. The hands already
    /// given are told too, so the order of the builders does not matter.
    pub fn with_lane(mut self, lane: WriteLane) -> Self {
        if let Some(tools) = self.tools.take() {
            self.tools = Some(tools.with_lane(lane.clone()));
        }
        self.lane = Some(lane);
        self
    }

    /// Give the model hands: a workspace and a sandbox policy for its tools.
    pub fn with_tools(self, root: impl AsRef<std::path::Path>, policy: Policy) -> Self {
        let scope = Scope::new(root.as_ref());
        self.with_tools_scoped(root, policy, scope)
    }

    /// Give the model hands that walk the same scope the surface shows.
    pub fn with_tools_scoped(
        mut self,
        root: impl AsRef<std::path::Path>,
        policy: Policy,
        scope: Scope,
    ) -> Self {
        let tools = ToolRegistry::new(&root, policy)
            .with_net(self.net)
            .with_scope(scope)
            .with_limit(Some(std::time::Duration::from_secs(COMMAND_LIMIT)));
        // The log is a file in the workspace more often than not, and it grows
        // while a command runs. Naming it here is what keeps an undo of that
        // command from rewriting the conversation that recorded it.
        let log = self.store.path().to_path_buf();
        tools.own().add(&log);
        tools.own().add(log.with_extension("lock"));
        let root = root.as_ref().to_path_buf();
        let ops = tools.ledger();
        // Keep a template standing in the launch root. A topic that moves to
        // a worktree changes which root and which ledger the hands use, not
        // which launch they belong to.
        let template = tools.rebound(&root, ops.clone());
        self.launch_root = Some(root);
        self.launch_ops = Some(ops);
        self.launch_tools = Some(template);
        self.tools = Some(tools);
        self
    }

    /// Stand the hands in the root this topic works in. A topic's tree has
    /// its own ledger, so a row there cannot change the trunk's undo history
    /// before its landing (ADR 95).
    fn stand_in_topic_root(&mut self, topic: NodeId, path: &std::path::Path) {
        let Some(template) = &self.launch_tools else {
            return;
        };
        let ops = self
            .worktree_ops
            .entry(topic)
            .or_insert_with(pearl_tools::Ops::new)
            .clone();
        self.tools = Some(template.rebound(path, ops));
        self.root_for = Some(topic);
    }

    /// Put the hands back in the launch root and its ledger.
    fn stand_in_launch_root(&mut self) {
        let (Some(template), Some(root), Some(ops)) =
            (&self.launch_tools, &self.launch_root, &self.launch_ops)
        else {
            return;
        };
        self.tools = Some(template.rebound(root, ops.clone()));
        self.root_for = None;
    }

    /// Keep the thinking beside the answer: in the log for the record, on the
    /// node for the screen. Neither is sent back to the endpoint.
    fn keep_thinking(
        &mut self,
        id: NodeId,
        done: &pearl_provider::Completion,
    ) -> Result<(), RunnerError> {
        if let Some(thought) = &done.reasoning {
            self.store.append(EntryRole::Reasoning, thought.clone())?;
            let _ = self.queue.thought(id, thought.clone());
        }
        Ok(())
    }

    /// What this node's settled children found, one line each. A child that
    /// failed reports its failure: the parent decides what to do about a part
    /// that could not be done, rather than being stranded by it.
    fn findings(&self, parent: NodeId) -> Vec<String> {
        let Some(node) = self.queue.get(parent) else {
            return Vec::new();
        };
        node.children
            .iter()
            .filter_map(|c| self.queue.get(*c))
            .filter_map(|c| {
                if let Some(said) = c.result.clone().or_else(|| c.error.clone()) {
                    return Some(format!("{}: {said}", c.title));
                }
                // A child that stopped for want of rounds has answered
                // nothing and failed nothing. Saying so is not the same as
                // saying nothing: the parent decides with it or without it,
                // and silence read as success is a decision made by accident.
                (c.state == NodeState::Paused).then(|| {
                    format!(
                        "{}: paused without an answer -- the human can go on from its row",
                        c.title
                    )
                })
            })
            .collect()
    }

    /// The tools this loop offers: the workspace's, plus fan-out, which the
    /// loop performs itself because it needs the queue and the pool.
    pub fn all_specs(&self) -> Vec<pearl_provider::ToolSpec> {
        let mut specs = self.tools.as_ref().map(|t| t.specs()).unwrap_or_default();
        specs.push(pearl_provider::ToolSpec::new(
            ASK,
            "Stop and ask the human one question when the answer decides what to do next and guessing would waste the work. The task waits, visibly, until they answer; the answer arrives as the next message.",
            serde_json::json!({"type":"object","properties":{"question":{"type":"string"}},"required":["question"]}),
        ));
        specs.push(pearl_provider::ToolSpec::new(
            REQUEST_IMAGE,
            "Stop and ask the human to attach a picture when pixels are needed and no picture is on this row. Say why in `reason`; the row waits until they attach one with s and a pasted picture path, or answer with words. This never takes a screenshot: asking for evidence is not capturing it.",
            serde_json::json!({"type":"object","properties":{"reason":{"type":"string"}},"required":["reason"]}),
        ));
        specs.push(pearl_provider::ToolSpec::new(
            FANOUT,
            "Send work to child tasks that run at the same time, each in its own copy of the workspace and its own log. Use it for a wide search or a lot of reading even when there is only one part: what the child reads stays out of this conversation, and only its conclusion comes back. What a child changes lands in your tree as one undo when it settles; a file you changed meanwhile is refused rather than overwritten. Returns what each child found.",
            serde_json::json!({"type":"object","properties":{"titles":{"type":"array","items":{"type":"string"}}},"required":["titles"]}),
        ));
        specs
    }

    /// The names on offer, for a surface or a story that asks what is possible.
    pub fn tool_names(&self) -> Vec<String> {
        self.all_specs().iter().map(|s| s.name.clone()).collect()
    }

    /// Fan this node out and wait for the children, then report what each one
    /// found. A refusal is a tool result, not a dead task: the parent reads it
    /// and decides what to do next.
    async fn fanout(&mut self, parent: NodeId, arguments: &str) -> String {
        let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
        let titles: Vec<String> = args
            .get("titles")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if titles.is_empty() {
            return String::from("subagent: no titles given");
        }
        let cap = self.settings.subagents();
        if titles.len() > cap {
            return format!(
                "subagent: {} children asked for, but the limit is {cap}; split the work into smaller fan-outs or ask the human to raise `subagents {}`",
                titles.len(),
                titles.len()
            );
        }
        let spawned = match self.spawn(parent, &titles) {
            Ok(s) => s,
            Err(e) => return format!("subagent: {e}"),
        };
        if let Err(e) = self.run_children(&spawned, parent).await {
            return format!("subagent: {e}");
        }
        spawned
            .iter()
            .map(|s| {
                let node = self.queue.get(s.child);
                let title = node.as_ref().map(|n| n.title.clone()).unwrap_or_default();
                // A child taken away alone -- the human drilled into the
                // fan-out and stopped one of them -- has no result and no
                // error, because a cancelled row refuses both. The parent
                // still hears that it stopped, rather than that it said
                // nothing, which is not the same claim.
                let said = node
                    .as_ref()
                    .and_then(|n| {
                        n.result.clone().or_else(|| n.error.clone()).or_else(|| {
                            // A child that stopped for want of rounds is
                            // neither answered nor failed. The parent hears
                            // which, because the two are different work for
                            // it to do next.
                            (n.state == NodeState::Paused).then(|| {
                                String::from(
                                    "paused without an answer -- the human can go on from its row",
                                )
                            })
                        })
                    })
                    .unwrap_or_else(|| String::from("(cancelled before it answered)"));
                format!("- {title}: {said}")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Share the window's reading with the surface, so the fill and the folds
    /// are on the screen while the work runs.
    pub fn with_gauge(mut self, gauge: Gauge) -> Self {
        self.gauge = gauge;
        self
    }

    /// Share the ledger of takeable writes with the surface.
    pub fn with_ops(mut self, ops: pearl_tools::Ops) -> Self {
        self.tools = self.tools.take().map(|t| t.with_ops(ops.clone()));
        // The launch template has to share this ledger too, or a worktree
        // landing would be recorded in one ledger and the keyboard's `z`
        // would look in another.
        if let (Some(root), Some(template)) = (&self.launch_root, &self.launch_tools) {
            self.launch_tools = Some(template.rebound(root, ops.clone()));
        }
        self.launch_ops = Some(ops);
        self
    }

    /// The log the loop records into.
    pub fn log(&self) -> &Store {
        &self.store
    }

    /// The provider the loop asks, for callers that inspect or settle it.
    pub fn provider(&self) -> &P {
        &self.provider
    }

    /// The conversation this task will carry, as the request will carry it:
    /// the rows at or above it on its own line, except what a summary already
    /// stands in for and except the rounds a settled row left a line for.
    ///
    /// A row written below it is a plan the human has not asked about, and a
    /// row on another line is another conversation. The rows above it are its
    /// history, and what it pays for them is the handover each left, not the
    /// rounds that handover stands in for -- so this is also the view the room
    /// is measured on. A room measured on the rounds would price a request
    /// that is not being sent, and tell the row to fold a conversation it is
    /// not carrying.
    fn view_for_request(&self) -> Result<Vec<pearl_log::Entry>, StoreError> {
        let owners = self.queue.owners();
        let allowed = self.task.map(|id| self.queue.context_tasks(id));
        // The turns of the human a fold stands in for come back with the view,
        // apart from it: the summary measures the view, and what the human said
        // goes on the wire after the summary. A fold summarizes rounds, and the
        // human's turn is not a round.
        let (view, said) =
            self.store
                .read_view_scoped_spared(self.topic.as_deref(), &owners, allowed.as_ref())?;
        // A row that settled left a line for the row after it, and the rounds
        // it left are that line's to skip: what the next row needs is what was
        // promised and what was spent, not the transcript that produced them.
        // Without this a line of work paid for every round twice -- the row
        // that continued one paid for the thirty rounds above it on its first
        // message.
        let mut view = collapsed(view, &self.queue.handovers());
        // A fold keeps the newest rounds and may take the request with them.
        // The rounds are answers, and an answer without its question leaves
        // the queue digest as the only user turn with something to say --
        // which is how a task once answered the list instead of the human.
        // Put the request back where the summary ends and the kept rounds
        // begin, so the view always starts with what was asked.
        let mut asked = false;
        if let Some((task, seq, said)) = &self.request {
            if self.task == Some(*task) && !view.iter().any(|e| e.seq == *seq) {
                let after = view
                    .iter()
                    .take_while(|e| e.role == EntryRole::Fold)
                    .count();
                view.insert(after, Entry::new(*seq, EntryRole::User, said.clone()));
                asked = true;
            }
        }
        // Everything else the human said that a fold covered, in the order they
        // said it, right after the summary and the request: an answer to a
        // question whose list is in the summary is still an answer, and a
        // number alone is not.
        let mut at = view
            .iter()
            .take_while(|e| e.role == EntryRole::Fold)
            .count()
            + usize::from(asked);
        for entry in said {
            if view.iter().any(|e| e.seq == entry.seq) {
                continue;
            }
            view.insert(at, entry);
            at += 1;
        }
        Ok(view)
    }

    /// The conversation as it would go on the wire: the view this request
    /// carries, replayed, and the queue's digest under it.
    fn messages(&self) -> Result<Vec<ChatMessage>, StoreError> {
        let mut messages = replay(&self.view_for_request()?);
        // A heading with nothing under it is not context: a lone task's digest
        // is empty, and the sentence that introduced it talked about rows and
        // their owners to a conversation that has one row and no owner. The
        // digest exists to say what changed elsewhere; with nothing elsewhere
        // there is nothing to say, and the message it came in is a user turn
        // that reads like an instruction.
        let digest = self.queue.digest(self.task);
        if !digest.trim().is_empty() {
            messages.push(ChatMessage::new(
                Role::User,
                format!(
                    "The queue, as it stands. What is done is done -- do not redo it, and do not \
                     take work that another row still owns.\n\n{digest}"
                ),
            ));
        }
        Ok(messages)
    }

    /// Folds the older tool outputs of the request now being built, and tells
    /// the row once about the stretch that began.
    ///
    /// Four fifths of a long request was the same tool output re-read every
    /// round, and the fortieth reading of the first `grep` is worth nothing the
    /// first reading was not. The log keeps them whole, so the model loses
    /// nothing it cannot ask for again.
    ///
    /// It is a method rather than a block because the retry after a refusal
    /// needs the same thing: with the window full, the cheapest reading is a
    /// line in place of the older outputs, and a line costs less than a round
    /// -- dropping one costs the tool call and the answer, and the work has to
    /// be run again.
    fn fold_round(
        &mut self,
        id: NodeId,
        messages: &mut Vec<ChatMessage>,
        rounds: usize,
    ) -> Result<(), RunnerError> {
        // The tail and the line are one decision, so they are one value: the
        // fold point decides what may be carried whole, and the step decides
        // where the line leaves it. The meter weighs the tail in the
        // provider's own scale, because a budget in tokens is only a budget if
        // the count is in tokens.
        let fold = Fold::new(KEEP_RESULTS, RESULT_STEP, self.fold_at()).metered(self.meter);
        let folded = fold_results(
            messages,
            |m| m.tool_call_id.as_ref().map(|_| (None, m.content.as_str())),
            |m| &mut m.content,
            &fold,
        );
        if folded.folded <= self.stubbed.get() {
            return Ok(());
        }
        // A stretch is born into a conversation that may already hold folds --
        // a row the human resumed, a queue the window restored. Those are the
        // run's shape, and the notice that announced them is still on the row;
        // saying the count again at "round 1" is the one line a long report did
        // not need. What this row's own rounds do to the conversation is the
        // news.
        self.stubbed.set(folded.folded);
        // Counted on the row, not only announced, so the ledger can say later
        // what the announcer said once.
        self.queue.folded(id);
        if rounds > 1 {
            // The fold prepares the round now starting, which the row has not
            // billed yet: its number is the charged rounds plus one. A fresh
            // row counts the same way from one.
            let said = self
                .queue
                .get(id)
                .map(|n| n.cost.rounds as usize + 1)
                .unwrap_or(rounds);
            let _ = self.noticed(
                id,
                said,
                format!(
                    "results: folded {} older tool {} to a line each, kept the \
                     newest {} whole ({} of {} tokens); the log keeps them whole",
                    folded.folded,
                    if folded.folded == 1 {
                        "output"
                    } else {
                        "outputs"
                    },
                    folded.whole,
                    folded.carried,
                    fold.tail().tokens()
                ),
            );
        }
        Ok(())
    }

    /// Where a page stops and the rounds it leaves readable begin.
    ///
    /// `None` means the tail is the whole view, so a page would replace
    /// nothing. Otherwise the answer is the last entry the page covers and how
    /// many entries it leaves readable.
    ///
    /// The rules are ADR 75's, and each is a number that already exists:
    /// twelve is ADR 36's count of outputs that are work in hand, a quarter is
    /// the share of the fold point ADR 37 gave the tail, and four is the
    /// smallest tail that holds one exchange. The boundary is not a place in
    /// the middle of an exchange: an endpoint refuses a tool message whose
    /// call is behind the page, and a tail that opens with an answer whose
    /// question is gone reads as an interruption.
    fn page_boundary(&self, view: &[pearl_log::Entry]) -> Option<(u64, usize)> {
        let tools: Vec<usize> = view
            .iter()
            .enumerate()
            .filter(|(_, e)| e.call.is_some())
            .map(|(at, _)| at)
            .collect();
        // Nothing on the wire is older than the oldest of the newest twelve
        // outputs; with fewer than twelve, that is the first of them. With
        // none at all there is nothing the page can leave readable, so the
        // tail is the whole view and the page would replace nothing.
        let mut at = match tools.len().checked_sub(KEEP_RESULTS) {
            Some(from) => tools[from],
            None => *tools.first()?,
        };
        while at > 0 {
            let prev = &view[at - 1];
            let torn = (view[at].call.is_some() && prev.calls.is_some())
                || (view[at].role == EntryRole::Assistant && prev.role == EntryRole::User);
            if !torn {
                break;
            }
            at -= 1;
        }
        if at == 0 {
            return None;
        }
        let cap = self.fold_at() / 4;
        let weigh = |from: usize| -> u32 { view[from..].iter().map(|e| e.weighed_tokens()).sum() };
        while view.len() - at > 4 && weigh(at) > cap {
            at += 1;
        }
        if weigh(at) > cap {
            // Four entries of ordinary size are too much for this window, so
            // the page covers to the end and says so.
            at = view.len();
        }
        // A tail that opens with a tool result whose call the page holds is a
        // request the endpoint refuses.
        while at < view.len() && view[at].call.is_some() {
            at += 1;
        }
        if at == 0 {
            return None;
        }
        Some((view[at - 1].seq, view.len() - at))
    }

    /// Store the page a round wrote, standing in for the rounds before it.
    ///
    /// The model decides when its own work is worth less than the room it
    /// takes, and says so by writing a page: what the row has established,
    /// what it tried and learned, what is left. The page covers the rounds up
    /// to the last few readable ones and no further, so the next request
    /// carries the page and the newest work verbatim (ADR 75) -- nothing is
    /// summarised, nothing is truncated, and no second model is asked to read
    /// the transcript the first one wrote.
    fn take_page(&mut self, id: NodeId, round: usize, said: &str) -> Result<bool, RunnerError> {
        let Some(page) = facts::carry(said) else {
            return Ok(false);
        };
        // A page stands in for every answer before it, so it has to say what
        // is still owed: without that line the promises of the rows it covers
        // leave the conversation with it. The page is not taken, and the round
        // after is told why -- refusing costs one sentence, where taking it
        // costs work nobody can recover.
        if !facts::carries_the_owed(&page) {
            self.page_refused = true;
            let _ = self.noticed(
                id,
                round,
                "history: a page that does not say what is still owed was not taken",
            );
            return Ok(false);
        }
        let last = self.store.watermark();
        if last == 0 {
            return Ok(false);
        }
        // A page is worth taking only if it leaves the newest work readable.
        // The tail and the page are two projections of one history, so they
        // stop at the same place: the oldest of the newest twelve tool
        // outputs, backed up over a torn exchange, capped at a quarter of the
        // fold point. A page that would cover the whole view replaces nothing
        // and is refused -- the round is told, and the next request carries
        // the same words verbatim.
        let view = self.view_for_request()?;
        let Some((boundary, kept)) = self.page_boundary(&view) else {
            self.page_nothing = true;
            let _ = self.noticed(
                id,
                round,
                "history: a page that would have replaced nothing was not taken",
            );
            return Ok(false);
        };
        // A page that weighs more than the rounds it stands in for buys no
        // room: the request after it is bigger than the one before, and the
        // window it was written to fit is met again a round later with the
        // row's history already gone. It is refused for the same price as any
        // other page, one sentence.
        let replaced: u32 = view
            .iter()
            .filter(|e| e.seq <= boundary)
            .map(|e| estimate_text(&e.content))
            .sum();
        let paid = estimate_text(&page);
        if paid >= replaced {
            let _ = self.noticed(
                id,
                round,
                format!(
                    "history: a page heavier than the rounds it would replace was not taken ({paid} over {replaced} tokens)"
                ),
            );
            return Ok(false);
        }
        let was = self.read_view;
        self.store.append_fold(
            page,
            pearl_log::Coverage {
                first: 1,
                last: boundary,
            },
        )?;
        self.gauge.folded(id);
        self.queue.folded(id);
        // The page changes what a request carries, so the room the next round
        // reads is measured again rather than carried over from before it.
        self.read = None;
        self.read_view = self
            .view_for_request()?
            .iter()
            .fold(0u32, |n, e| n.saturating_add(e.weighed_tokens()));
        // A fold that happens silently is indistinguishable from a model that
        // forgot: the row says how much of its own history it wrote down.
        let tail = match kept {
            0 => String::from("the tail did not fit, so the page covers everything"),
            1 => String::from("kept the last 1 entry readable"),
            n => format!("kept the last {n} entries readable"),
        };
        let _ = self.noticed(
            id,
            round,
            format!(
                "history: folded {} rounds into a page, {tail}, {} -> {}, to fit the window",
                round.saturating_sub(1),
                pearl_core::tokens(was),
                pearl_core::tokens(self.read_view),
            ),
        );
        Ok(true)
    }
    /// Where the conversation is folded, in the meter's own scale.
    ///
    /// The human sets a window for a model, and nothing in the loop can check
    /// it against the model without spending a request. A refusal spends one:
    /// it says the conversation that went out was too long, and it says so
    /// after the prompt has been paid for and nothing came back. So a refusal
    /// is remembered, and the fold point moves to half of it -- half, because
    /// the reading that let the request out in the first place was the same
    /// estimate, and it must not be trusted to land just under the edge.
    ///
    /// Before any refusal this is the human's number, the product of the
    /// window and the share, which is the only reading there is. After one,
    /// it is the smaller of that and half of what was refused, because the
    /// estimate that sent the request out is the estimate that must not be
    /// trusted twice.
    fn fold_at(&self) -> u32 {
        let set = self.settings.fold_at();
        match self.ceiling {
            Some(ceiling) => set.min(ceiling / 2),
            None => set,
        }
    }

    /// Teach the meter what the request actually cost, so the next estimate is
    /// in the provider's scale rather than in a character count.
    fn learn(
        &mut self,
        id: NodeId,
        messages: &[ChatMessage],
        usage: pearl_provider::Usage,
        ms: u64,
        note: String,
        rounds: usize,
        asked_model: &str,
        images: u32,
    ) {
        let billed = usage.prompt_tokens;
        self.gauge.spent_with_cache(billed, usage.cached_tokens);
        let mut cost =
            pearl_core::Cost::round_with_images(billed, usage.completion_tokens, images, ms);
        cost.cached = usage.cached_tokens;
        cost.actual_usd_nano = usage.cost_nano_usd;
        let added = self.read.map(|was| billed.saturating_sub(was));
        self.read = Some(billed);
        let at = stamped_now();
        // The payer and the model are the two things the request went out
        // with. The house is read here while the selected row is still the
        // one that sent it; the model was captured before the request was
        // built, because an answer can land after the human changed rows.
        // The bill in the log and the charge in the gauge carry the same
        // stamp, house and model.
        let house = self.provider.house();
        let bill = match added {
            Some(added) => pearl_core::Bill::reading(cost, added, note).at(at),
            None => pearl_core::Bill::doing(cost, note).at(at),
        };
        let bill = bill.model(asked_model);
        let bill = if house.is_empty() {
            bill
        } else {
            bill.house(house.clone())
        };
        self.queue.charge(id, bill);
        if house.is_empty() {
            self.gauge.charge_at(cost, at);
        } else {
            self.gauge.charge_for_model(cost, at, house, asked_model);
        }
        self.tell_the_spend(id, rounds == 1);
        self.tell_the_cache(id, added.is_some(), billed, cost.cached.min(billed));
        // The same basis the view is weighed on, calls included: a meter
        // calibrated on the prose alone would learn a weight inflated by
        // everything it could not see, and then count the calls twice.
        let calls: Vec<String> = messages
            .iter()
            .filter(|m| !m.tool_calls.is_empty())
            .map(|m| serde_json::to_string(&m.tool_calls).unwrap_or_default())
            .collect();
        let estimated = self.meter.total(
            messages
                .iter()
                .map(|m| m.content.as_str())
                .chain(calls.iter().map(|c| c.as_str())),
        ) + messages.iter().fold(0u32, |n, m| {
            n.saturating_add(m.image_parts.iter().fold(0u32, |sum, part| {
                sum.saturating_add(pearl_image::estimate_tokens(&part.bytes, None, None))
            }))
        });
        self.meter.observe(estimated, billed);
    }

    /// Tell the human what a row has paid, once per whole window.
    ///
    /// The window is the number the human set for a conversation. A row that
    /// has sent more than that without settling is a row paid for twice over
    /// -- every round re-sends the whole conversation -- and the report
    /// already carries the bill of each round; what it does not say is that
    /// the total has crossed the line a person can act on. The number is
    /// what the endpoint billed across the row's rounds, and most of it is
    /// the conversation re-sent, not new work: the notice says so, because a
    /// total that reads like the row's own appetite reads as a lie to anyone
    /// who checks. Said once per window, and never on a stretch's first
    /// round: a row the human resumed was born billed, and the notice it
    /// earned before is still on the row.
    /// A notice stamped with the clock, since the queue keeps the line and the
    /// runner is the one that knows when. Every notice the loop writes goes
    /// through here, so the report never has to guess.
    fn noticed(
        &mut self,
        id: NodeId,
        round: usize,
        said: impl Into<String>,
    ) -> std::result::Result<Vec<Event>, pearl_core::QueueError> {
        self.queue.notice_at(id, &clock(), round, said)
    }

    fn tell_the_spend(&mut self, id: NodeId, first_round: bool) {
        let window = u64::from(self.settings.window());
        if window == 0 {
            return;
        }
        let Some(node) = self.queue.get(id) else {
            return;
        };
        let paid = u64::from(node.cost.up);
        let rounds = node.cost.rounds;
        // How much of that bill was reading the row had not paid for before.
        // The rest is the conversation re-sent, which is the part a human
        // cannot tell from the total: 600.0k billed says nothing about
        // whether the round learned anything. A record older than the
        // measurement counts its prompt as new, which is what it said at the
        // time (Cost::added); every later one says its own growth.
        let bills = self.queue.bills_since(id, 0);
        let mut new = 0u64;
        for (at, bill) in bills.iter().enumerate() {
            new += match bill.added {
                Some(added) => u64::from(added),
                None if at == 0 => u64::from(bill.cost.up),
                None => 0,
            };
        }
        let new = new.min(paid);
        let windows = (paid / window) as u32;
        let told = self.spend_told.get(&id).copied().unwrap_or(0);
        if windows == 0 || windows <= told {
            return;
        }
        self.spend_told.insert(id, windows);
        if first_round {
            return;
        }
        let _ = self.noticed(
            id,
            rounds as usize,
            format!(
                "spend: {rounds} rounds have billed {} up, {} of it new -- the \
                 rest was this conversation re-sent every round; if the row holds \
                 more than one acceptance, split it into rows",
                pearl_core::tokens(node.cost.up),
                pearl_core::tokens(new as u32),
            ),
        );
    }

    /// Tell the human when a row's cache let go.
    ///
    /// A conversation that grows round by round rides the endpoint's cache:
    /// only the new tail is billed fresh, and the bills show it -- the share
    /// served from cache sits near the top. A round whose share falls off a
    /// cliff, on a conversation that only grew, means the prefix was
    /// rewritten or the endpoint's cache let it go -- a pause long enough to
    /// outlive the cache, a knob changed mid-row, a cache evicted under
    /// load. The bill already carries the price; what it does not carry is
    /// the fall, which is the part a person can act on. Said once per row,
    /// and never on a round that had no cache to lose: a task's first
    /// request and the first after a fold are billed whole by design.
    fn tell_the_cache(&mut self, id: NodeId, grew: bool, up: u32, cached: u32) {
        let fell = self.cache.entry(id).or_default().observe(grew, up, cached);
        let Some(pct) = fell else {
            return;
        };
        let rounds = self.queue.get(id).map(|n| n.cost.rounds).unwrap_or(0);
        let _ = self.noticed(
            id,
            rounds as usize,
            format!(
                "cache: {pct}% of {} was served from cache -- the rest was full \
                 price; the prefix was rewritten or the endpoint's cache let it go",
                pearl_core::tokens(up),
            ),
        );
    }

    /// A second runner for another work line. It shares the queue, the log,
    /// the ledger, the gauge, the provider and the write lane, but keeps its
    /// own conversation state and its own scratch. A line that does not hold
    /// the lane cannot write the trunk even by accident.
    fn fork(&self, number: usize) -> Self
    where
        P: Clone,
    {
        let scratch =
            std::env::temp_dir().join(format!("pearl-line-{}-{number}", std::process::id()));
        Self {
            queue: self.queue.clone(),
            provider: self.provider.clone(),
            store: self.store.clone(),
            settings: self.settings.clone(),
            gauge: self.gauge.clone(),
            tools: self.tools.as_ref().map(|tools| tools.fork_line(scratch)),
            launch_root: self.launch_root.clone(),
            launch_tools: match (&self.launch_tools, &self.launch_root, &self.launch_ops) {
                (Some(tools), Some(root), Some(ops)) => Some(tools.rebound(root, ops.clone())),
                _ => None,
            },
            launch_ops: self.launch_ops.clone(),
            worktree_ops: self.worktree_ops.clone(),
            root_for: None,
            lane: self.lane.clone(),
            claims: self.claims.clone(),
            net: self.net,
            meter: self.meter,
            topic: None,
            task: None,
            request: None,
            billed: 0,
            read: None,
            read_view: 0,
            ceiling: None,
            stubbed: std::cell::Cell::new(0),
            spend_told: std::collections::HashMap::new(),
            cache: std::collections::HashMap::new(),
            asking: None,
            page_refused: false,
            page_nothing: false,
            images_logged: std::collections::HashMap::new(),
        }
    }

    /// Set the line claims a fleet of runners shares. A runner with claims
    /// takes one free line at a time instead of the first queued row.
    pub fn with_claims(mut self, claims: crate::LineClaims) -> Self {
        self.claims = Some(claims);
        self
    }

    /// Drain the queue with `lanes` runners at once. Each takes a row from a
    /// different line; rows on one line still run in their original order.
    pub async fn run_lanes(&mut self, lanes: usize) -> Result<usize, RunnerError>
    where
        P: Clone + Send + 'static,
    {
        let claims = crate::LineClaims::default();
        let workers = (0..lanes.max(1))
            .map(|number| self.fork(number).with_claims(claims.clone()))
            .collect();
        pearl_runtime::run_lanes(workers).await.map_err(line_error)
    }

    /// Serve the queue with several lines, waiting for new work between runs
    /// just as the single runner does.
    pub async fn serve_lanes(
        &mut self,
        stop: watch::Receiver<bool>,
        lanes: usize,
    ) -> Result<usize, RunnerError>
    where
        P: Clone + Send + 'static,
    {
        let claims = crate::LineClaims::default();
        let workers = (0..lanes.max(1))
            .map(|number| self.fork(number).with_claims(claims.clone()))
            .collect();
        pearl_runtime::serve_lanes(workers, stop)
            .await
            .map_err(line_error)
    }

    /// Run one task to completion: dispatch, ask the model, execute any tool
    /// calls and ask again, then finish. Returns the task id, or `None` when
    /// the queue has nothing dispatchable.
    pub async fn step(&mut self) -> Result<Option<NodeId>, RunnerError> {
        self.step_from(None).await
    }

    /// Step one claimed row. The line stays held until the row settles, so a
    /// second runner can work another line for the whole of this row without
    /// either runner seeing the other's conversation.
    async fn step_claimed(&mut self) -> Result<Option<NodeId>, RunnerError> {
        let Some(id) = self
            .claims
            .as_ref()
            .and_then(|claims| claims.take(&self.queue))
        else {
            return Ok(None);
        };
        let line = self.queue.line_of(id);
        let ran = self.step_from(Some(id)).await;
        if let Some(claims) = &self.claims {
            claims.put(line);
        }
        ran
    }

    async fn step_from(&mut self, chosen: Option<NodeId>) -> Result<Option<NodeId>, RunnerError> {
        // A row settles without a round ending it too: the human cancels while
        // the runner is between rounds, and then there is no last word to land
        // on. So whatever was in hand is closed before the next row starts. A
        // row already closed closes to nothing, which is what makes this safe
        // to call on every step.
        if let Some(last) = self.request.as_ref().map(|(id, _, _)| *id) {
            self.close_the_row(last)?;
        }
        let Some(id) = chosen.or_else(|| self.queue.next_queued()) else {
            return Ok(None);
        };
        // A child back in line is not a task of the human's: it goes on in
        // its own log and its own copy, with the rounds it already did, and
        // not in this conversation. Dispatch would give it this store and
        // these hands, which is a different task wearing its title. A part of
        // a topic has a parent too, and it is an ordinary task.
        if self
            .queue
            .get(id)
            .and_then(|n| n.parent)
            .and_then(|parent| self.queue.get(parent))
            .is_some_and(|parent| parent.form != Form::Topic)
        {
            return self.resume_child(id).await;
        }
        let ran = self.step_task(id).await;
        // Every exit lands here, so a round is written whatever ended the
        // task: an answer, a refusal, a cancel, or the round limit.
        if ran.is_ok() {
            self.log_bills(id)?;
            self.close_the_row(id)?;
        }
        ran
    }

    /// The rounds of a row that has settled, as one line.
    ///
    /// A row that has answered is a question and an answer to whoever reads
    /// the conversation next; the rounds between them were the working, and
    /// they say how the answer was reached. Nothing asks again once it has
    /// been reached, but the window carries them into every request of every
    /// row after it, and the endpoint charges for them again each time. On
    /// this repository's own log a ten-row session spent nine tenths of its
    /// prompt on work that had already been read as a conclusion -- the
    /// largest single cost the loop has, and the one nothing was watching.
    ///
    /// The log keeps every round, so this is a projection and not a rewrite
    /// (ADR 7): the conversation gets shorter, the record does not. A row still
    /// in hand is left whole, and so is one the human has held or one that ran
    /// out of rounds: those are waiting for an answer that is still unwritten,
    /// and their rounds are what that answer will be made of.
    fn close_the_row(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let settled = matches!(
            self.queue.get(id).map(|node| node.state),
            Some(NodeState::Done | NodeState::Failed | NodeState::Cancelled)
        );
        if !settled {
            return Ok(());
        }
        // A settled row leaves the row after it a line, whether it answered or
        // not: a line of work whose third row failed is read by its fourth, and
        // "it stopped here, having spent this" is what that row needs. The
        // rounds themselves are the working, and they stop travelling. This is
        // written before the rounds fold, because a row with nothing to fold
        // still leaves a line.
        if let Some(row) = self.queue.get(id) {
            self.advance_resolve_base(&row);
            let stopped = match row.state {
                NodeState::Failed => row.error.clone(),
                NodeState::Cancelled => Some(String::from("the human stopped it")),
                _ => None,
            };
            self.queue
                .leave(id, facts::handover(&row, stopped.as_deref()))?;
        }
        Ok(())
    }

    /// A finished resolve row is the decision for its conflicted path: move
    /// the path's base to the trunk's current bytes so the next landing
    /// carries the resolved worktree content instead of refusing it again.
    fn advance_resolve_base(&self, row: &pearl_core::Node) {
        if row.state != NodeState::Done || !row.title.starts_with(WORKTREE_RESOLVE) {
            return;
        }
        let topic = topic_from_hint(row).or_else(|| {
            self.topic
                .as_deref()
                .and_then(|topic| topic.parse::<NodeId>().ok())
        });
        let Some(topic) = topic else {
            return;
        };
        let Some(binding) = self.queue.worktree_of(topic) else {
            return;
        };
        let Some(root) = self.launch_root.as_ref() else {
            return;
        };
        let rel = std::path::Path::new(row.title[WORKTREE_RESOLVE.len()..].trim());
        if rel.as_os_str().is_empty()
            || rel.is_absolute()
            || rel.components().any(|part| {
                matches!(
                    part,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            return;
        }
        let snapshot = std::fs::read(root.join(rel))
            .ok()
            .map(|bytes| pearl_tools::FileSnapshot::of(&bytes));
        let _ = pearl_tools::worktree::advance_base(
            std::path::Path::new(&binding.path),
            &[(rel.to_path_buf(), snapshot)],
        );
    }

    /// Write the rounds this task has been billed for and the log has not
    /// seen. The bill is the round's own, and the round is over once its
    /// tools have run: that is why it is written here and not when the model
    /// answers.
    fn log_bills(&mut self, id: NodeId) -> Result<(), RunnerError> {
        for bill in self.queue.bills_since(id, self.billed) {
            let bill =
                serde_json::to_string(&bill).map_err(|e| RunnerError::Record(e.to_string()))?;
            self.store.append(EntryRole::Bill, bill)?;
            self.billed += 1;
        }
        Ok(())
    }

    async fn step_task(&mut self, id: NodeId) -> Result<Option<NodeId>, RunnerError> {
        // The rounds already on the row are the rounds the log has seen: a
        // bill is written when a stretch ends, and a row comes back from the
        // log carrying its bills. Starting from nought here wrote the first
        // stretch again every time the human bought another one, so a row
        // that went on cost twice what it cost.
        self.billed = self.queue.get(id).map(|n| n.bills.len()).unwrap_or(0);
        self.read = None;
        // This task's work belongs to its topic, if it has one: the entries go
        // into the log stamped with it, and the conversation this task reads
        // is that topic's -- its own, plus the shared line.
        //
        // Which row is in hand is what the view is read against, so it is said
        // before anything is measured: the room below is this row's request,
        // and a reading taken under the row before it priced the wrong line.
        let resolve_topic = self.resolve_topic(id);
        let topic = self.queue.topic_of(id).or(resolve_topic);
        // A landing is a row, so the human can read it and undo it. It does
        // not ask the model: the machine checked every path against the base
        // before a byte moved, and a model's account of that is worth less
        // than the ledger entry (ADR 95).
        if let Some(target) = self.landing_target(id) {
            self.queue.start(id)?;
            if let Some(lane) = self.lane.clone() {
                match lane
                    .acquire(
                        &self.queue,
                        id,
                        String::from("land worktree"),
                        std::time::Duration::from_secs(60),
                    )
                    .await
                {
                    Ok(guard) => {
                        let outcome = self.land_worktree(target, id);
                        drop(guard);
                        self.settle_landing(id, outcome)?;
                    }
                    Err(LaneWait::Cancelled) => {}
                    Err(LaneWait::TimedOut(at)) => {
                        self.queue
                            .fail(id, format!("not landed: waited {at:?} for the write lane"))?;
                    }
                }
            } else {
                let outcome = self.land_worktree(target, id);
                self.settle_landing(id, outcome)?;
            }
            return Ok(Some(id));
        }
        // The row's topic decides which tree its hands stand in. This is
        // done here, before the request is built, so the ground the model
        // reads and the files the tools touch are the same tree. Switching
        // back to the launch root is the other half: a bare row after a
        // worktree row must not write into that topic's tree.
        let bound = topic.and_then(|t| {
            self.queue
                .get(t)
                .and_then(|n| n.worktree.clone())
                .map(|w| (t, std::path::PathBuf::from(w.path)))
        });
        let standing = self.tools.as_ref().map(|t| t.root().to_path_buf());
        match bound {
            Some((t, path)) if standing.as_ref() != Some(&path) => {
                self.stand_in_topic_root(t, &path);
            }
            None if self.root_for.is_some() => self.stand_in_launch_root(),
            _ => {}
        }
        self.task = Some(id);
        self.topic = topic.map(|h| h.to_string());
        self.store.in_topic(self.topic.clone());
        // An entry belongs to the task it was spoken for, so the view can read
        // it in whichever topic that task sits under when the list is read.
        self.store.in_task(Some(id.to_string()));
        // The room is what a request carries, and the first request of a row
        // carries the line's history, not nothing: a row asked for on top of
        // thirty rounds inherits most of the window.
        self.read_view = self
            .view_for_request()
            .map(|view| {
                view.iter()
                    .fold(0u32, |n, e| n.saturating_add(e.weighed_tokens()))
            })
            .unwrap_or(0);
        self.stubbed.set(0);
        let title = self
            .queue
            .get(id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let steering: Vec<String> = self
            .queue
            .get(id)
            .map(|n| n.steering.iter().map(|s| s.text.clone()).collect())
            .unwrap_or_default();

        // A topic scopes the conversation, not the files: say what other lines
        // of work wrote before this row began, or this task reads a file as it
        // no longer is. Writes that land while the row is running are reported
        // at the next round instead, from this ledger point forward.
        let mut elsewhere_at = self.tools.as_ref().map(|t| t.high_water()).unwrap_or(0);
        if let (Some(topic), Some(tools)) = (topic, self.tools.as_ref()) {
            let own = self.queue.tasks_under(topic);
            if let Some(said) = tools.elsewhere(&own) {
                self.store.append(EntryRole::User, said)?;
            }
        }
        self.queue.start(id)?;
        for s in steering {
            self.store.append(EntryRole::User, s)?;
        }
        self.queue.drain_steering(id)?;
        let said = self.store.append(EntryRole::User, title.clone())?;
        self.request = Some((id, said, title));
        // A nested task is a decomposition: its parts ran first, and the whole
        // is only worth asking for once it can read what they found.
        for finding in self.findings(id) {
            self.store.append(EntryRole::User, finding)?;
        }

        // The wire conversation lives in memory for the tool rounds; the
        // log keeps the durable text record of everything that happened.
        let mut messages = self.messages()?;
        let specs = self.all_specs();

        let mut rounds = 0;
        // How many rounds in a row have asked for exactly one read. A run of
        // them is a task reading instead of working, and the loop says so in
        // the round's own answer rather than letting it stay silent.
        let mut single_calls = 0usize;
        // Whether this stretch has changed anything yet. Said in every round's
        // own answer while it has not: the model that answers a request with
        // words is the one who can tell what the words are worth, and the
        // number it reads costs nothing but the fingerprint it already takes.
        let mut stirred = false;
        // The round on which the tree last moved, this stretch. A row that
        // reads without changing anything is what the loop calls tipsy, and
        // the count is the one fact behind that word.
        let mut moved_at = 0usize;
        // The calls the last round asked for. A round of one call after
        // another is a conversation held one question at a time.
        let mut last_calls = 0usize;
        // A read the model already made: the arguments, how many tool answers
        // the conversation held when it was answered, the round, and the text.
        // The count is what makes the answer findable again after a fold: the
        // messages are rebuilt and renumbered, the number of tool answers is
        // not.
        let mut reads: std::collections::HashMap<String, (usize, usize, String)> =
            std::collections::HashMap::new();
        // The files this stretch has already looked at, and the round it
        // looked at them: a look that touches a known path is a re-read, and
        // the model that re-reads pays a full window to meet text it already
        // had. The flag says the re-read was named once; naming it again on
        // every round is noise, not signal. A fold empties the map -- after
        // one, the old text is gone and a re-read is a first read.
        let mut seen: std::collections::HashMap<String, (usize, bool)> =
            std::collections::HashMap::new();
        // One correction per task. An endpoint that refuses the retry too is
        // refusing something else, and looping would spend the human's money
        // finding that out.
        let mut taught = false;
        // One retry for the missing price. A first answer without a plan has
        // not promised anything, and tools must not run on that answer. A
        // second answer without one is a fault to read in the report, not a
        // loop to pay for.
        let mut price_retried = false;
        let mut price_retry_pending = false;
        // The rounds in a row that answered in call markup, this stretch.
        let mut mute = 0usize;
        // One recovery per task. An endpoint that refuses the folded request
        // too is refusing something a shorter history will not fix.
        let mut overflowed = false;
        loop {
            rounds += 1;
            // The rounds so far reach the log while the task is still running:
            // a window that dies mid-task loses the round in flight, not the
            // ones the human already read.
            self.log_bills(id)?;
            // Cancel is a promise the runner keeps, not one the screen makes.
            // Checked at the top of every round and again before the tools:
            // a task the human stopped stops calling the model and stops
            // spending, and what it did up to now is recorded as unfinished.
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task: everything above it is work in progress, not an answer]",
                )?;
                return Ok(Some(id));
            }
            // What the human said while the last round was running lands here,
            // at the boundary between rounds and never mid-token: the round is
            // over, so a correction reaches the model before the next request
            // instead of waiting for the task to be resumed -- which for most
            // tasks never happens. A task the human has corrected is a task
            // with a direction, and a direction that arrives after the answer
            // is not a correction at all.
            //
            // Read before the walls below, because a wall that fires before
            // the human's words are read makes the words unreachable: pressing
            // space would stop the row again, forever, without ever seeing what
            // they said.
            for message in self.read_steering(id)? {
                messages.push(message);
            }
            // Another line can write to the shared tree while this one is
            // working. Say what landed since the last round in the round that
            // follows it, once: the model reads the path in the request, and
            // the human reads the same sentence in the report. The ledger's
            // op id is the watermark, so a line that keeps writing does not
            // make this row repeat the note every round.
            let fresh = if let Some(topic) = topic {
                self.tools.as_ref().and_then(|tools| {
                    let own = self.queue.tasks_under(topic);
                    let (at, said) = tools.elsewhere_since(&own, elsewhere_at);
                    Some((at, said))
                })
            } else {
                None
            };
            if let Some((at, Some(said))) = fresh {
                elsewhere_at = at;
                self.store.append(EntryRole::User, said.clone())?;
                messages.push(ChatMessage::new(Role::User, said));
            }
            // Everything true of the row, in one message, rebuilt every
            // round: the room left against the point, how the row reads,
            // whether the tree has moved, and what this tree's last rows
            // promised and spent. One place writes these words, so a fact
            // cannot arrive in a tool result on one branch and not at all on
            // another -- and a fact rebuilt from the row cannot be folded
            // away, because it is never stored in the stream.
            let price_owed = price_retry_pending;
            price_retry_pending = false;
            let told = facts::Row {
                round: rounds,
                carried: self.read_view,
                point: self.fold_at(),
                changed: stirred,
                since: rounds.saturating_sub(1).saturating_sub(moved_at),
                calls: last_calls,
                fresh: new_share(&self.queue.bills_since(id, 0)),
                ledger: &self.queue.priced(5),
                settled: &self.queue.settled(5),
                price_owed,
                refused: self.page_refused,
                covered_nothing: self.page_nothing,
            };
            // A row that reads drunk is asked for words, and the door is shut
            // for that round: an instruction under a list of tools is advice,
            // and the log this came from is a row that read the same file
            // fifteen rounds running while every tool stayed on the table.
            let drunk = matches!(facts::sober(&told).0, facts::Sober::Drunk);
            let facts = facts::row(&told);
            self.page_refused = false;
            self.page_nothing = false;
            if !facts.is_empty() {
                // Before the last thing the human said, never after it: a
                // greeting is the request, and a request with a gauge under it
                // reads as the gauge being what was asked. On later rounds the
                // last turn is a tool result, and the facts lead it.
                let at = match messages.last().map(|m| m.role) {
                    Some(Role::User) => messages.len() - 1,
                    _ => messages.len(),
                };
                messages.insert(at, ChatMessage::new(Role::User, facts));
            }
            // The clock starts before the fold and before any retry, because
            // it is the human's wait that the line reports, not the length of
            // the call that finally answered.
            let began = std::time::Instant::now();
            // The report reads the same clock the bill will be written from,
            // so the number on the screen while the human waits and the time
            // in `round N` when the answer lands are one reading.
            self.queue.round_began(id, began);
            // The older outputs are a line each. Four fifths of a long
            // request was the same tool output re-read every round, and the
            // fortieth reading of the first `grep` is worth nothing the first
            // reading was not. The log keeps them whole, so the model loses
            // nothing it cannot ask for again.
            self.fold_round(id, &mut messages, rounds)?;
            // The wait for the model is the longest silence the human sits
            // through, so the task says what it is waiting for. A note is
            // presentation: a cancelled node refuses it and the work goes on.
            let _ = self.queue.note(id, "asking the model");
            // Captured here, before the answer and before any row change. The
            // bill and the gauge charge are written from this name, not from
            // whatever the selected row holds when the answer lands.
            let asked_model = self.settings.model();
            let request = CompletionRequest {
                model: asked_model.clone(),
                effort: self.settings.effort(),
                dialect: self.settings.dialect(),
                window: self.settings.window(),
                messages: messages.clone(),
                stream: false,
                tools: if drunk { Vec::new() } else { specs.clone() },
            };
            // A provider that refuses ends this task, not the run: the
            // surface still has a queue and the human still has other work.
            let completion = match self.provider.complete(request).await {
                Ok(completion) => completion,
                // A refusal about the thinking field is the endpoint telling
                // us its dialect. Believing it once is cheaper than making
                // the human read a 400 and guess which knob to set; asking
                // again without the field is the whole correction.
                Err(ProviderError::Refused { status, kind, .. })
                    if !taught
                        && matches!(
                            kind,
                            RefusalKind::ThinkingField | RefusalKind::ThinkingRung
                        ) =>
                {
                    taught = true;
                    // What the endpoint rejected decides how much of the
                    // ladder goes with it. A value it would not take costs
                    // that rung; a field it does not know costs every rung,
                    // and filing only the one in force would leave four more
                    // 400s waiting for the human to walk into.
                    let said = match self.settings.effort() {
                        Some(rung) if kind == RefusalKind::ThinkingRung => {
                            let said = self.settings.refuse(rung);
                            let _ = self.settings.apply("effort auto");
                            said
                        }
                        Some(_) | None => {
                            let said = self.settings.refuse_the_field();
                            let _ = self.settings.apply("effort auto");
                            said
                        }
                    };
                    let _ = self
                        .queue
                        .note(id, format!("refused ({status}): {said}, retrying"));
                    continue;
                }
                // A refusal for length is the endpoint saying the window is
                // full, which is the one thing a fold exists for. Failing the
                // row instead makes the human pay for the whole prompt and get
                // nothing, then press space and pay for it again.
                Err(ProviderError::Refused {
                    status,
                    kind: RefusalKind::ContextOverflow,
                    ..
                }) if !overflowed => {
                    overflowed = true;
                    // The conversation that went out was too long, and that is
                    // the only reading of the endpoint's window that is not a
                    // guess. Taken before the ask, so the room the next round
                    // reads is the one the endpoint just refused.
                    let shown = self.view_for_request()?;
                    let sent = shown
                        .iter()
                        .fold(0u32, |n, e| n.saturating_add(e.weighed_tokens()));
                    let learned = self.ceiling.map_or(sent, |seen| seen.min(sent));
                    self.ceiling = Some(learned);
                    // Without a page there is nothing to fold, so the row is
                    // asked for one rather than failed: the room belongs to
                    // the row now, and the words it needs are the ones the
                    // room line already asked for.
                    let _ = self.queue.note(
                        id,
                        format!("the window was full ({status}): asking for a page"),
                    );
                    // The retry has to be smaller than the request that was
                    // refused, and a page the row has not written cannot make
                    // it so. The first thing tried is a line in place of the
                    // older outputs: it keeps the command and what it found,
                    // and the model can ask for any of it again. Only what
                    // still does not fit is left out -- the request, the
                    // newest rounds and one line saying what is missing -- and
                    // the log keeps every word of them.
                    messages = self.messages()?;
                    self.fold_round(id, &mut messages, rounds)?;
                    let mut dropped = 0usize;
                    let weigh = |messages: &[ChatMessage]| -> u32 {
                        messages.iter().map(|m| estimate_text(&m.content)).sum()
                    };
                    while messages.len() > 3 && weigh(&messages) > self.fold_at() {
                        messages.remove(1);
                        dropped += 1;
                    }
                    // The row keeps the reading, not just the sentence the
                    // request carries: how many times the window refused it,
                    // and how many rounds the retry had to leave out.
                    self.queue.window_full(id, dropped);
                    if dropped > 0 {
                        messages.insert(1, ChatMessage::new(Role::User, facts::left_out(dropped)));
                    }
                    messages.push(ChatMessage::new(Role::User, facts::page_needed()));
                    continue;
                }
                Err(e) => {
                    self.queue.fail(id, format!("provider: {e}"))?;
                    return Ok(Some(id));
                }
            };
            let root = self.tools.as_ref().map(|tools| tools.root().to_path_buf());
            // The row's first answer is its price, and the price is not the
            // answer: a round that said `answer` while doing nothing but
            // counting the work spent the human's money on the one line they
            // read first, under the name of the round that finishes it. A
            // round that priced the work and started reading in the same
            // message did the read, so its line says the read and the promise
            // waits for the line above the rounds.
            let unpriced = self.queue.plan(id).is_none();
            let written = if unpriced {
                pearl_core::Plan::parse(&completion.content)
            } else {
                None
            };
            // A price written after the tool ran is a report, not an estimate.
            // The first answer without a plan is kept in the log and billed,
            // then the row asks once for the price before anything runs. The
            // second answer is allowed through even without one: a fault that
            // survives a correction belongs in the report, not in a loop.
            if unpriced && written.is_none() && !price_retried {
                price_retried = true;
                price_retry_pending = true;
                if !completion.content.trim().is_empty() {
                    self.store
                        .append(EntryRole::Assistant, completion.content.clone())?;
                }
                self.learn(
                    id,
                    &messages,
                    completion.usage,
                    began.elapsed().as_millis() as u64,
                    String::from("no plan"),
                    rounds,
                    &asked_model,
                    request_images(&messages),
                );
                let _ = self.queue.note(id, "no plan: asking for the price again");
                let correction = facts::plan_needed();
                self.store.append(EntryRole::User, correction.clone())?;
                // Keep the messages already shaped for this request. Rebuilding
                // from the log would drop the room line in front of the task
                // and move the history the cached prompt depends on (ADR 60).
                messages.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                messages.push(ChatMessage::new(Role::User, correction));
                continue;
            }
            let priced = written;
            let mut note = work(&completion, root.as_deref());
            if priced.is_some() && !completion.wants_tools() {
                // The promise's numbers are drawn once, above the rounds, in
                // full. This note names the round as the price without saying
                // them again; the plan is recorded on the row below.
                note = String::from("plan");
            }
            self.learn(
                id,
                &messages,
                completion.usage,
                began.elapsed().as_millis() as u64,
                note,
                rounds,
                &asked_model,
                request_images(&messages),
            );
            // The promise is recorded as soon as it is read, whatever the
            // round went on to do with it. Recorded only on the way to the
            // answer, a price written beside a tool call was dropped -- the
            // round took the tool branch and never reached the block below --
            // and the row spent its whole life with plan `None` while the
            // model believed it had priced the work.
            if let Some(plan) = priced {
                self.queue.plan_the_row(id, plan)?;
            }

            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the model was answering: the answer above was not kept]",
                )?;
                return Ok(Some(id));
            }
            // A call written in words is a call that never ran. A provider
            // that leaks its own tool syntax into `content` gives a round
            // whose words are markup, and the wire carries no call for it:
            // nothing was written, and the dump is not the answer to what the
            // row was asked. Settling it would put Done over words nobody can
            // read, so the words go to the log, the row is told that the call
            // did not run, and the round after it is the one that answers --
            // bounded, because a model that says it three times is a fault to
            // read about, not a loop to pay for.
            let ran_tools = completion.wants_tools()
                && (self.tools.is_some() || wants_fanout(&completion) || wants_ask(&completion));
            if !ran_tools && facts::words_carry_a_call(&completion.content) {
                self.store
                    .append(EntryRole::Assistant, completion.content.clone())?;
                mute += 1;
                if mute >= MUTE_LIMIT {
                    self.queue.fail(id, facts::never_words(mute))?;
                    return Ok(Some(id));
                }
                self.store.append(EntryRole::User, facts::call_in_words())?;
                messages = self.messages()?;
                continue;
            }
            if ran_tools {
                messages.push(ChatMessage::assistant_calls(completion.tool_calls.clone()));
                self.store.append_asked(
                    serde_json::to_string(&completion.tool_calls).unwrap_or_default(),
                    format!("[calling {} tool(s)]", completion.tool_calls.len()),
                )?;
                // A question is the loop's own move too: it needs the queue
                // and the human, not the workspace.
                for call in completion
                    .tool_calls
                    .iter()
                    .filter(|c| c.function.name == ASK)
                {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    let question = args
                        .get("question")
                        .and_then(|q| q.as_str())
                        .unwrap_or("")
                        .to_string();
                    let said = self.wait_for_human(id, &question, "waiting for you").await;
                    self.store.append_answered(call.id.clone(), said.clone())?;
                    messages.push(ChatMessage::tool_result(call.id.clone(), said));
                }
                // A request for a picture is the same wait with a different
                // ask: the row says what is missing and how to supply it. No
                // screen is captured here; the human provides the evidence.
                for call in completion
                    .tool_calls
                    .iter()
                    .filter(|c| c.function.name == REQUEST_IMAGE)
                {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    let reason = args
                        .get("reason")
                        .and_then(|q| q.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("the pixels matter to this task")
                        .to_string();
                    let question = format!(
                        "This task needs a picture: {reason}\nAttach it on this row with s, paste the picture path into the draft, and press Enter. You can answer with words instead if you have no picture."
                    );
                    let said = self
                        .wait_for_human(id, &question, "waiting for a picture")
                        .await;
                    self.store.append_answered(call.id.clone(), said.clone())?;
                    messages.push(ChatMessage::tool_result(call.id.clone(), said));
                }
                // Ordinary tools run through the registry; fan-out is the
                // loop's own move, because it needs the queue and the pool.
                {
                    if let Some(tools) = &mut self.tools {
                        let tools_began = std::time::Instant::now();
                        // A write belongs to the whole line, not just this
                        // row: a sibling's file is ours, another topic's is
                        // not. Bind the set before any tool can write.
                        let own = topic
                            .map(|t| self.queue.tasks_under(t))
                            .unwrap_or_else(|| vec![id.to_string()]);
                        tools.for_task(id.to_string());
                        tools.for_tasks(own);
                        // A shell command cannot be walked away from between
                        // calls, so the wait asks the row itself whether the
                        // human still wants it. This is the arming for that
                        // question, and the reason a cancel reaches inside a
                        // command rather than waiting for the round to end.
                        tools.for_row(self.queue.clone(), id);
                        let root = tools.root().to_path_buf();
                        // The calls of this round, in the order the model asked
                        // for them. Only the readings are gathered into a list
                        // that may be answered at once: a write and a command
                        // are a sequence, and answering them in a different
                        // order would be a different workspace.
                        let asked: Vec<(usize, Value)> = completion
                            .tool_calls
                            .iter()
                            .enumerate()
                            .filter(|(_, call)| call.function.name != FANOUT)
                            .filter(|(_, call)| call.function.name != ASK)
                            .filter(|(_, call)| call.function.name != REQUEST_IMAGE)
                            .filter(|(_, call)| call.function.name != "look")
                            .map(|(at, call)| {
                                (
                                    at,
                                    serde_json::from_str(&call.function.arguments)
                                        .unwrap_or(Value::Null),
                                )
                            })
                            .collect();
                        for (at, args) in &asked {
                            let call = &completion.tool_calls[*at];
                            let _ = self
                                .queue
                                .note(id, act(&call.function.name, args, Some(&root)));
                        }
                        // Three calls in one message are the round the ground
                        // asks for; one call is a round that re-sends the whole
                        // conversation to do one thing. The count is what the
                        // loop says out loud once it has seen three in a row,
                        // whatever the tool: a read is where it shows first,
                        // but a shell command asked for alone is the same
                        // round-trip in slower clothes.
                        let single_call = asked.len() == 1;
                        single_calls = if single_call { single_calls + 1 } else { 0 };
                        // The words are not the evidence. A round that writes
                        // a scratch script in /tmp names a write and changed
                        // nothing of the row's, and a survey made of those is
                        // still a survey: on the log this was read from, a
                        // row wrote fifteen such scripts and never touched a
                        // file of its own. So the count is measured -- the
                        // workspace's fingerprints before the calls and after
                        // -- and `a_look` only decides what to call the round
                        // when a row has no hands to change anything with.
                        let looked = !asked.is_empty()
                            && asked.iter().all(|(at, _)| {
                                let call = &completion.tool_calls[*at];
                                a_look(&call.function.name, &call.function.arguments)
                            });
                        let before = fingerprints(tools);
                        let readings = asked.len() > 1
                            && asked.iter().all(|(at, _)| {
                                matches!(
                                    completion.tool_calls[*at].function.name.as_str(),
                                    "read" | "search"
                                )
                            });
                        let mut outputs: Vec<pearl_tools::ToolOutput> =
                            Vec::with_capacity(asked.len());
                        if readings {
                            // A read changes nothing, so the round's readings
                            // do not depend on each other: asking them together
                            // is one wait instead of three. Their answers are
                            // kept in the order they were asked for.
                            let futures = asked.iter().map(|(at, args)| {
                                let call = &completion.tool_calls[*at];
                                tools.inspect(&call.function.name, args.clone())
                            });
                            for output in futures::future::join_all(futures).await {
                                outputs.push(output.unwrap_or_else(|| {
                                    pearl_tools::ToolOutput::err("not a reading tool")
                                }));
                            }
                        } else {
                            for (at, args) in &asked {
                                let call = &completion.tool_calls[*at];
                                outputs.push(tools.call(&call.function.name, args.clone()).await);
                            }
                        }
                        let worked = match (before, fingerprints(tools)) {
                            (Some(before), Some(after)) => before != after,
                            // A row without hands has no workspace to measure,
                            // so the command's words are all there is to read.
                            _ => !looked,
                        };
                        // `look` is a host tool: pixels are not a string, so
                        // its answer is built here rather than by the shell
                        // registry. The log keeps the reference beside the
                        // tool message, so a replay sends the same picture.
                        for call in completion
                            .tool_calls
                            .iter()
                            .filter(|c| c.function.name == "look")
                        {
                            let args: Value = serde_json::from_str(&call.function.arguments)
                                .unwrap_or(Value::Null);
                            let _ = self.queue.note(id, "looking at a picture on this row");
                            let (said, refs, parts) = match look_image(&self.queue, id, &args) {
                                Ok(found) => found,
                                Err(why) => (why, Vec::new(), Vec::new()),
                            };
                            let said = format!("{said}\n[round {rounds}]");
                            // The tool answer already carried these pixels.
                            // Mark them sent so the next human turn does not
                            // send the same picture a second time.
                            if !refs.is_empty() {
                                let seen = self.images_logged.entry(id).or_default();
                                for image in &refs {
                                    seen.insert((image.label.clone(), image.fingerprint));
                                }
                            }
                            self.store.append_answered_with_images(
                                call.id.clone(),
                                said.clone(),
                                refs,
                            )?;
                            messages.push(
                                ChatMessage::tool_result(call.id.clone(), said).with_images(parts),
                            );
                        }
                        for ((at, _), mut output) in asked.iter().zip(outputs) {
                            let call = &completion.tool_calls[*at];
                            if let Some(notice) = output.notice.clone() {
                                let _ = self.noticed(id, rounds, notice);
                            }
                            // A file read twice, unchanged, is the same text
                            // paid for twice. Said as a line when the first
                            // copy is still in the window: once it has been
                            // folded away, the model would be told to look at
                            // text it can no longer see.
                            if call.function.name == "read" {
                                let held =
                                    messages.iter().filter(|m| m.tool_call_id.is_some()).count();
                                match reads.get(&call.function.arguments) {
                                    Some((at, round, body))
                                        if *body == output.content
                                            && held.saturating_sub(*at) <= KEEP_RESULTS =>
                                    {
                                        output.content = format!(
                                            "[unchanged since round {round}: the file has not \
                                             changed, and the text you read then is above]"
                                        );
                                    }
                                    _ => {
                                        reads.insert(
                                            call.function.arguments.clone(),
                                            (held, rounds, output.content.clone()),
                                        );
                                    }
                                }
                            }
                            // The log keeps the answer as the tool gave it:
                            // the round number is the loop talking, not the
                            // tool, and a replay must not inherit it.
                            self.store
                                .append_answered(call.id.clone(), output.content.clone())?;
                            let mut said = output.content;
                            // A look at a file this stretch already read is
                            // named once: the window was paid to carry the
                            // text once, and paying again to meet the same
                            // words is a re-read the loop can see and the
                            // model cannot. A call that is not a look may
                            // have written -- a file the row itself changed
                            // is a file whose old text is gone, and a look
                            // at it again is fresh.
                            let is_look = a_look(&call.function.name, &call.function.arguments);
                            for path in touched(&call.function.name, &call.function.arguments) {
                                match seen.get(&path).copied() {
                                    Some((at, false)) if is_look => {
                                        seen.insert(path.clone(), (at, true));
                                        said.push_str(&format!(
                                            "\n[the loop: {path} was already read in round {at}]"
                                        ));
                                    }
                                    Some(known) if is_look => {
                                        seen.insert(path, known);
                                    }
                                    _ if is_look => {
                                        seen.insert(path, (rounds, false));
                                    }
                                    _ => {
                                        seen.remove(&path);
                                    }
                                }
                            }
                            if single_calls >= 3 {
                                said.push_str(&format!(
                                    "\n[the loop: {single_calls} rounds in a row have each \
                                     asked for one call; the calls you already know you \
                                     need belong in one message]"
                                ));
                            }
                            if call.function.name == "bash" {
                                if let Ok(args) =
                                    serde_json::from_str::<Value>(&call.function.arguments)
                                {
                                    if let Some(command) =
                                        args.get("command").and_then(Value::as_str)
                                    {
                                        if let Some(nudge) = sed_range_nudge(command) {
                                            said.push_str(&format!("\n[the loop: {nudge}]"));
                                        }
                                    }
                                }
                            }
                            said.push_str(&format!("\n[round {rounds}]"));
                            messages.push(ChatMessage::tool_result(call.id.clone(), said));
                        }
                        // The round's line is one round-trip: the model's wait
                        // and the tools it asked for.
                        self.queue
                            .add_time(id, tools_began.elapsed().as_millis() as u64);
                        stirred |= worked;
                        last_calls = asked.len();
                        if worked {
                            moved_at = rounds;
                        }
                    }
                }
                for call in &completion.tool_calls {
                    if call.function.name != FANOUT {
                        continue;
                    }
                    let fanout_began = std::time::Instant::now();
                    let _ = self.queue.note(id, "fanning out");
                    let text = self.fanout(id, &call.function.arguments).await;
                    // The round is what the human waited for. Children pay
                    // their own rows, but this row's bill was the one holding
                    // the conversation while they ran.
                    self.queue
                        .add_time(id, fanout_began.elapsed().as_millis() as u64);
                    self.store.append_answered(call.id.clone(), text.clone())?;
                    messages.push(ChatMessage::tool_result(
                        call.id.clone(),
                        format!("{text}\n[round {rounds}]"),
                    ));
                }
                // A page written on this round stands in for the rounds before
                // it, this one included: the round is the page's own source,
                // and a page that left it behind would carry its raw material
                // beside its summary.
                if self.take_page(id, rounds, &completion.content)? {
                    messages = self.messages()?;
                }
                // A round that priced the work and started it in the same
                // message is a round the price block below never sees, so the
                // words the price owes the model are said here, after the last
                // result: a tool message has to follow the call it answers.
                if let Some(plan) = priced {
                    messages.push(ChatMessage::new(Role::User, facts::plan_taken(Some(plan))));
                }
                continue;
            }

            self.keep_thinking(id, &completion)?;
            self.store
                .append(EntryRole::Assistant, completion.content.clone())?;
            // A row's first message says what the work will cost. The number
            // is recorded and never gates anything: it is what the row
            // promised, and the promise is read back to it every round against
            // what it has spent. A question asked before a spend hands the
            // decision to the human; the row does the work it was given.
            if let Some(plan) = priced {
                // The price is not the work. The round after it is, so the
                // loop goes on with the words the row owes itself: a row that
                // answers with a price has answered nothing yet.
                messages.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                messages.push(ChatMessage::new(Role::User, facts::plan_taken(Some(plan))));
                continue;
            }
            // What this row wrote, so the report can say whether its work
            // happened. The ledger names the task behind every write; a
            // whole-tree comparison taken across the row would also name paths
            // another line wrote while this one was reading, and the reader
            // would be told it changed things it never touched.
            let changed = self
                .tools
                .as_ref()
                .map(|tools| tools.paths_of(&id.to_string()))
                .unwrap_or_default();
            self.queue.changed_to(id, changed)?;
            // The page is taken out of the answer even on the round that
            // answers: a row that fills its window while answering writes the
            // page in that same message, and what the human reads is the
            // answer beside it (ADR 68). A round that said only the page has
            // answered nothing yet -- the fold is recorded and the row goes
            // on, because a page standing where the answer belongs is exactly
            // how a request gets settled without being done.
            let wrote_a_page = facts::carry(&completion.content).is_some();
            if wrote_a_page {
                self.take_page(id, rounds, &completion.content)?;
            }
            // A page is not the answer, taken or not: a row that wrote one and
            // nothing else has said what it did and nothing about the request,
            // so the words go to the log -- the fold if it was taken, the
            // whole page if it was not -- and the row goes on.
            let said = if wrote_a_page {
                facts::without_page(&completion.content)
            } else {
                completion.content.clone()
            };
            if wrote_a_page && said.trim().is_empty() {
                messages = self.messages()?;
                continue;
            }
            // A row that read drunk was asked for words and has answered in
            // them, so the work is not finished -- it is out of this row's
            // hands. The moves it would have offered are not offered here: a
            // key the human has to press to continue the row is the work
            // handed back over their head, and what the row can name it can
            // start. The first move becomes the row after it, which is queued
            // and goes on at once; the words that would have offered the
            // moves are not the answer, so the answer is what is left of it.
            let answered = if drunk {
                let (words, moves) = pearl_core::next::split(&said);
                if let Some(the_move) = moves.first() {
                    self.queue.continue_after(id, the_move.clone())?;
                }
                words.to_string()
            } else {
                said
            };
            self.queue.complete(id, answered)?;
            return Ok(Some(id));
        }
    }

    /// Put the task in front of the human and wait for their answer.
    ///
    /// The row says it is waiting and shows the question; the answer comes back
    /// as the human's next message, so the model reads it where a person would
    /// put it. A task taken away, finished or failed while the question stands
    /// ends the wait -- a question nobody can answer is not a reason to hang.
    async fn wait_for_human(&mut self, id: NodeId, question: &str, note: &str) -> String {
        // The line is written while the row is still running: a note is only
        // kept on a running row, and asking first put the row in the state
        // that refused it -- so the one line that said the loop was waiting on
        // a human was the one line that never landed.
        let _ = self.queue.note(id, note);
        if let Err(e) = self.queue.ask(id, question) {
            return format!("ask: {e}");
        }
        self.asking = Some(question.to_string());
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            if self.halted(id) {
                self.asking = None;
                return String::from("ask: the human took the task away before answering");
            }
            match self.queue.get(id).map(|n| n.state) {
                Some(pearl_core::NodeState::Running) => {
                    return String::from(
                        "ask: the human has answered; their answer is the next message",
                    );
                }
                Some(pearl_core::NodeState::Queued)
                | Some(pearl_core::NodeState::Paused)
                | Some(pearl_core::NodeState::AwaitingInput) => {}
                _ => {
                    self.asking = None;
                    return String::from("ask: the task ended before the question was answered");
                }
            }
        }
    }

    /// Move what the human said while the task worked into the conversation.
    ///
    /// The scheduler decides where the boundary is; this only carries out what
    /// it drained. Each drained message is written to the log in the human's
    /// name and handed back for the wire, in that order, so a resumed task
    /// reads it from the record rather than being told it twice. A task whose
    /// state has moved on drains nothing: the words stay on the row for
    /// whoever picks the work up next.
    fn read_steering(&mut self, id: NodeId) -> Result<Vec<ChatMessage>, RunnerError> {
        let mut read = Vec::new();
        let mut asking = self.asking.take();
        // Pictures belong to the row, but a request is built from the log:
        // without this, a person attaches a screenshot, presses Enter, and the
        // next round sees only the words. A per-row set remembers what this
        // conversation already sent. Reading the whole log here would copy a
        // night of work into memory just to answer one line.
        let known = self.images_logged.get(&id).cloned().unwrap_or_default();
        let mut fresh = Some(
            self.queue
                .images(id)
                .into_iter()
                .filter(|image| !known.contains(&(image.label.clone(), image.fingerprint)))
                .collect::<Vec<_>>(),
        );
        for event in Scheduler::new().at_boundary(&mut self.queue, id) {
            if let Event::SteeringInjected { text, .. } = event {
                // The first thing the human says after a question answers it,
                // and the words alone do not say what: "17" is a number only
                // beside the list it counts. The question goes with the answer
                // into the human's own turn, which is the one thing a fold
                // keeps.
                let text = match asking.take() {
                    Some(asked) => format!("{text}\n\n[answering: {asked}]"),
                    None => text,
                };
                let images = fresh.take().unwrap_or_default();
                if !images.is_empty() {
                    let seen = self.images_logged.entry(id).or_default();
                    for image in &images {
                        seen.insert((image.label.clone(), image.fingerprint));
                    }
                }
                let text = if images.is_empty() {
                    text
                } else {
                    let labels = images
                        .iter()
                        .map(|i| format!("图{} {}", i.label, i.name))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{text}\n\n[attached: {labels}]")
                };
                let message = if images.is_empty() {
                    self.store.append(EntryRole::User, text.clone())?;
                    ChatMessage::new(Role::User, text.clone())
                } else {
                    let (parts, missing) = image_parts(&images);
                    let said = with_missing(text.clone(), missing);
                    self.store
                        .append_with_images(EntryRole::User, said.clone(), images)?;
                    ChatMessage::new(Role::User, said).with_images(parts)
                };
                // The turn is handed back as a message too: rebuilding the
                // conversation from the log is not guaranteed before the next
                // request, and a picture read only from the log would be lost
                // in the one request that answers the human.
                read.push(message);
            }
        }
        self.asking = asking;
        Ok(read)
    }

    /// Whether the human has taken this task away from the runner.
    ///
    /// Waiting on an answer is the runner's own work, not the human's: the row
    /// it asked the question on is the row it is holding. Read as a cancel,
    /// the wait ended on its first poll -- a fifth of a second, less time than
    /// it takes to read a question -- and the answer that came later arrived
    /// at a row no loop was standing on. The human answered, the row said it
    /// was running, and the round never moved again.
    fn halted(&self, id: NodeId) -> bool {
        !matches!(
            self.queue.get(id).map(|node| node.state),
            Some(NodeState::Running | NodeState::AwaitingInput)
        )
    }

    /// A side question: ask the model against the log as read-only context and
    /// return the answer and what it was billed. Nothing enters the queue or
    /// the log; the aside lives on the surface, not in the record.
    ///
    /// The bill is returned rather than only charged because the aside is the
    /// one charge nothing writes down: handed back, it can be shown in the line
    /// that shows the answer, and a total holding a charge no line explains
    /// stops being unexplainable.
    pub async fn btw(&mut self, question: &str) -> Result<(String, pearl_core::Cost), RunnerError> {
        let mut messages = self.messages()?;
        messages.push(ChatMessage::new(Role::User, question.to_string()));
        let asked_model = self.settings.model();
        let request = CompletionRequest {
            model: asked_model.clone(),
            effort: self.settings.effort(),
            dialect: self.settings.dialect(),
            window: self.settings.window(),
            messages,
            stream: false,
            tools: vec![],
        };
        let began = std::time::Instant::now();
        let completion = self.provider.complete(request).await?;
        // A side question enters no task and no log, but it is still billed.
        let mut cost = pearl_core::Cost::round(
            completion.usage.prompt_tokens,
            completion.usage.completion_tokens,
            began.elapsed().as_millis() as u64,
        );
        cost.cached = completion.usage.cached_tokens;
        cost.actual_usd_nano = completion.usage.cost_nano_usd;
        let house = self.provider.house();
        if house.is_empty() {
            self.gauge.charge(cost);
        } else {
            self.gauge
                .charge_for_model(cost, stamped_now(), house, asked_model);
        }
        Ok((completion.content, cost))
    }

    /// Drain the queue, running every dispatchable task in order.
    pub async fn run(&mut self) -> Result<usize, RunnerError> {
        let mut count = 0;
        while self.step().await?.is_some() {
            count += 1;
        }
        Ok(count)
    }

    /// Serve the queue until `stop` trips: run what has been placed, then wait
    /// for more instead of returning. This is the surface's engine -- the
    /// process keeps one queue in front of the human and behind it a runner
    /// that never exits because the queue happened to be empty.
    pub async fn serve(&mut self, stop: watch::Receiver<bool>) -> Result<usize, RunnerError>
    where
        P: Send + Sync + 'static,
    {
        pearl_runtime::serve(self, stop).await
    }

    /// Fan a running node out into child tasks, each with its own derived
    /// log. The children are the parallel execution; the human keeps one
    /// focus on the parent. The parent finishes only when every child settles.
    pub fn spawn(
        &mut self,
        parent: NodeId,
        titles: &[impl AsRef<str>],
    ) -> Result<Vec<Spawned>, RunnerError> {
        let pool = SubagentPool::new(self.store.dir()).with_own(
            self.tools
                .as_ref()
                .map(|t| t.own().clone())
                .unwrap_or_default(),
        );
        let workspace = self.tools.as_ref().map(|t| t.root().to_path_buf());
        Ok(pool.spawn(&mut self.queue, parent, titles, workspace.as_deref())?)
    }

    /// Run the children of a fan-out at the same time, each in its own
    /// workspace copy, and settle each one as its result arrives. The queue
    /// marks every child running before the fan-in, so the surface shows them
    /// all in flight while they are, and the human's focus never leaves the
    /// parent.
    pub async fn run_children(
        &mut self,
        spawned: &[Spawned],
        row: NodeId,
    ) -> Result<usize, RunnerError> {
        // A child has the hands its parent has, because its work lands: the
        // copy keeps two children from colliding, and `land` puts what one of
        // them changed into the trunk as one op (M125).
        let mut titles = Vec::with_capacity(spawned.len());
        for s in spawned {
            titles.push(
                self.queue
                    .get(s.child)
                    .map(|n| n.title.clone())
                    .unwrap_or_default(),
            );
            self.queue.start(s.child)?;
        }

        let provider = &self.provider;
        let settings = &self.settings;
        let queue = &self.queue;
        let gauge = &self.gauge;
        let hands = self.tools.as_ref();
        let runs = spawned.iter().zip(titles).map(|(s, title)| async move {
            let settled = match Store::open(&s.log) {
                Ok(store) => {
                    let tools = child_tools(hands, queue, &s.workspace, &s.log, s.child);
                    run_child(
                        provider,
                        settings,
                        title,
                        store,
                        tools,
                        queue.clone(),
                        s.child,
                        gauge.clone(),
                    )
                    .await
                }
                Err(e) => Err(e.to_string()),
            };
            (s.child, settled)
        });
        let outcomes = futures::future::join_all(runs).await;

        let mut settled = 0;
        for (child, result) in outcomes {
            let Some(spawn) = spawned.iter().find(|s| s.child == child) else {
                continue;
            };
            self.settle_child(spawn, result, row)?;
            settled += 1;
        }
        Ok(settled)
    }

    /// Put a child's ending on its row: what it answered and what that lands
    /// in the trunk, that it stopped for want of rounds and may go on, or why
    /// it failed with its copy kept as the only record of the attempt.
    fn settle_child(
        &mut self,
        spawn: &Spawned,
        ended: Result<Ending, String>,
        row: NodeId,
    ) -> Result<(), RunnerError> {
        let child = spawn.child;
        // Where the row stands decides what its last stretch leaves behind.
        //
        // A row the human stopped with the space bar is going on: the next
        // stretch begins against the copy it was given and the before-snapshot
        // beside its log, so a paused child keeps both (ADR 61). Its rounds
        // stop where they stand, and nothing about the stretch is landed or
        // thrown away.
        //
        // The human's cancel walks the tree, so a child can be settled by the
        // press before its last round is read back here. There is no row left
        // to report to, and work nobody asked for any more does not land in
        // the trunk -- nor does the work of a row that failed, because a copy
        // left behind in the scratch root is never read again. What it wrote
        // is still in its own log, which is where the row is read.
        match self.queue.get(child).map(|node| node.state) {
            Some(NodeState::Paused) => return Ok(()),
            Some(NodeState::Running) => {}
            _ => {
                Self::unmake(&spawn.workspace);
                return Ok(());
            }
        }
        // A landing happens at the end of the child's last round. Naming that
        // round is what places the line in the child's report, where the
        // rounds above it already say what the landing concluded.
        let round = self.queue.get(child).map_or(0, |n| n.bills.len());
        match ended {
            Ok(Ending::Answered(text)) => {
                let landing = self.land(spawn, row).unwrap_or_else(|why| {
                    Landing::Refused(Refusal {
                        why,
                        conflicts: Vec::new(),
                    })
                });
                let landed = match landing {
                    Landing::Landed(said) => {
                        let _ = self.noticed(child, round, said);
                        true
                    }
                    Landing::None => true,
                    Landing::Refused(refusal) => {
                        // A conflict leaves the child's version of that path
                        // in its copy. Throwing the copy away made the report
                        // say work had been done that nobody could find. Keep
                        // it and name every path still there, with both
                        // versions, so the next round need not open a diff.
                        let mut said = format!("not landed: {}", refusal.why);
                        for (path, child_text, trunk_text) in &refusal.conflicts {
                            said.push_str(&format!(
                                " | child's {}: {} | trunk's {}: {}",
                                path.display(),
                                child_text,
                                path.display(),
                                trunk_text
                            ));
                        }
                        if !spawn.workspace.as_os_str().is_empty() {
                            said.push_str(&format!(
                                " | its work is in {}",
                                spawn.workspace.display()
                            ));
                        }
                        let _ = self.noticed(child, round, pearl_core::one_line(&said));
                        if !refusal.conflicts.is_empty() {
                            self.open_resolve_row(row, &refusal);
                        }
                        false
                    }
                };
                self.queue.complete(child, text)?;
                // Only a landing that reached the trunk leaves a second
                // workspace that belongs to nobody. A refused one keeps its
                // copy as the only record of what the child wrote.
                if landed {
                    Self::unmake(&spawn.workspace);
                }
            }
            Err(why) => {
                // A child that failed has not landed, so what it wrote is
                // still only in its copy -- and that copy is the only record
                // of the attempt. It is named and kept, and the human throws
                // it away when they are done with it.
                let kept = (!spawn.workspace.as_os_str().is_empty())
                    .then(|| spawn.workspace.display().to_string());
                let said = match kept {
                    Some(dir) => format!("{why} (its work is in {dir})"),
                    None => why,
                };
                self.queue.fail(child, said)?;
            }
        }
        Ok(())
    }

    /// Which topic a resolve row is for, from its steering marker.
    fn resolve_topic(&self, id: NodeId) -> Option<NodeId> {
        let node = self.queue.get(id)?;
        node.title
            .starts_with(WORKTREE_RESOLVE)
            .then(|| topic_from_hint(&node))
            .flatten()
    }

    /// Settle a landing row without letting a mechanical failure kill the
    /// runner: the row fails in words, the binding and tree stay, and the next
    /// row runs.
    fn settle_landing(
        &mut self,
        id: NodeId,
        outcome: Result<String, RunnerError>,
    ) -> Result<(), RunnerError> {
        match outcome {
            Ok(said) => {
                self.queue.complete(id, said)?;
            }
            Err(why) => {
                self.queue.fail(id, format!("landing failed: {why}"))?;
            }
        }
        Ok(())
    }

    /// Which topic a landing row is for. The id travels in the row's own
    /// steering, so a restored row knows its tree without a second index.
    fn landing_target(&self, id: NodeId) -> Option<NodeId> {
        let node = self.queue.get(id)?;
        if !node.title.starts_with(WORKTREE_LANDING) {
            return None;
        }
        topic_from_hint(&node).or_else(|| {
            node.title
                .strip_prefix(WORKTREE_LANDING)
                .and_then(|rest| rest.split_whitespace().last())
                .and_then(|id| id.parse::<NodeId>().ok())
        })
    }

    /// Put one topic's worktree into the trunk as one undoable landing.
    /// The worktree keeps its own ledger; only this op crosses into the
    /// launch's ledger (ADR 95).
    fn land_worktree(&mut self, topic: NodeId, row: NodeId) -> Result<String, RunnerError> {
        let Some(binding) = self.queue.get(topic).and_then(|node| node.worktree.clone()) else {
            return Ok(String::from("this topic no longer has a worktree to land"));
        };
        let path = std::path::PathBuf::from(&binding.path);
        let node = self.queue.get(topic);
        let title = node
            .as_ref()
            .map(|node| node.title.clone())
            .unwrap_or_else(|| String::from("the worktree"));
        if let Some(node) = &node {
            let unfinished: Vec<String> = node
                .children
                .iter()
                .filter_map(|child| self.queue.get(*child))
                .filter(|child| !child.is_settled())
                .map(|child| child.title.clone())
                .collect();
            if !unfinished.is_empty() {
                return Ok(pearl_core::one_line(&format!(
                    "not landed: \"{title}\" still has unfinished work ({}); wait for it or cancel it before landing",
                    unfinished.join(", ")
                )));
            }
        }
        if !path.is_dir() {
            return Err(RunnerError::Workspace(format!(
                "this topic's worktree is gone: {}",
                path.display()
            )));
        }
        if !pearl_tools::worktree::base_path(&path).is_file() {
            return Err(RunnerError::Workspace(format!(
                "the worktree at {} has no pearl base",
                path.display()
            )));
        }
        let base = pearl_tools::worktree::read_base(&path).map_err(|why| {
            RunnerError::Workspace(format!("{why}; its work is still in {}", path.display()))
        })?;
        // The landing writes into the trunk, even though the row may sit
        // under the topic whose tree is being landed.
        self.stand_in_launch_root();
        let landing = self
            .land_from(&path, &base, &title, row, true)
            .map_err(RunnerError::Workspace)?;
        let said = match landing {
            Landing::Landed(said) => said,
            Landing::None => format!("nothing to land from {title}"),
            Landing::Refused(refusal) => {
                let mut said = format!("not landed: {}", refusal.why);
                for (conflict, worktree_text, trunk_text) in &refusal.conflicts {
                    said.push_str(&format!(
                        " | worktree's {}: {} | trunk's {}: {}",
                        conflict.display(),
                        worktree_text,
                        conflict.display(),
                        trunk_text
                    ));
                }
                said.push_str(&format!(" | its work is still in {}", path.display()));
                self.open_worktree_resolve_row(topic, &refusal);
                return Ok(pearl_core::one_line(&said));
            }
        };
        self.queue.unbind_worktree(topic)?;
        let root = self
            .launch_root
            .clone()
            .ok_or_else(|| RunnerError::Workspace(String::from("the launch root is unknown")))?;
        if let Err(why) = pearl_tools::worktree::remove(&root, &path) {
            return Ok(format!(
                "{said}; the worktree at {} is still there: {why}",
                path.display()
            ));
        }
        Ok(said)
    }

    /// Open the row that resolves a refused landing, beside the row that
    /// fanned out. The model in the next round can read the two versions and
    /// decide; a human can hold, move or cancel the row with the keys they
    /// already know. One open resolve row per parent, so a task that keeps
    /// fanning out into the same conflict does not bury the queue (M158).
    fn open_resolve_row(&mut self, parent: NodeId, refusal: &Refusal) {
        self.open_resolve_row_with(
            parent,
            refusal,
            "resolve the landing:",
            1,
            "the child wrote",
            None,
        );
    }

    /// The same idea for a worktree, with a bound: a topic can touch dozens
    /// of paths, and one `O` must not pour a hundred rows onto the queue.
    /// The rest of the conflicts stay in the worktree and are named in the
    /// landing row's report (ADR 95).
    fn open_worktree_resolve_row(&mut self, topic: NodeId, refusal: &Refusal) {
        self.open_resolve_row_with(
            topic,
            refusal,
            WORKTREE_RESOLVE,
            3,
            "the worktree wrote",
            Some(topic),
        );
    }

    fn open_resolve_row_with(
        &mut self,
        parent: NodeId,
        refusal: &Refusal,
        prefix: &str,
        limit: usize,
        source: &str,
        linked: Option<NodeId>,
    ) {
        let mut open = self
            .queue
            .view()
            .iter()
            .filter(|n| {
                n.title.starts_with(prefix)
                    && !matches!(
                        n.state,
                        NodeState::Done | NodeState::Failed | NodeState::Cancelled
                    )
            })
            .count();
        for (path, child_text, trunk_text) in &refusal.conflicts {
            if open >= limit {
                break;
            }
            let title = format!("{prefix} {}", path.display());
            let Ok((id, _)) = self.queue.continue_after(parent, title) else {
                break;
            };
            open += 1;
            let mut words = String::new();
            if let Some(topic) = linked {
                words.push_str(&format!("{WORKTREE_TARGET} {topic}\n"));
            }
            words.push_str(&format!(
                "[the landing was refused] {}\n{source} in {}:\n{}\nThe trunk now holds in {}:\n{}\nDecide what should become of this path. Edit {} in this worktree to the content that should land; the next O carries it to the trunk.",
                refusal.why,
                path.display(),
                child_text,
                path.display(),
                trunk_text,
                path.display()
            ));
            let _ = self.queue.steer(id, words);
        }
    }

    /// Go on with a child the human gave another stretch.
    ///
    /// A child that spent its rounds stopped with its work in hand: a log of
    /// every round and a copy holding what it wrote. Both are still there, and
    /// the key that goes on with a row goes on with this one -- the same log,
    /// the same copy, and the same before-snapshot, so the second stretch reads
    /// the first as work in progress and what it writes lands as its own.
    async fn resume_child(&mut self, id: NodeId) -> Result<Option<NodeId>, RunnerError> {
        let title = self
            .queue
            .get(id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let log = child_log(&self.store.dir(), id);
        let base = read_base(&log).unwrap_or_default();
        let workspace = self
            .tools
            .as_ref()
            .map(|tools| child_copy(tools.root(), id))
            .filter(|copy| copy.is_dir())
            .unwrap_or_default();
        self.queue.start(id)?;
        let store = Store::open(&log)?;
        let tools = child_tools(self.tools.as_ref(), &self.queue, &workspace, &log, id);
        let ended = run_child(
            &self.provider,
            &self.settings,
            title,
            store,
            tools,
            self.queue.clone(),
            id,
            self.gauge.clone(),
        )
        .await;
        self.settle_child(
            &Spawned {
                child: id,
                log,
                workspace,
                base,
            },
            ended,
            id,
        )?;
        Ok(Some(id))
    }

    /// Throw a child's copy away, and the shelf it stood on if it is the last.
    ///
    /// Only ever called on a path this run made, and only once nothing reads
    /// it: a copy is the whole workspace, and a fan-out of ten leaves ten of
    /// them beside the parent if nobody puts them back.
    fn unmake(workspace: &std::path::Path) {
        if workspace.as_os_str().is_empty() || !workspace.exists() {
            return;
        }
        let _ = std::fs::remove_dir_all(workspace);
        if let Some(shelf) = workspace.parent() {
            // Fails while another child is still in it, which is the answer
            // wanted: the shelf goes when the last copy does.
            let _ = std::fs::remove_dir(shelf);
        }
    }

    /// Put a child's files into the trunk as one op. What differs from the
    /// copy the child was handed is what it changed. Clean paths cross even
    /// when another path has moved in the trunk; only that path stays behind
    /// (ADR 48, ADR 95).
    fn land(&self, spawned: &Spawned, row: NodeId) -> Result<Landing, String> {
        let title = self
            .queue
            .get(spawned.child)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        self.land_from(&spawned.workspace, &spawned.base, &title, row, false)
    }

    /// The same landing for any second tree: a worktree leaves its files in
    /// the trunk through this door, exactly as a fan-out child does (ADR 95).
    fn land_from(
        &self,
        workspace: &std::path::Path,
        base: &[(std::path::PathBuf, FileSnapshot)],
        title: &str,
        row: NodeId,
        refresh_base: bool,
    ) -> Result<Landing, String> {
        let Some(tools) = &self.tools else {
            return Ok(Landing::None);
        };
        if workspace.as_os_str().is_empty() {
            return Ok(Landing::None);
        }
        let scope = tools.scope().retarget(workspace);
        let now = Baseline::snapshots_of_scoped(workspace, tools.own(), &scope)
            .map_err(|e| e.to_string())?;
        let mut changed: Vec<(std::path::PathBuf, Option<Vec<u8>>)> = Vec::new();
        for (rel, snapshot) in &now {
            let untouched = base.iter().any(|(had, old)| had == rel && old == snapshot);
            if !untouched {
                let bytes = std::fs::read(workspace.join(rel)).map_err(|e| e.to_string())?;
                changed.push((rel.clone(), Some(bytes)));
            }
        }
        for (rel, _) in base {
            if !now.iter().any(|(has, _)| has == rel) {
                changed.push((rel.clone(), None));
            }
        }
        if changed.is_empty() {
            return Ok(Landing::None);
        }
        let root = tools.root();
        let mut files = Vec::with_capacity(changed.len());
        let mut conflicts = Vec::new();
        let mut converged: Vec<(std::path::PathBuf, Option<FileSnapshot>)> = Vec::new();
        let mut clean_updates: Vec<(std::path::PathBuf, Option<FileSnapshot>)> = Vec::new();
        for (rel, after) in &changed {
            let path = root.join(rel);
            let before = std::fs::read(&path).ok();
            // Both sides have let this path go. There is no version to choose
            // between and no write to make: refusing here opened a resolve row
            // for a path nobody held, which is what Finder metadata did when a
            // child's copy dropped it and the trunk had none either.
            if after.is_none() && before.is_none() {
                converged.push((rel.clone(), None));
                continue;
            }
            // Both sides already hold these bytes. Writing them again would
            // change nothing, and refusing asked the human to choose between
            // two identical versions of the path.
            if after
                .as_ref()
                .zip(before.as_ref())
                .is_some_and(|(child, trunk)| child == trunk)
            {
                converged.push((rel.clone(), after.as_deref().map(FileSnapshot::of)));
                continue;
            }
            let expected: Option<&FileSnapshot> = base
                .iter()
                .find(|(had, _)| had == rel)
                .map(|(_, snapshot)| snapshot);
            let same = match (expected, &before) {
                (Some(old), Some(bytes)) => old.matches(bytes),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let child_text = after
                    .as_ref()
                    .map(|bytes| shown(bytes))
                    .unwrap_or_else(|| String::from("<the child deleted this path>"));
                let trunk_text = before
                    .as_ref()
                    .map(|bytes| shown(bytes))
                    .unwrap_or_else(|| String::from("<the trunk has no such path>"));
                conflicts.push((rel.clone(), child_text, trunk_text));
                continue;
            }
            clean_updates.push((rel.clone(), after.as_deref().map(FileSnapshot::of)));
            files.push((path, before, after.clone()));
        }
        let landed = files.len();
        for (path, _, after) in &files {
            match after {
                Some(bytes) => {
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
                }
                None => {
                    std::fs::remove_file(path).map_err(|e| e.to_string())?;
                }
            }
        }
        if let Some(suite) = self.settings.tests() {
            if let Err(why) = run_suite(root, &suite) {
                for (path, before, _) in &files {
                    match before {
                        Some(bytes) => {
                            let _ = std::fs::write(path, bytes);
                        }
                        None => {
                            let _ = std::fs::remove_file(path);
                        }
                    }
                }
                return Ok(Landing::Refused(Refusal { why, conflicts }));
            }
        }
        // Clean paths cross as one undo even when another path has to stay.
        // Leaving them in the worktree because one file moved in the trunk
        // stranded work the human could no longer find on the trunk.
        if !files.is_empty() {
            let ops = tools.ledger();
            let op = ops.next_op();
            // The row that asked for the child is the row whose undo takes the
            // landing back: the files are in the trunk because of its round,
            // not because of the child's own copy, which is thrown away.
            ops.record_landing(op, row.to_string(), format!("land {title}"), files);
        }
        if refresh_base {
            let mut updates = converged;
            updates.extend(clean_updates);
            pearl_tools::worktree::advance_base(workspace, &updates)?;
        }
        if landed == 0 && conflicts.is_empty() {
            return Ok(Landing::None);
        }
        if !conflicts.is_empty() {
            let names = conflicts
                .iter()
                .map(|(path, _, _)| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Landing::Refused(Refusal {
                why: format!(
                    "{names} changed in the trunk after {title} started, so those paths stayed in the worktree"
                ),
                conflicts,
            }));
        }
        Ok(Landing::Landed(format!(
            "landed {landed} file(s) from {title}"
        )))
    }
}

/// Run one child to completion in its own log and workspace copy, and
/// return its final text. A child that fails returns its reason, which settles
/// the node as failed rather than touching its siblings' trees.
async fn run_child<P: Provider>(
    provider: &P,
    settings: &Settings,
    title: String,
    mut store: Store,
    mut tools: Option<ToolRegistry>,
    queue: Queue,
    id: NodeId,
    gauge: pearl_core::Gauge,
) -> Result<Ending, String> {
    // A child's entries belong to the child, so its own log says whose they
    // are: that is how the report is read back for that row.
    store.in_task(Some(id.to_string()));
    // A child going on is not a child being born. Its log already holds the
    // words it was given and every round it spent, and the round that stopped
    // it is the work this stretch starts from: appending the ground and the
    // title again would ask a fresh question and throw that away -- and the
    // copy would still hold the writes nobody could name.
    let already = store
        .read_view(None, &Default::default())
        .map_err(|e| e.to_string())?;
    if already.is_empty() {
        // A child is a task, and was born without the words a task is born
        // with: neither the rule about putting the reads in one message nor the
        // one about answering and stopping ever reached it, so the tasks that
        // re-read the most were the ones nobody had told.
        if let Some(hands) = &tools {
            store
                .append(
                    EntryRole::System,
                    crate::ground::child_words(hands.root(), hands.policy(), hands.net()),
                )
                .map_err(|e| e.to_string())?;
        }
        store
            .append(EntryRole::User, title)
            .map_err(|e| e.to_string())?;
    } else {
        store
            .append(
                EntryRole::User,
                String::from(
                    "[going on: the human gave this task another stretch; the rounds above \
                     are work in progress, not an answer]",
                ),
            )
            .map_err(|e| e.to_string())?;
    }
    let messages = store
        .read_view(None, &Default::default())
        .map_err(|e| e.to_string())?;
    let mut messages = replay(&messages);
    let specs = tools.as_ref().map(|t| t.specs()).unwrap_or_default();
    let mut rounds = 0;
    // What the child's last request was billed for, so its rows say what a
    // round added rather than the whole conversation it re-read.
    let mut read: Option<u32> = None;
    // The line the child's older outputs were folded at, so it is told once
    // per seam and not once per round.
    let mut stubbed = 0;
    loop {
        // A child whose row has been taken away is a child nobody is going to
        // read. The parent's cancel walks the tree, so the row is already
        // settled by the time the next round comes round -- and without this
        // it kept asking the model, and paying for it, until its rounds ran
        // out, which made a cancelled fan-out the most expensive kind there
        // was. The rounds it did are in its own log, which is where the row is
        // read from, so the log also says why they stop.
        if stopped(&queue, id) {
            let _ = store.append(
                EntryRole::User,
                "[the human took this task away: the rounds above are work in progress, not an answer]",
            );
            return Err(TAKEN_AWAY.into());
        }
        rounds += 1;
        // A child's conversation is its work, and its older outputs are worth
        // as little to it as they are to the parent: the same line as the
        // newest few are the work in hand. Without this a child that reads
        // forty files re-sent all forty on every round, and the fan-out that
        // exists to spend less spent more.
        let fold = Fold::new(KEEP_RESULTS, RESULT_STEP, settings.fold_at());
        let folded = fold_results(
            &mut messages,
            |m| m.tool_call_id.as_ref().map(|_| (None, m.content.as_str())),
            |m| &mut m.content,
            &fold,
        );
        if folded.folded > stubbed {
            // A child going on is born into a conversation that already holds
            // folds, and the notice that announced them is still on the row;
            // the stretch's first round sets the baseline and says nothing.
            stubbed = folded.folded;
            queue.folded(id);
            if rounds > 1 {
                let said = queue
                    .get(id)
                    .map(|n| n.cost.rounds as usize + 1)
                    .unwrap_or(rounds);
                let _ = queue.notice_at(
                    id,
                    &clock(),
                    said,
                    format!(
                        "results: folded {} older tool {} to a line each, kept the \
                         newest {} whole ({} of {} tokens); the log keeps them whole",
                        folded.folded,
                        if folded.folded == 1 {
                            "output"
                        } else {
                            "outputs"
                        },
                        folded.whole,
                        folded.carried,
                        fold.tail().tokens()
                    ),
                );
            }
        }
        let _ = queue.note(id, "asking the model");
        let asked_model = settings.model();
        let request = CompletionRequest {
            model: asked_model.clone(),
            effort: settings.effort(),
            dialect: settings.dialect(),
            window: settings.window(),
            messages: messages.clone(),
            stream: false,
            tools: specs.clone(),
        };
        let began = std::time::Instant::now();
        queue.round_began(id, began);
        let completion = provider
            .complete(request)
            .await
            .map_err(|e| e.to_string())?;
        let mut cost = pearl_core::Cost::round(
            completion.usage.prompt_tokens,
            completion.usage.completion_tokens,
            began.elapsed().as_millis() as u64,
        );
        // What the endpoint served from its cache is half of what the round
        // cost. A child's row is read in the same window as its parent's, and
        // a bill that forgets the saving makes the fan-out the expensive part
        // of the night when it was the cheap one.
        cost.cached = completion.usage.cached_tokens;
        cost.actual_usd_nano = completion.usage.cost_nano_usd;
        let added = read.map(|was| completion.usage.prompt_tokens.saturating_sub(was));
        read = Some(completion.usage.prompt_tokens);
        let root = tools.as_ref().map(|tools| tools.root().to_path_buf());
        // A child is told to price its work in its first message, just as a
        // row in the trunk is. Reading that price here is the difference
        // between a report that shows what the child promised and one that
        // settles the estimate as the answer and never does the work.
        let priced = match queue.plan(id) {
            Some(_) => None,
            None => pearl_core::Plan::parse(&completion.content),
        };
        let mut note = work(&completion, root.as_deref());
        if priced.is_some() && !completion.wants_tools() {
            // The estimate's numbers have a line of their own above the
            // rounds, in full. This note only names the round as the price:
            // repeating the numbers here printed the same promise twice,
            // once in each shape. The plan itself is still recorded below.
            note = String::from("plan");
        }
        let at = stamped_now();
        let house = provider.house();
        let bill = match added {
            Some(added) => pearl_core::Bill::reading(cost, added, note).at(at),
            None => pearl_core::Bill::doing(cost, note).at(at),
        };
        let bill = bill.model(asked_model.clone());
        let bill = if house.is_empty() {
            bill
        } else {
            bill.house(house.clone())
        };
        queue.charge(id, bill.clone());
        // The promise is recorded as soon as it is read, whether the round
        // went on to call tools or not. A price left until the answer is
        // settled is a report written after the spend, not an estimate.
        if let Some(plan) = priced {
            queue.plan_the_row(id, plan).map_err(|e| e.to_string())?;
        }
        // The round's bill, written where the round happened. A child asks
        // for no tools of its own here, so the wait is the whole round.
        if let Ok(text) = serde_json::to_string(&bill) {
            store
                .append(EntryRole::Bill, text)
                .map_err(|e| e.to_string())?;
        }
        if house.is_empty() {
            gauge.charge_at(cost, at);
        } else {
            gauge.charge_for_model(cost, at, house, asked_model);
        }
        // The child's token count joins the log's total, not the window on
        // screen: the human is still watching the parent's row.
        gauge.spent_in_child(
            completion.usage.prompt_tokens,
            completion.usage.cached_tokens,
        );
        if completion.wants_tools() {
            if let Some(hands) = &mut tools {
                messages.push(ChatMessage::assistant_calls(completion.tool_calls.clone()));
                store
                    .append(
                        EntryRole::Assistant,
                        format!("[calling {} tool(s)]", completion.tool_calls.len()),
                    )
                    .map_err(|e| e.to_string())?;
                for call in &completion.tool_calls {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    let _ = queue.note(id, act(&call.function.name, &args, Some(hands.root())));
                    let output = hands.call(&call.function.name, args).await;
                    if let Some(notice) = output.notice.clone() {
                        let _ = queue.notice(id, rounds, notice);
                    }
                    store
                        .append_answered(call.id.clone(), output.content.clone())
                        .map_err(|e| e.to_string())?;
                    messages.push(ChatMessage::tool_result(
                        call.id.clone(),
                        format!("{}\n[round {rounds}]", output.content),
                    ));
                }
                // A price written beside tool calls has no place to be said
                // after the results unless the loop says it here. The child
                // gets the same correction as a row in the trunk.
                if let Some(plan) = priced {
                    messages.push(ChatMessage::new(Role::User, facts::plan_taken(Some(plan))));
                }
                continue;
            }
        }
        store
            .append(EntryRole::Assistant, completion.content.clone())
            .map_err(|e| e.to_string())?;
        if let Some(plan) = priced {
            // The price is not the work. The child owes the round after it;
            // settling here put the estimate on the page as the answer.
            messages.push(ChatMessage::new(
                Role::Assistant,
                completion.content.clone(),
            ));
            messages.push(ChatMessage::new(Role::User, facts::plan_taken(Some(plan))));
            continue;
        }
        return Ok(Ending::Answered(completion.content));
    }
}

/// The hands a child works with: its own copy, its own log kept out of its own
/// reads, and whatever the parent counts as pearl's own state. A child's
/// command is the human's to take away too: cancelling the fan-out settles
/// this child's row, and a command it was in the middle of has to stop with
/// it, not run on for the bound.
fn child_tools(
    parent: Option<&ToolRegistry>,
    queue: &Queue,
    workspace: &Path,
    log: &Path,
    child: NodeId,
) -> Option<ToolRegistry> {
    if workspace.as_os_str().is_empty() {
        return None;
    }
    let policy = parent.map(|t| t.policy()).unwrap_or(Policy::ReadOnly);
    let net = parent.map(|t| t.net()).unwrap_or_default();
    let mut tools = ToolRegistry::new(workspace, policy)
        .with_net(net)
        .with_limit(Some(std::time::Duration::from_secs(COMMAND_LIMIT)));
    tools.for_row(queue.clone(), child);
    tools.own().add(log);
    tools.own().add(log.with_extension("lock"));
    if let Some(parent) = parent {
        for path in parent.own().paths() {
            tools.own().add(path);
        }
    }
    Some(tools)
}

/// Map log entries onto the wire conversation.
/// Name the act in the words the human would use: the tool and the thing it
/// touches. An argument that is not a path or a command is left out rather than
/// guessed at; what it did is kept whole, and the pane, which knows its width,
/// is what shortens the line to fit.
/// What a round was doing, in the words a bill line carries. One call says
/// what it touched; a round of several says its shape, because six `read`
/// lines are not what the reader of a bill is asking for.
/// The bill for a round that ended in words carries the first sentence of
/// those words, not just the word `answer`. The whole answer is drawn below
/// the bills, but a reader scanning the rounds cannot tell one answer from
/// another when every one of them says `answer`. The offered moves are not
/// part of the answer, and a round with no words still says only `answer`.
/// The pane knows the width and fits the note to it, so the loop does not cut
/// the sentence short.
fn answer_note(content: &str) -> String {
    let (said, _) = pearl_core::next::split(content);
    match said.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(first) => format!("answer {}", pearl_core::one_line(first)),
        None => String::from("answer"),
    }
}

fn work(completion: &Completion, root: Option<&Path>) -> String {
    if !completion.wants_tools() {
        return answer_note(&completion.content);
    }
    // Every call says what it asked for, not only the name of the tool: a
    // round that read two files and a round that read one are different rounds
    // with the same word, and the report is the only place the difference was
    // ever going to show. Past two calls the tail is counted, because a note
    // that is a paragraph is a note the pane clips in the middle of a path.
    const NAMED: usize = 2;
    let mut said: Vec<String> = completion
        .tool_calls
        .iter()
        .take(NAMED)
        .map(|call| {
            let args: Value = serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
            act(&call.function.name, &args, root)
        })
        .collect();
    let rest = completion.tool_calls.len().saturating_sub(said.len());
    if rest > 0 {
        said.push(format!("+{rest}"));
    }
    // Several readings in one round are asked at once, not one after the
    // other. The output is the same either way, so without this mark the bill
    // is the only place a person could tell -- and it said nothing. The test
    // is the same one the tool dispatch uses, so the note cannot claim a
    // parallel wait the round did not make (runner.rs, readings).
    let together = completion.tool_calls.len() > 1
        && completion
            .tool_calls
            .iter()
            .all(|call| matches!(call.function.name.as_str(), "read" | "search"));
    let line = if together {
        format!("{} (together)", said.join(", "))
    } else {
        said.join(", ")
    };
    // The row this note is drawn on is laid out as one line, and the arguments
    // are whatever the model wrote: a heredoc's body, a script, the text of a
    // file being saved. A note carrying breaks was drawn as a row shorter than
    // its neighbours, so the bill at the end stood in a column of its own.
    pearl_core::one_line(&line)
}

fn act(tool: &str, args: &Value, root: Option<&Path>) -> String {
    const TELLING: [&str; 5] = ["command", "text", "path", "pattern", "query"];
    // A read of a range says which range: `read src/x.rs` and
    // `read src/x.rs:1200-1400` are different acts, and the row is the
    // only place the human sees which part was looked at. The range belongs
    // to every file of a call that named several.
    let range = match (
        args.get("offset").and_then(Value::as_u64),
        args.get("limit").and_then(Value::as_u64),
    ) {
        (Some(from), Some(count)) => format!(":{from}-{}", from + count.saturating_sub(1)),
        (Some(from), None) => format!(":{from}-"),
        _ => String::new(),
    };
    // The tool takes `paths` before `path`, so the note does too. A row that
    // read two files in one call used to bill a bare `read`: the call ran and
    // the human could not tell which files, or that there were two.
    if let Some(paths) = args.get("paths").and_then(Value::as_array) {
        let named: Vec<String> = paths
            .iter()
            .filter_map(Value::as_str)
            .map(|path| format!("{}{}", from_root(path, root), range))
            .collect();
        if !named.is_empty() {
            return format!("{tool} {}", named.join(", "));
        }
    }
    for key in TELLING {
        if let Some(value) = args.get(key).and_then(Value::as_str) {
            let named = if key == "command" {
                without_own_cd(value, root)
            } else if key == "path" {
                format!("{}{}", from_root(value, root), range)
            } else {
                value.to_string()
            };
            return format!("{tool} {named}");
        }
    }
    // A fan-out names its width: one round that sends four children out is
    // four tasks and four bills, and `subagent` alone reads like one.
    if let Some(titles) = args.get("titles").and_then(Value::as_array) {
        return format!("{tool} +{}", titles.len());
    }
    tool.to_string()
}

/// A command as a model writes it usually opens with the workspace's own
/// `cd ... && `, which is the same forty characters in every round and says
/// what the status line already says. It is dropped when it names the
/// workspace and shortened to its last name when it names somewhere else, so
/// the room goes to the command that the line is about.
fn without_own_cd(command: &str, root: Option<&Path>) -> String {
    let Some(rest) = command.strip_prefix("cd ") else {
        return command.to_string();
    };
    let Some((dir, tail)) = rest.split_once(" && ") else {
        return command.to_string();
    };
    let dir = dir.trim().trim_matches(['"', '\'']);
    let here = match root {
        // The model writes the directory it was told about, which is not always
        // the path this process was handed (`/var` and `/private/var` are the
        // same place on a Mac), so both are resolved before they are compared.
        Some(root) => {
            let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            root == Path::new(dir)
                || std::fs::canonicalize(dir)
                    .map(|was| was == root)
                    .unwrap_or(false)
        }
        None => false,
    };
    if here {
        return tail.to_string();
    }
    format!("cd {} && {tail}", last_name(dir))
}

/// A path as the row shows it: from the workspace root when it points inside.
///
/// The model learns the tree's real name from `pwd` and from every compiler
/// error it reads, so the name it writes is often eighty characters of
/// directory the human already knows and the pane already counts -- the row
/// elides it in the middle of the name the reader wanted. Every other line
/// that speaks of a file, the log and the baseline and the `cd` rule above,
/// names it from the root. This makes the row the last of them.
fn from_root(path: &str, root: Option<&Path>) -> String {
    let Some(root) = root else {
        return path.to_string();
    };
    let name = Path::new(path);
    if !name.has_root() {
        return path.to_string();
    }
    // The model writes the directory it was told about, which is not always the
    // path this process was handed, so both ends are resolved before they are
    // compared -- and the name is cut as written first, so a symlinked root
    // still names the file the model named.
    let roots = [
        root.to_path_buf(),
        std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
    ];
    let names = [
        name.to_path_buf(),
        std::fs::canonicalize(name).unwrap_or_else(|_| name.to_path_buf()),
    ];
    for under in &roots {
        for it in &names {
            if let Ok(inside) = it.strip_prefix(under) {
                if !inside.as_os_str().is_empty() {
                    return inside.display().to_string();
                }
            }
        }
    }
    path.to_string()
}

/// The last name of a path, for a note that has no room for the whole of it.
fn last_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

/// The log as the request it came from. A message that asked for tools comes
/// back as a message that asked for tools, and a tool message comes back
/// answering the call it named -- a tool result with no id is not a message the
/// model can answer, and an endpoint says so out loud rather than guessing.
/// A log written before calls were recorded has neither: its announcement is
/// plain text and its tool messages name nothing, so those messages are
/// dropped. Replaying them would be sending an unanswered question and calling
/// it a conversation.
/// Replace a settled row's rounds with the line it left, inside the row: the
/// request it answered and the answer it gave stay, and everything between
/// them -- the tool calls, the outputs, the checks -- becomes one line saying
/// what it promised and what it was billed. A row is read by every row after
/// it in the line, so this is what a line pays for its history: two messages
/// and a line, not thirty rounds.
fn collapsed(
    view: Vec<Entry>,
    handovers: &std::collections::HashMap<String, String>,
) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(view.len());
    let mut at = 0;
    while at < view.len() {
        let task = match view[at].task.as_deref() {
            Some(task) => task.to_string(),
            None => {
                out.push(view[at].clone());
                at += 1;
                continue;
            }
        };
        let end = view[at..]
            .iter()
            .position(|e| e.task.as_deref() != Some(task.as_str()))
            .map(|n| at + n)
            .unwrap_or(view.len());
        let run = &view[at..end];
        at = end;
        let Some(handover) = handovers.get(&task) else {
            out.extend(run.iter().cloned());
            continue;
        };
        let request = run.iter().find(|e| e.role == EntryRole::User);
        let answer = run.iter().rev().find(|e| e.role == EntryRole::Assistant);
        match (request, answer) {
            // A row with one message has nothing to collapse.
            _ if run.len() <= 2 => out.extend(run.iter().cloned()),
            (Some(request), Some(answer)) => {
                out.push(request.clone());
                out.push(Entry::new(answer.seq, EntryRole::Fold, handover.clone()));
                out.push(answer.clone());
            }
            _ => {
                out.push(run[0].clone());
                out.push(Entry::new(run[0].seq, EntryRole::Fold, handover.clone()));
            }
        }
    }
    out
}

/// The pictures an entry put on the wire, and the names of any that could not
/// be read back. A missing file is said in the message rather than dropped in
/// silence: the model must know that `图1` names nothing.
fn image_parts(images: &[pearl_image::ImageRef]) -> (Vec<ImagePart>, Vec<String>) {
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    for reference in images {
        match std::fs::read(&reference.path) {
            Ok(bytes) if reference.matches(&bytes) => parts.push(ImagePart::new(
                reference.label.clone(),
                reference.mime.as_str(),
                bytes,
            )),
            Ok(_) => missing.push(format!(
                "{} changed on disk since it was attached",
                reference.name
            )),
            Err(_) => missing.push(format!("{} is no longer on disk", reference.name)),
        }
    }
    (parts, missing)
}

fn wire_images(entry: &Entry) -> (Vec<ImagePart>, Vec<String>) {
    image_parts(&entry.images)
}

fn look_image(
    queue: &Queue,
    id: NodeId,
    args: &Value,
) -> Result<(String, Vec<pearl_image::ImageRef>, Vec<ImagePart>), String> {
    let label = args.get("label").and_then(Value::as_str);
    let name = args.get("name").and_then(Value::as_str);
    let found = queue.images(id).into_iter().find(|image| {
        label.is_some_and(|l| image.label == l) || name.is_some_and(|n| image.name == n)
    });
    let Some(reference) = found else {
        return Err(String::from(
            "no picture on this row has that label or name",
        ));
    };
    let bytes = std::fs::read(&reference.path)
        .map_err(|_| format!("{} is no longer on disk", reference.name))?;
    if !reference.matches(&bytes) {
        return Err(format!(
            "{} changed on disk since it was attached",
            reference.name
        ));
    }
    let said = format!("looked at 图{} {}", reference.label, reference.name);
    let part = ImagePart::new(reference.label.clone(), reference.mime.as_str(), bytes);
    Ok((said, vec![reference], vec![part]))
}

fn request_images(messages: &[ChatMessage]) -> u32 {
    messages
        .iter()
        .fold(0u32, |n, m| n.saturating_add(m.image_parts.len() as u32))
}

fn with_missing(content: String, missing: Vec<String>) -> String {
    if missing.is_empty() {
        return content;
    }
    let note = format!("[pictures not sent: {}]", missing.join("; "));
    if content.trim().is_empty() {
        note
    } else {
        format!("{content}\n{note}")
    }
}

pub fn replay(entries: &[Entry]) -> Vec<ChatMessage> {
    // A call is a question to the tools, and a question the conversation never
    // got an answer to is not one the endpoint will take: it refuses a request
    // whose `tool_calls` have no `tool_call_id` after them. A row the human
    // stopped between the call and its answer, and a row whose rounds were
    // folded to a line, both leave one behind -- and the row that comes next
    // paid for it with a 400 it could do nothing about.
    let answered: std::collections::HashSet<&str> =
        entries.iter().filter_map(|e| e.call.as_deref()).collect();
    // The other half: a result whose call is not in the view is a message with
    // nobody to answer either. A view that begins mid-round -- a fold's
    // boundary, a page's -- can start on a tool entry, and the endpoint refuses
    // that request in the same breath.
    let asked: std::collections::HashSet<String> = entries
        .iter()
        .filter_map(|e| e.calls.as_deref())
        .filter_map(|calls| serde_json::from_str::<Vec<ToolCall>>(calls).ok())
        .flatten()
        .map(|call| call.id)
        .collect();
    entries
        .iter()
        // Thinking is the human's record, not a message the model had: an
        // endpoint that returns it rejects it as input on the next request.
        .filter(|e| e.role != EntryRole::Reasoning)
        // The queue is the surface's state, not a message: it is replayed into
        // the human's list, never into the model's conversation.
        .filter(|e| e.role != EntryRole::Queue)
        .filter_map(|e| match (e.role, e.call.as_deref()) {
            (EntryRole::Tool, Some(call)) => asked.contains(call).then(|| {
                let (parts, missing) = wire_images(e);
                ChatMessage::tool_result(call, with_missing(e.content.clone(), missing))
                    .with_images(parts)
            }),
            // A tool message that names no call, or a call that names nothing
            // to send, is not a message.
            (EntryRole::Tool, None) => None,
            (_, _) => match e
                .calls
                .as_deref()
                .map(serde_json::from_str::<Vec<ToolCall>>)
            {
                Some(Ok(calls)) if !calls.is_empty() => {
                    let calls: Vec<ToolCall> = calls
                        .into_iter()
                        .filter(|call| answered.contains(call.id.as_str()))
                        .collect();
                    if calls.is_empty() {
                        // Every call went unanswered: what is left is what the
                        // row said, and a row that said nothing leaves nothing.
                        return (!e.content.trim().is_empty())
                            .then(|| ChatMessage::new(provider_role(e.role), e.content.clone()));
                    }
                    Some(ChatMessage::assistant_calls(calls))
                }
                _ => {
                    let (parts, missing) = wire_images(e);
                    let text = with_missing(e.content.clone(), missing);
                    (!text.trim().is_empty() || !parts.is_empty())
                        .then(|| ChatMessage::new(provider_role(e.role), text).with_images(parts))
                }
            },
        })
        .collect()
}

fn provider_role(role: EntryRole) -> Role {
    match role {
        EntryRole::System => Role::System,
        EntryRole::User => Role::User,
        EntryRole::Assistant => Role::Assistant,
        EntryRole::Reasoning => Role::Assistant,
        EntryRole::Tool => Role::Tool,
        // A launch mark is where the view begins, so it is never on the wire.
        EntryRole::Launch => Role::System,
        // A summary is context the model reads, not a message it had -- and it
        // is put on the human's side of the wire, because a fold that takes
        // the task's opening message must still leave the conversation starting
        // with a user, which every endpoint requires.
        EntryRole::Fold => Role::User,
        // Filtered out before this is asked; a queue snapshot is the human's
        // list and has no place on the wire.
        EntryRole::Queue | EntryRole::Bill | EntryRole::Usage => Role::System,
    }
}

/// Run the suite the human named, in the trunk, and say what it said when it
/// refuses. The suite is the only check a landing gets without a reader
/// (ADR 48), so its own last words are what the child's report carries.
fn run_suite(root: &std::path::Path, command: &str) -> Result<(), String> {
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(root)
        .output()
        .map_err(|e| format!("the suite `{command}` could not start: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let words: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .chain(String::from_utf8_lossy(&out.stderr).lines())
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
        .collect();
    let said = if words.is_empty() {
        format!("exit {:?}", out.status.code())
    } else {
        words[words.len().saturating_sub(3)..].join(" | ")
    };
    Err(format!("the suite `{command}` refused it: {said}"))
}

#[cfg(test)]
mod image_replay_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn given_a_logged_picture_when_the_history_is_replayed_then_the_request_carries_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"Man").unwrap();
        let reference = pearl_image::ImageRef::new("1", &path, b"Man").unwrap();
        let entry = Entry::new(1, EntryRole::User, "why 图1?").with_images(vec![reference]);

        let messages = replay(&[entry]);

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, "why 图1?");
        assert_eq!(messages[0].image_parts.len(), 1);
        assert_eq!(
            messages[0].image_parts[0].data_url(),
            "data:image/png;base64,TWFu"
        );
    }

    #[test]
    fn given_a_picture_on_the_row_when_the_model_looks_at_it_by_label_then_pixels_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"Man").unwrap();
        let queue = Queue::new();
        let (id, _) = queue.append("look at this");
        let reference = pearl_image::ImageRef::new("1", &path, b"Man").unwrap();
        queue.attach_images(id, vec![reference]).unwrap();

        let (said, refs, parts) = look_image(&queue, id, &json!({"label":"1"})).unwrap();

        assert_eq!(said, "looked at 图1 shot.png");
        assert_eq!(refs.len(), 1);
        assert_eq!(parts[0].data_url(), "data:image/png;base64,TWFu");
    }

    #[test]
    fn given_a_picture_that_was_deleted_when_the_history_is_replayed_then_the_request_says_so() {
        let reference = pearl_image::ImageRef::new("1", "/no/such/shot.png", b"Man").unwrap();
        let entry = Entry::new(1, EntryRole::User, "why 图1?").with_images(vec![reference]);

        let messages = replay(&[entry]);

        assert_eq!(messages[0].image_parts.len(), 0);
        assert!(
            messages[0]
                .content
                .contains("shot.png is no longer on disk")
        );
    }
}

/// Map a fleet failure into the runner's error vocabulary.
fn line_error(error: WorkerError<RunnerError>) -> RunnerError {
    match error {
        WorkerError::Worker(error) => error,
        WorkerError::Stopped(why) => RunnerError::Workspace(why),
    }
}

impl<P: Provider + Send + Sync + 'static> Worker for Runner<P> {
    type Error = RunnerError;

    fn ready(&self) -> bool {
        match &self.claims {
            Some(claims) => claims.has_free(&self.queue),
            None => self.queue.next_queued().is_some(),
        }
    }

    fn advance(&mut self) -> impl std::future::Future<Output = Result<bool, RunnerError>> + Send {
        async move {
            if self.claims.is_some() {
                Ok(self.step_claimed().await?.is_some())
            } else {
                Ok(Runner::step(self).await?.is_some())
            }
        }
    }
}
