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
use crate::reads::{
    read_path_key, sed_range_nudge, shell_output_lines, shell_read_spec, shell_reads_only,
};
use crate::replay::{
    collapsed, image_parts, look_image, normalize_tool_pairs, request_images, with_missing,
};
pub use crate::replay::{replay, replay_owned};
use crate::tools::ToolRegistry;
use pearl_context::fold::{Fold, RESULT_STEP, fold_results_at};
use pearl_context::{CacheWatch, Meter, estimate_text, truncate_output};
use pearl_core::{Event, Line, NodeId, NodeState, Queue, Scheduler};
use pearl_gauge::Gauge;
use pearl_log::{Entry, Role as EntryRole, Store, StoreError};
#[cfg(test)]
use pearl_provider::ToolCall;
use pearl_provider::{
    ChatMessage, Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Role,
};
use pearl_runtime::Worker;
use pearl_sandbox::{Network, Policy};
use pearl_settings::Settings;
use pearl_tools::Scope;
use serde_json::Value;
use std::collections::HashMap;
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
/// The tool that reads a skill the ground listed by name. The loop answers it
/// itself: the body lives in the tree or in pearl's home, not in the workspace
/// tools.
const SKILL: &str = "skill";
/// How often a serving launch looks for work lines that were emptied while it
/// was running. A line can empty without a row settling (the human withdraws
/// or cancels its last row, or its branch is merged outside the runner), so
/// the launch looks again instead of waiting for the next start.

fn wants_ask(c: &pearl_provider::Completion) -> bool {
    c.tool_calls.iter().any(|t| {
        t.function.name == ASK
            || t.function.name == REQUEST_IMAGE
            || t.function.name == SURFACE
            || t.function.name == SKILL
    })
}

/// An amount in billionths of `unit`, spelled the way the surface spells
/// money. No currency is converted: the unit is the one the human set the
/// ceiling in, and the sign is only a shorter spelling of the vendor's word.
fn spend_said(nano: u64, unit: &str) -> String {
    let amount = format!("{}", nano as f64 / 1e9);
    pearl_price::money(&amount, unit)
}

