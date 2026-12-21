//! runner --- the loop that drains the queue through a provider and tools.
//!
//! The loop dispatches the next queued node on its line, asks the model, and
//! either finishes the node or executes the tool calls the model requests and
//! asks again. A launch may fork one runner per work line; each keeps its own
//! conversation state while sharing the queue, log and ledger. Each topic
//! works in its own git worktree; the default line works on the user's branch.
//! Tool calls run under the node; the log records every result, so a file edit
//! is revertible from the log. The model is chosen per request; the queue is
//! the subject the loop serves.

use crate::facts;
use crate::tools::ToolRegistry;
use pearl_context::fold::{Fold, KEEP_RESULTS, RESULT_STEP, fold_results};
use pearl_context::{CacheWatch, Meter, estimate_text, truncate_output};
use pearl_core::{Event, Gauge, NodeId, NodeState, Queue, Scheduler, Settings};
use pearl_log::{Entry, Role as EntryRole, Store, StoreError};
use pearl_provider::ImagePart;
use pearl_provider::{
    ChatMessage, Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Role,
    ToolCall,
};
use pearl_runtime::{Worker, WorkerError};
use pearl_sandbox::{Network, Policy};
use pearl_tools::Scope;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::watch;

/// A bound on tool rounds, so a model that never stops calling tools cannot
/// spin forever. The loop finishes the node in error when it trips.
/// The tool that lets a task stop and ask the human a question. The loop runs
/// it itself: the answer is the human's next message, not a workspace call.
const ASK: &str = "ask";
/// The tool that asks a human for a picture. Like `ask`, the loop waits on the
/// row; unlike `ask`, it asks for evidence and never reaches for a screen of
/// its own. The human attaches a picture and answers on the same row.
const REQUEST_IMAGE: &str = "request_image";
/// The tool that reads what the human's screen is showing. Like a picture,
/// it is the surface's to answer, not the workspace's: PEARL's own rendered
/// frame and the report past the page, never a capture of the OS screen.
const SURFACE: &str = "surface";
/// Reads the live surface by part: `all`, `screen`, `report`, or `list`.
pub type SurfaceRead = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// How many resolve rows one conflict may open before the runner gives up and
/// names the paths to the human. A model that cannot settle the conflict once
/// is not served by paying for the same round without end.
const MAX_RESOLVE: u32 = 3;

/// The branch a directory is on, for a commit message that names its work.
pub fn branch_label(dir: &Path) -> Option<String> {
    pearl_tools::worktree::discover(dir).and_then(|repo| repo.current_branch())
}
fn wants_ask(c: &pearl_provider::Completion) -> bool {
    c.tool_calls.iter().any(|t| {
        t.function.name == ASK || t.function.name == REQUEST_IMAGE || t.function.name == SURFACE
    })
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

/// How long one shell command may run. This is the one bound left, and it is
/// not about the run: a command that never ends holds a round open forever, and
/// the answer to that is a clock on the command, not a wall on the work.
const COMMAND_LIMIT: u64 = 600;
/// How long one model request may wait before it is abandoned as a transport
/// failure. Without a bound a stalled socket holds a row open forever.
const REQUEST_TIMEOUT_SECS: u64 = 300;
/// Waits between transient provider failures. A lost packet should cost a
/// pause, not the whole conversation.
const RETRY_DELAYS_MS: [u64; 3] = [500, 1_000, 2_000];
/// A row is warned to conclude at the soft limit and forced to answer at the
/// hard limit. The bounds are safety nets, not a workflow: a healthy task
/// should settle well before them.
const ROUND_SOFT: usize = 16;
const ROUND_HARD: usize = 32;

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

/// The one sentence the loop adds when a turn asks for a file range through
/// `sed -n 'A,Bp'` instead of the read tool. The log keeps the tool answer
/// alone; the sentence is wire-only and appears at the tail of that answer.
fn sed_range_nudge(command: &str) -> Option<String> {
    let command = without_the_walk_in(command);
    let mut parts = command.trim().splitn(2, char::is_whitespace);
    if parts.next() != Some("sed") {
        return None;
    }
    let rest = parts.next()?;
    if !rest.starts_with("-n") {
        return None;
    }
    let after_flag = rest[2..].trim_start();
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
        "read this with the read tool: offset {start}, limit {} -- it names the file and skips the baseline every shell command pays",
        end - start + 1
    ))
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

/// How one streamed round spent its time: waiting for the first content
/// delta, then producing the rest. Both readings stay `None` for a wire that
/// answered whole with no delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StreamTiming {
    ttft_ms: u64,
    gen_ms: u64,
}

/// The loop: a queue, a provider, a log, and optionally a set of tools.
pub struct Runner<P: Provider> {
    pub queue: Queue,
    provider: P,
    store: Store,
    settings: Settings,
    gauge: Gauge,
    tools: Option<ToolRegistry>,
    /// The workspace root the launch was given, before any topic worktree
    /// points its registry somewhere else.
    root: Option<std::path::PathBuf>,
    /// The live surface the `surface` tool reads, when a surface is running
    /// with this loop. `None` for a one-shot run: the tool is not offered.
    surface: Option<SurfaceRead>,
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
    /// Pictures already put into this row's conversation. They stay on the
    /// row as marks the human can see; only the first human turn after one is
    /// attached carries the pixels, or the next ten rounds pay to see the
    /// same screenshot again.
    images_logged: std::collections::HashMap<NodeId, std::collections::HashSet<(String, u128)>>,
    /// How many older outputs the previous request folded; a new fold is
    /// named once in the report rather than every round.
    last_fold: usize,
    /// The prediction for the request in flight, written onto its bill.
    pending_estimate: Option<pearl_core::Estimate>,
    /// How many resolve rows a topic sync has opened without settling, so a
    /// conflict that cannot be resolved stops instead of spinning.
    sync_tries: std::collections::HashMap<NodeId, u32>,
    /// Whether this runner has already queued merges for topic branches left
    /// ahead of their main lines by a previous process.
    recovered: bool,
}

/// What preparing a topic row's worktree decided.
enum Prepared {
    /// The row may run in the worktree the tools are now pointed at.
    Ready,
    /// The row cannot run; the reason is written onto it as its failure.
    Failed(String),
    /// A resolve row was opened at the front of the topic; it runs first.
    Resolve(NodeId),
}

/// What one call to `step_task` did.
enum RowStep {
    /// The row was carried and may be settled and measured.
    Ran(NodeId),
    /// A resolve row opened before the row could start; it runs first, then
    /// the original row is tried again.
    Resolve {
        resolve_id: NodeId,
        original: NodeId,
    },
}

fn sync_conflict_prompt(paths: &[String]) -> String {
    format!(
        "Resolve the git merge conflicts in this topic's worktree so the main line can be synced in. Conflicted paths: {}. Edit them to keep both sides' intended changes and remove every conflict marker, then answer with a short summary. The merge is committed automatically when the row ends.",
        paths.join(", ")
    )
}

