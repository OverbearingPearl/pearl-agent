//! pearl --- what the command line asks for, as a value.
//!
//! The arguments decide one thing: open the surface, run one task and exit, or
//! read the log's usage and exit. That decision is made here rather than inside
//! `main` so a story can read it without starting a terminal, and so the binary
//! stays a switch over a plan.
//!
//! A mode is a subcommand and a modifier is a flag: `run`, `queue` and `usage`
//! name what the program does, while `--root`, `--log` and `--fresh` describe
//! how it does it. One mode has one spelling, so a modifier never stands in
//! for a command.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::Provider;
use pearl_runner::{Policy, Runner, RunnerError};
use pearl_tools::Scope;
use pearl_tools::sandbox::Network;

/// The log a launch opens when the human names none: every run in this
/// directory, beside the tree it was first launched in.
const DEFAULT_LOG: &str = "pearl-log.jsonl";

/// What the arguments ask pearl to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Open the live surface over the queue. This is what no subcommand means:
    /// the surface is the program, and `run` is the one task you fire and
    /// forget.
    Surface {
        /// Where the conversation the surface carries is written and read.
        log: PathBuf,
        /// The tree the tools work in and a relative log lands in.
        root: PathBuf,
        /// Whether the launch kept the conversation the last run left off
        /// instead of beginning one of its own.
        resumed: bool,
        /// Whether the human named the file with `--log`. A named log is a
        /// promise the file is there; only the flagless default may open a
        /// new one, and only `--fresh` says so on purpose.
        named: bool,
        /// Where this launch's shell may reach. A launch nobody told keeps
        /// the loopback.
        network: Network,
    },
    /// Print what the log says about key use, then leave. It opens nothing and
    /// changes nothing: a report is read, not acted on.
    Usage {
        /// The log to read.
        log: PathBuf,
    },
    /// Fetch a rate-card snapshot and leave. An explicit command, because a
    /// launch drawing a number on the status line must not reach the network.
    Price {},
    /// Run one task end to end, print what it said, and exit.
    Run {
        /// The task to carry out.
        task: String,
        /// The model to use for this request.
        model: String,
        /// Where the log is written.
        log: PathBuf,
        /// The tree the tools work in and a relative log lands in.
        root: PathBuf,
        /// Whether the launch kept the conversation the last run left off.
        resumed: bool,
        /// Whether the human named the file with `--log`.
        named: bool,
        /// Where this launch's shell may reach.
        network: Network,
    },
}

#[derive(Parser)]
#[command(
    name = "pearl",
    version,
    about = "A queue-centric agent development environment."
)]
struct Cli {
    /// What to do. With no subcommand, `pearl` opens the surface.
    #[command(subcommand)]
    command: Option<Command>,
    /// The tree the tools read and write in. A relative `--log` lands here
    /// too, because a person naming the tree they mean is not also naming a
    /// file in the directory they happen to be standing in.
    #[arg(long, short = 'C', default_value = ".", global = true)]
    root: PathBuf,
    /// Where the conversation is written and read. Defaults to
    /// `pearl-log.jsonl` in the root. A relative name lands in `--root`, not in
    /// the shell's directory. A file named with `--log` must already hold a
    /// conversation: `--fresh` is how a new one is begun.
    // A log is every run in a directory: each launch opens this file, the
    // log is replayed on every request, and fold only folds at the
    // threshold. So the file has to be nameable from the default entry point
    // -- the surface *is* the program -- or a launch that meant to start clean
    // goes on appending to the log every earlier run wrote. Global for that
    // reason: `queue` only means "the default", and asking for it to pass a
    // flag said the default was a different program.
    #[arg(long, global = true)]
    log: Option<PathBuf>,
    /// Start a new conversation, leaving the last run's list and words behind.
    /// The file before the mark is kept beside it and named, so
    /// `--log <that file>` still reads the run just left.
    // The default is to carry on: a person who leaves and comes back to a
    // directory expects their list, and a queue that empties itself with the
    // window is a working memory the surface threw away. `--fresh` is for
    // starting over on purpose -- and the one launch that writes the mark the
    // view starts after. It is not global: a report opens nothing, so a flag
    // that starts a conversation has nothing to say there. Writing it before
    // the report is refused for the same reason.
    #[arg(long)]
    fresh: bool,
    /// Let this launch's shell reach the network. It lasts for this launch
    /// and no longer -- nothing is kept, and no setting remembers it -- and
    /// writes still land only under the workspace.
    // Global, so it reads the same on either side of the subcommand; refused
    // on the usage report, which opens no process for it to open.
    #[arg(long, global = true)]
    allow_network: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Run one task end to end against the model.
    Run {
        /// The task to carry out.
        task: String,
        /// The model to use for this request.
        #[arg(long, default_value = "deepseek-chat")]
        model: String,
        /// Start a new conversation instead of carrying the last one on.
        /// The file before the mark is kept beside it and named.
        #[arg(long)]
        fresh: bool,
    },
    /// Open the queue as a live flow surface. This is what no subcommand means.
    Queue {
        /// Start a new conversation instead of carrying the last one on.
        /// The file before the mark is kept beside it and named.
        #[arg(long)]
        fresh: bool,
    },
    /// Say which keys this log shows a human pressing, and leave.
    Usage {},
    /// Refresh the local rate-card snapshot from each house's own published
    /// prices: DeepSeek's official page in yuan and OpenRouter's catalog in
    /// dollars. Needs `--allow-network`; a launch fetches nothing by itself.
    Price {},
}

