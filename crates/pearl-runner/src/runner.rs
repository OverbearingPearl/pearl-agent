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

use crate::replay::{collapsed, image_parts, request_images, with_missing};
pub use crate::replay::{replay, replay_owned};
use crate::tools::ToolRegistry;
use pearl_context::{CacheWatch, ContextBudget, Meter};
use pearl_core::{Event, Line, NodeId, NodeState, Queue, Scheduler};
use pearl_gauge::Gauge;
use pearl_log::{Role as EntryRole, Store, StoreError};
use pearl_provider::{
    ChatMessage, Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Role,
};
use pearl_runtime::Worker;
use pearl_sandbox::{Network, Policy};
use pearl_settings::Settings;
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
/// The tool that reads a skill the ground listed by name. The loop answers it
/// itself: the body lives in the tree or in pearl's home, not in the workspace
/// tools.
const SKILL: &str = "skill";
/// How often a serving launch looks for work lines that were emptied while it
/// was running. A line can empty without a row settling (the human withdraws
/// or cancels its last row, or its branch is merged outside the runner), so
/// the launch looks again instead of waiting for the next start.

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

/// How long one model request may wait before it is abandoned as a transport
/// failure. Without a bound a stalled socket holds a row open forever.
const REQUEST_TIMEOUT_SECS: u64 = 300;
/// Waits between transient provider failures: 500ms doubling to 32s, seven
/// retries and 63.5s of patience in all (ADR 233). A lost network outlasts a
/// three second budget; the first retry is still quick enough that a reset
/// socket costs nothing a person notices.
pub const RETRY_DELAYS_MS: [u64; 7] = [500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000];

/// The normal row retries an empty response after this pause, at most twice.
pub(crate) const EMPTY_REPLY_DELAY_MS: u64 = 200;
/// The normal row's current `max_turns` safety cap, not a workflow.
pub(crate) const MAX_NORMAL_TURNS: usize = 1_000;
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

/// How many resolve or commit rows a merge back into the current branch gets
/// before Pearl aborts it and leaves the checkout clean for the human.
const MERGE_ATTEMPTS: u32 = 3;

/// How many characters of the person's own words a prompt quotes: enough to
/// read a language off, short enough to stay a sample rather than a task.
pub(crate) const LANGUAGE_SAMPLE_CHARS: usize = 40;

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
pub(crate) struct StreamTiming {
    ttft_ms: u64,
    gen_ms: u64,
}

/// The loop: a queue, a provider, a log, and optionally a set of tools.
pub struct Runner<P: Provider> {
    pub queue: Queue,
    provider: P,
    pub(crate) store: Store,
    pub(crate) settings: Settings,
    pub(crate) gauge: Gauge,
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
    pub(crate) meter: Meter,
    /// The line whose conversation is being written: the task in flight
    /// belongs to it, and every round it asks for is stamped with it.
    pub(crate) topic: Option<String>,
    /// The task in flight.
    pub(crate) task: Option<NodeId>,
    /// The commit the row in flight's line stood on when the row began. What
    /// the branch gained by the row's end is the row's commits, whether they
    /// were made through a tool or in a shell.
    pub(crate) row_head: Option<String>,
    /// How many of the task's rounds the log has been told about. A round's
    /// bill is final only once its tools have run, so it is written after the
    /// round rather than inside it.
    pub(crate) billed: usize,
    /// Each row's cache watch: the last cached share and whether the fall
    /// was already named. The rule itself lives in `pearl_context`.
    pub(crate) cache: std::collections::HashMap<NodeId, CacheWatch>,
    /// The question the row in flight is waiting on, while it waits.
    asking: Option<String>,
    /// Pictures already put into this row's conversation.
    pub(crate) images_logged:
        std::collections::HashMap<NodeId, std::collections::HashSet<(String, u128)>>,
    /// Serializes worktree releases across the forked runners and the serving
    /// sweeper, so two hands never ask git to remove the same worktree at once.
    pub(crate) releases: Arc<std::sync::Mutex<()>>,
    /// The readings of the oneshot row in flight, when the human asked for one.
    pub(crate) row_oneshot: Option<pearl_core::node::Oneshot>,
    /// The price snapshot loaded for a oneshot spend ceiling, read at most once
    /// per row. `None` means not tried yet; an empty list means no snapshot.
    price_cards: Option<Vec<pearl_price::Card>>,
    /// A real window learned from an endpoint's context-overflow refusal for
    /// the row in flight. It only lowers the table's answer, never raises it.
    pub(crate) learned_window: Option<u32>,
    /// The transcript file for the row in flight, when one is being kept.
    pub(crate) transcript: Option<PathBuf>,
    /// Waits between transient provider failures, in milliseconds. A story
    /// shortens this so a lost socket is proven without a minute's sleep.
    retry_delays_ms: Vec<u64>,
}

