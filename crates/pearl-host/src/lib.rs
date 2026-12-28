//! pearl-host — the embedding face of PEARL for scenario hosts.
//!
//! A host owns its triggers, integrations, approvals and side effects. It
//! calls this crate for one PEARL run and reads the structured outcome; no
//! terminal is opened and nothing here depends on the TUI.

use pearl_core::{Event, NodeId, NodeState, Position, Queue, QueueError, Request};
use pearl_log::{Entry, Role, StateLog, Store, StoreError};
use pearl_provider::Provider;
pub use pearl_runner::{Network, Policy};
use pearl_runner::{Runner, RunnerError};
use pearl_settings::Settings;
use std::path::{Path, PathBuf};

pub use pearl_runner::ground::words as ground_words;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("log: {0}")]
    Log(#[from] StoreError),
    #[error("queue: {0}")]
    Queue(#[from] QueueError),
    #[error("runner: {0}")]
    Runner(#[from] RunnerError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("the task vanished from the queue: {0}")]
    Missing(NodeId),
}

/// The structured result of one run: what a host reads instead of prose.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RunOutcome {
    pub id: NodeId,
    pub state: NodeState,
    pub answer: Option<String>,
    pub error: Option<String>,
    pub cost_up: u32,
    pub cost_down: u32,
    pub rounds: u32,
    pub ms: u64,
    pub changed: Option<u32>,
    pub changed_paths: Vec<String>,
    /// How many commits the row's commands left, when they were countable.
    pub commits: Option<u32>,
}

impl RunOutcome {
    pub fn from_queue(queue: &Queue, id: NodeId) -> Option<Self> {
        let node = queue.get(id)?;
        Some(Self {
            id,
            state: node.state,
            answer: node.result.clone(),
            error: node.error.clone(),
            cost_up: node.cost.up,
            cost_down: node.cost.down,
            rounds: node.cost.rounds,
            ms: node.cost.ms,
            changed: node.changed,
            changed_paths: node.changed_paths.clone(),
            commits: node.commits,
        })
    }

    pub fn state_name(&self) -> &'static str {
        match self.state {
            NodeState::Queued => "queued",
            NodeState::Running => "running",
            NodeState::AwaitingInput => "awaiting_input",
            NodeState::Paused => "paused",
            NodeState::Done => "done",
            NodeState::Failed => "failed",
            NodeState::Cancelled => "cancelled",
        }
    }
}

/// One run a host asks PEARL for: a workspace root, a model, a task and the
/// optional scenario instructions that ride beside the runtime statement.
#[derive(Debug, Clone)]
pub struct RunRequest {
    pub root: PathBuf,
    pub log: PathBuf,
    pub model: String,
    pub launch: String,
    pub extra_system: String,
    pub task: String,
    pub key: Option<String>,
    pub policy: Policy,
    pub network: Network,
}

impl RunRequest {
    pub fn new(
        root: impl Into<PathBuf>,
        model: impl Into<String>,
        task: impl Into<String>,
    ) -> Self {
        let root = root.into();
        let log = root.join("pearl-log.jsonl");
        Self {
            root,
            log,
            model: model.into(),
            launch: String::new(),
            extra_system: String::new(),
            task: task.into(),
            key: None,
            policy: Policy::WorkspaceWrite,
            network: Network::Loopback,
        }
    }

    pub fn with_launch(mut self, launch: impl Into<String>) -> Self {
        self.launch = launch.into();
        self
    }