/// Read the arguments into the plan they describe. A usage error, `--help` and
/// `--version` all come back as a `clap::Error`, which the binary prints or
/// exits on rather than deciding here.
pub fn plan(args: impl IntoIterator<Item = String>) -> Result<Plan, clap::Error> {
    let cli = Cli::try_parse_from(args)?;
    if cli.fresh
        && matches!(
            &cli.command,
            Some(Command::Usage {}) | Some(Command::Price {})
        )
    {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "`--fresh` starts a conversation; the usage report opens none\n",
        ));
    }
    if cli.allow_network && matches!(&cli.command, Some(Command::Usage {})) {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "`--allow-network` opens a process; the usage report opens none\n",
        ));
    }
    let network = if cli.allow_network {
        Network::Any
    } else {
        Network::Loopback
    };
    let root = cli.root;
    let named = cli.log.is_some();
    let log = log_in(&root, cli.log.unwrap_or_else(|| PathBuf::from(DEFAULT_LOG)));
    Ok(match cli.command {
        Some(Command::Run { task, model, fresh }) => Plan::Run {
            task,
            model,
            log,
            root,
            resumed: !(cli.fresh || fresh),
            named,
            network,
        },
        Some(Command::Usage {}) => Plan::Usage { log },
        Some(Command::Price {}) => Plan::Price {},
        Some(Command::Queue { fresh }) => Plan::Surface {
            log,
            root,
            resumed: !(cli.fresh || fresh),
            named,
            network,
        },
        None => Plan::Surface {
            log,
            root,
            resumed: !cli.fresh,
            named,
            network,
        },
    })
}

/// The log a launch opens, read against the tree it works in.
///
/// `--log` is a path a human types, so it can be either: an absolute one is
/// the file they named, and a relative one is the file in the tree `--root`
/// names. Without this, `pearl -C ../other` would read and write the log of
/// the shell's directory -- the one place the person was not looking.
fn log_in(root: &std::path::Path, log: PathBuf) -> PathBuf {
    // The default root is the shell's own directory, and joining it would
    // print `./pearl-log.jsonl` where the human wrote `pearl-log.jsonl`.
    if log.is_absolute() || root == std::path::Path::new(".") {
        log
    } else {
        root.join(log)
    }
}

/// Open the log this launch records.
///
/// A launch begins a conversation: the mark it appends is where the view
/// starts, so the first request carries what this run said and not what every
/// run before it said. `resumed` is the human saying "keep the one the last run
/// left off", and it is the only launch that writes no mark.
pub fn log(
    path: &std::path::Path,
    resumed: bool,
    network: Network,
) -> Result<Store, pearl_log::StoreError> {
    // An empty file would resume into an empty conversation and say nothing:
    // the human asked for the last run and would get a fresh log wearing
    // its name. A missing launch is a wrong path, and a wrong path has to be
    // read as one -- before `open`, which would create the file it refused.
    // Read the size before `open`, which creates the file it is about to
    // refuse: a refusal that leaves a file behind is a refusal the human has
    // to clean up for nothing.
    if resumed
        && std::fs::metadata(path)
            .map(|m| m.len() == 0)
            .unwrap_or(true)
    {
        return Err(pearl_log::StoreError::Nothing {
            path: path.to_path_buf(),
        });
    }
    let mut store = Store::open(path)?;
    if !resumed {
        // The mark is the record of what this launch was given, so the log
        // says which launches could reach the world. A launch nobody opened
        // writes the empty mark every log before it wrote.
        store.append_launch(launch_note(network))?;
    }
    Ok(store)
}