/// What one call to `step_task` did.
enum RowStep {
    /// The row was carried and may be settled and measured.
    Ran(NodeId),
    /// The row did not run: a resolve row was opened ahead of it and runs
    /// first. Nothing on the row settled, so it is not measured.
    Deferred(NodeId),
    /// The row has not run: it has stopped to ask the human whether to
    /// dispatch it, and stays queued behind the answer. Nothing settled, so
    /// nothing is measured.
    Asked(NodeId),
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
            billed: 0,
            cache: std::collections::HashMap::new(),
            asking: None,
            images_logged: std::collections::HashMap::new(),
            releases: Arc::new(std::sync::Mutex::new(())),
            row_oneshot: None,
            price_cards: None,
            learned_window: None,
            transcript: None,
            meter: Meter::new(),
            retry_delays_ms: RETRY_DELAYS_MS.to_vec(),
        }
    }

    /// How long the loop waits between transient provider failures. A story
    /// passes its own waits so a lost connection costs milliseconds.
    pub fn with_retry_delays(mut self, delays_ms: impl IntoIterator<Item = u64>) -> Self {
        self.retry_delays_ms = delays_ms.into_iter().collect();
        self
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
            );
        self.tools = Some(tools);
        self
    }

    /// Keep the thinking beside the answer: the whole trail in the log for the
    /// record, its first line on the node for the screen. Neither is sent back
    /// to the endpoint.
    pub(crate) fn keep_thinking(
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

    /// The live surface reader, when a surface is attached.
    pub(crate) fn surface_read(&self) -> Option<&SurfaceRead> {
        self.surface.as_ref()
    }

    /// The person's own words for the work `id` belongs to, as a short sample
    /// a prompt can quote (ADR 242). `None` when no row it came from holds any.
    pub(crate) fn language_anchor(&self, id: NodeId) -> Option<String> {
        self.queue.language_anchor(id, LANGUAGE_SAMPLE_CHARS)
    }

    /// The conversation this task starts from: the rows at or above it on its
    /// line, replayed with settled rows collapsed to their handovers. The
    /// editable transcript begins here; from the first call on, the file is
    /// what the model sees, not a fresh projection of the log.
    pub(crate) fn seed_messages(&self, id: NodeId) -> Result<Vec<ChatMessage>, StoreError> {
        let owners = self.queue.owners();
        let allowed = self.queue.context_tasks(id);
        let mut view =
            self.store
                .read_view_scoped(self.topic.as_deref(), &owners, Some(&allowed))?;
        // A retry starts a fresh attempt: the log keeps every earlier round for
        // the record, but the next request must not replay them.
        let attempts = self.queue.attempts();
        view.retain(|entry| {
            entry.task.as_deref().is_none_or(|task| {
                attempts
                    .get(task)
                    .is_none_or(|attempt| entry.attempt == *attempt)
            })
        });
        let mut view = collapsed(view, &self.queue.handovers());
        // The system prompt is built fresh for each request from the normal-row
        // text, never read back from the log as a conversation turn.
        view.retain(|entry| entry.role != EntryRole::System);
        let mut messages = replay_owned(view);
        for message in &mut messages {
            if message.role == Role::System {
                message.role = Role::User;
            }
        }
        Ok(messages)
    }

    /// The shell output session directory for one row. Two lanes never write
    /// the same output file; the editable transcript is kept per line below.
    pub(crate) fn row_session_dir(&self, id: NodeId) -> PathBuf {
        self.store
            .dir()
            .join(".pearl-sessions")
            .join(id.to_string())
    }

    /// The editable transcript for `id`'s line. Rows on one line run serially,
    /// so this path stays stable across them and the normal system prompt
    /// remains byte-identical for the provider's prefix cache. Concurrent
    /// lines get different paths.
    pub(crate) fn transcript_path(&self, id: NodeId) -> PathBuf {
        let line = self.queue.line_of(id).unwrap_or(id);
        self.store
            .dir()
            .join(".pearl-sessions")
            .join(format!("line-{line}"))
            .join("transcript.json")
    }

    /// The active context budget for the row in flight: the model's resolved
    /// window, lowered by any real ceiling the endpoint named.
    pub(crate) fn row_context_budget(&self) -> ContextBudget {
        let model = self.row_model();
        let mut budget = match self.row_endpoint() {
            Some(endpoint) => ContextBudget::for_window(
                self.settings.context_window_for_endpoint(&model, &endpoint),
            ),
            None => self.settings.context_budget_for(&model),
        };
        if let Some(learned) = self.learned_window {
            budget = ContextBudget::for_window(budget.window.min(learned));
        }
        budget
    }

    /// The endpoint the row in flight names, when it names one of its own.
    ///
    /// A row placed before endpoints travelled beside models carries a model
    /// id alone. When that id names one candidate, that candidate's endpoint
    /// is still the right server; an ambiguous id stays on the status bar.
    pub(crate) fn row_endpoint(&self) -> Option<String> {
        let oneshot = self.row_oneshot.as_ref()?;
        if let Some(endpoint) = &oneshot.endpoint {
            return Some(endpoint.clone());
        }
        let model = oneshot.model.as_deref()?;
        let candidates = self.settings.candidates();
        let mut matches = candidates.iter().filter(|c| c.model == model);
        let first = matches.next()?;
        if matches.next().is_none() {
            Some(first.endpoint.clone())
        } else {
            None
        }
    }

    /// The house that bills the row in flight: the row's own endpoint when it
    /// names one, else the provider's live house.
    pub(crate) fn row_house(&self) -> String {
        match self.row_endpoint() {
            Some(endpoint) => self.settings.house_for_endpoint(&endpoint),
            None => self.provider.house(),
        }
    }

    /// The dialect the row in flight speaks: the house of its own endpoint
    /// when it names one, else the status bar's.
    pub(crate) fn row_dialect(&self) -> pearl_settings::Dialect {
        match self.row_endpoint() {
            Some(endpoint) => {
                let house = self.settings.house_for_endpoint(&endpoint);
                self.settings.dialect_for_house(&house)
            }
            None => self.settings.dialect(),
        }
    }

    /// The model a oneshot row names, else the one the status bar chose.
    pub(crate) fn row_model(&self) -> String {
        self.row_oneshot
            .as_ref()
            .and_then(|o| o.model.clone())
            .unwrap_or_else(|| self.settings.model())
    }

    /// The thinking rung this row sends. A oneshot row carries its own effort
    /// and only its own: `None` there is `auto`, no word on the wire, never
    /// the status bar's rung. A normal row reads the bar, with the lowered
    /// rung a commit hand-off asks for.
    pub(crate) fn row_effort(&self, commit_row: bool) -> Option<pearl_settings::Effort> {
        if let Some(oneshot) = self.row_oneshot.as_ref() {
            return oneshot
                .effort
                .as_deref()
                .and_then(pearl_settings::Effort::parse);
        }
        if commit_row {
            commit_row_effort(self.settings.effort())
        } else {
            self.settings.effort()
        }
    }

    /// After the endpoint refused the thinking word: a plain row leaves the
    /// status bar on auto for the next request, a oneshot row drops to auto
    /// for itself alone and leaves the status bar as the human set it.
    pub(crate) fn row_went_auto(&mut self) {
        match self.row_oneshot.as_mut() {
            Some(o) => o.effort = None,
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
    pub(crate) fn price_cards(&mut self) -> &[pearl_price::Card] {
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
    pub(crate) fn oneshot_ceiling_reached(&mut self, id: NodeId, rounds: usize) -> Option<String> {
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
        let provider_house = self.row_house();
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
    /// Before the first content delta the whole ladder waits a minute out
    /// (ADR 233). After it, one broken wire is re-asked once and no more: the
    /// second request is byte for byte the one that went out, so the only
    /// thing the break costs beyond the wait is a prompt a person pressing `R`
    /// would have paid for anyway. The round the break lost is billed before
    /// that second request goes out, so the log carries the money it spent
    /// (ADR 247). A refusal the endpoint meant is still never re-asked.
    pub(crate) async fn ask_with_retry(
        &mut self,
        id: NodeId,
        request: &CompletionRequest,
    ) -> Result<(Completion, Option<StreamTiming>, Option<String>), ProviderError> {
        let mut attempt = 0usize;
        let mut mid_stream = false;
        loop {
            let mut first_seen = false;
            let started = std::time::Instant::now();
            let result = self
                .ask_stream(request, |at| {
                    first_seen = true;
                    self.queue.round_first_token(id, at);
                })
                .await;
            match result {
                Ok(answer) => return Ok(answer),
                Err(error) if !first_seen => {
                    if attempt >= self.retry_delays_ms.len() || !retryable_provider_error(&error) {
                        return Err(error);
                    }
                    let wait = self.retry_delays_ms[attempt];
                    let short: String = error.to_string().chars().take(120).collect();
                    let said = format!(
                        "the connection was lost ({short}): asking again, retry {}/{} in {}ms",
                        attempt + 1,
                        self.retry_delays_ms.len(),
                        wait
                    );
                    // The live line says what the row is doing now; the notice
                    // keeps it in the report afterwards, so a row that was
                    // bridged by a retry can be told from one that never
                    // stumbled, and a row that ran out of retries says how
                    // many it spent before it failed.
                    let _ = self.queue.note(id, said.clone());
                    let _ = self.queue.notice(id, 0, said);
                    tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                    attempt += 1;
                }
                Err(error) => {
                    // The endpoint had started answering, so its prompt was
                    // paid for whatever came of the rest of it: the round is
                    // on the bill whether or not another request follows.
                    self.bill_lost_round(id, request, started.elapsed().as_millis() as u64);
                    let wait = self.retry_delays_ms.first().copied();
                    match wait {
                        Some(wait) if !mid_stream && retryable_broken_stream(&error) => {
                            mid_stream = true;
                            let short: String = error.to_string().chars().take(120).collect();
                            let said = format!(
                                "the stream broke after the answer had started ({short}): asking again once in {wait}ms; the round it lost is on the bill"
                            );
                            let _ = self.queue.note(id, said.clone());
                            let _ = self.queue.notice(id, 0, said);
                            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                            // The clock the next answer is measured against is
                            // the request that will carry it, not the one the
                            // wire dropped.
                            self.queue.round_began(id, std::time::Instant::now());
                        }
                        _ => return Err(error),
                    }
                }
            }
        }
    }

    /// One streaming request: the first delta marks the round's first-token
    /// time and is handed to `on_first`; the thinking deltas collect into the
    /// round's title, so the screen has a line to show while the round runs
    /// and after it, without a second request for it. The whole completion is
    /// still what comes back, with the timing when any delta arrived.
    pub(crate) async fn ask_stream(
        &self,
        request: &CompletionRequest,
        mut on_first: impl FnMut(std::time::Instant) + Send,
    ) -> Result<(Completion, Option<StreamTiming>, Option<String>), ProviderError> {
        let began = std::time::Instant::now();
        let mut first: Option<std::time::Instant> = None;
        let mut thinking = String::new();
        let endpoint = self.row_endpoint();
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
            let request = request.clone();
            let work = async {
                tokio::time::timeout(
                    std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS),
                    self.provider.stream(request, &mut on_delta),
                )
                .await
            };
            pearl_runtime::with_endpoint(endpoint, work).await
        };
        let completed = match answer {
            Ok(result) => result,
            Err(_) => Err(ProviderError::Transport(format!(
                "request timed out after {REQUEST_TIMEOUT_SECS}s"
            ))),
        };
        let mut completion = completed?;
        normalize_usage(request.dialect, &mut completion.usage);
        let ended = std::time::Instant::now();
        let timing = first.map(|at| StreamTiming {
            ttft_ms: at.saturating_duration_since(began).as_millis() as u64,
            gen_ms: ended.saturating_duration_since(at).as_millis() as u64,
        });
        let trail = (!thinking.is_empty()).then_some(thinking);
        Ok((completion, timing, trail))
    }

    /// Put a request the wire cut in half on the row's bill.
    ///
    /// The endpoint had answered and started streaming, so that round's prompt
    /// was paid for whether or not a word of the answer survived. Until this it
    /// left no line anywhere: the loop only billed a round it held a
    /// `Completion` for, so a break mid-answer read as a round that cost
    /// nothing, and the money was invisible in the log, the window's ledger and
    /// the oneshot ceilings alike.
    ///
    /// The provider's own count arrives in the last chunk, which is the chunk
    /// the break took. The prompt is therefore the loop's own estimate and the
    /// partial answer is not counted at all; the note says so, so the bill is
    /// not read as an invoice beside its neighbours. The meter is deliberately
    /// not taught from this figure: a sample this round made up would move
    /// every later estimate, and the fill and cache readings belong to answers
    /// the endpoint reported.
    pub(crate) fn bill_lost_round(&mut self, id: NodeId, request: &CompletionRequest, ms: u64) {
        let estimate = wire_total(&request.messages, &self.meter);
        let cost =
            pearl_cost::Cost::round_with_images(estimate, 0, request_images(&request.messages), ms);
        let at = stamped_now();
        let house = self.row_house();
        let bill = pearl_cost::Bill::reading(cost, estimate, LOST_ROUND_NOTE)
            .at(at)
            .model(request.model.clone());
        let bill = if house.is_empty() {
            bill
        } else {
            bill.house(house.clone())
        };
        self.queue.charge(id, bill);
        if house.is_empty() {
            self.gauge.charge_at(cost, at);
        } else {
            self.gauge
                .charge_for_model(cost, at, house, request.model.clone());
        }
    }

    /// Teach the meter what the request actually cost, so the next estimate is
    /// in the provider's scale rather than in a character count.
    pub(crate) fn learn(
        &mut self,
        id: NodeId,
        messages: &[ChatMessage],
        usage: pearl_provider::Usage,
        ms: u64,
        timing: Option<StreamTiming>,
        note: String,
        asked_model: &str,
        images: u32,
        reasoning_tokens: u32,
        thought: Option<String>,
        turns: Vec<pearl_cost::Turn>,
    ) {
        let billed = usage.prompt_tokens;
        let cached = usage.cached_tokens.min(billed);
        self.gauge.spent_with_cache(billed, cached);
        let mut cost =
            pearl_cost::Cost::round_with_images(billed, usage.completion_tokens, images, ms);
        if let Some(timing) = timing {
            cost.ttft_ms = Some(timing.ttft_ms);
            cost.gen_ms = Some(timing.gen_ms);
        }
        cost.cached = cached;
        cost.reasoning = reasoning_tokens;
        cost.actual_usd_nano = usage.cost_nano_usd;
        // The bill prints the prompt as fresh plus cached. Fresh is the part
        // the cache did not serve; comparing this round's prompt with the last
        // one instead made a compaction look free and a re-read after a
        // compaction look new.
        let fresh = billed.saturating_sub(cost.cached);
        let at = stamped_now();
        let house = self.row_house();
        let bill = pearl_cost::Bill::reading(cost, fresh, note).at(at);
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
        self.tell_the_cache(id, fresh > 0, billed, cost.cached);
        let estimated = wire_total(messages, &self.meter);
        self.meter.observe(estimated, billed);
    }

    /// A notice stamped with the clock, since the queue keeps the line and the
    /// runner is the one that knows when. Every notice the loop writes goes
    /// through here, so the report never has to guess.
    pub(crate) fn noticed(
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
    /// carries the round's tool answer, but it is packed and read by
    /// the loop; failures are worth keeping straight when asking whether the
    /// model misread its own tool or the harness handed it a broken shell or
    /// a refused write. Nothing here reaches the model or the surface: it is
    /// a record for the human.
    fn round_failure_log(&self) -> PathBuf {
        self.store.dir().join("pearl-round-failures.jsonl")
    }

    pub(crate) fn log_round_failure(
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

    /// Tell the human when a row's cache let go.
    ///
    /// A conversation that grows round by round rides the endpoint's cache:
    /// only the new tail is billed fresh, and the cached part should grow or
    /// stay put. A round whose absolute cached tokens fall while the
    /// conversation only grew means the prefix was rewritten or the
    /// endpoint's cache let it go -- a pause long enough to outlive the
    /// cache, a knob changed mid-row, a cache evicted under load. A larger
    /// fresh tail alone lowers the cached share without losing the prefix,
    /// so the share is not the test. Said once per row, and never on a round
    /// that had no cache to lose.
    pub(crate) fn tell_the_cache(&mut self, id: NodeId, grew: bool, up: u32, cached: u32) {
        let fell = self.cache.entry(id).or_default().observe(grew, up, cached);
        let Some(pct) = fell else {
            return;
        };
        let rounds = self.queue.get(id).map(|n| n.cost.rounds).unwrap_or(0);
        let _ = self.noticed(
            id,
            rounds as usize,
            format!(
                "cache: only {pct}% of {} was served from cache and the cached \
                 prefix shrank -- the prefix was rewritten or the endpoint's cache let it go",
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
        runner.retry_delays_ms = self.retry_delays_ms.clone();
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
            RowStep::Asked(row) => Ok(Some(row)),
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
                        .resolve_on_line(source, "Commit the resolved merge with git")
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
                    true,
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
                    false,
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
        commit_only: bool,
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
                if commit_only {
                    let _ = self.queue.commit_only_to(row);
                }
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
    /// to answer it: a oneshot row decides for itself, and the
    /// notice records the question it answered.
    pub(crate) fn self_answered(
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
            "an autonomous"
        };
        format!("{kind}: {lead}{mode} row{rest}")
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
        // A row whose words PEARL itself wrote -- a commit of another row's
        // paths, a sync-resolve of a merge -- carries the names of the files
        // and lines it has to touch, not a request to move the work: routing it
        // by that text sent a commit row for the winnow submodule to the winnow
        // line. Those rows stay where they were opened.
        let routed_already = self.queue.get(id).is_some_and(|node| {
            node.dispatch_group.is_some()
                || node.split_from.is_some()
                || node.dispatch_continuation
                || !node.dispatch_lineage.is_empty()
                || node.commit_of.is_some()
                || node.commit_only
                || node.resolve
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
            // The repository the row already stands in. Naming it is naming
            // the line the row is on, not another line: a workline row that
            // names its own repository must stay on that workline rather than
            // be sent back to its baseline.
            let origin_repo = line
                .as_ref()
                .map(|held| held.repo.clone())
                .filter(|repo| !repo.is_empty());
            let mut targets: Vec<(NodeId, String)> = Vec::new();
            let mut seen: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
            // Existing baselines are candidates first, whatever repository they
            // belong to. Worklines are never candidates: nobody dispatches to a
            // workline. A baseline of the origin line's own repository is not a
            // candidate either: that baseline is the line the workline belongs
            // to, so a mention of the repository is the row's own line.
            for held in self.queue.lines() {
                if !held.is_baseline() || Some(held.id) == origin {
                    continue;
                }
                if origin_repo
                    .as_deref()
                    .is_some_and(|repo| pearl_core::same_repo(&held.repo, repo))
                {
                    continue;
                }
                let named = roots.iter().any(|root| {
                    pearl_git::submodule::names_repo(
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
                let repos = pearl_git::submodule::repositories(root);
                for (declared, path) in &repos {
                    if !pearl_git::submodule::names_repo(root, declared, path, &task_text) {
                        continue;
                    }
                    let repo = path.to_string_lossy().to_string();
                    let own_repo = line
                        .as_ref()
                        .is_some_and(|held| pearl_core::same_repo(&held.repo, &repo));
                    if let Some(held) = self.queue.baseline_for_repo(&repo) {
                        if !own_repo && Some(held.id) != origin && seen.insert(held.id) {
                            targets.push((held.id, held.name));
                        }
                        continue;
                    }
                    // The task names the row's own repository and no baseline
                    // exists for it; keep the row where it is rather than
                    // inventing a second line for the same repository.
                    if own_repo {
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
            let origin_repos = pearl_git::submodule::repositories(&route_root);
            let origin_work = (!targets.is_empty())
                .then(|| pearl_git::submodule::names_origin_work(&origin_repos, &task_text))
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
            // A dispatch the row's own words ask for is a move of the human's
            // work off the line they typed it on, so a human at the surface is
            // asked first and the row waits on the answer. Only the two
            // answers move anything: `y` dispatches, anything else leaves the
            // row on its own line and never asks again. A launch with no
            // surface has nobody to answer, so it keeps auto-dispatching.
            if origin_work.is_none() && !targets.is_empty() {
                let declined = self
                    .queue
                    .get(id)
                    .is_some_and(|node| node.dispatch_declined);
                let at_surface = self.surface.is_some();
                // The question is asked once per row: a refusal is remembered,
                // and so is the answer the row was already given before a
                // restart put it back on the queue.
                let mut answered = self.queue.take_dispatch_reply(id);
                let yes = match (declined, &answered, at_surface) {
                    (true, _, _) => false,
                    (_, Some(reply), _) => answers_yes(reply),
                    (false, None, true) => {
                        // The row is held here for as long as the question
                        // stands, the way a row that asked through the tool
                        // waits: the lane and the line stay busy, so no later
                        // row on this line runs while the human reads it.
                        let names: Vec<&str> =
                            targets.iter().map(|(_, name)| name.as_str()).collect();
                        let question = dispatch_question(&names, targets.len());
                        let reply = match self.wait_for_dispatch(id, &question).await {
                            Some(reply) => reply,
                            None => return Ok(RowStep::Asked(id)),
                        };
                        let yes = answers_yes(&reply);
                        answered = Some(reply);
                        yes
                    }
                    (false, None, false) => true,
                };
                if !yes {
                    let names: Vec<&str> = targets.iter().map(|(_, name)| name.as_str()).collect();
                    if !declined {
                        self.queue.decline_dispatch(id);
                    }
                    let notice = match &answered {
                        Some(_) => format!(
                            "git: the human kept this row on its line instead of dispatching to {}",
                            names.join(", ")
                        ),
                        None => format!(
                            "git: stayed on its own line instead of dispatching to {}",
                            names.join(", ")
                        ),
                    };
                    let _ = self.queue.notice_topic(id, 0, notice);
                    targets.clear();
                }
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
                let before = self.queue.line_of(id);
                let moved = match origin {
                    Some(origin) => self.queue.dispatch_to_line(id, line_id, origin).map(|_| ()),
                    None => self.queue.assign_line(id, line_id),
                };
                // A dispatch already standing on the target, or past it in
                // its lineage, is a structural no-op: the row did not move.
                // The notice and the checkout to run in follow the row, not
                // the request.
                let landed = moved.is_ok() && self.queue.line_of(id) == Some(line_id);
                let notice = match &moved {
                    Ok(()) if landed => format!(
                        "git: task targets line {name}; moved row to line:{name} · branch ⍇ {branch}"
                    ),
                    Ok(()) if before == Some(line_id) => {
                        format!("git: task targets line {name}; the row is already on line:{name}")
                    }
                    Ok(()) => format!(
                        "git: task targets line {name}; the row stays on its own line: line:{name} is already in its dispatch chain"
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
                if landed {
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
                            String::from("Commit the resolved merge with git"),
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
        // A superproject worktree starts with empty submodule directories when
        // git creates it, and an older line may predate this materialization.
        // Give the row a complete family tree before any tool is pointed at it.
        // This is local worktree bookkeeping, not a clone, and is a no-op once
        // the submodules are already there.
        if workspace.is_none()
            && let Some(held) = &line
            && held.has_linked_worktree()
            && !held.repo.is_empty()
        {
            let worktree = PathBuf::from(held.checkout());
            let repo = PathBuf::from(&held.repo);
            if worktree.is_dir()
                && repo.is_dir()
                && let Err(e) = pearl_git::submodule::materialize_worktree(&repo, &worktree)
            {
                let _ = self.queue.notice_topic(
                    id,
                    0,
                    format!(
                        "git: could not materialize submodules in {}: {e}",
                        worktree.display()
                    ),
                );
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
        self.learned_window = None;
        self.transcript = None;
        let topic = self.queue.line_of(id);
        self.task = Some(id);
        self.topic = topic.map(|h| h.to_string());
        self.store.in_topic(self.topic.clone());
        self.store.in_task(Some(id.to_string()));
        let (title, steering, attempt, logged): (String, Vec<String>, u32, bool) = self
            .queue
            .get(id)
            .map(|n| {
                (
                    n.title.clone(),
                    n.steering.iter().map(|s| s.text.clone()).collect(),
                    n.attempt,
                    n.task_logged,
                )
            })
            .unwrap_or_default();

        self.queue.start(id)?;
        self.store.in_attempt(attempt);
        for s in steering {
            self.store.append(EntryRole::User, s)?;
        }
        self.queue.drain_steering(id)?;
        // The task is written once per attempt. A row that goes on with the
        // attempt it already has -- a pause resumed, a restart, a row a lost
        // network interrupted -- must not put its words at the front of the
        // conversation a second time (ADR 216, ADR 237).
        if !logged {
            // A dispatch that fanned one draft onto several lines copies the
            // whole draft into every child: the child reads the same words its
            // siblings read. Tell it which line it is the row for before its
            // own words, so the parts about other lines are read as theirs
            // instead of as work this tree cannot write. A same-line split
            // already holds only its own task and needs no note (ADR 238).
            if let Some(node) = self.queue.get(id)
                && node.split_from.is_some()
                && node.dispatch_group.is_some()
                && let Some(line) = self.queue.line_of(id).and_then(|lid| self.queue.line(lid))
            {
                let note = crate::prompts::split_child_note(&line.name);
                self.store.append(EntryRole::Note, note)?;
            }
            // A row PEARL opened reads PEARL's English wording for its task,
            // and starts a conversation of its own, so nothing in it says what
            // language the person writes in. Quote their nearest own words
            // (ADR 242). A row whose title already holds those words -- the
            // human's own row, a split child that carries the draft -- needs
            // no note.
            if self.row_oneshot.is_none()
                && let Some(sample) = self.language_anchor(id)
                && crate::prompts::usable_language_sample(&sample)
                && !pearl_core::one_line(&title).contains(&sample)
            {
                let note = crate::prompts::language_note(&sample);
                self.store.append(EntryRole::Note, note)?;
            }
            self.store.append(EntryRole::User, title.clone())?;
            self.queue.mark_task_logged(id)?;
        }
        // The one thing that crosses a restart: what failed, once. A row that
        // goes on with its own conversation gets no note at all -- its next
        // request is the one that failed (ADR 237).
        if let Some(failure) = self.queue.take_retry_note(id) {
            self.store
                .append(EntryRole::Note, crate::prompts::retry_note(&failure))?;
        }
        let session = self.row_session_dir(id);
        if let Some(root) = row_root.as_deref() {
            let _ = pearl_git::worktree::exclude_local(root, ".pearl-sessions/");
        }
        let oneshot = self.row_oneshot.is_some();
        if let Some(tools) = self.tools.as_mut() {
            tools.set_session(session);
            tools.set_oneshot(oneshot);
            tools.set_turn(0);
            tools.for_row(self.queue.clone(), id);
        }
        if self.row_oneshot.is_some() {
            self.run_oneshot_row(id, &title, row_root.as_deref())
                .await?;
        } else {
            self.run_normal_row(id, &title, row_root.as_deref()).await?;
        }
        Ok(RowStep::Ran(id))
    }

    /// A row that only commits work already in the tree: the Pearl-opened
    /// commit row for another row's uncommitted paths (`commit_of`), or the
    /// resolve row that commits a staged merge (`commit_only`). They share the
    /// short hand, the lowered effort and the commit-only prompt.
    pub(crate) fn is_commit_handoff(&self, id: NodeId) -> bool {
        self.queue
            .get(id)
            .is_some_and(|n| n.commit_of.is_some() || n.commit_only)
    }

    /// Whether this row answers its own questions instead of stopping for a
    /// human. A oneshot row has no human by contract; every other row may ask.
    pub(crate) fn runs_without_a_human(&self) -> bool {
        self.row_oneshot.is_some()
    }

    /// Put the task in front of the human and wait for their answer.
    ///
    /// The row says it is waiting and shows the question; the answer comes back
    /// as the human's next message, so the model reads it where a person would
    /// put it. A task taken away, finished or failed while the question stands
    /// ends the wait -- a question nobody can answer is not a reason to hang.
    pub(crate) async fn wait_for_human(
        &mut self,
        id: NodeId,
        question: &str,
        note: &str,
    ) -> String {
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

    /// Ask the human whether to dispatch this row, and wait on the row until
    /// they answer.
    ///
    /// A dispatch happens inside the runner, where there is no card to show, so
    /// the question stands on the row through the queue's own question state --
    /// the same state the `ask` tool's question stands in -- and the runner
    /// stays on this row until the answer arrives. Staying is the whole point:
    /// the row is what the lane and its line are holding, so the line cannot
    /// run another row past an unanswered question about where this belongs.
    ///
    /// `Some(reply)` is the human's words; `None` means the row was taken away
    /// before anyone answered, or the question could not be put to them at all.
    /// Either way the row stays on its own line and is not asked again: a
    /// question a human walked away from is not one to keep asking.
    async fn wait_for_dispatch(&mut self, id: NodeId, question: &str) -> Option<String> {
        if self.queue.ask_dispatch(id, question).is_err() {
            return None;
        }
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            if let Some(reply) = self.queue.take_dispatch_reply(id) {
                return Some(reply);
            }
            if self.halted(id) {
                self.queue.decline_dispatch(id);
                return None;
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
    pub(crate) fn read_steering(&mut self, id: NodeId) -> Result<Vec<ChatMessage>, RunnerError> {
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
    pub(crate) fn halted(&self, id: NodeId) -> bool {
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
/// another when every one of them says `answer`. A round with no words still
/// says only `answer`.
/// The pane knows the width and fits the note to it, so the loop does not cut
/// the sentence short.
fn answer_note(content: &str) -> String {
    match content.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(first) => format!("answer {}", pearl_core::one_line(first)),
        None => String::from("answer"),
    }
}

/// What the bill of a request the wire cut in half says it is. The endpoint
/// never reported its own count, so the prompt line is the loop's estimate and
/// the partial answer is missing from the down line: the note is what keeps
/// that bill from being read as an invoice.
pub(crate) const LOST_ROUND_NOTE: &str =
    "answer cut mid-stream: prompt counted at the loop's estimate, partial answer not counted";

/// Whether a failure the endpoint had already started answering by is worth one
/// more request. The prompt is paid for either way, so the choice is between
/// re-asking the same request at once and failing the row -- and `R` on a
/// failed row re-asks the same request anyway (ADR 237), at the price of a
/// person noticing it first. A broken wire is the one case that is worth it; a
/// decode failure or a refusal is the endpoint's answer and would only come
/// back the same.
pub(crate) fn retryable_broken_stream(error: &ProviderError) -> bool {
    match error {
        ProviderError::Transport(_) => true,
        ProviderError::EmptyResponse | ProviderError::Refused { .. } | ProviderError::Decode(_) => {
            false
        }
    }
}

/// Whether a provider failure is worth another request. A refusal the
/// endpoint meant (bad request, auth, context overflow, thinking dialect) is
/// not; a lost connection, timeout, rate limit or server fault is.
pub(crate) fn retryable_provider_error(error: &ProviderError) -> bool {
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
/// `learn` calibrates against means the compression threshold, the status line
/// and the provider's bill all speak in one unit.
pub(crate) fn wire_tokens(message: &ChatMessage, meter: &Meter) -> u32 {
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
pub(crate) fn wire_total(messages: &[ChatMessage], meter: &Meter) -> u32 {
    messages
        .iter()
        .fold(0u32, |n, m| n.saturating_add(wire_tokens(m, meter)))
}

pub(crate) fn thought_title(text: &str) -> Option<String> {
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
pub(crate) fn round_turns(completion: &Completion, root: Option<&Path>) -> Vec<pearl_cost::Turn> {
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

pub(crate) fn work(completion: &Completion, root: Option<&Path>) -> String {
    if !completion.wants_tools() {
        return answer_note(&completion.content);
    }
    const NAMED: usize = 2;
    // Up to two calls are named on the row. A file tool names the path it
    // touched, because the path is what says what the round was about: two
    // reads are the same word and different rounds. A shell command keeps its
    // whole text too: the report knows the pane width and wraps the note to
    // it, so the row is as long as the window allows without covering the
    // bill on its right. Past the two calls, the tail is counted (`+2`).
    let mut said: Vec<String> = Vec::new();
    for call in completion.tool_calls.iter().take(NAMED) {
        let args: Value = serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
        let named = act(&call.function.name, &args, root);
        said.push(named);
    }
    let rest = completion.tool_calls.len().saturating_sub(said.len());
    if rest > 0 {
        said.push(format!("+{rest}"));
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

/// Put provider usage onto Pearl's cost contract: `prompt_tokens` is the
/// whole prompt, including the cache-served part.
///
/// The pinned `pearl-anthropic-messages` wire maps Anthropic's `input_tokens`
/// to `prompt_tokens` and `cache_read_input_tokens` to `cached_tokens`.
/// Anthropic's `input_tokens` excludes cache reads and cache writes, so without
/// this normalization the cache share could exceed 100% and the fresh split
/// could underflow. Cache-write tokens are not exposed by the pinned provider
/// revision and cannot be recovered here; when its wire adds them to the
/// prompt total, this adjustment should be removed.
pub(crate) fn normalize_usage(dialect: pearl_provider::Dialect, usage: &mut pearl_provider::Usage) {
    if dialect == pearl_provider::Dialect::Anthropic {
        usage.prompt_tokens = usage.prompt_tokens.saturating_add(usage.cached_tokens);
    }
    usage.cached_tokens = usage.cached_tokens.min(usage.prompt_tokens);
}

/// What a round's tool did, when it was not what was asked.
///
/// The shell answers with a number and every other tool with its own words, so
/// a command that came apart reads as `✗ 101` and a refusal as `✗ read-only:
/// this launch does not write files`. Both are the same kind of news as far as
/// a reader of the record is concerned, and both ride on the round's own bill.
/// A round that worked says nothing.
pub(crate) fn outcome_of(
    tool: &str,
    output: &pearl_tools::ToolOutput,
) -> Option<pearl_cost::RoundOutcome> {
    if !output.is_error {
        return None;
    }
    if tool == "bash" {
        if let Some(code) = exit_code_of(&output.content) {
            return Some(pearl_cost::RoundOutcome::Exit(code));
        }
        // A timeout carries no exit code, but the tail already says why. Do
        // not copy the whole captured output into a Refused reason.
        if let Some(tail) = output
            .content
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| line.starts_with("[killed after "))
        {
            let why = tail.trim_start_matches('[').trim_end_matches(']');
            return Some(pearl_cost::RoundOutcome::Refused(why.to_string()));
        }
    }
    Some(pearl_cost::RoundOutcome::Refused(output.content.clone()))
}

/// The number the shell printed as its own answer.
///
/// Normal FreeHand-shaped bash output appends `[exit 101, 1.2s]` after the
/// body, while older records wrote `exit 101` at the head (sometimes after an
/// `[op ...]` prefix). Scan for a line naming the code, newest first, so a
/// command that echoed the word `exit` in its own output cannot beat the
/// harness tail.
pub(crate) fn exit_code_of(content: &str) -> Option<i32> {
    for raw in content.lines().rev() {
        let line = raw.trim();
        let rest = if let Some(rest) = line.strip_prefix("[exit ") {
            Some(rest)
        } else if let Some(rest) = line.strip_prefix("exit ") {
            Some(rest)
        } else if let Some(rest) = line.strip_prefix("[op ") {
            rest.split_once("] ")
                .and_then(|(_, rest)| rest.strip_prefix("exit "))
        } else {
            None
        };
        if let Some(rest) = rest {
            let digits: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            if let Ok(code) = digits.parse::<i32>() {
                return Some(code);
            }
        }
    }
    None
}

/// One call as the row has room for it: its first line, cut at `limit`
/// characters with a `…` where the rest went.
pub(crate) fn clip_said(said: &str, limit: usize) -> String {
    let line = said.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}

pub(crate) fn act(tool: &str, args: &Value, root: Option<&Path>) -> String {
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
pub(crate) fn line_slug(name: &str) -> String {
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
/// The question a row stops on before its work is moved to other lines. It
/// names every line the row would go to, so the human answers about the lines
/// they would actually get rather than about `yes`.
fn dispatch_question(names: &[&str], count: usize) -> String {
    let which = names
        .iter()
        .map(|name| format!("line:{name}"))
        .collect::<Vec<_>>()
        .join(", ");
    if count >= 2 {
        format!(
            "dispatch this row to {count} lines: {which}?\ny keeps it and splits the row onto them, n runs it on its own line"
        )
    } else {
        format!(
            "dispatch this row to {which}?\ny keeps it and moves the row there, n runs it on its own line"
        )
    }
}

/// Whether an answer to a dispatch question is a yes. The question promises
/// `y` and `n`, and a human who types the Chinese `是`/`好`/`对` or `no` means
/// the same thing, so the words for both are read the same way.
fn answers_yes(reply: &str) -> bool {
    let said = reply.trim().to_ascii_lowercase();
    matches!(
        said.as_str(),
        "y" | "yes" | "是" | "好" | "好的" | "对" | "可以"
    )
}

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

impl<P: Provider + Send + Sync + 'static> Worker for Runner<P> {
    type Error = RunnerError;

    fn ready(&self) -> bool {
        // The dispatcher runs from the idle gate as well as from `step_from`,
        // so a serving fleet wakes as soon as the last submodule row settles.
        self.queue.coordinate_dispatches();
        match &self.claims {
            Some(claims) => {
                // The human can lower or raise the lane count while the work
                // runs; the gate reads the live setting every poll.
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

#[cfg(test)]
mod round_outcome_tests {
    use super::{exit_code_of, outcome_of};
    use pearl_cost::RoundOutcome;

    #[test]
    fn a_normal_bash_tail_names_the_exit_code() {
        assert_eq!(exit_code_of("output\n[exit 101, 1.2s]"), Some(101));
        assert_eq!(exit_code_of("[exit 0, 0.0s]"), Some(0));
        assert_eq!(exit_code_of("print exit 7\nmore\n[exit 0, 0.1s]"), Some(0));
        assert_eq!(exit_code_of("[killed after 30s timeout]"), None);
    }

    #[test]
    fn an_old_op_prefix_still_names_the_exit_code() {
        assert_eq!(exit_code_of("[op 01] exit 127: no such file"), Some(127));
        assert_eq!(exit_code_of("exit 2\nbody"), Some(2));
    }

    #[test]
    fn a_failed_bash_is_an_exit_not_a_refused_dump() {
        let out = pearl_tools::ToolOutput::err("body\n[exit 101, 0.2s]");
        assert_eq!(outcome_of("bash", &out), Some(RoundOutcome::Exit(101)));
        let timed = pearl_tools::ToolOutput::err("body\n[killed after 30s timeout]");
        assert_eq!(
            outcome_of("bash", &timed),
            Some(RoundOutcome::Refused(String::from(
                "killed after 30s timeout"
            )))
        );
    }
}

#[cfg(test)]
mod usage_normalization_tests {
    use super::normalize_usage;
    use pearl_provider::{Dialect, Usage};

    #[test]
    fn anthropic_cache_reads_are_added_to_the_prompt_total() {
        let mut usage = Usage {
            prompt_tokens: 100,
            cached_tokens: 250,
            ..Usage::default()
        };
        normalize_usage(Dialect::Anthropic, &mut usage);
        assert_eq!(usage.prompt_tokens, 350);
        assert_eq!(usage.cached_tokens, 250);
    }

    #[test]
    fn cached_tokens_can_never_exceed_the_prompt() {
        let mut usage = Usage {
            prompt_tokens: 300,
            cached_tokens: 400,
            ..Usage::default()
        };
        normalize_usage(Dialect::OpenAi, &mut usage);
        assert_eq!(usage.prompt_tokens, 300);
        assert_eq!(usage.cached_tokens, 300);
    }
}