fn merge_conflict_prompt(branch: &str, paths: &[String]) -> String {
    format!(
        "Resolve the git merge conflicts in the main worktree after merging {branch}. Conflicted paths: {}. Edit them to keep both sides' intended changes and remove every conflict marker, then answer with a short summary. The merge is committed automatically when the row ends.",
        paths.join(", ")
    )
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
            root: None,
            surface: None,
            claims: None,
            net: Network::Loopback,
            topic: None,
            task: None,
            request: None,
            billed: 0,
            read: None,
            read_view: 0,
            ceiling: None,
            spend_told: std::collections::HashMap::new(),
            cache: std::collections::HashMap::new(),
            asking: None,
            images_logged: std::collections::HashMap::new(),
            last_fold: 0,
            pending_estimate: None,
            sync_tries: std::collections::HashMap::new(),
            recovered: false,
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

    /// Attach the live surface so the task can read its frame and the report
    /// past the page. A runner without one does not offer the tool.
    pub fn with_surface(mut self, surface: SurfaceRead) -> Self {
        self.surface = Some(surface);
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
        self.root = Some(root.as_ref().to_path_buf());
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
        self.tools = Some(tools);
        self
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

    /// The tools this loop offers: the workspace's, plus the host tools.
    pub fn all_specs(&self) -> Vec<pearl_provider::ToolSpec> {
        let mut specs = self.tools.as_ref().map(|t| t.specs()).unwrap_or_default();
        specs.push(pearl_provider::ToolSpec::new(
            ASK,
            "Ask the human one question and wait for the answer.",
            serde_json::json!({"type":"object","properties":{"question":{"type":"string"}},"required":["question"]}),
        ));
        specs.push(pearl_provider::ToolSpec::new(
            REQUEST_IMAGE,
            "Ask the human to attach a picture when pixels are needed; the row waits for a picture or words.",
            serde_json::json!({"type":"object","properties":{"reason":{"type":"string"}},"required":["reason"]}),
        ));
        if self.surface.is_some() {
            specs.push(pearl_provider::ToolSpec::new(
                SURFACE,
                "Read the live PEARL surface: the frame on screen and the full report beyond the visible page (`part`: all, screen, report, list; default all).",
                serde_json::json!({"type":"object","properties":{"part":{"type":"string","enum":["all","screen","report","list"]}}}),
            ));
        }
        specs
    }

    /// The names on offer, for a surface or a story that asks what is possible.
    pub fn tool_names(&self) -> Vec<String> {
        self.all_specs().iter().map(|s| s.name.clone()).collect()
    }

    /// Share the window's reading with the surface, so the fill and the folds
    /// are on the screen while the work runs.
    pub fn with_gauge(mut self, gauge: Gauge) -> Self {
        self.gauge = gauge;
        self
    }

    /// Share the ledger of takeable writes with the surface.
    pub fn with_ops(mut self, ops: pearl_tools::Ops) -> Self {
        self.tools = self.tools.take().map(|t| t.with_ops(ops));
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
        // begin, after any system statement the view opens with, so the view
        // still starts with the harness contract and then what was asked.
        let mut asked = false;
        if let Some((task, seq, said)) = &self.request {
            if self.task == Some(*task) && !view.iter().any(|e| e.seq == *seq) {
                let after = view
                    .iter()
                    .take_while(|e| matches!(e.role, EntryRole::System | EntryRole::Fold))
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
            .take_while(|e| matches!(e.role, EntryRole::System | EntryRole::Fold))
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
        Ok(replay_owned(self.view_for_request()?))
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
        let cap = self.working_at() / 4;
        let weigh = |from: usize| -> u32 { view[from..].iter().map(|e| e.weighed_tokens()).sum() };
        let mut at = view.len();
        while at > 0 {
            let next = at - 1;
            if view.len() - next > 8 || weigh(next) > cap {
                break;
            }
            at = next;
        }
        if at == 0 {
            return None;
        }
        while at > 0 && at < view.len() {
            let prev = &view[at - 1];
            let torn = (view[at].call.is_some() && prev.calls.is_some())
                || (view[at].role == EntryRole::Assistant && prev.role == EntryRole::User);
            if !torn {
                break;
            }
            at -= 1;
        }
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
            return Ok(false);
        };
        // A page that weighs more than the rounds it stands in for buys no
        // room: the request after it is bigger than the one before, and the
        // window it was written to fit is met again a round later with the
        // row's history already gone. It is refused for the same price as any
        // other page, one sentence.
        let replaced: u32 = view
            .iter()
            .filter(|e| e.seq <= boundary && e.role != EntryRole::System)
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
    /// A harness-written summary page for the oldest entries when tool-output
    /// folding is not enough. It is deterministic, shorter than what it
    /// replaces, and appended as a Fold so the log keeps every original word.
    fn auto_page(&mut self, id: NodeId, round: usize) -> Result<bool, RunnerError> {
        let view = self.view_for_request()?;
        let Some((boundary, kept)) = self.page_boundary(&view) else {
            return Ok(false);
        };
        let mut page = String::from("[harness] earlier work folded automatically:\n");
        let mut replaced = 0u32;
        let mut named = 0usize;
        for entry in &view {
            if entry.seq > boundary || matches!(entry.role, EntryRole::System | EntryRole::Fold) {
                continue;
            }
            replaced = replaced.saturating_add(estimate_text(&entry.content));
            let Some(first) = entry
                .content
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
            else {
                continue;
            };
            if page.len() > 1_800 {
                page.push_str("- ... more older entries are kept whole in the log\n");
                break;
            }
            let role = match entry.role {
                EntryRole::User => "user",
                EntryRole::Note => "note",
                EntryRole::Assistant => "assistant",
                EntryRole::Tool => "tool",
                _ => "entry",
            };
            let short: String = first.chars().take(160).collect();
            page.push_str(&format!("- {role}: {short}\n"));
            named += 1;
        }
        if named == 0 {
            return Ok(false);
        }
        let paid = estimate_text(&page);
        if paid >= replaced {
            return Ok(false);
        }
        self.store.append_fold(
            page,
            pearl_log::Coverage {
                first: 1,
                last: boundary,
            },
        )?;
        self.gauge.folded(id);
        self.queue.folded(id);
        self.read = None;
        self.read_view = self
            .view_for_request()?
            .iter()
            .fold(0u32, |n, e| n.saturating_add(e.weighed_tokens()));
        let _ = self.noticed(
            id,
            round,
            format!(
                "history: auto-folded {} older entries into a page, kept the last {kept} entries readable, {} -> {}",
                named,
                pearl_core::tokens(replaced),
                pearl_core::tokens(paid)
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
    fn working_at(&self) -> u32 {
        let set = self.settings.working_at();
        match self.ceiling {
            Some(ceiling) => set.min(ceiling / 2),
            None => set,
        }
    }

    /// Ask the model, waiting out a transient failure or timeout a few times
    /// before giving the row up. A single lost socket used to fail a row that
    /// had already spent sixty-five rounds building its conversation.
    ///
    /// Retries stop at the first content delta: a second request after the
    /// endpoint has already started answering would be billed twice for the
    /// same round, so a failure from that point ends the round instead.
    async fn ask_with_retry(
        &self,
        id: NodeId,
        request: &CompletionRequest,
    ) -> Result<(Completion, Option<StreamTiming>), ProviderError> {
        let mut attempt = 0usize;
        loop {
            let mut first_seen = false;
            let result = self
                .ask_stream(request, |at| {
                    first_seen = true;
                    self.queue.round_first_token(id, at);
                })
                .await;
            match result {
                Ok(answer) => return Ok(answer),
                Err(error)
                    if !first_seen
                        && attempt < RETRY_DELAYS_MS.len()
                        && retryable_provider_error(&error) =>
                {
                    // A lost socket used to be silent: the row sat on "asking
                    // the model" through the backoff and then failed with the
                    // endpoint's own words, so the human could not tell a
                    // retry from a hang. The human is waiting through this,
                    // so the line says what it is waiting on and for how
                    // long. A note is presentation: a cancelled node refuses
                    // it and the work goes on.
                    let short: String = error.to_string().chars().take(120).collect();
                    let _ = self.queue.note(
                        id,
                        format!(
                            "the connection was lost ({short}): asking again, retry {}/{} in {}ms",
                            attempt + 1,
                            RETRY_DELAYS_MS.len(),
                            RETRY_DELAYS_MS[attempt]
                        ),
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(RETRY_DELAYS_MS[attempt]))
                        .await;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// One streaming request: the first delta marks the round's first-token
    /// time and is handed to `on_first`; the whole completion is still what
    /// comes back, with the timing when any delta arrived.
    async fn ask_stream(
        &self,
        request: &CompletionRequest,
        mut on_first: impl FnMut(std::time::Instant) + Send,
    ) -> Result<(Completion, Option<StreamTiming>), ProviderError> {
        let began = std::time::Instant::now();
        let mut first: Option<std::time::Instant> = None;
        let answer = {
            let mut on_delta = |_delta: pearl_provider::Delta| {
                if first.is_none() {
                    let at = std::time::Instant::now();
                    first = Some(at);
                    on_first(at);
                }
            };
            tokio::time::timeout(
                std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS),
                self.provider.stream(request.clone(), &mut on_delta),
            )
            .await
        };
        let completed = match answer {
            Ok(result) => result,
            Err(_) => Err(ProviderError::Transport(format!(
                "request timed out after {REQUEST_TIMEOUT_SECS}s"
            ))),
        };
        let completion = completed?;
        let ended = std::time::Instant::now();
        let timing = first.map(|at| StreamTiming {
            ttft_ms: at.saturating_duration_since(began).as_millis() as u64,
            gen_ms: ended.saturating_duration_since(at).as_millis() as u64,
        });
        Ok((completion, timing))
    }

    /// Teach the meter what the request actually cost, so the next estimate is
    /// in the provider's scale rather than in a character count.
    fn learn(
        &mut self,
        id: NodeId,
        messages: &[ChatMessage],
        usage: pearl_provider::Usage,
        ms: u64,
        timing: Option<StreamTiming>,
        note: String,
        rounds: usize,
        asked_model: &str,
        images: u32,
        reasoning_tokens: u32,
    ) {
        let billed = usage.prompt_tokens;
        self.gauge.spent_with_cache(billed, usage.cached_tokens);
        let mut cost =
            pearl_core::Cost::round_with_images(billed, usage.completion_tokens, images, ms);
        if let Some(timing) = timing {
            cost.ttft_ms = Some(timing.ttft_ms);
            cost.gen_ms = Some(timing.gen_ms);
        }
        cost.cached = usage.cached_tokens;
        cost.reasoning = reasoning_tokens;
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
        let mut bill = match added {
            Some(added) => pearl_core::Bill::reading(cost, added, note).at(at),
            None => pearl_core::Bill::doing(cost, note).at(at),
        };
        bill.estimate = self.pending_estimate.take();
        let mut bill = bill.model(asked_model);
        if !house.is_empty() {
            bill = bill.house(house.clone());
        }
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
        // time (Cost::added); every later one says its own growth. A bill
        // written after a fold carries no `added` -- the fold resets the
        // meter's baseline -- so its growth is read from the prompt it
        // replaced: a smaller prompt after a fold added nothing, and a prompt
        // that grew still says by how much.
        let bills = self.queue.bills_since(id, 0);
        let mut new = 0u64;
        let mut before = 0u32;
        for (at, bill) in bills.iter().enumerate() {
            new += match bill.added {
                Some(added) => u64::from(added),
                None if at == 0 => u64::from(bill.cost.up),
                None => u64::from(bill.cost.up.saturating_sub(before)),
            };
            before = bill.cost.up;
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
    /// the ledger, the gauge and the provider, but keeps its own conversation
    /// state. A topic points its tools at its own worktree before each row.
    fn fork(&self, _number: usize) -> Self
    where
        P: Clone,
    {
        Self {
            queue: self.queue.clone(),
            provider: self.provider.clone(),
            store: self.store.clone(),
            settings: self.settings.clone(),
            gauge: self.gauge.clone(),
            tools: self.tools.as_ref().map(|tools| tools.fork()),
            root: self.root.clone(),
            surface: self.surface.clone(),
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
            spend_told: std::collections::HashMap::new(),
            cache: std::collections::HashMap::new(),
            asking: None,
            images_logged: std::collections::HashMap::new(),
            last_fold: 0,
            pending_estimate: None,
            sync_tries: self.sync_tries.clone(),
            recovered: true,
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
        self.recover_merges();
        if self.queue.next_queued().is_none() && self.queue.has_merges() {
            return self.run_merge().await;
        }
        self.step_from(None).await
    }

    /// A topic branch that already carries commits but has no merge queued --
    /// a row whose commit was made by hand, or a previous process that stopped
    /// before merging -- is queued once when this runner starts. The queue
    /// deduplicates by topic and repository, so repeated recovery is harmless.
    fn recover_merges(&mut self) {
        if self.recovered {
            return;
        }
        self.recovered = true;
        for (topic, wt) in self.queue.worktree_topics() {
            let path = PathBuf::from(&wt.path);
            if !path.is_dir() {
                continue;
            }
            let main_root = PathBuf::from(&wt.repo);
            for committed in
                pearl_tools::worktree::pending_commits(&path, &main_root, &topic.to_string())
            {
                self.queue.request_merge_in(
                    committed.repo.to_string_lossy().into_owned(),
                    topic,
                    committed.branch.clone(),
                    wt.path.clone(),
                    Some(committed.commit.clone()),
                );
            }
        }
    }

    /// Step one claimed row. The line stays held until the row settles, so a
    /// second runner can work another line for the whole of this row without
    /// either runner seeing the other's conversation. When no row can be
    /// claimed and the default line is free, a queued merge uses that line.
    async fn step_claimed(&mut self) -> Result<Option<NodeId>, RunnerError> {
        self.recover_merges();
        if let Some(id) = self
            .claims
            .as_ref()
            .and_then(|claims| claims.take(&self.queue))
        {
            let line = self.queue.line_of(id);
            let ran = self.step_from(Some(id)).await;
            if let Some(claims) = &self.claims {
                claims.put(line);
            }
            return ran;
        }
        if self.queue.has_merges()
            && self
                .claims
                .as_ref()
                .is_some_and(|claims| claims.claim(None))
        {
            let ran = self.run_merge().await;
            if let Some(claims) = &self.claims {
                claims.put(None);
            }
            return ran;
        }
        Ok(None)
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
        let mut next = chosen;
        let mut retry: Vec<NodeId> = Vec::new();
        loop {
            let Some(id) = next.take().or_else(|| self.queue.next_queued()) else {
                return Ok(None);
            };
            match self.step_task(id).await? {
                RowStep::Resolve {
                    resolve_id,
                    original,
                } => {
                    retry.push(original);
                    next = Some(resolve_id);
                }
                RowStep::Ran(id) => {
                    // Every exit lands here, so a round is written whatever
                    // ended the task: an answer, a refusal, a cancel, or the
                    // round limit.
                    self.log_bills(id)?;
                    self.close_the_row(id)?;
                    self.after_row(id)?;
                    if let Some(again) = retry.pop() {
                        next = Some(again);
                    } else {
                        return Ok(Some(id));
                    }
                }
            }
        }
    }

    /// Cut or reuse the topic's worktree, point the tools at it, and sync it
    /// with the user's current branch before the row starts. A conflict opens
    /// a resolve row at the front of the topic and hands it back to the
    /// scheduler; the original row is tried again when that row settles.
    async fn prepare_topic_row(
        &mut self,
        id: NodeId,
        topic: NodeId,
    ) -> Result<Prepared, RunnerError> {
        let Some(launch_root) = self.root.clone() else {
            return Ok(Prepared::Ready);
        };
        let repo = match pearl_tools::worktree::require(&launch_root) {
            Ok(repo) => repo,
            Err(e) => return Ok(Prepared::Failed(e.to_string())),
        };
        let topic_name = topic.to_string();
        let worktree = match self.queue.worktree_of(topic) {
            Some(bound) => {
                let path = PathBuf::from(&bound.path);
                if path.is_dir() {
                    if let Err(e) =
                        pearl_tools::worktree::ensure_submodules(&path, &repo.root, &topic_name)
                    {
                        return Ok(Prepared::Failed(e.to_string()));
                    }
                    pearl_tools::worktree::TopicWorktree {
                        root: path,
                        branch: bound.branch,
                    }
                } else {
                    match pearl_tools::worktree::ensure_worktree(
                        &repo,
                        &topic_name,
                        repo.current_head().as_deref(),
                    ) {
                        // The recorded path is gone and a new worktree was cut
                        // at a fresh place. Bind it again: every later label
                        // write, every draw, looks the topic up by `wt.path`,
                        // and a stale one hides the row's real repository for
                        // the rest of the session.
                        Ok(wt) => {
                            let bound = pearl_core::Worktree {
                                repo: repo.root.to_string_lossy().into_owned(),
                                path: wt.root.to_string_lossy().into_owned(),
                                branch: wt.branch.clone(),
                            };
                            self.queue.bind_worktree(topic, bound)?;
                            wt
                        }
                        Err(e) => return Ok(Prepared::Failed(e.to_string())),
                    }
                }
            }
            None => match pearl_tools::worktree::ensure_worktree(
                &repo,
                &topic_name,
                repo.current_head().as_deref(),
            ) {
                Ok(wt) => {
                    let bound = pearl_core::Worktree {
                        repo: repo.root.to_string_lossy().into_owned(),
                        path: wt.root.to_string_lossy().into_owned(),
                        branch: wt.branch.clone(),
                    };
                    self.queue.bind_worktree(topic, bound)?;
                    wt
                }
                Err(e) => return Ok(Prepared::Failed(e.to_string())),
            },
        };
        if let Some(tools) = self.tools.take() {
            let mut tools = tools;
            tools.for_root(&worktree.root);
            self.tools = Some(tools);
        }
        let resolve_row = self.queue.get(id).map(|node| node.resolve).unwrap_or(false);
        if resolve_row {
            return Ok(Prepared::Ready);
        }
        match pearl_tools::worktree::sync_from_main(&worktree.root, &repo.root) {
            Ok(
                pearl_tools::worktree::SyncOutcome::UpToDate
                | pearl_tools::worktree::SyncOutcome::Merged,
            ) => {
                self.sync_tries.remove(&topic);
                Ok(Prepared::Ready)
            }
            Ok(pearl_tools::worktree::SyncOutcome::Conflicts(paths)) => {
                let tries = self.sync_tries.entry(topic).or_insert(0);
                *tries += 1;
                if *tries > MAX_RESOLVE {
                    let _ = pearl_tools::worktree::abort_merge(&worktree.root);
                    let _ = self.queue.notice_topic(
                        topic,
                        0,
                        format!(
                            "worktree: sync conflicts in {} could not be resolved automatically",
                            paths.join(", ")
                        ),
                    );
                    return Ok(Prepared::Failed(format!(
                        "sync conflicts could not be resolved automatically: {}",
                        paths.join(", ")
                    )));
                }
                let title = sync_conflict_prompt(&paths);
                let (resolve_id, _) = self.queue.add_resolve_before(id, title)?;
                Ok(Prepared::Resolve(resolve_id))
            }
            Err(e) => Ok(Prepared::Failed(e.to_string())),
        }
    }

    /// Commit what a topic's row changed in its worktree and queue a merge
    /// for the main line. A row that failed or was stopped after writing is
    /// committed too: the tree holds work, whichever way the row ended.
    fn after_row(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let Some(topic) = self.queue.topic_of(id) else {
            return Ok(());
        };
        let Some(bound) = self.queue.worktree_of(topic) else {
            return Ok(());
        };
        let root = PathBuf::from(&bound.path);
        if !root.is_dir() {
            return Ok(());
        }
        if let Some(tools) = self.tools.take() {
            let mut tools = tools;
            tools.for_root(&root);
            self.tools = Some(tools);
        }
        let title = self
            .queue
            .get(id)
            .map(|n| n.title.lines().next().unwrap_or("row").to_string())
            .unwrap_or_else(|| String::from("row"));
        let topic_title = self
            .queue
            .get(topic)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| topic.to_string());
        let message = format!("{}: {}", topic_title, title);
        let main_root = PathBuf::from(&bound.repo);
        match pearl_tools::worktree::commit_topic(&root, &main_root, &topic.to_string(), &message) {
            Ok(pearl_tools::worktree::TopicCommits::Committed(commits)) => {
                for committed in commits {
                    self.queue.request_merge_in(
                        committed.repo.to_string_lossy().into_owned(),
                        topic,
                        committed.branch.clone(),
                        bound.path.clone(),
                        Some(committed.commit.clone()),
                    );
                    let short: String = committed.commit.chars().take(7).collect();
                    let name = committed
                        .repo
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| committed.repo.to_string_lossy().into_owned());
                    let _ = self.queue.notice_topic(
                        topic,
                        0,
                        format!(
                            "worktree: committed {} path(s) in {name} as {short} on {} and queued a merge",
                            committed.paths.len(),
                            committed.branch
                        ),
                    );
                }
            }
            Ok(pearl_tools::worktree::TopicCommits::Conflicts(paths)) => {
                let _ = self.queue.notice_topic(
                    topic,
                    0,
                    format!("worktree: merge conflicts remain in {}", paths.join(", ")),
                );
            }
            Err(e) => {
                let said = format!("worktree: could not commit this row: {e}");
                let _ = self.queue.notice_topic(topic, 0, said);
                let already_resolving =
                    self.queue.get(id).map(|node| node.resolve).unwrap_or(false);
                if !already_resolving {
                    let short: String = e
                        .to_string()
                        .replace(['\n', '\r'], " ")
                        .chars()
                        .take(500)
                        .collect();
                    let title = format!(
                        "The repository's commit hook refused the automatic commit ({short}). The changes are staged in this worktree: inspect the hook or its message rules, commit the staged work with a message the repository accepts, then answer briefly."
                    );
                    let _ = self.queue.add_resolve_after(id, title);
                }
            }
        }
        Ok(())
    }

    /// Carry the next queued merge into the main line while the main line is
    /// idle. A conflict opens a resolve row at the root and requeues the
    /// merge; the scheduler runs the resolve row first and the next pass
    /// finishes the merge.
    async fn run_merge(&mut self) -> Result<Option<NodeId>, RunnerError> {
        let Some(mut request) = self.queue.take_merge() else {
            return Ok(None);
        };
        let Some(launch_root) = self.root.clone() else {
            self.queue.requeue_merge(request);
            return Ok(None);
        };
        let target_root = if request.repo.is_empty() {
            launch_root.clone()
        } else {
            PathBuf::from(&request.repo)
        };
        let repo = match pearl_tools::worktree::require(&target_root) {
            Ok(repo) => repo,
            Err(e) => {
                let topic = request.topic;
                let _ = self.queue.notice(topic, 0, format!("merge: {e}"));
                self.queue.requeue_merge(request);
                return Ok(Some(topic));
            }
        };
        // The merge lands in the repository it was asked for: a submodule's
        // merge lands in the submodule's main checkout, not in the
        // superproject the launch root names.
        if let Some(tools) = self.tools.take() {
            let mut tools = tools;
            tools.for_root(&repo.root);
            self.tools = Some(tools);
        }
        match pearl_tools::worktree::merge_into_main_reporting(&repo.root, &request.branch) {
            Ok((pearl_tools::worktree::MergeOutcome::Merged, warnings)) => {
                for warning in warnings {
                    let _ = self
                        .queue
                        .notice_topic(request.topic, 0, format!("merge: {warning}"));
                }
                let target = repo
                    .current_branch()
                    .unwrap_or_else(|| String::from("HEAD"));
                if request.drop {
                    let check = pearl_tools::worktree::check_drop(
                        &repo,
                        Path::new(&request.worktree),
                        &request.branch,
                    );
                    match check {
                        pearl_tools::worktree::DropCheck::Dirty => {
                            self.queue.clear_drop(request.topic);
                            let _ = self.queue.notice_topic(
                                request.topic,
                                0,
                                String::from(
                                    "drop: the merge landed, but the worktree has uncommitted changes; the topic stays on the list",
                                ),
                            );
                        }
                        pearl_tools::worktree::DropCheck::Unmerged => {
                            self.queue.clear_drop(request.topic);
                            let _ = self.queue.notice_topic(
                                request.topic,
                                0,
                                String::from(
                                    "drop: the merge landed, but the topic still has unmerged work; the topic stays on the list",
                                ),
                            );
                        }
                        pearl_tools::worktree::DropCheck::Ready => {
                            pearl_tools::worktree::remove_worktree(
                                &repo,
                                Path::new(&request.worktree),
                                &request.branch,
                            );
                            let _ = self.queue.finish_drop(request.topic);
                        }
                    }
                } else {
                    let _ = self.queue.notice_topic(
                        request.topic,
                        0,
                        format!("merge: {} merged into {target}", request.branch),
                    );
                }
                Ok(Some(request.topic))
            }
            Ok((pearl_tools::worktree::MergeOutcome::Conflicts(paths), _)) => {
                request.attempts = request.attempts.saturating_add(1);
                if request.attempts > MAX_RESOLVE {
                    let _ = self.queue.notice_topic(
                        request.topic,
                        0,
                        format!(
                            "merge: conflicts in {} still need a model resolve row (attempt {})",
                            paths.join(", "),
                            request.attempts
                        ),
                    );
                }
                let title = merge_conflict_prompt(&request.branch, &paths);
                let (resolve_id, _) = self
                    .queue
                    .add_resolve_root(repo.root.to_string_lossy().into_owned(), title)?;
                self.queue.requeue_merge(request);
                Ok(Some(resolve_id))
            }
            Err(e) => {
                request.attempts = request.attempts.saturating_add(1);
                let topic = request.topic;
                let _ = self.queue.notice_topic(
                    topic,
                    0,
                    format!("merge: {} waits for the main line: {e}", request.branch),
                );
                self.queue.requeue_merge(request);
                Ok(Some(topic))
            }
        }
    }

    /// The rounds of a row that has settled, as one line.
    ///
    /// What this row wrote and what it committed, written onto the row before
    /// it settles.
    ///
    /// The ledger names the task behind every write; a whole-tree comparison
    /// taken across the row would also name paths another line wrote while this
    /// one was reading, and the reader would be told it changed things it never
    /// touched. Both facts belong to the row whether it answered or failed: a
    /// row that committed and then lost its endpoint still committed.
    /// Tell the surface which submodule this row's topic is working in, from
    /// the paths the row's ledger says it has written so far. Reads the cached
    /// `.gitmodules` list and never spawns git, so it is cheap beside a
    /// round's tools.
    fn name_topic_work(&self, id: NodeId) {
        let Some(topic) = self.queue.topic_of(id) else {
            return;
        };
        let Some(bound) = self.queue.worktree_of(topic) else {
            return;
        };
        let Some(tools) = self.tools.as_ref() else {
            return;
        };
        let paths = tools.paths_of(&id.to_string());
        pearl_tools::worktree::remember_worktree_label_from_paths(
            Path::new(&bound.path),
            Path::new(&bound.repo),
            &paths,
        );
    }

    fn keep_facts(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let changed = self
            .tools
            .as_ref()
            .map(|tools| tools.paths_of(&id.to_string()))
            .unwrap_or_default();
        self.queue.changed_to(id, changed)?;
        let commits = self
            .tools
            .as_ref()
            .and_then(|t| t.commits_of(&id.to_string()));
        self.queue.commits_to(id, commits)?;
        Ok(())
    }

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

    async fn step_task(&mut self, id: NodeId) -> Result<RowStep, RunnerError> {
        // A topic works in its own git worktree: cut or reuse it and sync it
        // with the user's current branch before the row opens a round.
        if let Some(topic) = self.queue.topic_of(id) {
            match self.prepare_topic_row(id, topic).await? {
                Prepared::Ready => {}
                Prepared::Failed(reason) => {
                    self.queue.start(id)?;
                    self.queue.fail(id, reason)?;
                    return Ok(RowStep::Ran(id));
                }
                Prepared::Resolve(resolve_id) => {
                    return Ok(RowStep::Resolve {
                        resolve_id,
                        original: id,
                    });
                }
            }
        } else if let Some(tools) = self.tools.as_mut() {
            // A row with no topic runs in the repository it was opened for: a
            // resolve row opened at the root says which one, and everything
            // else works in the launch root.
            let root = self
                .queue
                .get(id)
                .and_then(|node| node.resolve_repo.clone())
                .map(PathBuf::from)
                .or_else(|| self.root.clone());
            if let Some(root) = root {
                tools.for_root(root);
            }
        }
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
        let topic = self.queue.topic_of(id);
        self.task = Some(id);
        self.topic = topic.map(|h| h.to_string());
        self.store.in_topic(self.topic.clone());
        // An entry belongs to the task it was spoken for, so the view can read
        // it in whichever topic that task sits under when the list is read.
        self.store.in_task(Some(id.to_string()));
        let (title, steering): (String, Vec<String>) = self
            .queue
            .get(id)
            .map(|n| {
                (
                    n.title.clone(),
                    n.steering.iter().map(|s| s.text.clone()).collect(),
                )
            })
            .unwrap_or_default();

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
        // A resumed or retried row already paid for the rounds in its bills.
        // The hard bound is the row's bound, not this process stretch's
        // bound, or pressing R on a 65-round failure buys another 32 rounds.
        let base_rounds = self
            .queue
            .get(id)
            .map(|n| n.cost.rounds as usize)
            .unwrap_or(0);
        let anchor = if base_rounds == 0 {
            facts::price_anchor(&self.queue.settled(5))
        } else {
            None
        };

        let mut rounds = 0;
        // How many rounds in a row have asked for exactly one read. A run of
        // them is a task reading instead of working, and the loop says so in
        // the round's own answer rather than letting it stay silent.
        // One correction per task. An endpoint that refuses the retry too is
        // refusing something else, and looping would spend the human's money
        // finding that out.
        let mut taught = false;
        // How many rounds in a row have asked for exactly one tool call, and
        // which read paths this row already saw. Both are wire-only reminders:
        // they sit at the tail of a fresh tool answer and never enter the log.
        let mut single_calls = 0usize;
        let mut seen_reads: std::collections::HashMap<String, (usize, bool)> =
            std::collections::HashMap::new();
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
                return Ok(RowStep::Ran(id));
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
            // The clock starts before the fold and before any retry, because
            // it is the human's wait that the line reports, not the length of
            // the call that finally answered.
            let began = std::time::Instant::now();
            // The report reads the same clock the bill will be written from,
            // so the number on the screen while the human waits and the time
            // in `round N` when the answer lands are one reading.
            self.queue.round_began(id, began);
            // The wait for the model is the longest silence the human sits
            // through, so the task says what it is waiting for. A note is
            // presentation: a cancelled node refuses it and the work goes on.
            let _ = self.queue.note(id, "asking the model");
            // Captured here, before the answer and before any row change. The
            // bill and the gauge charge are written from this name, not from
            // whatever the selected row holds when the answer lands.
            let asked_model = self.settings.model();
            // Older tool outputs are shortened in the wire view only. The log
            // keeps every result whole, and the rule is deterministic: the
            // same history always folds to the same bytes, so replay and a
            // later round see one conversation.
            let total_rounds = base_rounds.saturating_add(rounds);
            let closing = total_rounds >= ROUND_HARD;
            let point = self.working_at();
            // Keep the working view folded on the closing round too: skipping
            // the fold unfolded the whole history for one request (47k tokens
            // where the previous round carried 16k) and made the estimate miss
            // wildly. The tool schema stays identical, so the fold seam is the
            // only thing that can change the cached prefix.
            let (mut request_messages, folded) = fold_request(&messages, point);
            let mut folded_count = folded.folded;
            let fold_before = self.last_fold;
            // The tool-output fold is cheap and deterministic; when even that
            // leaves the conversation well over budget, the harness makes a
            // compact page of the oldest entries itself. A model that never
            // writes a carry block no longer leaves the row to overflow.
            let over_after_fold: u32 = request_messages
                .iter()
                .map(|m| estimate_text(&m.content))
                .sum();
            let mut auto_paged = false;
            if over_after_fold > point.saturating_add(point / 2) {
                auto_paged = self.auto_page(id, rounds)?;
                if auto_paged {
                    messages = self.messages()?;
                    let (next, more) = fold_request(&messages, point);
                    request_messages = next;
                    folded_count = folded_count.max(more.folded);
                }
            }
            if folded_count > fold_before || auto_paged {
                seen_reads.clear();
            }
            if folded_count > fold_before {
                self.last_fold = folded_count;
                let _ = self.noticed(
                    id,
                    rounds,
                    format!(
                        "history: folded {} older tool outputs to stubs to hold the working context at {}",
                        folded_count,
                        pearl_core::tokens(point)
                    ),
                );
            }
            let prev_view = self.read_view;
            self.read_view = request_messages
                .iter()
                .map(|m| estimate_text(&m.content))
                .sum::<u32>();
            let bills = self
                .queue
                .get(id)
                .map(|n| n.bills.clone())
                .unwrap_or_default();
            self.pending_estimate = Some(predict_estimate(
                &bills,
                self.read_view,
                prev_view,
                folded_count > fold_before || auto_paged,
                closing,
                static_prefix_tokens(&messages, &specs),
            ));
            request_messages.push(ChatMessage::new(
                Role::User,
                facts::status(
                    total_rounds,
                    ROUND_SOFT,
                    ROUND_HARD,
                    self.read_view,
                    self.settings.budget(),
                    self.working_at(),
                    self.queue.get(id).map(|n| n.cost).unwrap_or_default(),
                    anchor.as_deref(),
                ),
            ));
            let request = CompletionRequest {
                model: asked_model.clone(),
                effort: self.settings.effort(),
                dialect: self.settings.dialect(),
                window: self.settings.window(),
                messages: request_messages,
                // The tool schema stays byte-identical even on the forced
                // answer round: clearing it changed the prompt prefix and made
                // the last round a full-price cache miss.
                tools: specs.clone(),
            };
            // A provider that refuses ends this task, not the run: the
            // surface still has a queue and the human still has other work.
            let (mut completion, timing) = match self.ask_with_retry(id, &request).await {
                Ok(answer) => answer,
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
                    let dropped = trim_to_budget(&mut messages, self.working_at());
                    // The row keeps the reading, not just the sentence the
                    // request carries: how many times the window refused it,
                    // and how many rounds the retry had to leave out.
                    self.queue.window_full(id, dropped);
                    if dropped > 0 {
                        messages.insert(1, ChatMessage::new(Role::User, facts::left_out(dropped)));
                    }
                    continue;
                }
                Err(e) => {
                    // The row is settling here, and what it wrote and committed
                    // before the endpoint refused it is still true of the tree:
                    // recorded first, so a row that committed and then failed
                    // does not read as one that touched nothing.
                    self.keep_facts(id)?;
                    self.queue.fail(id, format!("provider: {e}"))?;
                    return Ok(RowStep::Ran(id));
                }
            };
            let mut plan_only = false;
            if let Some(plan) = pearl_core::Plan::parse(&completion.content) {
                if self.queue.plan(id).is_none() {
                    self.queue.plan_the_row(id, plan)?;
                }
                let stripped = pearl_core::Plan::strip(&completion.content);
                if stripped.trim().is_empty() && !completion.wants_tools() {
                    plan_only = true;
                } else {
                    completion.content = stripped;
                }
            }
            let root = self.tools.as_ref().map(|tools| tools.root().to_path_buf());
            let note = work(&completion, root.as_deref());
            self.learn(
                id,
                &messages,
                completion.usage,
                began.elapsed().as_millis() as u64,
                timing,
                note,
                rounds,
                &asked_model,
                request_images(&messages),
                completion
                    .reasoning
                    .as_deref()
                    .map(estimate_text)
                    .unwrap_or(0),
            );
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the model was answering: the answer above was not kept]",
                )?;
                return Ok(RowStep::Ran(id));
            }
            if plan_only {
                self.keep_thinking(id, &completion)?;
                self.store
                    .append(EntryRole::Assistant, completion.content.clone())?;
                messages.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                continue;
            }
            let ran_tools = base_rounds.saturating_add(rounds) < ROUND_HARD
                && completion.wants_tools()
                && (self.tools.is_some() || wants_ask(&completion));
            if ran_tools {
                messages.push(ChatMessage::assistant_calls(completion.tool_calls.clone()));
                self.store.append_asked(
                    serde_json::to_string(&completion.tool_calls).unwrap_or_default(),
                    format!("[calling {} tool(s)]", completion.tool_calls.len()),
                )?;
                self.keep_thinking(id, &completion)?;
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
                // The live surface is the host's too: the task reads the
                // frame the human is looking at and the report past the
                // page, never the screen itself.
                for call in completion
                    .tool_calls
                    .iter()
                    .filter(|c| c.function.name == SURFACE)
                {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    let part = args.get("part").and_then(Value::as_str).unwrap_or("all");
                    let said = match &self.surface {
                        Some(read) => read(part).unwrap_or_else(|why| format!("surface: {why}")),
                        None => String::from("surface: no live surface is attached to this launch"),
                    };
                    self.store.append_answered(call.id.clone(), said.clone())?;
                    messages.push(ChatMessage::tool_result(
                        call.id.clone(),
                        truncate_output(&said),
                    ));
                }
                // Ordinary tools run through the shared registry.
                {
                    if let Some(tools) = &mut self.tools {
                        let tools_began = std::time::Instant::now();
                        tools.for_task(id.to_string());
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
                            .filter(|(_, call)| !call.function.name.is_empty())
                            .filter(|(_, call)| call.function.name != ASK)
                            .filter(|(_, call)| call.function.name != REQUEST_IMAGE)
                            .filter(|(_, call)| call.function.name != SURFACE)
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
                        let single_reminder = if asked.len() == 1 {
                            single_calls += 1;
                            (single_calls >= 3).then(|| {
                                format!(
                                    "{single_calls} rounds in a row have each asked for one call; the calls you already know you need belong in one message"
                                )
                            })
                        } else {
                            single_calls = 0;
                            None
                        };
                        let total_outputs = outputs.len();
                        // The round was charged when the model answered and its
                        // tools ran after that, so what they did is written
                        // onto the bill the round already has: the money and
                        // the failure are one line's. A round that worked
                        // writes nothing, and the first call that did not work
                        // speaks for the round.
                        if let Some(outcome) =
                            asked
                                .iter()
                                .zip(outputs.iter())
                                .find_map(|((at, _), output)| {
                                    outcome_of(
                                        completion.tool_calls[*at].function.name.as_str(),
                                        output,
                                    )
                                })
                        {
                            self.queue.mark_round(id, outcome);
                        }
                        for (index, ((at, args), output)) in asked.iter().zip(outputs).enumerate() {
                            let call = &completion.tool_calls[*at];
                            if let Some(notice) = output.notice.clone() {
                                let _ = self.noticed(id, rounds, notice);
                            }
                            let mut notes: Vec<String> = Vec::new();
                            match call.function.name.as_str() {
                                "read" => {
                                    let mut paths: Vec<String> = Vec::new();
                                    if let Some(path) = args.get("path").and_then(Value::as_str) {
                                        paths.push(path.to_string());
                                    }
                                    if let Some(list) = args.get("paths").and_then(Value::as_array)
                                    {
                                        for path in list.iter().filter_map(Value::as_str) {
                                            paths.push(path.to_string());
                                        }
                                    }
                                    for path in paths {
                                        if let Some((round, warned)) = seen_reads.get_mut(&path) {
                                            if !*warned {
                                                *warned = true;
                                                notes.push(format!(
                                                    "{path} was already read in round {round}"
                                                ));
                                            }
                                        } else {
                                            seen_reads.insert(path, (rounds, false));
                                        }
                                    }
                                }
                                "bash" => {
                                    if let Some(command) =
                                        args.get("command").and_then(Value::as_str)
                                        && let Some(nudge) = sed_range_nudge(command)
                                    {
                                        notes.push(nudge);
                                    }
                                }
                                _ => {}
                            }
                            if index + 1 == total_outputs
                                && let Some(reminder) = &single_reminder
                            {
                                notes.push(reminder.clone());
                            }
                            self.store
                                .append_answered(call.id.clone(), output.content.clone())?;
                            let mut said = truncate_output(&output.content);
                            for note in notes {
                                said.push_str(&format!("\n[the loop: {note}]"));
                            }
                            messages.push(ChatMessage::tool_result(call.id.clone(), said));
                        }
                        // The round's line is one round-trip: the model's wait
                        // and the tools it asked for.
                        self.queue
                            .add_time(id, tools_began.elapsed().as_millis() as u64);
                        // Name the repository this row's work is in while the
                        // row is still running, not only after it commits: the
                        // topic row read `rust` for the whole first row even
                        // while its writes landed in `pearl-agent`.
                        self.name_topic_work(id);
                    }
                }
                // A page written on this round stands in for the rounds before
                // it, this one included: the round is the page's own source,
                // and a page that left it behind would carry its raw material
                // beside its summary.
                if self.take_page(id, rounds, &completion.content)? {
                    messages = self.messages()?;
                }
                continue;
            }

            self.keep_thinking(id, &completion)?;
            self.store
                .append(EntryRole::Assistant, completion.content.clone())?;
            self.keep_facts(id)?;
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
            let mut said = if wrote_a_page {
                facts::without_page(&completion.content)
            } else {
                completion.content.clone()
            };
            if said.trim().is_empty() && base_rounds.saturating_add(rounds) >= ROUND_HARD {
                said = String::from(
                    "stopped at the hard round limit without a written answer; the log keeps the rounds above",
                );
            }
            if wrote_a_page && said.trim().is_empty() {
                messages = self.messages()?;
                continue;
            }
            // A row that stops at the hard round limit is the shape ADR 67 was
            // written for: the round it stops in has no tools, so the work its
            // answer names in the `next` block is work it knows how to start
            // and cannot. Offering those moves on keys hands the rest of the
            // line back to the human at the exact place the row got stuck.
            // The first move opens as the row after this one, queued, and goes
            // on at once; the block comes out of the answer, so this row
            // offers no key for work that is already a row the human can read,
            // steer, or stop.
            // A row PEARL opened is the same shape at any round: nothing typed
            // it, so handing its gaps back on keys is handing back what the
            // row was opened to carry on. It goes on until the block it ends
            // with names nothing left to do.
            let ours = self.queue.get(id).is_some_and(|n| n.opened_after.is_some());
            if base_rounds.saturating_add(rounds) >= ROUND_HARD || ours {
                // Only a block that names what is still left opens a row: the
                // gap is what makes the move work rather than padding, and a
                // block without one is not an offer at all.
                let (words, offer) = pearl_core::next::split(&said);
                if let Some(the_move) = offer.moves.first().map(|mv| mv.said.clone()) {
                    let words = words.to_string();
                    self.queue.continue_after(id, the_move)?;
                    said = words;
                }
            }
            self.queue.complete(id, said)?;
            return Ok(RowStep::Ran(id));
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
        // Ask against the conversation the human is looking at: the focused
        // row decides which topic and which tasks the view may read, the same
        // scope its own rounds would get.
        self.task = self.queue.focus();
        self.topic = self
            .task
            .and_then(|id| self.queue.topic_of(id))
            .map(|h| h.to_string());
        let messages = self.messages()?;
        // The same working budget every round is held to: older tool outputs
        // fold to stubs, and what still does not fit is left out of the front
        // so a long session cannot make a side question overflow the window.
        let point = self.working_at();
        let (mut messages, _folded) = fold_request(&messages, point);
        let weighed: u32 = messages.iter().map(|m| estimate_text(&m.content)).sum();
        if weighed > point {
            trim_to_budget(&mut messages, point);
        }
        let images = request_images(&messages);
        messages.push(ChatMessage::new(Role::User, question.to_string()));
        let asked_model = self.settings.model();
        let request = CompletionRequest {
            model: asked_model.clone(),
            effort: self.settings.effort(),
            dialect: self.settings.dialect(),
            window: self.settings.window(),
            messages,
            tools: vec![],
        };
        let began = std::time::Instant::now();
        // A side question waits out a transient failure like a round does,
        // and a refusal for length retries with half the room before it is
        // called a failure.
        let (completion, timing) = match self.ask_quiet(&request).await {
            Ok(answer) => answer,
            Err(ProviderError::Refused {
                kind: RefusalKind::ContextOverflow,
                ..
            }) => {
                let mut tighter = request.clone();
                trim_to_budget(&mut tighter.messages, point / 2);
                self.ask_quiet(&tighter).await?
            }
            Err(error) => return Err(error.into()),
        };
        // A side question enters no task and no log, but it is still billed.
        let mut cost = pearl_core::Cost::round_with_images(
            completion.usage.prompt_tokens,
            completion.usage.completion_tokens,
            images,
            began.elapsed().as_millis() as u64,
        );
        if let Some(timing) = timing {
            cost.ttft_ms = Some(timing.ttft_ms);
            cost.gen_ms = Some(timing.gen_ms);
        }
        cost.cached = completion.usage.cached_tokens;
        cost.reasoning = completion
            .reasoning
            .as_deref()
            .map(estimate_text)
            .unwrap_or(0);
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

    /// Ask once, waiting out a transient failure or timeout the same way a
    /// round does, without a row to note the retries on. A side question has
    /// no queue node; the surface's own line is the only clock it has.
    async fn ask_quiet(
        &self,
        request: &CompletionRequest,
    ) -> Result<(Completion, Option<StreamTiming>), ProviderError> {
        let mut attempt = 0usize;
        loop {
            match self.ask_stream(request, |_| {}).await {
                Ok(answer) => return Ok(answer),
                Err(error)
                    if attempt < RETRY_DELAYS_MS.len() && retryable_provider_error(&error) =>
                {
                    tokio::time::sleep(std::time::Duration::from_millis(RETRY_DELAYS_MS[attempt]))
                        .await;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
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

/// Predict the next round from the previous one and the measured growth of
/// the view. A steady prefix re-sends its whole prompt from cache, so the
/// predicted cached half is the previous billed prompt; a fold or a fresh page
/// starts the cache cold. The estimate is written to the bill beside it.
/// The part of every request that does not change when old history is
/// folded: the system statement and the tool schemas. After a fold the cache
/// can still serve this much; predicting zero was needlessly pessimistic.
fn static_prefix_tokens(messages: &[ChatMessage], specs: &[pearl_provider::ToolSpec]) -> u32 {
    let system = messages
        .first()
        .filter(|m| m.role == Role::System)
        .map(|m| estimate_text(&m.content))
        .unwrap_or(0);
    let tools = specs.iter().fold(0u32, |sum, spec| {
        let args = serde_json::to_string(&spec.parameters).unwrap_or_default();
        sum.saturating_add(estimate_text(&spec.name))
            .saturating_add(estimate_text(&spec.description))
            .saturating_add(estimate_text(&args))
    });
    system.saturating_add(tools)
}

fn predict_estimate(
    bills: &[pearl_core::Bill],
    view: u32,
    previous_view: u32,
    cache_reset: bool,
    closing: bool,
    static_prefix: u32,
) -> pearl_core::Estimate {
    let Some(previous) = bills.last() else {
        return pearl_core::Estimate {
            up: view,
            down: 300,
            ms: 2_000,
            ..Default::default()
        };
    };
    let ratio = if previous_view > 0 {
        f64::from(previous.cost.up) / f64::from(previous_view)
    } else {
        1.0
    };
    let up = (f64::from(view) * ratio).round() as u32;
    let cached = if cache_reset {
        static_prefix.min(up)
    } else {
        previous.cost.up.min(up)
    };
    let recent: Vec<&pearl_core::Bill> = bills.iter().rev().take(5).collect();
    let mut downs: Vec<u32> = recent.iter().map(|b| b.cost.down).collect();
    let mut times: Vec<u64> = recent.iter().map(|b| b.cost.ms).collect();
    downs.sort_unstable();
    times.sort_unstable();
    let median_down = downs[downs.len() / 2];
    let median_ms = times[times.len() / 2];
    let avg_down = downs.iter().map(|&n| u64::from(n)).sum::<u64>() / downs.len() as u64;
    let avg_ms = times.iter().sum::<u64>() / times.len() as u64;
    let max_down = *downs.last().unwrap_or(&0);
    let max_ms = *times.last().unwrap_or(&0);
    let (down, ms) = if closing {
        (
            (avg_down * 3)
                .max(u64::from(max_down) * 2)
                .min(u64::from(u32::MAX)) as u32,
            (avg_ms * 2).max(max_ms + max_ms / 2),
        )
    } else {
        (median_down, median_ms)
    };
    pearl_core::Estimate {
        up,
        cached,
        down,
        ms,
    }
}
/// Whether a provider failure is worth another request. A refusal the
/// endpoint meant (bad request, auth, context overflow, thinking dialect) is
/// not; a lost connection, timeout, rate limit or server fault is.
fn retryable_provider_error(error: &ProviderError) -> bool {
    match error {
        ProviderError::Transport(_) | ProviderError::EmptyResponse => true,
        ProviderError::Refused { status, kind, .. } => {
            !matches!(
                kind,
                RefusalKind::ContextOverflow
                    | RefusalKind::ThinkingField
                    | RefusalKind::ThinkingRung
            ) && matches!(*status, 408 | 409 | 425 | 429 | 500..=599)
        }
        ProviderError::Decode(_) => false,
    }
}

/// Fold the wire copy of a conversation into a working budget. The log is
/// untouched: the rule is a pure function of the same bytes, so every replay
/// produces the same view.
fn fold_request(messages: &[ChatMessage], point: u32) -> (Vec<ChatMessage>, pearl_context::Folded) {
    let mut out = messages.to_vec();
    let weighed = out.iter().map(|m| estimate_text(&m.content)).sum::<u32>();
    if weighed <= point {
        return (out, pearl_context::Folded::default());
    }
    let rule = Fold::new(KEEP_RESULTS, RESULT_STEP, point);
    let folded = fold_results(
        &mut out,
        |m| (m.role == Role::Tool).then_some((None, m.content.as_str())),
        |m| &mut m.content,
        &rule,
    );
    (out, folded)
}

/// Drop the oldest whole exchanges from a refused request until it fits the
/// working budget. The first request and the system statement stay, and an
/// assistant's tool calls leave together with their results so the endpoint
/// never receives a torn pair.
fn trim_to_budget(messages: &mut Vec<ChatMessage>, budget: u32) -> usize {
    let weigh = |m: &ChatMessage| estimate_text(&m.content);
    let has_system = messages.first().is_some_and(|m| m.role == Role::System);
    let keep_first = if has_system {
        messages
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, m)| m.role == Role::User && m.tool_calls.is_empty())
            .map(|(i, _)| i)
    } else {
        messages
            .iter()
            .enumerate()
            .find(|(_, m)| m.role == Role::User && m.tool_calls.is_empty())
            .map(|(i, _)| i)
    };
    let mut dropped = 0usize;
    loop {
        let total: u32 = messages.iter().map(weigh).sum();
        if total <= budget || messages.len() <= 3 {
            break;
        }
        let start = if has_system {
            if keep_first == Some(1) { 2 } else { 1 }
        } else if keep_first == Some(0) {
            1
        } else {
            0
        };
        if start >= messages.len() {
            break;
        }
        // An assistant call and the tool messages answering it are one unit.
        let mut end = start + 1;
        if messages[start].role == Role::Assistant && !messages[start].tool_calls.is_empty() {
            while end < messages.len() && messages[end].role == Role::Tool {
                end += 1;
            }
        } else if messages[start].role == Role::Tool {
            end = start + 1;
        }
        messages.drain(start..end);
        dropped += 1;
    }
    dropped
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

/// What a round's tool did, when it was not what was asked.
///
/// The shell answers with a number and every other tool with its own words, so
/// a command that came apart reads as `✗ 101` and a refusal as `✗ read-only:
/// this launch does not write files`. Both are the same kind of news as far as
/// a reader of the record is concerned, and both ride on the round's own bill.
/// A round that worked says nothing.
fn outcome_of(tool: &str, output: &pearl_tools::ToolOutput) -> Option<pearl_core::RoundOutcome> {
    if !output.is_error {
        return None;
    }
    if tool == "bash"
        && let Some(code) = exit_code_of(&output.content)
    {
        return Some(pearl_core::RoundOutcome::Exit(code));
    }
    Some(pearl_core::RoundOutcome::Refused(output.content.clone()))
}

/// The number the shell printed as its own answer: `exit 101`, or `exit 127:
/// the loader could not start it`.
fn exit_code_of(content: &str) -> Option<i32> {
    // A command that ran says `[op 3] exit 2` on its first line and then
    // the words it printed. The op tag is the sandbox's, not the shell's,
    // so the number is read off the head of the report, after that tag.
    let head = content.lines().next().unwrap_or_default();
    let head = match head.strip_prefix("[op ") {
        Some(tail) => tail.split_once("] ").map_or(head, |(_, rest)| rest),
        None => head,
    };
    let rest = head.strip_prefix("exit ")?;
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse().ok()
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
    let mut iter = view.into_iter().peekable();
    while let Some(first) = iter.next() {
        let Some(task) = first.task.clone() else {
            out.push(first);
            continue;
        };
        let mut run = vec![first];
        while iter
            .peek()
            .is_some_and(|next| next.task.as_deref() == Some(task.as_str()))
        {
            if let Some(next) = iter.next() {
                run.push(next);
            }
        }
        let Some(handover) = handovers.get(&task) else {
            out.extend(run);
            continue;
        };
        let request = run.iter().position(|e| e.role == EntryRole::User);
        let answer = run.iter().rposition(|e| e.role == EntryRole::Assistant);
        if run.len() <= 2 {
            out.extend(run);
            continue;
        }
        match (request, answer) {
            (Some(request), Some(answer)) => {
                let answer_seq = run[answer].seq;
                let mut cells: Vec<Option<Entry>> = run.into_iter().map(Some).collect();
                let request = cells[request].take().expect("request present");
                let answer = cells[answer].take().expect("answer present");
                out.push(request);
                out.push(Entry::new(answer_seq, EntryRole::Fold, handover.clone()));
                out.push(answer);
            }
            _ => {
                let seq = run[0].seq;
                out.push(run.into_iter().next().expect("run is not empty"));
                out.push(Entry::new(seq, EntryRole::Fold, handover.clone()));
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
    replay_owned(entries.to_vec())
}

/// The same replay, taking ownership of entries so their text moves into the
/// wire messages instead of being copied once more.
pub fn replay_owned(entries: Vec<Entry>) -> Vec<ChatMessage> {
    // A call is a question to the tools, and a question the conversation never
    // got an answer to is not one the endpoint will take: it refuses a request
    // whose `tool_calls` have no `tool_call_id` after them. A row the human
    // stopped between the call and its answer, and a row whose rounds were
    // folded to a line, both leave one behind -- and the row that comes next
    // paid for it with a 400 it could do nothing about.
    let newest_system = entries
        .iter()
        .rev()
        .find(|e| e.role == EntryRole::System)
        .map(|e| e.seq);
    let answered: std::collections::HashSet<String> =
        entries.iter().filter_map(|e| e.call.clone()).collect();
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
        .into_iter()
        // Thinking is the human's record, not a message the model had: an
        // endpoint that returns it rejects it as input on the next request.
        .filter(|e| e.role != EntryRole::Reasoning)
        // The queue is the surface's state, not a message: it is replayed into
        // the human's list, never into the model's conversation.
        .filter(|e| e.role != EntryRole::Queue)
        // A log that has been launched more than once carries the ground it
        // was born with; only the latest system statement is on the wire.
        .filter(|e| e.role != EntryRole::System || newest_system == Some(e.seq))
        .filter_map(|e| match (e.role, e.call.clone()) {
            (EntryRole::Tool, Some(call)) => asked.contains(&call).then(|| {
                let (parts, missing) = wire_images(&e);
                ChatMessage::tool_result(call, with_missing(truncate_output(&e.content), missing))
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
                            .then(|| ChatMessage::new(provider_role(e.role), e.content));
                    }
                    Some(ChatMessage::assistant_calls(calls))
                }
                _ => {
                    let (parts, missing) = wire_images(&e);
                    let text = with_missing(e.content, missing);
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
        // A harness note is not the human's turn, but the model still has to
        // read it as one on the wire; fold coverage is what tells them apart.
        EntryRole::Note => Role::User,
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
            Some(claims) => {
                claims.has_free(&self.queue) || (self.queue.has_merges() && !claims.is_held(None))
            }
            None => self.queue.next_queued().is_some() || self.queue.has_merges(),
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