/// What a launch mark says about the network it was given.
fn launch_note(network: Network) -> &'static str {
    match network {
        Network::Any => "net:on",
        Network::Loopback => "",
    }
}

/// Keep the log a fresh start is about to put out of the view.
///
/// `--fresh` does not truncate: it appends a launch mark, and every reader --
/// `read_restore`, `view`, a fold -- begins after the newest mark (ADR 23).
/// The bytes survive, but nothing in the product reads across the mark, so
/// starting over on the same file is a one-way door wearing the clothes of a
/// mode switch. Before the mark is written, copy the file beside it and hand
/// the path back: the way back is then `pearl --log <that file>`, not a repair.
///
/// The copy is named for the moment it was cut, `before-fresh.20261210T194107`,
/// because the log records no time of its own: a counter would say how many
/// fresh starts ago the run was kept, and the human looking for it remembers
/// Tuesday evening, not the seventh copy. A second start within the same
/// second takes the next suffix rather than overwriting the first; the name
/// is claimed with `create_new` so two launches cannot pick the same one.
///
/// Nothing is copied when there is no file or it is empty: a beginning is not
/// a loss. The copy is refused rather than skipped when it cannot be made,
/// because a fresh launch that could not keep the run before it is the one
/// thing this function exists to prevent.
pub fn keep_before_fresh(path: &std::path::Path) -> std::io::Result<Option<PathBuf>> {
    let length = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if length == 0 {
        return Ok(None);
    }
    // The name is printed for a human to type back, so it must be the path
    // from the root of the filesystem, with no `..` to resolve in the head:
    // the same words work from any shell.
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let dir = std::fs::canonicalize(dir)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pearl-log");
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("jsonl");
    let stamp = jiff::ZonedDateTime::now()
        .strftime("%Y%m%dT%H%M%S")
        .to_string();
    for n in 1..=999 {
        let name = if n == 1 {
            format!("{stem}.before-fresh.{stamp}.{extension}")
        } else {
            format!("{stem}.before-fresh.{stamp}-{n}.{extension}")
        };
        let candidate = dir.join(name);
        let mut out = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let copied = std::fs::File::open(path)
            .and_then(|mut input| std::io::copy(&mut input, &mut out))
            .map(|_| ());
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&candidate);
            return Err(e);
        }
        return Ok(Some(candidate));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!(
            "a thousand files beside {} already say before-fresh",
            path.display()
        ),
    ))
}

/// Start the runner over a queue the caller already holds, and return the halt
/// switch and the task it runs on.
///
/// The caller passes the queue it keeps, not a copy: the surface edits the
/// tree the runner drains, and the failure mode this signature makes
/// impossible is two queues that never see each other's work.
///
/// It passes the root as well, for the same reason: the ground a row's tools
/// see is the tree the launch named, and a runner that read it from the
/// process's directory instead worked in the shell's tree while the surface,
/// the log and the human's screen all named another. `pearl -C ../other`
/// grepped this repository for a question about that one.
/// The confinement every runner works under. One declaration, so the surface
/// names the same ground the runner is held to.
pub const RUNNER_POLICY: Policy = Policy::WorkspaceWrite;

/// How many work lines one launch may run at once. A topic is a line and the
/// bare rows under the root share one more; rows inside a line stay serial.
pub const LINES: usize = 4;

#[allow(clippy::too_many_arguments)]
pub fn spawn_runner<P: Provider + Send + Sync + 'static>(
    root: PathBuf,
    queue: Queue,
    provider: P,
    store: Store,
    settings: pearl_core::Settings,
    ops: pearl_tools::Ops,
    gauge: pearl_core::Gauge,
    network: Network,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<Result<usize, RunnerError>>,
) {
    spawn_runner_with_scope(
        root,
        queue,
        provider,
        store,
        settings,
        ops,
        gauge,
        Scope::default(),
        network,
    )
}