    pub fn with_system(mut self, extra: impl Into<String>) -> Self {
        self.extra_system = extra.into();
        self
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// Run one fresh task to a settled state and return its structured outcome.
///
/// The run directory is the workspace: a new PEARL log, a launch mark when
/// `launch` is non-empty, one System entry (the runtime statement plus the
/// scenario instructions), one keyed task, and the queue snapshot written when
/// the row settles.
pub async fn run_once<P: Provider + Sync>(
    provider: P,
    request: RunRequest,
) -> Result<RunOutcome, HostError> {
    std::fs::create_dir_all(&request.root)?;
    let mut store = Store::open(&request.log)?;
    if !request.launch.is_empty() {
        store.append(Role::Launch, request.launch.clone())?;
    }
    ground_with(
        &store,
        &request.root,
        request.policy,
        request.network,
        &request.extra_system,
    )?;
    let queue = Queue::new();
    let mut asked = Request::task(request.task);
    if let Some(key) = request.key.clone() {
        asked = asked.with_key(key);
    }
    let (id, _, _) = queue.place_once(asked, Position::Last)?;
    let settings = Settings::new(request.model);
    let model = settings.model();
    let mut runner = Runner::new(queue.clone(), provider, store.clone(), model)
        .with_settings(settings)
        .with_tools(&request.root, request.policy)
        .with_net(request.network);
    runner.run().await?;
    keep(&queue, store.clone());
    RunOutcome::from_queue(&queue, id).ok_or(HostError::Missing(id))
}

/// Put the word of the ground into the log, once.
pub fn ground(
    store: &Store,
    root: &Path,
    policy: Policy,
    network: Network,
) -> Result<bool, StoreError> {
    ground_with(store, root, policy, network, "")
}

/// The same, with the scenario instructions appended to the runtime
/// statement inside the single System entry: PEARL replays only the newest
/// System entry, so the two must travel together.
pub fn ground_with(
    store: &Store,
    root: &Path,
    policy: Policy,
    network: Network,
    extra: &str,
) -> Result<bool, StoreError> {
    let mut words = ground_words(root, policy, network);
    if !extra.trim().is_empty() {
        words.push_str("\n\n");
        words.push_str(extra);
    }
    if store.said(Role::System, &words)? {
        return Ok(false);
    }
    store.clone().append(Role::System, words)?;
    Ok(true)
}

/// Put the last run's queue back on a fresh handle with everything unfinished
/// held, rehydrating what each task answered.
pub fn restore_queue(store: &Store, queue: &Queue) -> Result<Option<usize>, StoreError> {
    restore_from(store.state_path(), queue, |feed| {
        store.for_each_restore_report(feed)
    })
}

/// The same restore from a log path, read without a store and without its
/// lease: a build under test can see the list a running PEARL is holding
/// without opening a second writer on the file.
pub fn restore_queue_at(path: &Path, queue: &Queue) -> Result<Option<usize>, StoreError> {
    restore_from(pearl_log::state::state_path(path), queue, |feed| {
        Store::for_each_restore_report_at(path, feed)
    })
}

/// Put back the saved list: from its own journal when one exists, and from
/// the conversation log's newest snapshot for a workspace written before the
/// journal was split out of it. Either way the run's answers, thinking and
/// bills are streamed back from the log beside it, so a long night's thinking
/// is never held twice while the list is restored.
fn restore_from(
    state: PathBuf,
    queue: &Queue,
    feed: impl FnOnce(&mut dyn FnMut(Entry)) -> Result<(), StoreError>,
) -> Result<Option<usize>, StoreError> {
    let saved = pearl_log::state::read(&state)?;
    let held = saved.snapshot.and_then(|snapshot| queue.restore(&snapshot));
    let mut reports = Reports::default();
    feed(&mut |entry| reports.add(entry))?;
    if let Some(held) = held {
        reports.apply(queue);
        return Ok(Some(held));
    }
    let Some(snapshot) = reports.queue_snapshot.take() else {
        return Ok(None);
    };
    let held = queue.restore(&snapshot);
    reports.apply(queue);
    Ok(held)
}

/// Everything the queue needs from one run's log, built as the log streams
/// past: each row's answer, joined thinking and bills, plus the newest list
/// snapshot for a workspace with no state journal yet.
#[derive(Default)]
struct Reports {
    reports: std::collections::HashMap<String, pearl_core::Report>,
    /// What a row's current round has said so far, waiting for the bill that
    /// ends it: the round's thinking and the turns it took. A round is billed
    /// after its tools run, so the words arrive first and the bill attaches
    /// them to itself when it comes.
    pending: std::collections::HashMap<String, Round>,
    queue_snapshot: Option<String>,
}

/// One round being read, from its thinking to its bill.
#[derive(Default)]
struct Round {
    thought: Option<String>,
    turns: Vec<pearl_cost::Turn>,
}

impl Reports {
    fn add(&mut self, entry: Entry) {
        let Entry {
            role,
            content,
            calls,
            task,
            ..
        } = entry;
        if role == Role::Queue {
            self.queue_snapshot = Some(content);
            return;
        }
        let Some(task) = task else {
            return;
        };
        let report = self.reports.entry(task.clone()).or_default();
        match role {
            Role::Assistant if calls.is_none() => report.result = Some(content),
            Role::Reasoning => {
                match &mut report.reasoning {
                    Some(earlier) if !earlier.is_empty() => {
                        earlier.push_str("\n\n");
                        earlier.push_str(&content);
                    }
                    _ => report.reasoning = Some(content.clone()),
                }
                let round = self.pending.entry(task.clone()).or_default();
                match &mut round.thought {
                    Some(earlier) if !earlier.is_empty() => {
                        earlier.push_str("\n\n");
                        earlier.push_str(&content);
                    }
                    _ => round.thought = Some(content),
                }
            }
            Role::Assistant => {
                let round = self.pending.entry(task.clone()).or_default();
                // The log writes a placeholder beside the calls rather than
                // words the model spoke, so a round that asked for tools says
                // nothing of its own.
                let said = if calls.is_none() {
                    content
                } else {
                    String::new()
                };
                round.turns.push(pearl_cost::Turn {
                    said,
                    call: calls.unwrap_or_default(),
                    result: String::new(),
                });
            }
            Role::Tool => {
                let round = self.pending.entry(task.clone()).or_default();
                match round.turns.last_mut() {
                    Some(turn) if turn.result.is_empty() => turn.result = content,
                    _ => round.turns.push(pearl_cost::Turn {
                        said: String::new(),
                        call: String::new(),
                        result: content,
                    }),
                }
            }
            Role::Bill => {
                if let Ok(mut bill) = serde_json::from_str::<pearl_cost::Bill>(&content) {
                    if let Some(round) = self.pending.remove(&task) {
                        bill.thought = round.thought;
                        bill.turns = round.turns;
                    }
                    report.bills.push(bill);
                }
            }
            _ => {}
        }
    }

    fn apply(self, queue: &Queue) {
        for (task, report) in self.reports {
            if let Ok(id) = task.parse() {
                queue.rehydrate(id, report);
            }
        }
    }
}

/// Write the list down, so a run with no surface still leaves one.
pub fn keep(queue: &Queue, store: Store) {
    let _ = save_state(queue, &store);
}

/// Write the list's journal beside the log: the delta from what was last
/// saved, or nothing when the list did not move. Returns whether a line was
/// appended.
pub fn save_state(queue: &Queue, store: &Store) -> Result<bool, StoreError> {
    let mut journal = StateLog::open(store.state_path())?;
    journal.apply(&queue.log_snapshot())
}

/// What a settled row says: the answer, or why it failed.
pub fn spoken(queue: &Queue, id: NodeId) -> Option<String> {
    let node = queue.get(id)?;
    if node.state == NodeState::Failed {
        return node.error.clone().or(node.result.clone());
    }
    node.result.clone()
}

/// Place a keyed request once; returns the row and whether it was created.
pub fn place_once(
    queue: &Queue,
    request: Request,
    position: Position,
) -> Result<(NodeId, bool, Vec<Event>), QueueError> {
    queue.place_once(request, position)
}