/// The fresh, cache-excluding part of one round's uplink prompt. A bill keeps
/// the split the endpoint reported; an old bill without it falls back to its
/// own charge, never guessing cache that was not there.
fn fresh_tokens(bill: &pearl_cost::Bill) -> u64 {
    match bill.added {
        Some(added) => u64::from(added),
        None => {
            let up = u64::from(bill.cost.up);
            up.saturating_sub(u64::from(bill.cost.cached.min(bill.cost.up)))
        }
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
/// The rung a commit row runs at, whatever the launch set: the model has one
/// tool call to make and nothing to reason about, and at `high` every round
/// of a hand-off row spent around seven hundred thinking tokens working out
/// what `git status` already said.
const COMMIT_ROW_EFFORT: pearl_settings::Effort = pearl_settings::Effort::Low;

/// The ladder a rung sits on, so a ceiling can lower a rung without the enum
/// having to carry an order.
fn effort_rank(effort: pearl_settings::Effort) -> u8 {
    use pearl_settings::Effort;
    match effort {
        Effort::Off => 0,
        Effort::Minimal => 1,
        Effort::Low => 2,
        Effort::Medium => 3,
        Effort::High => 4,
        Effort::XHigh => 5,
        Effort::Max => 6,
    }
}

/// A commit row's effort: the launch's own rung, lowered to `low` when that is
/// higher. A lower launch rung stands.
fn commit_row_effort(asked: Option<pearl_settings::Effort>) -> Option<pearl_settings::Effort> {
    match asked {
        Some(rung) if effort_rank(rung) > effort_rank(COMMIT_ROW_EFFORT) => Some(COMMIT_ROW_EFFORT),
        other => other,
    }
}

/// A row PEARL opened only to commit another row's uncommitted paths runs
/// under this short budget instead of a row's own. It has one tool call to
/// make and nothing to change, and the full budget turned every commit row
/// into a fresh ten-round orientation over work it did not do.
const COMMIT_SOFT: usize = 2;
const COMMIT_HARD: usize = 4;

/// The (soft, hard) round ceilings one row runs under: a oneshot row's own
/// typed ceiling (no soft nudge, no hard limit unless the human typed one), a
/// commit row's short hand, or the flow's budget -- halved in cautious.
fn round_budget(
    flow: pearl_settings::Flow,
    oneshot: Option<Option<usize>>,
    commit_row: bool,
) -> (usize, usize) {
    if let Some(rounds) = oneshot {
        return (usize::MAX, rounds.unwrap_or(usize::MAX));
    }
    if commit_row {
        return (COMMIT_SOFT, COMMIT_HARD);
    }
    match flow {
        pearl_settings::Flow::Aggressive => (ROUND_SOFT, ROUND_HARD),
        pearl_settings::Flow::Cautious => (ROUND_SOFT / 2, ROUND_HARD / 2),
    }
}
/// How many sandbox refusals one row may collect before the loop warns the
/// model and fences the direction. A model that keeps probing past the
/// boundary is paying for the same dead end every round and, in aggressive
/// flow, would open a row for the next probe as well. At this count the
/// row gets one harness message to abandon the direction or work inside the
/// boundary; a further refusal ends the row, and no continuation row opens.
const SANDBOX_REFUSAL_LIMIT: usize = 3;

/// How many resolve or commit rows a merge back into the current branch gets
/// before Pearl aborts it and leaves the checkout clean for the human.
const MERGE_ATTEMPTS: u32 = 3;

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
    pub(crate) store: Store,
    settings: Settings,
    gauge: Gauge,
    pub(crate) tools: Option<ToolRegistry>,
    /// The workspace root the launch was given, before any topic worktree
    /// points its registry somewhere else.
    pub(crate) root: Option<std::path::PathBuf>,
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
    /// The commit the row in flight's line stood on when the row began. What
    /// the branch gained by the row's end is the row's commits, whether they
    /// were made through the commit tool or in a shell.
    pub(crate) row_head: Option<String>,
    /// The request of the task in flight: the task, its sequence in the log,
    /// and the words the human used. The kept tail of a fold is rounds of
    /// answers, so a summary can stand in for the question too -- and a model
    /// shown the answers without it reads the queue digest as the ask. The
    /// wire view puts this message back when the fold took it.
    request: Option<(NodeId, u64, String)>,
    /// How many of the task's rounds the log has been told about. A round's
    /// bill is final only once its tools have run, so it is written after the
    /// round rather than inside it.
    pub(crate) billed: usize,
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
    pub(crate) spend_told: std::collections::HashMap<NodeId, u32>,
    /// Each row's cache watch: the last cached share and whether the fall
    /// was already named. The rule itself lives in `pearl_context`.
    pub(crate) cache: std::collections::HashMap<NodeId, CacheWatch>,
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
    pub(crate) images_logged:
        std::collections::HashMap<NodeId, std::collections::HashSet<(String, u128)>>,
    /// How many older outputs the previous request folded; a new fold is
    /// named once in the report rather than every round.
    last_fold: usize,
    /// The prediction for the request in flight, written onto its bill.
    pending_estimate: Option<pearl_cost::Estimate>,
    /// What the launch root says in the System ground, read once, so a row in
    /// another tree only adds what that tree says beyond it.
    pub(crate) launch_tree: Option<String>,
    pub(crate) launch_skills: Option<String>,
    /// Serializes worktree releases across the forked runners and the serving
    /// sweeper, so two hands never ask git to remove the same worktree at once.
    pub(crate) releases: Arc<std::sync::Mutex<()>>,
    /// The readings of the oneshot row in flight, when the human asked for one.
    /// While it is set the row's own model, effort, window, ttl and ceilings
    /// replace the status bar's, and the row opens no lines of its own.
    pub(crate) row_oneshot: Option<pearl_core::node::Oneshot>,
    /// The price snapshot loaded for a oneshot spend ceiling, read at most once
    /// per row. `None` means not tried yet; an empty list means no snapshot.
    price_cards: Option<Vec<pearl_price::Card>>,
}

/// What one call to `step_task` did.
enum RowStep {
    /// The row was carried and may be settled and measured.
    Ran(NodeId),
    /// The row did not run: a resolve row was opened ahead of it and runs
    /// first. Nothing on the row settled, so it is not measured.
    Deferred(NodeId),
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
            row_head: None,
            request: None,
            billed: 0,
            read_view: 0,
            ceiling: None,
            spend_told: std::collections::HashMap::new(),
            cache: std::collections::HashMap::new(),
            asking: None,
            images_logged: std::collections::HashMap::new(),
            last_fold: 0,
            pending_estimate: None,
            launch_tree: None,
            launch_skills: None,
            releases: Arc::new(std::sync::Mutex::new(())),
            row_oneshot: None,
            price_cards: None,
            meter: Meter::new(),
        }
    }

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
        let root = root.as_ref();
        self.root = Some(root.to_path_buf());
        let path = root.to_string_lossy().into_owned();
        let repo = pearl_git::worktree::discover(root);
        let repo_root = repo
            .as_ref()
            .map(|r| r.root.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let branch = repo
            .as_ref()
            .and_then(|r| r.current_branch())
            .unwrap_or_else(|| String::from("main"));
        let base = pearl_git::worktree::head_sha(root).unwrap_or_default();
        self.queue
            .set_default_line(&repo_root, &path, &branch, &base);
        let tools = ToolRegistry::new(&root, policy)
            .with_net(self.net)
            .with_scope(scope)
            .with_store(self.store.clone())
            .with_ignored(
                self.store
                    .runtime_paths()
                    .into_iter()
                    .chain([self.round_failure_log()]),
            )
            .with_limit(Some(std::time::Duration::from_secs(COMMAND_LIMIT)));
        self.tools = Some(tools);
        self
    }

    /// Keep the thinking beside the answer: the whole trail in the log for the
    /// record, its first line on the node for the screen. Neither is sent back
    /// to the endpoint.
    fn keep_thinking(
        &mut self,
        id: NodeId,
        done: &pearl_provider::Completion,
        streamed: Option<&str>,
    ) -> Result<(), RunnerError> {
        if let Some(thought) = done.reasoning.as_deref().or(streamed) {
            self.store
                .append(EntryRole::Reasoning, thought.to_string())?;
            if let Some(title) = thought_title(thought) {
                let _ = self.queue.thought(id, title);
            }
        }
        Ok(())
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
            "Ask the human to attach a picture when pixels are needed.",
            serde_json::json!({"type":"object","properties":{"reason":{"type":"string"}},"required":["reason"]}),
        ));
        if self.surface.is_some() {
            specs.push(pearl_provider::ToolSpec::new(
                SURFACE,
                "Read PEARL's surface: frame on screen and full report (`part`: all, screen, report, list; default all).",
                serde_json::json!({"type":"object","properties":{"part":{"type":"string","enum":["all","screen","report","list"]}}}),
            ));
        }
        specs.push(pearl_provider::ToolSpec::new(
            SKILL,
            "Read a skill named in the ground; returns its full words.",
            serde_json::json!({"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}),
        ));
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
        let (view, said) = self.scoped_view(None)?;
        Ok(self.assemble_view(view, said))
    }

    /// The view the next request would carry if `page` were appended, without
    /// writing it. Used by `take_page` to weigh a fold on the same terms the
    /// wire will see.
    fn view_after_fold(
        &self,
        page: &pearl_log::Entry,
    ) -> Result<Vec<pearl_log::Entry>, StoreError> {
        let (view, said) = self.scoped_view(Some(page))?;
        Ok(self.assemble_view(view, said))
    }

    fn scoped_view(
        &self,
        extra: Option<&pearl_log::Entry>,
    ) -> Result<(Vec<Entry>, Vec<Entry>), StoreError> {
        let owners = self.queue.owners();
        let allowed = self.task.map(|id| self.queue.context_tasks(id));
        match extra {
            Some(page) => self.store.read_view_scoped_spared_after_fold(
                self.topic.as_deref(),
                &owners,
                allowed.as_ref(),
                page,
            ),
            None => {
                self.store
                    .read_view_scoped_spared(self.topic.as_deref(), &owners, allowed.as_ref())
            }
        }
    }

    /// Put a settled row's handovers and the row's own request back into the
    /// log's projection: the part of the request that does not come from the
    /// read alone.
    fn assemble_view(&self, view: Vec<Entry>, said: Vec<Entry>) -> Vec<Entry> {
        let mut view = collapsed(view, &self.queue.handovers());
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
        view
    }

    /// What a view weighs on the wire after the loop's stub folding, in the
    /// meter's own scale. Both sides of the page guard are measured here: one
    /// raw entry count against a folded request is what let a page pass as a
    /// saving while the request it produced was heavier than the one before.
    fn request_weight(&self, view: &[Entry]) -> u32 {
        let seqs: HashMap<String, u64> = view
            .iter()
            .filter_map(|entry| entry.call.as_ref().map(|call| (call.clone(), entry.seq)))
            .collect();
        let messages = replay_owned(view.to_vec());
        fold_request_weighed(
            &messages,
            self.fold_at(),
            self.row_ttl(),
            &seqs,
            &self.meter,
        )
        .2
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
    /// The tail is bounded by the entries it holds, not by a second token
    /// figure: eight is the newest exchange or two, and the fold point is the
    /// only weight in the loop (ADR 147). A page is taken when the door says
    /// so, and the door is one number.
    ///
    /// The boundary is not a place in the middle of an exchange: an endpoint
    /// refuses a tool message whose call is behind the page, and a tail that
    /// opens with an answer whose question is gone reads as an interruption.
    fn page_boundary(&self, view: &[pearl_log::Entry]) -> Option<(u64, usize)> {
        let mut at = view.len().saturating_sub(8);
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
        let view = self.view_for_request()?;
        let Some((boundary, kept)) = self.page_boundary(&view) else {
            return Ok(false);
        };
        let replaced: u32 = view
            .iter()
            .filter(|e| e.seq <= boundary && e.role != EntryRole::System)
            .map(|e| entry_tokens(e, &self.meter))
            .sum();
        let paid = self.meter.tokens(&page);
        if paid >= replaced {
            let _ = self.noticed(
                id,
                round,
                format!("history: a page heavier than the rounds it would replace was not taken ({paid} over {replaced} tokens)"),
            );
            return Ok(false);
        }
        let covers = pearl_log::Coverage {
            first: 1,
            last: boundary,
        };
        let before = self.request_weight(&view);
        let projected = Entry::fold(last.saturating_add(1), page.clone(), covers);
        let after_view = self.view_after_fold(&projected)?;
        let after = self.request_weight(&after_view);
        if after >= before {
            let _ = self.noticed(
                id,
                round,
                format!(
                    "history: a page that would not shrink the request was not taken ({} over {} tokens)",
                    pearl_cost::tokens(after),
                    pearl_cost::tokens(before),
                ),
            );
            return Ok(false);
        }
        self.store.append_fold(page, covers)?;
        self.gauge.folded(id);
        self.queue.folded(id);
        self.cache.entry(id).or_default().after_fold();
        self.read_view = after;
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
                pearl_cost::tokens(before),
                pearl_cost::tokens(after),
            ),
        );
        Ok(true)
    }
    /// Where the conversation is folded, in the meter's own scale.
    ///
    /// The human sets the window and the product folds at a fixed three
    /// eighths of it. Nothing in the loop can check that against the model
    /// without spending a request. A refusal spends one: it says the
    /// conversation that went out was too long, and it says so after the
    /// prompt has been paid for and nothing came back. So a refusal is
    /// remembered as a hidden ceiling, and the fold point moves to half of it
    /// -- half, because the reading that let the request out in the first
    /// place was the same estimate, and it must not be trusted to land just
    /// under the edge.
    ///
    /// Before any refusal this is exactly `Settings::fold_at`. After one, it
    /// is the smaller of that and half of what was refused. This is a
    /// runtime safety bound, not a second human-facing knob.
    fn fold_at(&self) -> u32 {
        let set = Settings::fold_at_window(self.row_window());
        match self.ceiling {
            Some(ceiling) => set.min(ceiling / 2),
            None => set,
        }
    }

    /// The model a oneshot row names, else the one the status bar chose.
    fn row_model(&self) -> String {
        self.row_oneshot
            .as_ref()
            .and_then(|o| o.model.clone())
            .unwrap_or_else(|| self.settings.model())
    }

    /// The thinking rung this row sends. A oneshot row's own word, when it
    /// has one, wins over the status bar; `auto` -- no word on the wire -- is
    /// spelled as the absence of a rung, so `None` here means auto.
    fn row_effort(&self, commit_row: bool) -> Option<pearl_settings::Effort> {
        match self.row_oneshot.as_ref().and_then(|o| o.effort.as_deref()) {
            Some(word) => pearl_settings::Effort::parse(word),
            None if commit_row => commit_row_effort(self.settings.effort()),
            None => self.settings.effort(),
        }
    }

    /// How many newest tool results stay whole for this row.
    fn row_ttl(&self) -> usize {
        self.row_oneshot
            .as_ref()
            .and_then(|o| o.ttl)
            .unwrap_or_else(|| self.settings.ttl())
    }

    /// The context size this row was opened with, which is also where its
    /// fold point rides.
    fn row_window(&self) -> u32 {
        self.row_oneshot
            .as_ref()
            .and_then(|o| o.window)
            .unwrap_or_else(|| self.settings.window())
    }

    /// After the endpoint refused the thinking word: a plain row leaves the
    /// status bar on auto for the next request, a oneshot row drops to auto
    /// for itself alone and leaves the status bar as the human set it.
    fn row_went_auto(&mut self) {
        match self.row_oneshot.as_mut() {
            Some(o) => o.effort = Some(String::from("auto")),
            None => {
                let _ = self.settings.apply("effort auto");
            }
        }
    }

    /// The price cards this row can estimate from, loaded at most once.
    ///
    /// A missing or malformed snapshot is an empty list, not a failure: with
    /// no card there is no cost information, and a spend ceiling that cannot
    /// be checked is not a reason to stop a oneshot row.
    fn price_cards(&mut self) -> &[pearl_price::Card] {
        if self.price_cards.is_none() {
            self.price_cards = Some(
                pearl_price::load_snapshot(&pearl_price::snapshot_path())
                    .map(|snapshot| snapshot.cards)
                    .unwrap_or_default(),
            );
        }
        self.price_cards.as_deref().unwrap_or(&[])
    }

    /// Whether the oneshot row has reached any ceiling the human set.
    ///
    /// Rounds and fresh uplink tokens are exact counts. Spend is never
    /// converted between units: an endpoint invoice is USD, a card estimate is
    /// in its own currency, and only bills that can be read in the ceiling's
    /// unit are added. A bill that cannot be priced is not guessed at; if the
    /// known share already reaches the ceiling the row still stops, since the
    /// true spend can only be higher. `None` means no ceiling was reached.
    /// The returned string is the fallback answer when the round itself wrote
    /// no prose.
    fn oneshot_ceiling_reached(&mut self, id: NodeId, rounds: usize) -> Option<String> {
        let oneshot = self.row_oneshot.clone()?;
        if let Some(cap) = oneshot.rounds
            && rounds >= cap
        {
            let _ = self.noticed(
                id,
                rounds,
                format!("rounds: the oneshot ceiling of {cap} was reached; the row stops here"),
            );
            return Some(format!(
                "stopped at the oneshot round ceiling of {cap} without a written answer; the log keeps the rounds above"
            ));
        }
        let bills = self.queue.get(id)?.bills.clone();
        if let Some(cap) = oneshot.tokens {
            let fresh = bills
                .iter()
                .filter(|bill| bill.cost.rounds > 0)
                .fold(0u64, |sum, bill| sum.saturating_add(fresh_tokens(bill)));
            if fresh >= cap {
                let _ = self.noticed(
                    id,
                    rounds,
                    format!(
                        "tokens: the oneshot fresh-token ceiling of {cap} was reached ({fresh} sent without cache); the row stops here"
                    ),
                );
                return Some(format!(
                    "stopped at the oneshot fresh-token ceiling of {cap} without a written answer; the log keeps the rounds above"
                ));
            }
        }
        let cap = oneshot.spend?;
        let explicit_unit = oneshot.spend_unit.clone();
        let unit = explicit_unit.clone().unwrap_or_else(|| String::from("USD"));
        let provider_house = self.provider.house();
        let row_model = self.row_model();
        let cards = if explicit_unit.is_some() {
            self.price_cards().to_vec()
        } else {
            Vec::new()
        };
        let mut spent = 0u64;
        for bill in bills.iter().filter(|bill| bill.cost.rounds > 0) {
            if let Some(actual) = bill.cost.actual_usd_nano
                && unit.eq_ignore_ascii_case("USD")
            {
                spent = spent.saturating_add(actual);
                continue;
            }
            // Without a named unit only the endpoint's own invoice is known,
            // and that invoice is USD. Guessing a card's currency would turn
            // a credits ceiling into a different number of credits.
            if explicit_unit.is_none() {
                continue;
            }
            let house = bill.house.as_deref().unwrap_or(&provider_house);
            let model = bill.model.as_deref().unwrap_or(&row_model);
            let Some(at) = bill.at else {
                continue;
            };
            let Some(card) = cards.iter().find(|card| {
                card.house.eq_ignore_ascii_case(house)
                    && card.key.eq_ignore_ascii_case(model)
                    && card.currency.eq_ignore_ascii_case(&unit)
            }) else {
                continue;
            };
            let usage = pearl_price::Usage {
                prompt_tokens: bill.cost.up,
                completion_tokens: bill.cost.down,
                cached_tokens: bill.cost.cached,
                image_parts: bill.cost.images,
                rounds: bill.cost.rounds,
                // A reported USD invoice cannot be added to another currency;
                // let the matching card answer in the unit being counted.
                actual_usd_nano: None,
            };
            if let Some(nano) = pearl_price::estimate_nano(card, &usage, at) {
                spent = spent.saturating_add(nano);
            }
        }
        if spent < cap {
            // Some bills may be unreadable in this unit, but the known share
            // still sits under the line: the ceiling is not proved reached,
            // and a oneshot row keeps going unless a limit definitely bites.
            return None;
        }
        let _ = self.noticed(
            id,
            rounds,
            format!(
                "spend: the oneshot ceiling of {} was reached ({} counted); the row stops here",
                spend_said(cap, &unit),
                spend_said(spent, &unit),
            ),
        );
        Some(format!(
            "stopped at the oneshot spend ceiling of {} without a written answer; the log keeps the rounds above",
            spend_said(cap, &unit)
        ))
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
    ) -> Result<(Completion, Option<StreamTiming>, Option<String>), ProviderError> {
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
    /// time and is handed to `on_first`; the thinking deltas collect into the
    /// round's title, so the screen has a line to show while the round runs
    /// and after it, without a second request for it. The whole completion is
    /// still what comes back, with the timing when any delta arrived.
    async fn ask_stream(
        &self,
        request: &CompletionRequest,
        mut on_first: impl FnMut(std::time::Instant) + Send,
    ) -> Result<(Completion, Option<StreamTiming>, Option<String>), ProviderError> {
        let began = std::time::Instant::now();
        let mut first: Option<std::time::Instant> = None;
        let mut thinking = String::new();
        let answer = {
            let mut on_delta = |delta: pearl_provider::Delta| {
                if first.is_none() {
                    let at = std::time::Instant::now();
                    first = Some(at);
                    on_first(at);
                }
                if let pearl_provider::Delta::Reasoning(text) = delta {
                    thinking.push_str(&text);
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
        let trail = (!thinking.is_empty()).then_some(thinking);
        Ok((completion, timing, trail))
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
        thought: Option<String>,
        turns: Vec<pearl_cost::Turn>,
    ) {
        let billed = usage.prompt_tokens;
        self.gauge.spent_with_cache(billed, usage.cached_tokens);
        let mut cost =
            pearl_cost::Cost::round_with_images(billed, usage.completion_tokens, images, ms);
        if let Some(timing) = timing {
            cost.ttft_ms = Some(timing.ttft_ms);
            cost.gen_ms = Some(timing.gen_ms);
        }
        cost.cached = usage.cached_tokens;
        cost.reasoning = reasoning_tokens;
        cost.actual_usd_nano = usage.cost_nano_usd;
        // The bill prints the prompt as fresh plus cached. Fresh is the part
        // the cache did not serve; comparing this round's prompt with the last
        // one instead made a fold look free and a re-read after a fold look
        // new.
        let fresh = billed.saturating_sub(cost.cached.min(billed));
        let at = stamped_now();
        let house = self.provider.house();
        let mut bill = pearl_cost::Bill::reading(cost, fresh, note).at(at);
        bill.estimate = self.pending_estimate.take();
        let mut bill = bill.model(asked_model);
        if !house.is_empty() {
            bill = bill.house(house.clone());
        }
        // What the round was, kept on the round's own bill so the report can
        // unfold it before any log is read back: the thinking it did and the
        // call it asked for. The tools answer after the bill, so the result is
        // filled in beside it.
        bill.thought = thought;
        bill.turns = turns;
        self.queue.charge(id, bill);
        if house.is_empty() {
            self.gauge.charge_at(cost, at);
        } else {
            self.gauge.charge_for_model(cost, at, house, asked_model);
        }
        self.tell_the_spend(id, rounds == 1);
        self.tell_the_cache(id, fresh > 0, billed, cost.cached.min(billed));
        let estimated = wire_total(messages, &self.meter);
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

    /// A round's tool call that came back wrong -- a shell command with a
    /// non-zero exit, or any other tool refusing or failing -- written to its
    /// own log beside the conversation log. The conversation log already
    /// carries the round's tool answer, but it is folded, packed and read by
    /// the loop; failures are worth keeping straight when asking whether the
    /// model misread its own tool or the harness handed it a broken shell or
    /// a refused write. Nothing here reaches the model or the surface: it is
    /// a record for the human.
    fn round_failure_log(&self) -> PathBuf {
        self.store.dir().join("pearl-round-failures.jsonl")
    }

    fn log_round_failure(
        &self,
        id: NodeId,
        round: usize,
        tool: &str,
        input: &Value,
        output: &pearl_tools::ToolOutput,
    ) {
        let path = self.round_failure_log();
        // `output` is what the model was shown, which the shell may have cut
        // in the middle already. `raw` is the whole capture, written when
        // there is one, so the log keeps what the model was not shown.
        let mut record = serde_json::json!({
            "at": clock(),
            "row": id.to_string(),
            "line": self.topic,
            "round": round,
            "tool": tool,
            "input": input,
            "output": output.content,
        });
        if let Some(raw) = &output.raw {
            record["raw"] = serde_json::json!(raw);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write;
            let _ = writeln!(file, "{record}");
        }
    }

    fn tell_the_spend(&mut self, id: NodeId, first_round: bool) {
        let window = u64::from(self.row_window());
        if window == 0 {
            return;
        }
        let Some(node) = self.queue.get(id) else {
            return;
        };
        let paid = u64::from(node.cost.up);
        let rounds = node.cost.rounds;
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
                 rest was this conversation re-sent every round",
                pearl_cost::tokens(node.cost.up),
                pearl_cost::tokens(new as u32),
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
                pearl_cost::tokens(up),
            ),
        );
    }

    /// A second runner for another work line. It shares the queue, the log,
    /// the ledger, the gauge and the provider, but keeps its own conversation
    /// state. A topic points its tools at its own worktree before each row.
    pub(crate) fn fork(&self, _number: usize) -> Self
    where
        P: Clone,
    {
        let mut runner = Self::new(
            self.queue.clone(),
            self.provider.clone(),
            self.store.clone(),
            String::new(),
        );
        runner.settings = self.settings.clone();
        runner.gauge = self.gauge.clone();
        runner.tools = self.tools.as_ref().map(|tools| tools.fork());
        runner.root = self.root.clone();
        runner.surface = self.surface.clone();
        runner.claims = self.claims.clone();
        runner.net = self.net;
        runner.meter = self.meter;
        runner.launch_tree = self.launch_tree.clone();
        runner.launch_skills = self.launch_skills.clone();
        runner.releases = Arc::clone(&self.releases);
        runner
    }

    /// Set the line claims a fleet of runners shares. A runner with claims
    /// takes one free line at a time instead of the first queued row.
    pub fn with_claims(mut self, claims: crate::LineClaims) -> Self {
        self.claims = Some(claims);
        self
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
        if let Some(id) = self
            .claims
            .as_ref()
            .and_then(|claims| claims.take(&self.queue))
        {
            let ran = self.step_from(Some(id)).await;
            if let Some(claims) = &self.claims {
                claims.put(id);
            }
            return ran;
        }
        Ok(None)
    }

    async fn step_from(&mut self, chosen: Option<NodeId>) -> Result<Option<NodeId>, RunnerError> {
        if let Some(last) = self.request.as_ref().map(|(id, _, _)| *id) {
            self.close_the_row(last)?;
        }
        // A dispatch batch that settled since the last step owes the default
        // baseline one continuation. It is idempotent, so running it here and
        // in `Worker::ready` can only open it once.
        self.queue.coordinate_dispatches();
        let id = match chosen.or_else(|| self.queue.next_queued()) {
            Some(id) => id,
            None => return Ok(None),
        };
        // The next row on a line does not run over the previous row's
        // uncommitted changes. A Pearl-opened commit row takes its place in
        // this step and the blocked row stays queued behind it; the commit
        // row is never blocked again, so a model that does not commit cannot
        // make Pearl open commit rows without end.
        let id = match self.queue.blocking_uncommitted(id) {
            Some((blocker, paths)) => {
                let blocker_serial = self.queue.get(blocker).map(|node| node.serial).unwrap_or(0);
                let title = format!(
                    "Commit the {} path(s) row #{blocker_serial} left uncommitted: {}; use the commit tool so the next row on this line can run",
                    paths.len(),
                    paths.join(", ")
                );
                let commit = self.queue.resolve_before(id, title)?;
                self.queue.commit_of_to(commit, blocker)?;
                let commit_serial = self.queue.get(commit).map(|node| node.serial).unwrap_or(0);
                let _ = self.queue.notice_topic(
                    id,
                    0,
                    format!(
                        "git: row #{blocker_serial} left {} path(s) uncommitted; queued commit row #{commit_serial} ahead of this one",
                        paths.len()
                    ),
                );
                commit
            }
            None => id,
        };
        // A merge request is a real row on the default line. It is selected
        // through the same serial queue as every other row; here it runs the
        // git merge directly instead of asking a model.
        if self
            .queue
            .get(id)
            .is_some_and(|node| node.merge_of.is_some())
        {
            return self.run_merge_row(id);
        }
        match self.step_task(id).await? {
            RowStep::Ran(id) => {
                self.log_bills(id)?;
                self.close_the_row(id)?;
                self.after_row(id)?;
                Ok(Some(id))
            }
            RowStep::Deferred(row) => Ok(Some(row)),
        }
    }

    /// Run one merge row: bring the source line's worktree up to date, merge
    /// its branch into the default line's checkout, and settle the row.
    ///
    /// A conflict opens a resolve row and leaves the merge row waiting for its
    /// next attempt. If the merge cannot finish after the allowed attempts,
    /// the in-progress git merge is aborted and the merge row fails with the
    /// reason, so the human sees exactly what stopped it.
    fn run_merge_row(&mut self, id: NodeId) -> Result<Option<NodeId>, RunnerError> {
        let Some(source) = self.queue.get(id).and_then(|node| node.merge_of) else {
            return Ok(Some(id));
        };
        let Some(line) = self.queue.line(source) else {
            return self.merge_failed(id, "git: the line to merge no longer exists".to_string());
        };
        if line.repo.is_empty() || line.branch.is_empty() {
            return self.merge_failed(
                id,
                format!("git: line {} has no repository branch to merge", line.name),
            );
        }
        if line.is_baseline() {
            return self.merge_failed(
                id,
                format!(
                    "git: line {} is a baseline; only a workline branch can be merged",
                    line.name
                ),
            );
        }
        let Some(host) = self.queue.merge_host(source) else {
            return self.merge_failed(
                id,
                format!("git: line {} has no baseline to merge into", line.name),
            );
        };
        let main_root = PathBuf::from(&line.repo);
        if !main_root.is_dir() {
            return self.merge_failed(
                id,
                format!(
                    "git: cannot merge {}: repository {} is missing",
                    line.branch,
                    pearl_core::paths::display(&line.repo)
                ),
            );
        }
        let attempts = self
            .queue
            .get(id)
            .map(|node| node.merge_attempts)
            .unwrap_or(0);
        // The line's own worktree is brought onto the current commit first, so
        // the merge into main fast-forwards and the line's commits land as
        // themselves. A conflict here is left to the merge below, whose resolve
        // row works in that repository's main checkout, where the conflict
        // actually sits. A resolved sync that still needs a commit is finished
        // through the commit tool on the line first, so the resolution is not
        // thrown away by aborting it.
        let sync_worktree = line.worktree_path().map(PathBuf::from);
        if let Some(worktree) = sync_worktree.as_ref().filter(|path| path.is_dir()) {
            match pearl_git::worktree::sync_from_main(&worktree, &main_root) {
                Ok(pearl_git::worktree::SyncOutcome::NeedsCommit) => {
                    match self
                        .queue
                        .resolve_on_line(source, "Commit the resolved merge with the commit tool")
                    {
                        Ok(row) => return Ok(Some(row)),
                        Err(e) => {
                            let _ = pearl_git::worktree::abort_merge(&worktree);
                            return self.merge_failed(
                                id,
                                format!("git: could not queue the commit for {}: {e}", line.branch),
                            );
                        }
                    }
                }
                Ok(pearl_git::worktree::SyncOutcome::Conflicts(_)) | Err(_) => {
                    let _ = pearl_git::worktree::abort_merge(&worktree);
                }
                Ok(_) => {}
            }
        }
        // The branch the merge lands in is whatever the repository's main
        // checkout has checked out: `merge_into_main` merges into HEAD there,
        // and that checkout can be a submodule whose branch differs from the
        // default line's.
        let into = pearl_git::worktree::discover(&main_root)
            .and_then(|repo| repo.current_branch())
            .filter(|branch| !branch.is_empty() && *branch != line.branch)
            .or_else(|| {
                (!host.branch.is_empty() && host.branch != line.branch).then(|| host.branch.clone())
            })
            .unwrap_or_else(|| String::from("main"));
        // The branch tip is the commit that lands, whether the merge
        // fast-forwards, writes a merge commit, or finds it already in. It is
        // read before the merge so it still names the branch's own commit
        // afterwards, and it is appended to the settled text and to every
        // failure below: a merge that stopped has to say which commit it
        // stopped on.
        let landing = pearl_git::worktree::branch_head_sha(&main_root, &line.branch)
            .filter(|sha| !sha.is_empty());
        if let Some(sha) = landing.as_deref() {
            self.queue.mark_merge_head(id, sha.to_string());
        }
        let short: String = landing
            .as_deref()
            .map(|sha| sha.chars().take(7).collect())
            .unwrap_or_default();
        let at = if short.is_empty() {
            String::new()
        } else {
            format!(" at {short}")
        };
        // The commit-msg subject of the commit that lands is written one line
        // under the result, in the report's body: the queue's list row reads
        // only the first line of a result, so the subject never crowds the
        // branch name out of the narrow list.
        let subject = landing
            .as_deref()
            .and_then(|sha| pearl_git::worktree::commit_subject(&main_root, sha))
            .map(|subject| pearl_core::one_line(&subject))
            .filter(|subject| !subject.is_empty());
        let outcome = pearl_git::worktree::merge_into_main(&main_root, &line.branch);
        match outcome {
            Ok(pearl_git::worktree::MergeOutcome::Merged)
            | Ok(pearl_git::worktree::MergeOutcome::UpToDate) => {
                let said = if matches!(outcome, Ok(pearl_git::worktree::MergeOutcome::UpToDate)) {
                    format!("{} was already in {}{}", line.branch, into, at)
                } else {
                    format!("merged {} into {}{}", line.branch, into, at)
                };
                let settled = match &subject {
                    Some(subject) => format!("{said}\nsubject: {subject}"),
                    None => said,
                };
                self.queue.start(id)?;
                self.queue.complete(id, settled)?;
                self.close_the_row(id)?;
                self.release_line(source);
                Ok(Some(id))
            }
            Ok(pearl_git::worktree::MergeOutcome::NeedsCommit) => {
                // A non-fast-forward merge is staged but not committed: its
                // message has to be written, and checked by the repository's
                // commit-msg hook, through Pearl's commit tool.
                if attempts.saturating_add(1) >= MERGE_ATTEMPTS {
                    return self.merge_gave_up(
                        id,
                        &main_root,
                        &line.branch,
                        &at,
                        "no commit message landed",
                    );
                }
                return self.queue_merge_resolve(
                    id,
                    &host,
                    &line,
                    attempts,
                    format!("Commit the merge of {}", line.branch),
                    "the commit",
                    &at,
                );
            }
            Ok(pearl_git::worktree::MergeOutcome::Conflicts(paths)) => {
                let list = paths.join(", ");
                if attempts.saturating_add(1) >= MERGE_ATTEMPTS {
                    return self.merge_gave_up(
                        id,
                        &main_root,
                        &line.branch,
                        &at,
                        &format!("conflicts in {list}"),
                    );
                }
                return self.queue_merge_resolve(
                    id,
                    &host,
                    &line,
                    attempts,
                    format!("Resolve merge conflicts: {list}"),
                    "a resolve row",
                    &at,
                );
            }
            Err(e) => {
                // Nothing pearl started is in progress here: either the merge
                // could not begin, or a different merge or rebase was already
                // in the checkout and must be left to the human.
                self.merge_failed(
                    id,
                    format!("git: could not merge {}{}: {e}", line.branch, at),
                )
            }
        }
    }

    /// Queue the resolve row a stopped merge needs on its host, and retry this
    /// row once that resolve has landed; `what` names the row in a failure.
    fn queue_merge_resolve(
        &mut self,
        id: NodeId,
        host: &Line,
        line: &Line,
        attempts: u32,
        title: String,
        what: &str,
        at: &str,
    ) -> Result<Option<NodeId>, RunnerError> {
        let host_in_main = host.is_baseline() && pearl_core::same_repo(host.checkout(), &line.repo);
        let opened = if host_in_main {
            self.queue.resolve_on_line(host.id, title)
        } else {
            self.queue
                .resolve_on_line_in(host.id, title, line.repo.clone())
        };
        match opened {
            Ok(row) => {
                self.queue.retry_merge_row(id, attempts.saturating_add(1));
                Ok(Some(row))
            }
            Err(e) => {
                let _ = pearl_git::worktree::abort_merge(Path::new(&line.repo));
                self.merge_failed(
                    id,
                    format!("git: could not queue {what} for {}{at}: {e}", line.branch),
                )
            }
        }
    }

    /// Abort the merge in `main_root` and fail the row, out of attempts.
    fn merge_gave_up(
        &mut self,
        id: NodeId,
        main_root: &Path,
        branch: &str,
        at: &str,
        why: &str,
    ) -> Result<Option<NodeId>, RunnerError> {
        let _ = pearl_git::worktree::abort_merge(main_root);
        self.merge_failed(
            id,
            format!("git: could not merge {branch}{at} after {MERGE_ATTEMPTS} tries; {why}"),
        )
    }

    /// Fail a merge row and stop the row loop on it.
    fn merge_failed(&mut self, id: NodeId, error: String) -> Result<Option<NodeId>, RunnerError> {
        self.queue.start(id)?;
        self.queue.fail(id, error)?;
        self.close_the_row(id)?;
        Ok(Some(id))
    }

    /// What the harness says when the model calls `kind` on a row with no human
    /// to answer it: a oneshot or aggressive row decides for itself, and the
    /// notice records the question it answered.
    fn self_answered(
        &mut self,
        id: NodeId,
        rounds: usize,
        kind: &str,
        gist: &str,
        lead: &str,
        rest: &str,
    ) -> String {
        if !gist.trim().is_empty() {
            let _ = self.noticed(
                id,
                rounds,
                format!("{kind} (self-answered): {}", pearl_core::one_line(gist)),
            );
        }
        let mode = if self.row_oneshot.is_some() {
            "a oneshot"
        } else {
            "an aggressive"
        };
        format!("{kind}: {lead}{mode} row{rest}")
    }

    /// Record one answered call in the log and hand its result back to the
    /// wire: the seq is keyed to the call id, and the message the model reads
    /// is the answer, shortened when it is a tool's reading.
    fn answer_call(
        &mut self,
        call: &str,
        said: String,
        seqs: &mut HashMap<String, u64>,
        shortened: bool,
    ) -> std::result::Result<ChatMessage, RunnerError> {
        let seq = self.store.append_answered(call.to_string(), said.clone())?;
        seqs.insert(call.to_string(), seq);
        let content = if shortened {
            truncate_output(&said)
        } else {
            said
        };
        Ok(ChatMessage::tool_result(call.to_string(), content))
    }

    /// Open the row a sync left behind ahead of this one on the row's own line
    /// and return it, so the caller can defer to it. A oneshot row settles
    /// inside itself and opens no row ahead of it: the sync is undone and the
    /// row is told why. `None` means nothing was queued and the row runs on the
    /// line as it stands.
    fn open_ahead_of_sync(
        &mut self,
        id: NodeId,
        worktree: &Path,
        title: String,
        queued: String,
        oneshot: String,
        refused: String,
    ) -> Option<NodeId> {
        if self.row_oneshot.is_some() {
            let _ = pearl_git::worktree::abort_merge(worktree);
            let _ = self.queue.notice_topic(id, 0, oneshot);
            return None;
        }
        match self.queue.resolve_before(id, title) {
            Ok(row) => {
                let _ = self.queue.notice_topic(id, 0, queued);
                Some(row)
            }
            Err(_) => {
                let _ = pearl_git::worktree::abort_merge(worktree);
                let _ = self.queue.notice_topic(id, 0, refused);
                None
            }
        }
    }

    async fn step_task(&mut self, id: NodeId) -> Result<RowStep, RunnerError> {
        let mut line = self.queue.line_of(id).and_then(|lid| self.queue.line(lid));
        let workspace = self.queue.get(id).and_then(|node| node.workspace);
        let workspace = workspace.as_deref().filter(|root| !root.is_empty());
        // Read the row's oneshot readings before any guard asks whether it may
        // open another row. The routing, sync and resolve guards all sit above
        // the point where the row's own limits are read, and each of them must
        // see that this row settles inside itself.
        self.row_oneshot = self.queue.get(id).and_then(|n| n.oneshot.clone());
        self.price_cards = None;
        if let Some(root) = workspace
            && !Path::new(root).is_dir()
        {
            self.queue.start(id)?;
            let _ = self
                .queue
                .fail(id, format!("workspace {root}: no such directory"));
            return Ok(RowStep::Ran(id));
        }
        let task_text = self
            .queue
            .get(id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let base = match workspace {
            Some(workspace) => PathBuf::from(workspace),
            None => line
                .as_ref()
                .map(|held| {
                    if !held.repo.is_empty() {
                        PathBuf::from(&held.repo)
                    } else if !held.checkout().is_empty() {
                        PathBuf::from(held.checkout())
                    } else {
                        self.root.clone().unwrap_or_else(|| PathBuf::from("."))
                    }
                })
                .or_else(|| self.root.clone())
                .unwrap_or_else(|| PathBuf::from(".")),
        };
        // A merge resolve row runs where the merge is in progress, on the line
        // it belongs to: it must not be rerouted, cut a worktree, or sync the
        // line's worktree underneath itself. Every other row whose text names
        // other lines is auto-dispatched to those lines' baselines. Dispatch is
        // free in every direction -- baseline to baseline, superproject to
        // submodule and back, workline to baseline -- with one structural
        // restriction: a dispatch never lands on a workline. A row that was
        // already dispatched (a materialized child, a moved row, or the
        // coordinator continuation) does not route again; its provenance stops
        // the bounce. Several named lines fan out; one named line moves the
        // row. Targets in this row's dispatch lineage or already carrying the
        // same work in its chain are skipped, so the same work cannot be sent
        // round a loop. The origin checkout's own paths still win (ADR 195).
        let routed_already = self.queue.get(id).is_some_and(|node| {
            node.dispatch_group.is_some()
                || node.split_from.is_some()
                || node.dispatch_continuation
                || !node.dispatch_lineage.is_empty()
        });
        if workspace.is_none() && self.row_oneshot.is_none() && !routed_already {
            let origin = self.queue.line_of(id);
            let mut roots: Vec<PathBuf> = Vec::new();
            if let Some(root) = &self.root {
                roots.push(root.clone());
            }
            if let Some(held) = &line
                && !held.repo.is_empty()
            {
                let repo = PathBuf::from(&held.repo);
                if !roots
                    .iter()
                    .any(|root| pearl_core::same_repo(&root.to_string_lossy(), &held.repo))
                {
                    roots.push(repo);
                }
            }
            if roots.is_empty() {
                roots.push(base.clone());
            }
            let mut targets: Vec<(NodeId, String)> = Vec::new();
            let mut seen: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
            // Existing baselines are candidates first, whatever repository they
            // belong to. Worklines are never candidates: nobody dispatches to a
            // workline.
            for held in self.queue.lines() {
                if !held.is_baseline() || Some(held.id) == origin {
                    continue;
                }
                let named = roots.iter().any(|root| {
                    pearl_git::worktree::names_repo(
                        root,
                        &held.name,
                        Path::new(&held.repo),
                        &task_text,
                    )
                });
                if named && seen.insert(held.id) {
                    targets.push((held.id, held.name));
                }
            }
            // Discover submodules and repositories the queue has not seen yet.
            // A discovered repository becomes a baseline only when the task
            // names it and no baseline for it exists.
            for root in &roots {
                let repos = pearl_git::worktree::repositories(root);
                for (declared, path) in &repos {
                    if !pearl_git::worktree::names_repo(root, declared, path, &task_text) {
                        continue;
                    }
                    let repo = path.to_string_lossy().to_string();
                    if let Some(held) = self.queue.baseline_for_repo(&repo) {
                        if Some(held.id) != origin && seen.insert(held.id) {
                            targets.push((held.id, held.name));
                        }
                        continue;
                    }
                    // The task names the row's own repository and no baseline
                    // exists for it; keep the row where it is rather than
                    // inventing a second line for the same repository.
                    if line.as_ref().is_some_and(|held| {
                        held.is_baseline() && pearl_core::same_repo(&held.repo, &repo)
                    }) {
                        continue;
                    }
                    let branch = pearl_git::worktree::discover(path)
                        .and_then(|found| found.current_branch())
                        .filter(|branch| !branch.is_empty())
                        .unwrap_or_else(|| String::from("main"));
                    let (line_id, _) = self
                        .queue
                        .ensure_baseline_line(declared, &repo, &branch, true);
                    if Some(line_id) != origin && seen.insert(line_id) {
                        let name = self
                            .queue
                            .line(line_id)
                            .map(|held| held.name)
                            .unwrap_or_else(|| declared.clone());
                        targets.push((line_id, name));
                    }
                }
            }
            // Structural guards: never send the same work round a line it has
            // already stood on, and never dispatch it to a line that already
            // holds this work in the same chain.
            targets.retain(|(line_id, _)| {
                !self.queue.line_in_lineage(id, *line_id)
                    && !self.queue.work_in_chain_on_line(id, &task_text, *line_id)
            });
            let route_root = line
                .as_ref()
                .filter(|held| !held.repo.is_empty())
                .map(|held| PathBuf::from(&held.repo))
                .or_else(|| self.root.clone())
                .unwrap_or_else(|| base.clone());
            let origin_repos = pearl_git::worktree::repositories(&route_root);
            let origin_work = (!targets.is_empty())
                .then(|| pearl_git::worktree::names_origin_work(&origin_repos, &task_text))
                .flatten();
            if let Some(path) = &origin_work {
                let names: Vec<&str> = targets.iter().map(|(_, name)| name.as_str()).collect();
                let _ = self.queue.notice_topic(
                    id,
                    0,
                    format!(
                        "git: task names origin path {path}; the row stays on its line instead of routing to {}",
                        names.join(", ")
                    ),
                );
            }
            if origin_work.is_none() && targets.len() >= 2 {
                let group = NodeId::new();
                let total = targets.len();
                // Start the parent before its children exist: a queued parent
                // holds its split children back (Tree::ready), so placing them
                // first would leave them undispatched. Starting first also
                // keeps the gate open for every child placed below.
                self.queue.start(id)?;
                let mut names: Vec<String> = Vec::with_capacity(total);
                let mut missed: Vec<String> = Vec::new();
                for (line_id, name) in &targets {
                    // A child that could not be placed is named below rather
                    // than counted: the split never claims a line row it did
                    // not put in the queue.
                    match self.queue.place_split_from(
                        group,
                        id,
                        *line_id,
                        task_text.clone(),
                        origin,
                    ) {
                        Ok((child, _)) => {
                            if child == id {
                                missed.push(format!("{name}: a line earlier in the chain"));
                            } else {
                                names.push(name.clone());
                            }
                        }
                        Err(e) => missed.push(format!("{name}: {e}")),
                    }
                }
                // The batch records how many lines it meant to place, counting
                // one whose placement failed: the continuation can then report
                // the gap instead of silently dropping that line.
                self.queue.set_dispatch_expected(group, total as u32);
                let mut said = if names.is_empty() {
                    format!("could not dispatch to {total} line(s)")
                } else {
                    format!("split into {} lines: {}", names.len(), names.join(", "))
                };
                if !missed.is_empty() {
                    said.push_str(&format!("; could not place {}", missed.join(", ")));
                }
                let _ = self.queue.complete(id, said);
                return Ok(RowStep::Ran(id));
            }
            if origin_work.is_none() && targets.len() == 1 {
                let (line_id, name) = targets[0].clone();
                let branch = self
                    .queue
                    .line(line_id)
                    .map(|held| held.branch)
                    .filter(|branch| !branch.is_empty())
                    .unwrap_or_else(|| String::from("main"));
                let moved = match origin {
                    Some(origin) => self.queue.dispatch_to_line(id, line_id, origin).map(|_| ()),
                    None => self.queue.assign_line(id, line_id),
                };
                // The notice reports what happened: a refused move leaves the
                // row on its own line, and the row says so.
                let notice = match &moved {
                    Ok(()) => format!(
                        "git: task targets line {name}; moved row to line:{name} · branch ⍇ {branch}"
                    ),
                    Err(e) => format!(
                        "git: task targets line {name}; the move to line:{name} was refused ({e}); the task runs on its own line"
                    ),
                };
                let _ = self.queue.notice_topic(id, 0, notice);
                // The claim follows the row to its new line. If another
                // worker already holds that line, leave the row queued
                // there and let a later step take it, rather than running
                // two rows on one line at once.
                if self
                    .claims
                    .as_ref()
                    .is_some_and(|claims| claims.line_is_held_by_other(&self.queue, id))
                {
                    return Ok(RowStep::Deferred(id));
                }
                if moved.is_ok() {
                    line = self.queue.line(line_id);
                }
            }
        }
        if workspace.is_none()
            && let Some(held) = &line
            && held.has_linked_worktree()
            && !held.branch.is_empty()
        {
            let repo = if held.repo.is_empty() {
                self.root.clone().unwrap_or_else(|| PathBuf::from("."))
            } else {
                PathBuf::from(&held.repo)
            };
            // A workline whose worktree vanished, or whose directory is no
            // longer the checkout on its branch, is repaired before any tool
            // is pointed at it. A baseline has no linked worktree: it runs in
            // the repository checkout itself and is never "repaired" into one.
            // `create_worktree` refuses a path it cannot prove is the expected
            // checkout, so human files are never overwritten.
            let ready = held.worktree_path().map(Path::new).is_some_and(|path| {
                pearl_git::worktree::line_checkout_ready(&repo, path, &held.branch)
            });
            if !ready {
                let slug = line_slug(&held.name);
                match pearl_git::worktree::create_worktree(&repo, &slug, &held.branch, &held.base) {
                    Ok(path) => {
                        let repo_text = repo.to_string_lossy().to_string();
                        let path_text = path.to_string_lossy().to_string();
                        let base = held.base.clone();
                        let _ = self.queue.bind_line(
                            held.id,
                            &repo_text,
                            &path_text,
                            &held.branch,
                            &base,
                            true,
                        );
                        line = self.queue.line(held.id);
                    }
                    Err(e) => {
                        self.queue.start(id)?;
                        let _ = self.queue.fail(id, format!("line {}: {e}", held.name));
                        return Ok(RowStep::Ran(id));
                    }
                }
            } else if held.planned {
                // The checkout was already standing on the line's branch (for
                // example after a restart between creation and binding). The
                // plan is real now, so live cleanup may reclaim it later.
                let _ = self.queue.mark_line_materialized(held.id);
                line = self.queue.line(held.id);
            }
        }
        // A row on a line the human has moved on from starts by bringing that
        // line's worktree up to the current commit. A conflict the merge cannot
        // settle itself opens a resolve row ahead of this one, on this line, so
        // the resolve runs first and this row runs on top of it. A resolve row
        // is already standing on that conflict and runs without syncing again,
        // or it would keep opening another resolve row ahead of itself.
        let resolving = self.queue.get(id).is_some_and(|n| n.resolve);
        if workspace.is_none()
            && let Some(held) = &line
            && !resolving
            && held.has_linked_worktree()
            && !held.repo.is_empty()
        {
            let worktree = PathBuf::from(held.checkout());
            let main_root = PathBuf::from(&held.repo);
            if worktree.is_dir() && main_root.is_dir() {
                match pearl_git::worktree::sync_from_main(&worktree, &main_root) {
                    Ok(pearl_git::worktree::SyncOutcome::Conflicts(paths)) => {
                        let list = paths.join(", ");
                        if let Some(row) = self.open_ahead_of_sync(
                            id,
                            &worktree,
                            format!("Resolve merge conflicts: {list}"),
                            format!("git: {list} conflicts with the current commit; a resolve row runs first"),
                            format!("git: {list} conflicts with the current commit; a oneshot row opens no resolve row"),
                            format!("git: conflicts in {list} could not be queued for a resolve"),
                        ) {
                            return Ok(RowStep::Deferred(row));
                        }
                    }
                    Ok(pearl_git::worktree::SyncOutcome::NeedsCommit) => {
                        // A merge left resolved but uncommitted needs the
                        // commit tool before this row can run on top of it.
                        if let Some(row) = self.open_ahead_of_sync(
                            id,
                            &worktree,
                            String::from("Commit the resolved merge with the commit tool"),
                            String::from("git: the line's merge is resolved but not committed; a commit row runs first"),
                            String::from("git: the line's merge is resolved but not committed; a oneshot row opens no commit row"),
                            String::from("git: the resolved merge could not be queued for a commit"),
                        ) {
                            return Ok(RowStep::Deferred(row));
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let _ = pearl_git::worktree::abort_merge(&worktree);
                        let _ = self.queue.notice_topic(
                            id,
                            0,
                            format!("git: could not sync this line with the current commit: {e}"),
                        );
                    }
                }
            }
        }
        let row_root = workspace
            .map(PathBuf::from)
            .or_else(|| {
                line.as_ref()
                    .map(|l| PathBuf::from(l.checkout()))
                    .filter(|p| !p.as_os_str().is_empty())
            })
            .or_else(|| self.root.clone());
        // Where the line stood as the row was handed its work: what the branch
        // gains by the row's end is the row's commits, whoever made them.
        self.row_head = row_root.as_deref().and_then(pearl_git::worktree::head_sha);
        if let Some(tools) = self.tools.as_mut() {
            if let Some(root) = row_root.as_deref() {
                tools.for_root(root);
            }
            tools.for_task(id.to_string());
            // A row Pearl opened to commit the previous row's uncommitted
            // paths owns those paths for its commit call; it has touched
            // nothing else yet, and the commit tool commits a task's own
            // paths.
            if let Some(blocker) = self.queue.commit_of(id) {
                tools.adopt_paths(self.queue.uncommitted_of(blocker));
            }
        }
        self.billed = self.queue.get(id).map(|n| n.bills.len()).unwrap_or(0);
        // A runner carries one row's conversation at a time. The fold count
        // and view left by the previous row must not decide whether this
        // row's first fold is news or how its first estimate is scaled.
        self.last_fold = 0;
        self.read_view = 0;
        self.pending_estimate = None;
        let topic = self.queue.line_of(id);
        self.task = Some(id);
        self.topic = topic.map(|h| h.to_string());
        self.store.in_topic(self.topic.clone());
        self.store.in_task(Some(id.to_string()));
        // A oneshot row settles inside itself at its own pace: no soft nudge
        // to conclude and no hard limit unless the human set one. An ordinary
        // aggressive row keeps the soft "start concluding" nudge and the
        // 32-round handover: without the nudge the row spends its last rounds
        // unbidden, and the handover is what turns the ceiling's move into the
        // next row. Cautious keeps the half budgets and the offered move.
        let (round_soft, round_hard) = round_budget(
            self.settings.flow(),
            self.row_oneshot.as_ref().map(|oneshot| oneshot.rounds),
            self.queue.commit_of(id).is_some(),
        );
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
        if let Some(root) = row_root.as_deref() {
            let contract = self.row_contract(root);
            if !contract.is_empty() {
                self.store.append(EntryRole::Note, contract)?;
            }
        }

        let view = self.view_for_request()?;
        let mut seqs: HashMap<String, u64> = view
            .iter()
            .filter_map(|entry| entry.call.as_ref().map(|call| (call.clone(), entry.seq)))
            .collect();
        let mut messages = replay_owned(view);
        let specs = self.all_specs();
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
        let guess = if base_rounds == 0 {
            facts::estimated_plan(&self.queue.settled(5))
        } else {
            None
        };

        let mut rounds = 0;
        let mut taught = false;
        // How many times this row has already nudged the model to name a
        // concrete move after a `next` block left one out. Bounded so a model
        // that keeps answering with prose still hands the row back.
        let mut no_move_nudges = 0usize;
        let mut memory = RepeatMemory {
            root: row_root,
            ..Default::default()
        };
        let mut overflowed = false;
        // Concrete actions this row tried and that failed. Recorded on the
        // node only when the row leaves no tracked work behind; the
        // continuation guard reads them to refuse a move that would run the
        // same dead end again under a different title.
        let mut failed_actions: Vec<String> = Vec::new();
        // Tool calls the sandbox refused in this row, counted so repeated
        // probing past the boundary stops instead of buying round after
        // round and opening new rows for the next attempt. Once the limit
        // trips, the model is told to change course; a further refusal ends
        // the row and no next move may open another one.
        let mut sandbox_refusals = 0usize;
        let mut counted_refusals = 0usize;
        let mut sandbox_fused = false;
        loop {
            rounds += 1;
            self.log_bills(id)?;
            if self.halted(id) {
                self.store
                    .append(EntryRole::User, "[the human cancelled this task: everything above it is work in progress, not an answer]")?;
                return Ok(RowStep::Ran(id));
            }
            for message in self.read_steering(id)? {
                messages.push(message);
            }
            messages = normalize_tool_pairs(messages);
            let began = std::time::Instant::now();
            self.queue.round_began(id, began);
            let _ = self.queue.note(id, "asking the model");
            let asked_model = self.row_model();
            let total_rounds = base_rounds.saturating_add(rounds);
            let closing = total_rounds >= round_hard;
            let point = self.fold_at();
            let (mut request_messages, folded, request_weight) =
                fold_request_weighed(&messages, point, self.row_ttl(), &seqs, &self.meter);
            let folded_count = folded.folded;
            let fold_before = self.last_fold;
            let prev_view = self.read_view;
            self.read_view = request_weight;
            if folded_count > fold_before {
                self.last_fold = folded_count;
                // The stubs moved the middle of the conversation, so this
                // request carries a prefix no cache holds: billed whole by
                // design, and a new baseline for the rounds after it.
                self.cache.entry(id).or_default().after_fold();
                let _ = self.noticed(
                    id,
                    rounds,
                    format!(
                        "history: folded {} older tool outputs to stubs at the {} fold point (request now {})",
                        folded_count,
                        pearl_cost::tokens(point),
                        pearl_cost::tokens(self.read_view),
                    ),
                );
            }
            let bills = self
                .queue
                .get(id)
                .map(|n| n.bills.clone())
                .unwrap_or_default();
            self.pending_estimate = Some(predict_estimate(
                &bills,
                self.read_view,
                prev_view,
                folded_count > fold_before,
                closing,
                static_prefix_tokens(&messages, &specs, &self.meter),
            ));
            shorten_call_ids(&mut request_messages);
            let mut status = facts::status(
                total_rounds,
                round_soft,
                round_hard,
                self.read_view,
                self.fold_at(),
                self.queue.get(id).map(|n| n.cost).unwrap_or_default(),
                self.tools.as_ref().map(|t| t.root()),
                anchor.as_deref(),
                total_rounds == 1 && self.queue.plan(id).is_none(),
                self.last_fold > 0,
            );
            if self.row_oneshot.is_some() {
                status.push_str(
                    " | oneshot: no human is available and no row may be opened; decide for yourself from what you have and finish the task in this row",
                );
            } else if self.row_oneshot.is_none()
                && self.settings.flow() == pearl_settings::Flow::Aggressive
            {
                status.push_str(
                    " | aggressive: do not hand the decision back to the human; decide from what you have and keep going, and end with a ```next block: a `need:` line says `need: yes` while the work must continue or `need: no` when the task is delivered and the moves are optional polish, then the moves; the chain takes that move only when it is marked `need: yes`",
                );
            }
            if self.queue.commit_of(id).is_some() {
                status.push_str(
                    " | this row only commits the paths its title names: do not change files or run tests, do not re-survey the tree; call the commit tool now or name what blocks it",
                );
            }
            request_messages.push(ChatMessage::new(Role::User, status));
            let request = CompletionRequest {
                model: asked_model.clone(),
                effort: self.row_effort(self.queue.commit_of(id).is_some()),
                summary: None,
                dialect: self.settings.dialect(),
                window: self.row_window(),
                messages: request_messages,
                tools: specs.clone(),
            };
            let (mut completion, timing, title) = match self.ask_with_retry(id, &request).await {
                Ok(answer) => answer,
                Err(ProviderError::Refused { status, kind, .. })
                    if !taught
                        && matches!(
                            kind,
                            RefusalKind::ThinkingField | RefusalKind::ThinkingRung
                        ) =>
                {
                    taught = true;
                    let said = match self.row_effort(self.queue.commit_of(id).is_some()) {
                        Some(rung) if kind == RefusalKind::ThinkingRung => {
                            let said = self.settings.refuse(rung);
                            self.row_went_auto();
                            said
                        }
                        Some(_) | None => {
                            let said = self.settings.refuse_the_field();
                            self.row_went_auto();
                            said
                        }
                    };
                    let _ = self
                        .queue
                        .note(id, format!("refused ({status}): {said}, retrying"));
                    continue;
                }
                Err(ProviderError::Refused {
                    status,
                    kind: RefusalKind::ContextOverflow,
                    ..
                }) if !overflowed => {
                    overflowed = true;
                    let shown = self.view_for_request()?;
                    let sent = shown
                        .iter()
                        .fold(0u32, |n, e| n.saturating_add(entry_tokens(e, &self.meter)));
                    let learned = self.ceiling.map_or(sent, |seen| seen.min(sent));
                    self.ceiling = Some(learned);
                    let _ = self.queue.note(
                        id,
                        format!("the window was full ({status}): asking for a page"),
                    );
                    messages = self.messages()?;
                    let dropped = trim_to_fold(&mut messages, self.fold_at(), &self.meter);
                    self.queue.window_full(id, dropped);
                    if dropped > 0 {
                        messages.insert(1, ChatMessage::new(Role::User, facts::left_out(dropped)));
                        // Dropping the oldest exchanges rewrote the head of the
                        // conversation, so the retry carries a prefix no cache
                        // holds: billed whole by design, and the baseline for
                        // the rounds after it -- the same price a fold pays.
                        self.cache.entry(id).or_default().after_fold();
                    }
                    continue;
                }
                Err(e) => {
                    self.keep_facts(id)?;
                    self.queue.fail(id, format!("provider: {e}"))?;
                    return Ok(RowStep::Ran(id));
                }
            };
            let mut plan_only = false;
            let priced = pearl_core::Plan::parse(&completion.content);
            if priced.is_none()
                && total_rounds == 1
                && self.queue.plan(id).is_none()
                && let Some(guess) = guess
            {
                // The first round went by without a price. The human still
                // gets a number to hold the row to, marked as the estimate it
                // is, so the promised line never flickers out.
                self.queue.plan_the_row(id, guess)?;
            }
            if let Some(plan) = priced {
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
                &request.messages,
                completion.usage,
                began.elapsed().as_millis() as u64,
                timing,
                note,
                rounds,
                &asked_model,
                request_images(&request.messages),
                completion
                    .reasoning
                    .as_deref()
                    .map(estimate_text)
                    .unwrap_or(0),
                completion.reasoning.clone().or_else(|| title.clone()),
                round_turns(&completion, root.as_deref()),
            );
            if let Some(fallback) =
                self.oneshot_ceiling_reached(id, base_rounds.saturating_add(rounds))
            {
                let (words, _) = pearl_core::next::split(&completion.content);
                let said = if words.trim().is_empty() {
                    fallback
                } else {
                    words.trim().to_string()
                };
                self.queue.complete(id, said)?;
                return Ok(RowStep::Ran(id));
            }
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the model was answering: the answer above was not kept]",
                )?;
                return Ok(RowStep::Ran(id));
            }
            if plan_only {
                self.keep_thinking(id, &completion, title.as_deref())?;
                self.store
                    .append(EntryRole::Assistant, completion.content.clone())?;
                messages.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                continue;
            }
            let ran_tools = base_rounds.saturating_add(rounds) < round_hard
                && completion.wants_tools()
                && (self.tools.is_some() || wants_ask(&completion));
            if ran_tools {
                messages.push(ChatMessage::assistant_calls(completion.tool_calls.clone()));
                self.store.append_asked(
                    serde_json::to_string(&completion.tool_calls).unwrap_or_default(),
                    format!("[calling {} tool(s)]", completion.tool_calls.len()),
                )?;
                self.keep_thinking(id, &completion, title.as_deref())?;
                // Results are collected by call position so they reach the
                // wire in the same order as the calls that asked for them.
                let mut tool_results: Vec<Option<ChatMessage>> =
                    (0..completion.tool_calls.len()).map(|_| None).collect();
                // What each call answered, whole, for the report: the wire gets
                // the shortened copy, the round's own turn the full one.
                let mut spoken: Vec<Option<String>> =
                    (0..completion.tool_calls.len()).map(|_| None).collect();
                // The loop's own moves (ask, a picture, the surface, a skill)
                // answer here, each in the call position that asked for it.
                for (at, call) in completion.tool_calls.iter().enumerate().filter(|(_, c)| {
                    matches!(
                        c.function.name.as_str(),
                        ASK | REQUEST_IMAGE | SURFACE | SKILL
                    )
                }) {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    let field = |name: &str| {
                        args.get(name)
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string()
                    };
                    let (said, shortened) = match call.function.name.as_str() {
                        ASK => {
                            let question = field("question");
                            let said = if self.runs_without_a_human() {
                                self.self_answered(
                                    id,
                                    rounds,
                                    "ask",
                                    &question,
                                    "this is ",
                                    " with no human to ask: decide for yourself from what you have and keep going",
                                )
                            } else {
                                self.wait_for_human(id, &question, "waiting for you").await
                            };
                            (said, false)
                        }
                        REQUEST_IMAGE => {
                            let reason = args
                                .get("reason")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("the pixels matter to this task")
                                .to_string();
                            let said = if self.runs_without_a_human() {
                                self.self_answered(
                                    id,
                                    rounds,
                                    "request_image",
                                    &reason,
                                    "no picture can be attached to ",
                                    ": proceed with what you have and name the missing picture if it matters",
                                )
                            } else {
                                let question = format!(
                                    "This task needs a picture: {reason}\nAttach it on this row with s, paste the picture path into the draft, and press Enter. You can answer with words instead if you have no picture."
                                );
                                self.wait_for_human(id, &question, "waiting for a picture")
                                    .await
                            };
                            (said, false)
                        }
                        SURFACE => {
                            let part = args.get("part").and_then(Value::as_str).unwrap_or("all");
                            let said = match &self.surface {
                                Some(read) => {
                                    read(part).unwrap_or_else(|why| format!("surface: {why}"))
                                }
                                None => String::from(
                                    "surface: no live surface is attached to this launch",
                                ),
                            };
                            (said, true)
                        }
                        // A skill is the loop's own move too: the ground lists
                        // names only, and the body is read from the tree or
                        // pearl's home here, when the work asks for it by name.
                        _ => {
                            let root = self
                                .tools
                                .as_ref()
                                .map(|t| t.root().to_path_buf())
                                .or_else(|| self.root.clone())
                                .unwrap_or_default();
                            (pearl_skills::answer(&root, &field("name")), true)
                        }
                    };
                    spoken[at] = Some(said.clone());
                    tool_results[at] =
                        Some(self.answer_call(&call.id, said, &mut seqs, shortened)?);
                }
                {
                    if let Some(tools) = &mut self.tools {
                        let tools_began = std::time::Instant::now();
                        tools.for_row(self.queue.clone(), id);
                        let root = tools.root().to_path_buf();
                        let asked: Vec<(usize, Value)> = completion
                            .tool_calls
                            .iter()
                            .enumerate()
                            .filter(|(_, call)| {
                                !call.function.name.is_empty()
                                    && !matches!(
                                        call.function.name.as_str(),
                                        ASK | REQUEST_IMAGE | SURFACE | SKILL | "look"
                                    )
                            })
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
                        for (at, call) in completion
                            .tool_calls
                            .iter()
                            .enumerate()
                            .filter(|(_, c)| c.function.name == "look")
                        {
                            let args: Value = serde_json::from_str(&call.function.arguments)
                                .unwrap_or(Value::Null);
                            let _ = self.queue.note(id, "looking at a picture on this row");
                            let (said, refs, parts) = match look_image(&self.queue, id, &args) {
                                Ok(found) => found,
                                Err(why) => (why, Vec::new(), Vec::new()),
                            };
                            if !refs.is_empty() {
                                let seen = self.images_logged.entry(id).or_default();
                                for image in &refs {
                                    seen.insert((image.label.clone(), image.fingerprint));
                                }
                            }
                            let seq = self.store.append_answered_with_images(
                                call.id.clone(),
                                said.clone(),
                                refs,
                            )?;
                            seqs.insert(call.id.clone(), seq);
                            tool_results[at] = Some(
                                ChatMessage::tool_result(call.id.clone(), said).with_images(parts),
                            );
                        }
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
                        for ((at, args), output) in asked.iter().zip(outputs) {
                            let call = &completion.tool_calls[*at];
                            if let Some(notice) = output.notice.clone() {
                                let _ = self.noticed(id, rounds, notice);
                            }
                            if output.is_error
                                && output
                                    .notice
                                    .as_deref()
                                    .is_some_and(|notice| notice.starts_with("sandbox:"))
                            {
                                sandbox_refusals += 1;
                            }
                            if outcome_of(&call.function.name, &output).is_some() {
                                self.log_round_failure(
                                    id,
                                    rounds,
                                    &call.function.name,
                                    args,
                                    &output,
                                );
                                let fingerprint = act(&call.function.name, args, Some(&root));
                                if !fingerprint.trim().is_empty() {
                                    failed_actions.push(fingerprint);
                                }
                            }
                            let mut notes: Vec<String> = Vec::new();
                            let mut pointer: Option<String> = None;
                            let mut sed_nudge: Option<String> = None;
                            let mut shell_read: Option<(String, usize, usize)> = None;
                            let name = call.function.name.as_str();
                            // The lines a read without a seq covers: the answer
                            // is looked up and remembered by this same window.
                            let window = (name == "read" && args.get("seq").is_none())
                                .then(|| pearl_tools::read_window(args))
                                .flatten()
                                .map(|(paths, offset, limit)| {
                                    (paths, offset, (offset + limit).saturating_sub(1))
                                });
                            // A shell command may touch anything, so it clears
                            // the memory unless it is plainly read-only.
                            match name {
                                "edit" | "write" => {
                                    memory.wrote(args.get("path").and_then(Value::as_str));
                                }
                                "bash" => {
                                    let command = args.get("command").and_then(Value::as_str);
                                    let looks_only = command.is_some_and(shell_reads_only);
                                    if !looks_only {
                                        memory.wrote(None);
                                    }
                                    if looks_only && let Some(command) = command {
                                        sed_nudge = sed_range_nudge(command);
                                        if !output.is_error
                                            && let Some(spec) = shell_read_spec(command)
                                            && let Some(lines) = shell_output_lines(&output.content)
                                        {
                                            let start = spec.start;
                                            let end = start.saturating_add(lines.saturating_sub(1));
                                            let key = memory.key(&spec.path, &spec.walked);
                                            if let Some(seq) = memory.covers(&key, start, end) {
                                                pointer = Some(format!(
                                                    "{} lines {start}-{end} are already in this conversation at seq {seq}; call read {{\"seq\":{seq}}} if you need them again instead of running the same command",
                                                    spec.path
                                                ));
                                            } else {
                                                shell_read = Some((key, start, end));
                                            }
                                        }
                                    }
                                }
                                "read" if args.get("seq").is_none() => {
                                    if let Some((paths, offset, to)) = &window {
                                        let covered: Vec<Option<u64>> = paths
                                            .iter()
                                            .map(|path| {
                                                memory.covers(&memory.key(path, &[]), *offset, *to)
                                            })
                                            .collect();
                                        if let Some(seq) = covered.iter().copied().flatten().next()
                                            && covered.iter().all(Option::is_some)
                                        {
                                            let named = if paths.len() == 1 {
                                                format!("{} lines {offset}-{to}", paths[0])
                                            } else {
                                                format!("these {} files", paths.len())
                                            };
                                            pointer = Some(format!(
                                                "{named} are already in this conversation at seq {seq}; call read {{\"seq\":{seq}}} if you need them again instead of reading the same lines"
                                            ));
                                        }
                                    }
                                }
                                "search" => {
                                    if let Some(seq) = memory.searched(args) {
                                        pointer = Some(format!(
                                            "this exact search was already answered at seq {seq}; call read {{\"seq\":{seq}}} if you need the matches again"
                                        ));
                                    }
                                }
                                _ => {}
                            }
                            if pointer.is_none()
                                && let Some(nudge) = sed_nudge
                            {
                                notes.push(nudge);
                            }
                            let seq = self
                                .store
                                .append_answered(call.id.clone(), output.content.clone())?;
                            seqs.insert(call.id.clone(), seq);
                            spoken[*at] = Some(output.content.clone());
                            if let Some((key, start, end)) = shell_read {
                                memory.remember(key, (start, end, seq));
                            }
                            let mut said = match pointer {
                                Some(why) => format!("[the loop: {why}]"),
                                None => {
                                    match name {
                                        "read" if args.get("seq").is_none() => {
                                            if let Some((paths, offset, to)) = &window {
                                                for path in paths {
                                                    let key = memory.key(path, &[]);
                                                    memory.remember(key, (*offset, *to, seq));
                                                }
                                            }
                                        }
                                        "search" => memory.searched_at(args, seq),
                                        _ => {}
                                    }
                                    truncate_output(&output.content)
                                }
                            };
                            for note in notes {
                                said.push_str(&format!("\n[the loop: {note}]"));
                            }
                            tool_results[*at] =
                                Some(ChatMessage::tool_result(call.id.clone(), said));
                        }
                        self.queue
                            .add_time(id, tools_began.elapsed().as_millis() as u64);
                        self.name_topic_work(id);
                    }
                }
                // Every call needs an answer before the conversation goes on,
                // including one this launch cannot run (for example a
                // workspace tool when no workspace is attached). Answering it
                // here keeps the wire valid and tells the model why.
                for (at, result) in tool_results.iter_mut().enumerate() {
                    if result.is_none() {
                        let call = &completion.tool_calls[at];
                        let said = format!(
                            "tool `{}` was not run: no tool is available for it in this round",
                            call.function.name
                        );
                        let seq = self.store.append_answered(call.id.clone(), said.clone())?;
                        seqs.insert(call.id.clone(), seq);
                        spoken[at] = Some(said.clone());
                        *result = Some(ChatMessage::tool_result(call.id.clone(), said));
                    }
                }
                // The round's bill came when the model answered; what the
                // tools said back joins the turn it asked in, so the report
                // reads the whole round before any log is read back.
                for (at, said) in spoken.into_iter().enumerate() {
                    if let Some(said) = said {
                        self.queue.heard_round(id, at, said);
                    }
                }
                messages.extend(tool_results.into_iter().flatten());
                // A defensive pass: the round has already put its results in
                // call order, and this keeps any earlier weirdness from
                // reaching the provider and poisoning every later round.
                messages = normalize_tool_pairs(messages);
                if self.take_page(id, rounds, &completion.content)? {
                    messages = self.messages()?;
                }
                let refused_this_round = sandbox_refusals > counted_refusals;
                counted_refusals = sandbox_refusals;
                if refused_this_round && sandbox_fused {
                    // The model was already told to change course and hit
                    // the boundary again: the direction is a dead end, so
                    // end the row before another request or another row.
                    let _ = self.noticed(
                        id,
                        rounds,
                        format!(
                            "sandbox refusal repeated after the stop notice ({sandbox_refusals}); the row stopped instead of opening another round or row"
                        ),
                    );
                    let said = format!(
                        "stopped: the sandbox refused {sandbox_refusals} tool call(s) in this row, including one after the harness asked for another approach; the policy is fixed for this launch, so no further round or row was opened. Report what was blocked and what remains."
                    );
                    self.store.append(EntryRole::Assistant, said.clone())?;
                    self.queue.complete(id, said)?;
                    return Ok(RowStep::Ran(id));
                }
                if !sandbox_fused && sandbox_refusals >= SANDBOX_REFUSAL_LIMIT {
                    sandbox_fused = true;
                    let _ = self.noticed(
                        id,
                        rounds,
                        format!(
                            "sandbox refusal limit reached ({sandbox_refusals}); asked the model to abandon this direction or work inside the boundary"
                        ),
                    );
                    let note = format!(
                        "[harness] sandbox stop: {sandbox_refusals} tool call(s) in this row were refused by the sandbox. The boundary is fixed for this launch: do not retry the refused path or look for another way around the sandbox. Either abandon this direction or adjust to an approach that stays inside the allowed ground; if no such approach exists, report what was blocked and finish without a next block."
                    );
                    self.store.append(EntryRole::User, note)?;
                    messages = self.messages()?;
                }
                continue;
            }

            self.keep_thinking(id, &completion, title.as_deref())?;
            self.store
                .append(EntryRole::Assistant, completion.content.clone())?;
            self.keep_facts(id)?;
            if !failed_actions.is_empty() {
                // A commit made through the shell is not in `commits` until
                // `after_row` counts it, so check the branch head here too.
                // A row that moved the branch made progress and keeps no
                // failure record.
                let committed = self
                    .row_head
                    .as_deref()
                    .zip(self.tools.as_ref().map(|tools| tools.root()))
                    .is_some_and(|(before, root)| {
                        pearl_git::worktree::head_sha(root)
                            .is_some_and(|now| now.as_str() != before)
                    });
                if !committed {
                    // The queue keeps these only when the row left no tracked
                    // work (no commits, no changed path outside scratch), so
                    // a failure in a row that made progress never fences a
                    // retry.
                    self.queue.failed_actions_to(id, failed_actions.clone())?;
                }
            }
            let wrote_a_page = facts::carry(&completion.content).is_some();
            if wrote_a_page {
                self.take_page(id, rounds, &completion.content)?;
            }
            let mut said = if wrote_a_page {
                facts::without_page(&completion.content)
            } else {
                completion.content.clone()
            };
            let oneshot = self.row_oneshot.is_some();
            if said.trim().is_empty() && oneshot {
                // A oneshot row has no human to hand an empty answer back to.
                // Complete it with a plain statement so it never stands open.
                said = String::from(
                    "finished without a written answer; the log keeps the rounds above",
                );
            } else if said.trim().is_empty() && base_rounds.saturating_add(rounds) >= round_hard {
                said = String::from(
                    "stopped at the hard round limit without a written answer; the log keeps the rounds above",
                );
            }
            if wrote_a_page && said.trim().is_empty() {
                messages = self.messages()?;
                continue;
            }
            let (words, offer) = pearl_core::next::split(&said);
            if oneshot {
                // A oneshot row has no row it may open and no human to ask,
                // so it keeps working in this same row: its own next move (or
                // a named gap) becomes the next turn's instruction. This is
                // the one place the loop continues without a human, and it
                // stays bounded only by the ceilings the human set.
                let unfinished = !sandbox_fused
                    && offer.needed()
                    && (!offer.left.trim().is_empty() || !offer.moves.is_empty());
                if unfinished {
                    let mut note = String::from(
                        "[harness] keep going: this is a oneshot row with no human to ask; decide for yourself and finish the task.",
                    );
                    if !offer.left.trim().is_empty() {
                        note.push_str(&format!("\nleft: {}", offer.left.trim()));
                    }
                    if let Some(first) = offer.moves.first() {
                        note.push_str(&format!("\nyou named this next move: {}", first.said));
                    }
                    self.store.append(EntryRole::User, note)?;
                    messages = self.messages()?;
                    continue;
                }
                self.queue.complete(id, words.trim().to_string())?;
                return Ok(RowStep::Ran(id));
            }
            // ADR 129/186: a row that hit the hard limit turns its first move
            // into the next row on the same line. An aggressive row keeps
            // moving the same way -- it never hands the decision back -- and
            // takes every concrete next move it names. Cautious always offers
            // unless it hit its hard limit. A dispatch continuation always
            // carries the batch forward (ADR 167/181); a batch member never
            // opens a row of its own, because the coordinator owns the round.
            // There is no chain budget or row-count fuse: duplicate work in
            // the chain is refused structurally, and lineage stops a cycle.
            // A block marked `need: no` says the task is delivered and the
            // moves are optional polish, so even an aggressive row leaves it
            // as an offer instead of opening a row for it (ADR 204).
            let dispatch_continuation = self.queue.get(id).is_some_and(|n| n.dispatch_continuation);
            // A dispatch batch member (a split child or a moved row) is
            // continued by the origin line's coordinator, which waits for the
            // whole batch to settle and counts the round (ADR 167/181).
            let batch_member = !dispatch_continuation
                && self
                    .queue
                    .get(id)
                    .is_some_and(|n| n.dispatch_group.is_some());
            let hit_ceiling = base_rounds.saturating_add(rounds) >= round_hard;
            let aggressive = self.row_oneshot.is_none()
                && self.settings.flow() == pearl_settings::Flow::Aggressive
                && !sandbox_fused;
            let may_continue = !sandbox_fused
                && if dispatch_continuation {
                    true
                } else {
                    !batch_member && (aggressive || hit_ceiling)
                };
            let next_move = may_continue
                .then(|| offer.moves.first().map(|mv| (mv.kind, mv.said.clone())))
                .flatten();
            // An aggressive answer that says work is left but names no next
            // move used to complete and wait for a human to type "continue".
            // Nudge it in place, at most twice, to name one concrete move or
            // finish plainly. It never nudges a batch member or a continuation
            // (their next move is owned by the coordinator) or at the hard
            // ceiling.
            if next_move.is_none()
                && aggressive
                && !dispatch_continuation
                && !batch_member
                && !hit_ceiling
                && offer.needed()
                && !offer.left.trim().is_empty()
                && offer.moves.is_empty()
                && no_move_nudges < 2
            {
                no_move_nudges += 1;
                let _ = self.noticed(
                    id,
                    rounds,
                    format!(
                        "aggressive nudge {}/2: the next block named no move; asked for one concrete move or a plain finish",
                        no_move_nudges
                    ),
                );
                let mut note = String::from(
                    "[harness] keep going: this aggressive row still has work left, but your next block named no move. Name one concrete next move in a `next` block (with `need: yes`), or finish the task and end without one (or with `need: no` when the move is optional).",
                );
                note.push_str(&format!("\nleft: {}", offer.left.trim()));
                self.store.append(EntryRole::User, note)?;
                messages = self.messages()?;
                continue;
            }
            if let Some((kind, the_move)) = next_move {
                // A block whose `need:` line says no has delivered the task
                // and only offers polish; opening a row for it is the
                // improvement treadmill, so the move stays an offer.
                if !offer.needed() {
                    let _ = self.noticed(
                        id,
                        rounds,
                        "next block says need: no; the optional move is left as an offer",
                    );
                } else if self.queue.work_in_chain(id, &the_move) {
                    // A move that repeats work already in this chain would open
                    // a duplicate row (and in a dispatch chain, another round
                    // of the same dispatch). Work identity is structural, so
                    // this stops a loop without a numeric cap: the move stays
                    // an offer instead.
                    let _ = self.noticed(
                        id,
                        rounds,
                        "next move repeats work already in this chain; it is left as an offer",
                    );
                } else if self.queue.repeats_failed_action(id, kind, &the_move) {
                    // The row title can be paraphrased while the concrete
                    // action is the same command or file operation that just
                    // failed. Running it again would open a fresh row only to
                    // hit the same dead end, so leave it as an offer.
                    let _ = self.noticed(
                        id,
                        rounds,
                        "next move repeats an action this chain already failed with no progress; it is left as an offer",
                    );
                } else {
                    let words = words.to_string();
                    self.queue.continue_after(id, the_move)?;
                    said = words;
                }
            }
            self.queue.complete(id, said)?;
            return Ok(RowStep::Ran(id));
        }
    }

    /// Whether this row answers its own questions instead of stopping for a
    /// human. A oneshot row has no human by contract, and aggressive mode is
    /// meant to run like YOLO: it decides from what it has and keeps going.
    fn runs_without_a_human(&self) -> bool {
        self.row_oneshot.is_some() || self.settings.flow() == pearl_settings::Flow::Aggressive
    }

    /// Put the task in front of the human and wait for their answer.
    ///
    /// The row says it is waiting and shows the question; the answer comes back
    /// as the human's next message, so the model reads it where a person would
    /// put it. A task taken away, finished or failed while the question stands
    /// ends the wait -- a question nobody can answer is not a reason to hang.
    async fn wait_for_human(&mut self, id: NodeId, question: &str, note: &str) -> String {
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
        let sweeper = self.spawn_line_sweeper(&stop);
        let result = pearl_runtime::serve(self, stop).await;
        sweeper.abort();
        result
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
fn static_prefix_tokens(
    messages: &[ChatMessage],
    specs: &[pearl_provider::ToolSpec],
    meter: &Meter,
) -> u32 {
    let system = messages
        .first()
        .filter(|m| m.role == Role::System)
        .map(|m| meter.tokens(&m.content))
        .unwrap_or(0);
    let tools = specs.iter().fold(0u32, |sum, spec| {
        let args = serde_json::to_string(&spec.parameters).unwrap_or_default();
        sum.saturating_add(meter.tokens(&spec.name))
            .saturating_add(meter.tokens(&spec.description))
            .saturating_add(meter.tokens(&args))
    });
    system.saturating_add(tools)
}

fn predict_estimate(
    bills: &[pearl_cost::Bill],
    view: u32,
    previous_view: u32,
    cache_reset: bool,
    closing: bool,
    static_prefix: u32,
) -> pearl_cost::Estimate {
    let Some(previous) = bills.last() else {
        return pearl_cost::Estimate {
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
    let recent: Vec<&pearl_cost::Bill> = bills.iter().rev().take(5).collect();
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
    pearl_cost::Estimate {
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

/// What one message weighs on the wire, in the meter's scale: its text, the
/// JSON of the tool calls it carries, and its pictures. Weighing the same count
/// `learn` calibrates against means the fold point, the status line and the
/// provider's bill all speak in one unit.
fn wire_tokens(message: &ChatMessage, meter: &Meter) -> u32 {
    let mut n = meter.tokens(&message.content);
    if !message.tool_calls.is_empty() {
        let calls = serde_json::to_string(&message.tool_calls).unwrap_or_default();
        n = n.saturating_add(meter.tokens(&calls));
    }
    for part in &message.image_parts {
        n = n.saturating_add(pearl_image::estimate_tokens(&part.bytes, None, None));
    }
    n
}

/// The wire weight of a whole request, in the meter's scale.
fn wire_total(messages: &[ChatMessage], meter: &Meter) -> u32 {
    messages
        .iter()
        .fold(0u32, |n, m| n.saturating_add(wire_tokens(m, meter)))
}

/// The wire weight of one logged entry: content, calls and pictures, in the
/// meter's scale. Mirrors `wire_tokens` on the log side of the seam.
fn entry_tokens(entry: &Entry, meter: &Meter) -> u32 {
    let words = entry
        .weighed()
        .fold(0u32, |n, text| n.saturating_add(meter.tokens(text)));
    words.saturating_add(entry.image_tokens())
}

/// What this task already read or searched, keyed to the log entry that
/// answered it, so a repeat answers with that seq instead of the same bytes.
#[derive(Default)]
struct RepeatMemory {
    root: Option<PathBuf>,
    reads: HashMap<String, Vec<(usize, usize, u64)>>,
    searches: HashMap<String, u64>,
}

impl RepeatMemory {
    fn key(&self, path: &str, walked: &[String]) -> String {
        read_path_key(path, self.root.as_deref(), walked)
    }

    /// A write stales every earlier read of that path, and every search.
    /// `None` stands for a shell command that may have touched anything.
    fn wrote(&mut self, path: Option<&str>) {
        match path {
            Some(path) => {
                self.reads.remove(&self.key(path, &[]));
            }
            None => self.reads.clear(),
        }
        self.searches.clear();
    }

    /// Records the log entry that answered the lines `from..=to` of `key`.
    fn remember(&mut self, key: String, (from, to, seq): (usize, usize, u64)) {
        self.reads.entry(key).or_default().push((from, to, seq));
    }

    /// The log entry whose read already covers `from..=to`, if one does.
    fn covers(&self, key: &str, from: usize, to: usize) -> Option<u64> {
        self.reads
            .get(key)?
            .iter()
            .filter(|(first, last, _)| *first <= from && *last >= to)
            .min_by_key(|(first, last, _)| last.saturating_sub(*first))
            .map(|(_, _, seq)| *seq)
    }

    fn searched(&self, args: &Value) -> Option<u64> {
        self.searches.get(&search_key(args)?).copied()
    }

    fn searched_at(&mut self, args: &Value, seq: u64) {
        if let Some(key) = search_key(args) {
            self.searches.insert(key, seq);
        }
    }
}

/// The identity of a search call: the same pattern, path, glob and case
/// setting asks the same question and deserves the same entry back.
fn search_key(args: &Value) -> Option<String> {
    let text = args
        .get("text")
        .or_else(|| args.get("pattern"))
        .and_then(Value::as_str)?;
    let path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let glob = args.get("glob").and_then(Value::as_str).unwrap_or("");
    let ignore = args
        .get("ignore_case")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(format!(
        "{text}\u{001f}{path}\u{001f}{glob}\u{001f}{ignore}"
    ))
}

/// Replace long provider call ids with short deterministic ones for the wire.
///
/// The ordering is the message order, so the same history always maps to the
/// same ids and the cached prefix stays intact round after round. The log and
/// the tool-result index keep the provider's original ids; only the bytes sent
/// upstream shrink. A call and its result always receive the same name.
fn shorten_call_ids(messages: &mut [ChatMessage]) {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for message in messages.iter() {
        for call in &message.tool_calls {
            used.insert(call.id.clone());
        }
        if let Some(id) = &message.tool_call_id {
            used.insert(id.clone());
        }
    }
    let long = |id: &str| id.chars().count() > 8;
    if !messages.iter().any(|message| {
        message.tool_calls.iter().any(|call| long(&call.id))
            || message.tool_call_id.as_deref().is_some_and(long)
    }) {
        return;
    }
    let mut map: HashMap<String, String> = HashMap::new();
    let mut next = 1usize;
    let mut fresh = |id: &str, map: &mut HashMap<String, String>| -> String {
        if let Some(short) = map.get(id) {
            return short.clone();
        }
        let mut candidate = format!("c{next}");
        next += 1;
        while used.contains(&candidate) {
            candidate = format!("c{next}");
            next += 1;
        }
        used.insert(candidate.clone());
        map.insert(id.to_string(), candidate.clone());
        candidate
    };
    for message in messages.iter_mut() {
        for call in &mut message.tool_calls {
            if long(&call.id) {
                call.id = fresh(&call.id, &mut map);
            }
        }
        if let Some(id) = message.tool_call_id.clone()
            && long(&id)
        {
            message.tool_call_id = Some(fresh(&id, &mut map));
        }
    }
}

#[cfg(test)]
fn fold_request(
    messages: &[ChatMessage],
    point: u32,
    keep: usize,
    seqs: &HashMap<String, u64>,
    meter: &Meter,
) -> (Vec<ChatMessage>, pearl_context::Folded) {
    let (out, folded, _) = fold_request_weighed(messages, point, keep, seqs, meter);
    (out, folded)
}

/// Fold the wire copy and carry its final weight back, so the caller does not
/// walk the whole conversation a second time just to learn how big the request
/// it is about to send became.
fn fold_request_weighed(
    messages: &[ChatMessage],
    point: u32,
    keep: usize,
    seqs: &HashMap<String, u64>,
    meter: &Meter,
) -> (Vec<ChatMessage>, pearl_context::Folded, u32) {
    let before = wire_total(messages, meter);
    if before <= point {
        return (messages.to_vec(), pearl_context::Folded::default(), before);
    }
    let mut out = messages.to_vec();
    let rule = Fold::new(keep, RESULT_STEP).metered(*meter);
    let mut folded_at: Vec<usize> = Vec::new();
    let folded = fold_results_at(
        &mut out,
        |m| {
            (m.role == Role::Tool).then(|| {
                let seq = m
                    .tool_call_id
                    .as_ref()
                    .and_then(|call| seqs.get(call).copied());
                (seq, m.content.as_str())
            })
        },
        |m| &mut m.content,
        &rule,
        |at| folded_at.push(at),
    );
    if !folded_at.is_empty() {
        // A folded result's call still rides in the assistant message above
        // it. The id and name keep the pair valid, and the arguments -- often
        // the largest bytes on the wire after a long command -- belong to the
        // output that just became a stub. Blanking them in the same step keeps
        // the seam stable and leaves no torn call/result pair. The fold told
        // us exactly which results it stubbed, so there is no need to compare
        // every result string against its copy to find them again.
        let mut folded_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        for at in folded_at {
            if let Some(id) = &out[at].tool_call_id {
                folded_ids.insert(id.clone());
            }
        }
        for message in &mut out {
            for call in &mut message.tool_calls {
                if folded_ids.contains(&call.id) {
                    call.function.arguments = String::from("{}");
                }
            }
        }
    }
    let weight = if folded.folded > 0 {
        wire_total(&out, meter)
    } else {
        before
    };
    (out, folded, weight)
}

/// Drop the oldest whole exchanges from a refused request until it fits the
/// fold point. The first request and the system statement stay, and an
/// assistant's tool calls leave together with their results so the endpoint
/// never receives a torn pair.
fn trim_to_fold(messages: &mut Vec<ChatMessage>, fold: u32, meter: &Meter) -> usize {
    let weigh = |m: &ChatMessage| wire_tokens(m, meter);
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
        if total <= fold || messages.len() <= 3 {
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

/// The one line a round's thinking is named by on the screen: its first
/// sentence that carries a word, pressed to one line so no note breaks the
/// report's rows, and clipped so one thought cannot fill a page.
fn thought_title(text: &str) -> Option<String> {
    const TITLE_WORD: usize = 100;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let bare = line.trim_matches('*').trim();
    let line = pearl_core::one_line(if bare.is_empty() { line } else { bare });
    if line.is_empty() {
        return None;
    }
    match line.char_indices().nth(TITLE_WORD) {
        Some((at, _)) => Some(format!("{}…", line[..at].trim_end())),
        None => Some(line),
    }
}

/// What a round said and asked for, before its tools answer: the words that
/// came beside the calls and the calls themselves, as the wire wrote them.
/// A round that answered without calling anything has no turns.
fn round_turns(completion: &Completion, root: Option<&Path>) -> Vec<pearl_cost::Turn> {
    if !completion.wants_tools() {
        return Vec::new();
    }
    completion
        .tool_calls
        .iter()
        .enumerate()
        .map(|(at, call)| {
            let args: Value = serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
            pearl_cost::Turn {
                said: if at == 0 {
                    completion.content.clone()
                } else {
                    String::new()
                },
                call: act(&call.function.name, &args, root),
                result: String::new(),
            }
        })
        .collect()
}

fn work(completion: &Completion, root: Option<&Path>) -> String {
    if !completion.wants_tools() {
        return answer_note(&completion.content);
    }
    const NAMED: usize = 2;
    // A file tool names the path it touched, because the path is what says
    // what the round was about: two reads are the same word and different
    // rounds. Everything else is a shell command, and a command's text is long
    // enough to fill the row it rides on -- so those are counted, and their
    // text is left to the `call` block T opens.
    let mut said: Vec<String> = Vec::new();
    let mut named = 0usize;
    let mut ran = 0usize;
    for call in &completion.tool_calls {
        match call.function.name.as_str() {
            "read" | "search" | "write" | "edit" => {
                if named < NAMED {
                    let args: Value =
                        serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                    said.push(act(&call.function.name, &args, root));
                    named += 1;
                }
            }
            _ => ran += 1,
        }
    }
    let rest = completion
        .tool_calls
        .iter()
        .filter(|call| {
            matches!(
                call.function.name.as_str(),
                "read" | "search" | "write" | "edit"
            )
        })
        .count()
        .saturating_sub(named);
    if rest > 0 {
        said.push(format!("+{rest}"));
    }
    if ran > 0 {
        said.push(match ran {
            1 => String::from("Ran 1 shell command"),
            n => format!("Ran {n} shell commands"),
        });
    }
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
    pearl_core::one_line(&line)
}

/// What a round's tool did, when it was not what was asked.
///
/// The shell answers with a number and every other tool with its own words, so
/// a command that came apart reads as `✗ 101` and a refusal as `✗ read-only:
/// this launch does not write files`. Both are the same kind of news as far as
/// a reader of the record is concerned, and both ride on the round's own bill.
/// A round that worked says nothing.
fn outcome_of(tool: &str, output: &pearl_tools::ToolOutput) -> Option<pearl_cost::RoundOutcome> {
    if !output.is_error {
        return None;
    }
    if tool == "bash"
        && let Some(code) = exit_code_of(&output.content)
    {
        return Some(pearl_cost::RoundOutcome::Exit(code));
    }
    Some(pearl_cost::RoundOutcome::Refused(output.content.clone()))
}

/// The number the shell printed as its own answer: `exit 101`, or `exit 127:
/// the loader could not start it`.
fn exit_code_of(content: &str) -> Option<i32> {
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
    let range = match (
        args.get("offset").and_then(Value::as_u64),
        args.get("limit").and_then(Value::as_u64),
    ) {
        (Some(from), Some(count)) => format!(":{from}-{}", from + count.saturating_sub(1)),
        (Some(from), None) => format!(":{from}-"),
        _ => String::new(),
    };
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

/// The filesystem-safe slug a line's worktree uses, derived from its name.
fn line_slug(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        String::from("line")
    } else {
        slug.to_string()
    }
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
        Some(root) => {
            let root = pearl_core::paths::real(root);
            root == Path::new(dir) || std::fs::canonicalize(dir).is_ok_and(|was| was == root)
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
    let roots = [root.to_path_buf(), pearl_core::paths::real(root)];
    let names = [name.to_path_buf(), pearl_core::paths::real(name)];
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
    #[cfg(windows)]
    {
        path.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path)
            .to_string()
    }
    #[cfg(not(windows))]
    {
        path.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string()
    }
}

#[cfg(test)]
mod last_name_tests {
    use super::last_name;

    #[test]
    fn the_last_name_of_a_path_ignores_trailing_separators() {
        assert_eq!(last_name("/work/repo/"), "repo");
        assert_eq!(last_name("/"), "");
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_ends_at_either_separator() {
        assert_eq!(last_name(r"C:\work\repo"), "repo");
        assert_eq!(last_name(r"C:\work\repo\\"), "repo");
        assert_eq!(last_name("C:/work/repo/"), "repo");
    }
}

#[cfg(test)]
mod row_state_tests {
    use super::*;

    struct Quiet;

    impl Provider for Quiet {
        async fn stream(
            &self,
            _request: CompletionRequest,
            _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
        ) -> Result<Completion, ProviderError> {
            Ok(Completion::text("ok", "mock"))
        }
    }

    #[test]
    fn given_a_settled_row_when_it_closes_then_its_per_row_runner_state_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let (id, _) = queue.append("task");
        queue.start(id).unwrap();
        queue.complete(id, "answer").unwrap();
        let mut runner = Runner::new(queue.clone(), Quiet, store, "mock");
        runner.spend_told.insert(id, 2);
        runner.cache.entry(id).or_default().after_fold();
        runner
            .images_logged
            .entry(id)
            .or_default()
            .insert((String::from("shot"), 1));

        runner.close_the_row(id).unwrap();

        assert!(runner.spend_told.is_empty());
        assert!(runner.cache.is_empty());
        assert!(runner.images_logged.is_empty());
        assert!(queue.handover_of(id).is_some());
    }

    #[test]
    fn given_a_worktree_of_the_same_tree_when_a_row_asks_for_its_contract_then_the_words_are_not_said_twice()
     {
        let dir = tempfile::tempdir().unwrap();
        let launch = dir.path().join("repo");
        let worktree = launch.join(".pearl-line-1");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(launch.join("AGENTS.md"), "same words").unwrap();
        std::fs::write(worktree.join("AGENTS.md"), "same words").unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut runner = Runner::new(Queue::new(), Quiet, store, "mock")
            .with_tools(&launch, Policy::WorkspaceWrite);

        let note = runner.row_contract(&worktree);

        assert!(
            note.is_empty(),
            "a worktree of the launch tree paid for the same words twice: {note}"
        );
    }

    #[test]
    fn given_a_nested_checkout_with_its_own_words_when_a_row_asks_for_its_contract_then_only_its_words_are_said()
     {
        let dir = tempfile::tempdir().unwrap();
        let launch = dir.path().join("super");
        let sub = launch.join("pkg");
        std::fs::create_dir_all(sub.join(".git")).unwrap();
        std::fs::write(launch.join("AGENTS.md"), "super words").unwrap();
        std::fs::write(sub.join("AGENTS.md"), "sub words").unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut runner = Runner::new(Queue::new(), Quiet, store, "mock")
            .with_tools(&launch, Policy::WorkspaceWrite);

        let note = runner.row_contract(&sub);

        assert!(
            note.contains("sub words"),
            "the nested checkout's own words never reached the row: {note}"
        );
        assert!(
            !note.contains("super words"),
            "the row carried a tree it does not work in: {note}"
        );
        assert_eq!(
            note.matches("sub words").count(),
            1,
            "the nested checkout's words were said more than once: {note}"
        );
    }

    #[test]
    fn given_a_withdrawn_row_when_the_runner_closes_it_then_its_state_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let (id, _) = queue.append("task");
        queue.start(id).unwrap();
        queue.complete(id, "answer").unwrap();
        queue.withdraw(id).unwrap();
        let mut runner = Runner::new(queue, Quiet, store, "mock");
        runner.spend_told.insert(id, 2);
        runner.cache.entry(id).or_default().after_fold();
        runner.images_logged.entry(id).or_default();

        runner.close_the_row(id).unwrap();

        assert!(runner.spend_told.is_empty());
        assert!(runner.cache.is_empty());
        assert!(runner.images_logged.is_empty());
    }
}

impl<P: Provider + Send + Sync + 'static> Worker for Runner<P> {
    type Error = RunnerError;

    fn ready(&self) -> bool {
        // The dispatcher runs from the idle gate as well as from `step_from`,
        // so a serving fleet wakes as soon as the last submodule row settles.
        self.queue.coordinate_dispatches();
        match &self.claims {
            Some(claims) => {
                // The human can lower or raise the lane count while the
                // work runs; the gate reads the live setting every poll.
                claims.set_limit(self.settings.lanes());
                claims.has_free(&self.queue)
            }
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

#[cfg(test)]
mod wire_weight_tests {
    use super::*;
    use pearl_provider::{Function, ToolSpec};
    use serde_json::json;

    fn call_with_arguments(id: &str, argument_bytes: usize) -> ToolCall {
        ToolCall {
            id: id.to_string(),
            kind: String::from("function"),
            function: Function {
                name: String::from("workspace"),
                arguments: format!("{{\"input\":\"{}\"}}", "x".repeat(argument_bytes)),
            },
        }
    }

    fn meter_at(weight: f64) -> Meter {
        let mut meter = Meter::new();
        meter.observe(2_000, (2_000.0 * weight).round() as u32);
        assert!((meter.weight() - weight).abs() < 1e-9);
        meter
    }

    #[test]
    fn given_long_call_ids_when_the_request_is_shortened_twice_then_the_prefix_is_stable() {
        let call = |id: &str| ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: Function {
                name: "read".into(),
                arguments: "{}".into(),
            },
        };
        let mut messages = vec![
            ChatMessage::assistant_calls(vec![call("call_00_rlRl35Eq3f1UD38cey9k0591")]),
            ChatMessage::tool_result("call_00_rlRl35Eq3f1UD38cey9k0591", "alpha"),
        ];
        shorten_call_ids(&mut messages);
        let first_call = messages[0].tool_calls[0].id.clone();
        assert!(first_call.chars().count() <= 8, "{first_call}");
        assert_eq!(
            messages[1].tool_call_id.as_deref(),
            Some(first_call.as_str())
        );

        messages.extend([
            ChatMessage::assistant_calls(vec![call("call_01_ANMwWELvdksV2NcPRIWS7044")]),
            ChatMessage::tool_result("call_01_ANMwWELvdksV2NcPRIWS7044", "beta"),
        ]);
        shorten_call_ids(&mut messages);
        assert_eq!(messages[0].tool_calls[0].id, first_call);
        assert_eq!(
            messages[1].tool_call_id.as_deref(),
            Some(first_call.as_str())
        );
        assert_eq!(
            messages[2].tool_calls[0].id,
            messages[3].tool_call_id.clone().unwrap()
        );
        assert_ne!(messages[2].tool_calls[0].id, messages[0].tool_calls[0].id);
    }

    #[test]
    fn given_read_spans_when_a_range_is_covered_then_the_original_seq_is_found() {
        let mut memory = RepeatMemory::default();
        let key = memory.key("a.rs", &[]);
        for (start, end, seq) in [(1, 100, 11), (40, 60, 12)] {
            memory.remember(key.clone(), (start, end, seq));
        }
        assert_eq!(memory.covers(&key, 10, 40), Some(11));
        assert_eq!(memory.covers(&key, 45, 55), Some(12));
        assert_eq!(memory.covers(&key, 90, 120), None);
        memory.wrote(Some("a.rs"));
        assert_eq!(memory.covers(&key, 10, 40), None);
    }

    #[test]
    fn given_the_same_search_when_it_is_keyed_then_the_answer_is_the_same_key() {
        let a = search_key(&json!({"text": "fn main", "path": "src", "glob": "*.rs"}));
        let b = search_key(&json!({"text": "fn main", "path": "src", "glob": "*.rs"}));
        let c = search_key(
            &json!({"text": "fn main", "path": "src", "glob": "*.rs", "ignore_case": true}),
        );
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn given_a_pattern_alias_when_a_search_is_keyed_then_it_matches_the_text_key() {
        let alias = search_key(&json!({"pattern": "fn main", "path": "src", "glob": "*.rs"}));
        let text = search_key(&json!({"text": "fn main", "path": "src", "glob": "*.rs"}));
        assert_eq!(alias, text);
    }

    #[test]
    fn given_reasoning_on_a_tool_call_turn_when_pairs_are_normalized_then_it_survives() {
        let message = ChatMessage::assistant_calls(vec![call_with_arguments("call-1", 4)])
            .with_reasoning("the model thought this through");
        let out = normalize_tool_pairs(vec![message, ChatMessage::tool_result("call-1", "done")]);

        assert_eq!(
            out[0].reasoning_content.as_deref(),
            Some("the model thought this through"),
            "normalization dropped reasoning_content and broke DeepSeek replay"
        );
    }

    #[test]
    fn given_tool_calls_when_a_message_is_weighed_then_its_calls_count_too() {
        let meter = Meter::new();
        let calls = vec![call_with_arguments("call-1", 4_000)];
        let message = ChatMessage::assistant_calls(calls.clone());
        let calls_json = serde_json::to_string(&calls).unwrap();

        assert_eq!(wire_tokens(&message, &meter), meter.tokens(&calls_json));
        assert!(wire_tokens(&message, &meter) > 0);
    }

    #[test]
    fn given_a_conversation_pushed_over_only_by_its_calls_when_folded_then_the_old_results_fold() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
            ChatMessage::assistant_calls(vec![call_with_arguments("call-1", 20_000)]),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let content_only: u32 = messages.iter().map(|m| meter.tokens(&m.content)).sum();
        let point = content_only + 1;
        assert!(wire_total(&messages, &meter) > point);

        let (folded_messages, folded) = fold_request(
            &messages,
            point,
            pearl_context::KEEP_RESULTS,
            &HashMap::new(),
            &meter,
        );

        assert_eq!(folded.folded, 8);
        assert_eq!(
            folded_messages
                .iter()
                .filter(|m| m.content.starts_with("[folded:"))
                .count(),
            8
        );
    }

    #[test]
    fn given_a_folded_request_when_weighed_then_the_carried_weight_matches_what_is_sent() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let point = wire_total(&messages, &meter) / 2;
        let (out, folded, weight) = fold_request_weighed(
            &messages,
            point,
            pearl_context::KEEP_RESULTS,
            &HashMap::new(),
            &meter,
        );

        assert!(folded.folded > 0, "the over-point request did not fold");
        assert!(
            weight < wire_total(&messages, &meter),
            "the folded weight did not shrink"
        );
        assert_eq!(
            weight,
            wire_total(&out, &meter),
            "the carried weight was not the sent one"
        );
    }

    #[test]
    fn given_paired_calls_when_their_results_fold_then_the_arguments_go_with_them() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::assistant_calls(vec![call_with_arguments(
                &format!("call-{n}"),
                500,
            )]));
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let content_only: u32 = messages.iter().map(|m| meter.tokens(&m.content)).sum();
        let point = content_only + 1;
        assert!(wire_total(&messages, &meter) > point);

        let (out, folded) = fold_request(
            &messages,
            point,
            pearl_context::KEEP_RESULTS,
            &HashMap::new(),
            &meter,
        );

        assert_eq!(folded.folded, 8);
        let calls: Vec<&ToolCall> = out.iter().flat_map(|m| m.tool_calls.iter()).collect();
        assert_eq!(calls.len(), 12, "every call keeps its place in the pair");
        assert!(
            calls[..8]
                .iter()
                .all(|call| call.function.arguments == "{}")
        );
        assert!(
            calls[8..]
                .iter()
                .all(|call| call.function.arguments != "{}")
        );
        assert!(
            calls
                .iter()
                .all(|call| call.kind == "function" && call.function.name == "workspace")
        );
    }

    #[test]
    fn given_a_larger_ttl_when_the_history_folds_then_fewer_results_are_stubbed() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..40 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let point = wire_total(&messages, &meter) / 4;

        let (_, short) = fold_request(&messages, point, 4, &HashMap::new(), &meter);
        let (_, long) = fold_request(&messages, point, 16, &HashMap::new(), &meter);

        assert_eq!(short.whole, 8, "four kept plus the step remainder");
        assert_eq!(long.whole, 16);
        assert!(
            short.folded > long.folded,
            "a shorter ttl did not fold more: {} vs {}",
            short.folded,
            long.folded
        );
    }

    #[test]
    fn given_a_calibrated_meter_when_results_fold_then_the_carried_weight_uses_it() {
        let plain = Meter::new();
        let meter = meter_at(2.0);
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let plain_carried: u32 = messages
            .iter()
            .rev()
            .filter(|m| m.role == Role::Tool)
            .take(pearl_context::KEEP_RESULTS)
            .map(|m| plain.tokens(&m.content))
            .sum();
        let meter_carried: u32 = messages
            .iter()
            .rev()
            .filter(|m| m.role == Role::Tool)
            .take(pearl_context::KEEP_RESULTS)
            .map(|m| meter.tokens(&m.content))
            .sum();
        let point = wire_total(&messages, &meter) / 2;

        let (_, folded) = fold_request(
            &messages,
            point,
            pearl_context::KEEP_RESULTS,
            &HashMap::new(),
            &meter,
        );

        assert_eq!(folded.folded, 8);
        assert_eq!(folded.whole, 4);
        assert_eq!(folded.carried, meter_carried);
        assert!(folded.carried > plain_carried);
    }

    #[test]
    fn given_a_call_heavy_assistant_when_trimmed_then_the_call_and_its_result_leave_together() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "task"),
            ChatMessage::assistant_calls(vec![call_with_arguments("call-1", 20_000)]),
            ChatMessage::tool_result("call-1", "result"),
        ];

        let dropped = trim_to_fold(&mut messages, 100, &meter);

        assert_eq!(dropped, 1);
        assert_eq!(messages.len(), 2);
        assert!(messages.iter().all(|m| m.tool_calls.is_empty()));
        assert!(messages.iter().all(|m| m.role != Role::Tool));
    }

    #[test]
    fn given_the_same_content_and_calls_when_weighed_as_message_and_entry_then_the_counts_match() {
        let meter = meter_at(1.5);
        let calls = vec![call_with_arguments("call-1", 3_000)];
        let calls_json = serde_json::to_string(&calls).unwrap();
        let message = ChatMessage::assistant_calls(calls.clone());
        let mut entry = Entry::new(7, EntryRole::Assistant, "");
        entry.calls = Some(calls_json);

        assert_eq!(wire_tokens(&message, &meter), entry_tokens(&entry, &meter));
        assert_eq!(
            wire_total(std::slice::from_ref(&message), &meter),
            entry_tokens(&entry, &meter)
        );
    }

    #[test]
    fn given_a_calibrated_meter_when_the_static_prefix_is_weighed_then_the_meter_scales_it() {
        let plain = Meter::new();
        let meter = meter_at(2.0);
        let messages = vec![ChatMessage::new(Role::System, "you are an agent")];
        let specs = vec![ToolSpec::new(
            "read",
            "read a file from the workspace",
            json!({"type": "object", "properties": {"path": {"type": "string"}}}),
        )];

        let raw = static_prefix_tokens(&messages, &specs, &plain);
        let scaled = static_prefix_tokens(&messages, &specs, &meter);

        assert_eq!(scaled, raw * 2);
    }

    #[test]
    fn given_entry_numbers_when_results_fold_then_each_stub_names_its_seq() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let seqs: HashMap<String, u64> = (0..12)
            .map(|n| (format!("call-{n}"), 100 + n as u64))
            .collect();
        let point = wire_total(&messages, &meter) / 2;

        let (out, folded) =
            fold_request(&messages, point, pearl_context::KEEP_RESULTS, &seqs, &meter);

        assert_eq!(folded.folded, 8);
        for n in 0..8usize {
            let stub = &out[2 + n].content;
            assert!(
                stub.starts_with("[folded:"),
                "result {n} did not fold: {stub}"
            );
            assert!(
                stub.contains(&format!("[seq {}]", 100 + n)),
                "result {n} lost its entry number: {stub}"
            );
        }
        assert!(!out[10].content.contains("[seq"));
    }

    #[test]
    fn given_a_retrieved_output_when_it_ages_out_again_then_its_stub_keeps_the_number() {
        let meter = Meter::new();
        let mut messages = vec![
            ChatMessage::new(Role::System, "system"),
            ChatMessage::new(Role::User, "run the work"),
        ];
        for n in 0..12 {
            messages.push(ChatMessage::tool_result(
                format!("call-{n}"),
                format!("result {n}: {}", "y".repeat(1_000)),
            ));
        }
        let seqs: HashMap<String, u64> = (0..12)
            .map(|n| (format!("call-{n}"), 100 + n as u64))
            .collect();
        let point = wire_total(&messages, &meter) / 2;
        messages[2] = ChatMessage::tool_result(
            "call-0",
            format!("retrieved whole output: {}", "z".repeat(1_200)),
        );

        let (out, folded) =
            fold_request(&messages, point, pearl_context::KEEP_RESULTS, &seqs, &meter);

        assert_eq!(folded.folded, 8);
        let stub = &out[2].content;
        assert!(stub.starts_with("[folded:"), "{stub}");
        assert!(stub.contains("[seq 100]"), "{stub}");
    }
}

#[cfg(test)]
mod round_budget_tests {
    use super::*;
    use pearl_settings::Flow;

    /// A commit row is a hand-off, not a task: it gets a few rounds, not a
    /// row's full budget, whatever flow is running.
    #[test]
    fn given_a_commit_row_when_its_budget_is_read_then_it_is_short() {
        assert_eq!(
            round_budget(Flow::Cautious, None, true),
            (COMMIT_SOFT, COMMIT_HARD)
        );
        assert_eq!(
            round_budget(Flow::Aggressive, None, true),
            (COMMIT_SOFT, COMMIT_HARD)
        );
    }

    #[test]
    fn given_an_ordinary_row_when_its_budget_is_read_then_the_flow_decides() {
        assert_eq!(
            round_budget(Flow::Cautious, None, false),
            (ROUND_SOFT / 2, ROUND_HARD / 2)
        );
        assert_eq!(
            round_budget(Flow::Aggressive, None, false),
            (ROUND_SOFT, ROUND_HARD)
        );
    }

    #[test]
    fn given_a_oneshot_row_when_its_budget_is_read_then_its_own_ceiling_decides() {
        assert_eq!(
            round_budget(Flow::Aggressive, Some(Some(7)), true),
            (usize::MAX, 7)
        );
        assert_eq!(
            round_budget(Flow::Cautious, Some(None), false),
            (usize::MAX, usize::MAX)
        );
    }
}

#[cfg(test)]
mod commit_row_effort_tests {
    use super::*;
    use pearl_settings::Effort;

    #[test]
    fn given_a_high_launch_when_a_commit_row_asks_for_effort_then_it_is_low() {
        assert_eq!(commit_row_effort(Some(Effort::High)), Some(Effort::Low));
        assert_eq!(commit_row_effort(Some(Effort::Max)), Some(Effort::Low));
    }

    #[test]
    fn given_a_low_or_off_launch_when_a_commit_row_asks_for_effort_then_it_stands() {
        assert_eq!(commit_row_effort(Some(Effort::Low)), Some(Effort::Low));
        assert_eq!(commit_row_effort(Some(Effort::Off)), Some(Effort::Off));
        assert_eq!(commit_row_effort(None), None);
    }
}