/// The same launch with the surface's discovery scope. A key that puts an
/// ignored path back into reach reaches the runner's next search this way.
#[allow(clippy::too_many_arguments)]
pub fn spawn_runner_with_scope<P: Provider + Send + Sync + 'static>(
    root: PathBuf,
    queue: Queue,
    provider: P,
    store: Store,
    settings: pearl_core::Settings,
    ops: pearl_tools::Ops,
    gauge: pearl_core::Gauge,
    scope: Scope,
    network: Network,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<Result<usize, RunnerError>>,
) {
    let model = settings.model();
    let mut runner = Runner::new(queue, std::sync::Arc::new(provider), store, model)
        .with_settings(settings)
        .with_tools_scoped(root, RUNNER_POLICY, scope)
        .with_net(network)
        .with_ops(ops)
        .with_lane(pearl_runner::WriteLane::new())
        .with_gauge(gauge);
    let (halt, rx) = tokio::sync::watch::channel(false);
    let handle = tokio::spawn(async move { runner.serve_lanes(rx, LINES).await });
    (halt, handle)
}

/// Where the kept knobs live. `PEARL_CONFIG` names another, which is how a
/// project keeps its own defaults beside the work.
pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("PEARL_CONFIG") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| String::from("."));
    PathBuf::from(home).join(".pearl").join("config")
}

/// The knobs a process starts with: the house's own models seeded, then the
/// kept file read over them. Both the surface and a one-shot run build them
/// here, because a run that ignored the file would answer a different question
/// from the one the human configured.
pub fn knobs(model: &str, house: &str) -> pearl_core::Settings {
    knobs_at(model, house, &config_path())
}

/// The same, from a named file. The path is a parameter so a story can state
/// one without setting a process-wide variable other stories are reading.
pub fn knobs_at(model: &str, house: &str, path: &std::path::Path) -> pearl_core::Settings {
    let settings = pearl_core::Settings::new(model);
    settings.set_launch_house(house);
    settings.set_models(pearl_provider::auth::models_for(house));
    if let Err(e) = settings.load(path) {
        eprintln!("config {}: {e}", path.display());
    }
    settings
}

/// The queue the last run left, put back on a fresh handle with everything
/// unfinished held: a restore is a reading of the list, never a spending of the
/// human's money (ADR 29). Returns how many tasks came back held.
///
/// The sandbox is named on the header and enforced by the OS, and the model
/// knew neither: a task spent thirty-six rounds probing where it could write,
/// paying for the discovery in tokens and in a working tree it had to clean up
/// afterwards. A system message at the start says the root, what the policy
/// allows, what to do about a file outside it, and what the message itself is
/// asking for: the whole task, answered in words when it asks for no work.
///
/// Current, not merely first: a log keeps the words it was born with, and that
/// copy is the one the model reads. A launch that finds the ground already
/// current adds nothing; one that finds an older sentence adds the words in
/// force, so the fix reaches the log that needs it.
pub fn ground(
    store: &pearl_log::Store,
    root: &std::path::Path,
    policy: Policy,
    network: Network,
) -> Result<bool, pearl_log::StoreError> {
    let words = ground_words(root, policy, network);
    // Asked of the records that could answer, not of the run: a log a night
    // long held 72 MiB to find out whether one line was in it.
    if store.said(pearl_log::Role::System, &words)? {
        return Ok(false);
    }
    store.clone().append(pearl_log::Role::System, words)?;
    Ok(true)
}

fn ground_words(root: &std::path::Path, policy: Policy, network: Network) -> String {
    pearl_runner::ground::words(root, policy, network)
}

pub fn restore_queue(store: &Store, queue: &Queue) -> Result<Option<usize>, pearl_log::StoreError> {
    use pearl_log::Role;

    // One read for both halves: the list as it stood, and the work each row
    // did. The snapshot carries the list; the answers, the thinking and the
    // bills are the entries written when they happened (ADR 29). The read
    // takes the run, not the night: a tool result is work the model has
    // already read, and the list never shows it.
    let entries = store.read_restore()?;
    let began = entries
        .iter()
        .rposition(|entry| entry.role == Role::Launch)
        .map(|at| at + 1)
        .unwrap_or(0);
    let run = &entries[began..];
    let Some(snapshot) = run.iter().rev().find(|entry| entry.role == Role::Queue) else {
        return Ok(None);
    };
    let held = queue.restore(&snapshot.content);

    for (task, report) in reports_in(run) {
        if let Ok(id) = task.parse() {
            queue.rehydrate(id, report);
        }
    }
    // A child's work is in its own log, beside this one. Its report is read
    // there rather than copied here: a child's conversation is its own.
    for node in queue.view() {
        if node.parent.is_none() || node.result.is_some() {
            continue;
        }
        let beside = child_log(&store.dir(), node.id);
        if let Ok(entries) = Store::read_restore_at(&beside) {
            for (_, report) in reports_in(last_run(&entries)) {
                queue.rehydrate(node.id, report);
            }
        }
    }
    Ok(held)
}

/// Where a child's log is: in a directory of its own under the parent's, and
/// in the parent's own directory for logs written before that directory
/// existed. Both are read, so a session that predates the move keeps its
/// children's reports.
fn child_log(dir: &std::path::Path, child: pearl_core::NodeId) -> std::path::PathBuf {
    let shelf = dir.join(pearl_runner::spawn::CHILD_LOGS);
    let there = shelf.join(format!("parent-{child}.jsonl"));
    if there.exists() {
        return there;
    }
    dir.join(format!("parent-{child}.jsonl"))
}

/// The stretch of a log the last launch began.
fn last_run(entries: &[pearl_log::Entry]) -> &[pearl_log::Entry] {
    let began = entries
        .iter()
        .rposition(|entry| entry.role == pearl_log::Role::Launch)
        .map(|at| at + 1)
        .unwrap_or(0);
    &entries[began..]
}

/// What each task's work came to, read from the entries written for it.
fn reports_in(
    entries: &[pearl_log::Entry],
) -> std::collections::HashMap<String, pearl_core::Report> {
    use pearl_log::Role;

    let mut reports: std::collections::HashMap<String, pearl_core::Report> =
        std::collections::HashMap::new();
    for entry in entries {
        let Some(task) = entry.task.as_ref() else {
            continue;
        };
        let report = reports.entry(task.clone()).or_default();
        match entry.role {
            // The settling answer is the assistant message that asked for
            // nothing; a message that asked for tools is work on the way.
            Role::Assistant if entry.calls.is_none() => {
                report.result = Some(entry.content.clone());
            }
            Role::Reasoning => report.reasoning = Some(entry.content.clone()),
            Role::Bill => {
                if let Ok(bill) = serde_json::from_str::<pearl_core::Bill>(&entry.content) {
                    report.bills.push(bill);
                }
            }
            _ => {}
        }
    }
    reports
}

/// Write the list down, so a run with no surface still leaves one.
///
/// The surface keeps the snapshot in step with what it is editing; the one
/// shot command has nothing to keep it in step with, so it writes the list
/// once, when its row has settled. Without this the work was in the log and
/// not on the list, and the next launch said `no tasks yet` over a finished
/// row.
pub fn keep(queue: &Queue, mut store: Store) {
    let _ = store.append_queue(queue.snapshot());
}

/// What a one-shot run prints when its row settles: the row's own words.
///
/// The newest entry in a finished row's log is its bill -- what the answer
/// cost -- so printing the newest entry answered a question with a price. A
/// failed row prints why it failed: that is the only thing the human has to
/// act on, and a run that ends in silence, or in a JSON line, leaves them
/// with a question they paid for and no answer to read.
pub fn spoken(queue: &Queue, id: pearl_core::NodeId) -> Option<String> {
    let node = queue.get(id)?;
    if node.state == pearl_core::NodeState::Failed {
        return node.error.clone().or(node.result.clone());
    }
    node.result.clone()
}

/// Keep the log's newest queue snapshot in step with the list the human is
/// editing. The queue is the surface's state, so it is written whenever it
/// changes -- not only when a task runs, or a list built at the keyboard and
/// closed without a run would be lost.
pub fn watch_queue(queue: Queue, mut store: Store) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last = String::new();
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            // What counts as a change is the list, not the work in flight.
            let now = queue.standing();
            if now != last {
                let _ = store.append_queue(queue.snapshot());
                last = now;
            }
        }
    })
}
