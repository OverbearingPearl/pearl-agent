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

use clap::{CommandFactory, Parser, Subcommand};
use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::Provider;
use pearl_runner::{Policy, Runner, RunnerError};
use pearl_sandbox::Network;
use pearl_tools::Scope;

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
        /// What this launch's shell may write. Every human launch keeps the
        /// workspace boundary; only a developer launch's `--no-sandbox`
        /// chooses `Full`.
        policy: Policy,
    },
    /// Print what the log says about key use, then leave. It opens nothing and
    /// changes nothing: a report is read, not acted on.
    Usage {
        /// The log to read.
        log: PathBuf,
    },
    /// Rewrite the log compactly and leave.
    Compact {
        /// The log to rewrite.
        log: PathBuf,
    },
    /// Fetch a rate-card snapshot and leave. An explicit command, because a
    /// launch drawing a number on the status line must not reach the network.
    Price {},
    /// Draw the log's list as the surface would draw it and print it, with
    /// no terminal, no runner and no lease on the log: a new build reads the
    /// state a running PEARL holds.
    Render {
        /// The log to read.
        log: PathBuf,
        /// The tree the surface names in its header.
        root: PathBuf,
        /// The columns to draw at.
        width: u16,
        /// The rows to draw at.
        height: u16,
        /// What to print: all, screen, report, or list.
        part: String,
    },
    /// Print the developer help: every command and flag, hidden ones included,
    /// then leave. A developer's map of the launch, not a product surface.
    DevHelp,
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
        /// What this launch's tools may write.
        policy: Policy,
    },
}

#[derive(Parser)]
#[command(
    name = "pearl",
    version,
    about = "A queue-centric coding agent with editable lines.",
    long_about = "PEARL runs coding tasks on a flat queue, one row at a time per line. A line binds a git repository, a branch and an optional worktree; lines without a worktree are baselines, lines with one are worklines, and a workline merges back into its repository's baseline.\nRun `pearl` with no command to open the interactive surface; `pearl run` executes one task and exits.",
    disable_help_subcommand = true,
    after_help = "SURFACE KEYS\n  a / i       add a task after the focused row / at the front\n  Tab         cycle all lines / non-empty lines / running lines\n  l / L       open the line picker / fork a numbered workline\n  space       pause or run the focused row\n  c           cancel a live row, or drop a settled row\n  s / r       steer or answer / rewrite the focused row\n  d / ?       telemetry / full key help\n\nEXAMPLES\n  pearl\n  pearl run \"summarize this repo\"\n  pearl compact --log pearl-log.jsonl"
)]
struct Cli {
    /// What to do. With no subcommand, `pearl` opens the surface.
    #[command(subcommand)]
    command: Option<Command>,
    /// Workspace root the tools read and write in; relative `--log` lands here.
    #[arg(long, short = 'C', default_value = ".", global = true)]
    root: PathBuf,
    /// Conversation log path (default: `pearl-log.jsonl` under `--root`).
    #[arg(long, global = true)]
    log: Option<PathBuf>,
    /// Begin a new conversation instead of resuming this log.
    #[arg(long)]
    fresh: bool,
    /// Allow the confined shell to reach the network for this launch only.
    #[arg(long)]
    allow_network: bool,
    /// Run every command and write without the sandbox. Developer-only: a
    /// debug build or `PEARL_DEV=1` must confirm it, and the flag is hidden
    /// from the public help because it is not a product surface.
    #[arg(long, hide = true)]
    no_sandbox: bool,
    /// Print the full command surface, hidden commands and flags included.
    /// Hidden like the developer items it lists, not a product surface.
    #[arg(long, hide = true)]
    dev_help: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Run one task end to end against the model.
    Run {
        /// The task to carry out.
        task: String,
        /// The model to use for this request.
        #[arg(long, default_value = "deepseek-flash")]
        model: String,
    },
    /// Open the queue as the live surface. This is what no subcommand
    /// means, so it is kept as a name and left out of the help.
    #[command(hide = true)]
    Queue {},
    /// Internal render check (not part of the user surface).
    #[command(hide = true)]
    Render {
        /// The columns to draw at.
        #[arg(long, default_value_t = 100)]
        width: u16,
        /// The rows to draw at.
        #[arg(long, default_value_t = 30)]
        height: u16,
        /// What to print: all, screen, report, or list.
        #[arg(long, default_value = "all", value_parser = ["all", "screen", "report", "list"])]
        part: String,
    },
    /// Internal key-usage report.
    #[command(hide = true)]
    Usage {},
    /// Rewrite the log compactly: drop legacy list snapshots and pack large
    /// text so the JSONL file stays small.
    Compact {},
    /// Refresh the local price snapshot (needs --allow-network).
    Price {},
}

/// Render the developer help: every command and launch flag, including the
/// ones `hide = true` keeps out of the public help.
///
/// The public help stays the product surface; this one is the map a developer
/// working on PEARL reads to find the internal checks (`queue`, `render`,
/// `usage`) and the gated `--no-sandbox` switch.
pub fn dev_help() -> String {
    let mut command = Cli::command()
        .before_help("Developer help: includes hidden commands and flags.")
        .mut_args(|arg| arg.hide(false))
        .mut_subcommands(|sub| sub.hide(false));
    command.render_help().to_string()
}

/// Whether a launch may turn the sandbox off.
///
/// The switch is a developer's tool for working on PEARL itself, not a
/// product surface: a debug build carries it for the work, and a release
/// build honors it only when the process was started with `PEARL_DEV=1` --
/// an explicit act by the person at the keyboard, so an environment or a
/// script that merely passes the flag cannot open the boundary by accident.
pub fn no_sandbox_allowed(debug_build: bool, pearl_dev: Option<&str>) -> bool {
    debug_build || pearl_dev == Some("1")
}

/// Read the arguments into the plan they describe. A usage error, `--help` and
/// `--version` all come back as a `clap::Error`, which the binary prints or
/// exits on rather than deciding here.
pub fn plan(args: impl IntoIterator<Item = String>) -> Result<Plan, clap::Error> {
    let mut args: Vec<String> = args.into_iter().collect();
    if args.get(1).map(String::as_str) == Some("help") {
        let rest = args.split_off(2);
        args.truncate(1);
        args.extend(rest);
        args.push(String::from("--help"));
    }
    let cli = Cli::try_parse_from(args)?;
    if cli.dev_help {
        return Ok(Plan::DevHelp);
    }
    if cli.fresh
        && matches!(
            &cli.command,
            Some(Command::Usage {})
                | Some(Command::Price {})
                | Some(Command::Render { .. })
                | Some(Command::Compact {})
        )
    {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "`--fresh` starts a conversation; the usage report opens none\n",
        ));
    }
    if cli.allow_network
        && matches!(
            &cli.command,
            Some(Command::Usage {}) | Some(Command::Render { .. }) | Some(Command::Compact {})
        )
    {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "`--allow-network` opens a process; this report opens none\n",
        ));
    }
    if cli.no_sandbox
        && matches!(
            &cli.command,
            Some(Command::Usage {})
                | Some(Command::Price {})
                | Some(Command::Render { .. })
                | Some(Command::Compact {})
        )
    {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "`--no-sandbox` opens a process; this command opens none\n",
        ));
    }
    if cli.no_sandbox
        && !no_sandbox_allowed(
            cfg!(debug_assertions),
            std::env::var("PEARL_DEV").ok().as_deref(),
        )
    {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::InvalidValue,
            "`--no-sandbox` is a developer-only launch: use a debug build or set PEARL_DEV=1\n",
        ));
    }
    let network = if cli.allow_network {
        Network::Any
    } else {
        Network::Loopback
    };
    let policy = if cli.no_sandbox {
        Policy::Full
    } else {
        RUNNER_POLICY
    };
    let root = cli.root;
    let named = cli.log.is_some();
    let log = log_in(&root, cli.log.unwrap_or_else(|| PathBuf::from(DEFAULT_LOG)));
    Ok(match cli.command {
        Some(Command::Run { task, model }) => Plan::Run {
            task,
            model,
            log,
            root,
            resumed: !cli.fresh,
            named,
            network,
            policy,
        },
        Some(Command::Render {
            width,
            height,
            part,
        }) => Plan::Render {
            log,
            root,
            width,
            height,
            part,
        },
        Some(Command::Usage {}) => Plan::Usage { log },
        Some(Command::Compact {}) => Plan::Compact { log },
        Some(Command::Price {}) => Plan::Price {},
        Some(Command::Queue {}) => Plan::Surface {
            log,
            root,
            resumed: !cli.fresh,
            named,
            network,
            policy,
        },
        None => Plan::Surface {
            log,
            root,
            resumed: !cli.fresh,
            named,
            network,
            policy,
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
    log_with_policy(path, resumed, RUNNER_POLICY, network)
}

/// The same, with the sandbox policy this launch runs under, so a launch mark
/// records a boundary that was turned off.
pub fn log_with_policy(
    path: &std::path::Path,
    resumed: bool,
    policy: Policy,
    network: Network,
) -> Result<Store, pearl_log::StoreError> {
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
        store.append_launch(launch_note(policy, network))?;
    }
    Ok(store)
}

/// What a launch mark says about the boundary it was given. Silence is the
/// default: an ordinary launch says nothing about the sandbox or the network.
fn launch_note(policy: Policy, network: Network) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if policy == Policy::Full {
        parts.push("sandbox:off");
    }
    if network == Network::Any {
        parts.push("net:on");
    }
    parts.join(" ")
}

/// Keep the log a fresh start is about to put out of the view.
///
/// `--fresh` does not truncate: it appends a launch mark, and every reader --
/// replay, view, restore -- begins after the newest mark (ADR 23).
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

/// How many work lines one launch runs at once: `PEARL_LANES` when the
/// environment names one, else the live setting (two by default). The worker
/// fleet is started at the ceiling and the claims gate reads the setting, so
/// a status-bar change takes effect while the work is already running.
pub fn lanes(settings: &pearl_settings::Settings) -> usize {
    std::env::var("PEARL_LANES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .map(|n| n.clamp(1, pearl_settings::MAX_LANES))
        .unwrap_or_else(|| settings.lanes())
}

/// The same launch with a surface to read: the `surface` host tool answers
/// from the feed the live loop publishes, so a task can see the frame on the
/// glass and the report past the page.
#[allow(clippy::too_many_arguments)]
pub fn spawn_runner_with_surface<P: Provider + Send + Sync + 'static>(
    root: PathBuf,
    queue: Queue,
    provider: P,
    store: Store,
    settings: pearl_settings::Settings,
    gauge: pearl_gauge::Gauge,
    scope: Scope,
    policy: Policy,
    network: Network,
    surface: pearl_runner::SurfaceRead,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<Result<usize, RunnerError>>,
) {
    spawn_runner_with(
        root,
        queue,
        provider,
        store,
        settings,
        gauge,
        scope,
        policy,
        network,
        Some(surface),
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_runner_with<P: Provider + Send + Sync + 'static>(
    root: PathBuf,
    queue: Queue,
    provider: P,
    store: Store,
    settings: pearl_settings::Settings,
    gauge: pearl_gauge::Gauge,
    scope: Scope,
    policy: Policy,
    network: Network,
    surface: Option<pearl_runner::SurfaceRead>,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<Result<usize, RunnerError>>,
) {
    let model = settings.model();
    settings.set_lanes(lanes(&settings));
    let mut runner = Runner::new(queue, std::sync::Arc::new(provider), store, model)
        .with_settings(settings)
        .with_tools_scoped(root, policy, scope)
        .with_net(network)
        .with_gauge(gauge);
    if let Some(surface) = surface {
        runner = runner.with_surface(surface);
    }
    let (halt, rx) = tokio::sync::watch::channel(false);
    let fleet = pearl_settings::MAX_LANES;
    let handle = tokio::spawn(async move { runner.serve_lanes(rx, fleet).await });
    (halt, handle)
}

/// Where the kept knobs live. `PEARL_CONFIG` names another, which is how a
/// project keeps its own defaults beside the work.
pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("PEARL_CONFIG") {
        return PathBuf::from(p);
    }
    pearl_instructions::home()
        .unwrap_or_else(|| PathBuf::from(".").join(".pearl"))
        .join("config")
}

/// The knobs a process starts with: the house's own models seeded, then the
/// kept file read over them. Both the surface and a one-shot run build them
/// here, because a run that ignored the file would answer a different question
/// from the one the human configured.
pub fn knobs(model: &str, house: &str) -> pearl_settings::Settings {
    knobs_at(model, house, &config_path())
}

/// The same, from a named file. The path is a parameter so a story can state
/// one without setting a process-wide variable other stories are reading.
pub fn knobs_at(model: &str, house: &str, path: &std::path::Path) -> pearl_settings::Settings {
    let settings = pearl_settings::Settings::new(model);
    settings.set_launch_house(house);
    let mut models = pearl_provider::auth::models_for(house);
    if !models.iter().any(|m| m == model) {
        models.insert(0, model.to_string());
    }
    settings.set_models(models);
    if let Err(e) = settings.load(path) {
        eprintln!("config {}: {e}", path.display());
    }
    settings
}

/// Auto-provision one baseline line for every submodule repository the launch
/// discovers. A baseline has no linked worktree: it runs in that repository's
/// own checkout on its actual branch. Nested submodules are discovered
/// recursively and submodule directories may sit outside the superproject.
/// A submodule line is never removed, even when it is empty or its submodule
/// is no longer discovered: it is the human's way back to that repository.
pub fn auto_lines(queue: &Queue, repos: &[(String, std::path::PathBuf)]) -> usize {
    let mut added = 0;
    for (name, path) in repos.iter().skip(1) {
        let repo = path.to_string_lossy().to_string();
        let branch = pearl_git::worktree::branch_at(path)
            .filter(|branch| !branch.is_empty())
            .unwrap_or_else(|| String::from("main"));
        if let Some(mut line) = queue.baseline_for_repo(&repo) {
            // Reconcile metadata that older snapshots got wrong: a submodule
            // baseline is always a worktree-free line tracking the repository's
            // actual checked-out branch.
            let mut changed = false;
            if !line.submodule {
                line.submodule = true;
                changed = true;
            }
            if line.branch != branch {
                line.branch = branch;
                changed = true;
            }
            if changed {
                queue.add_line(line);
            }
            continue;
        }
        queue.add_line(
            pearl_core::Line::baseline(name, repo, branch)
                .owned()
                .submodule(),
        );
        added += 1;
    }
    added
}

/// Retire every owned workline that holds no row and whose branch is already
/// integrated into its repository. A submodule baseline stays, as does the
/// default line; a submodule workline is an ordinary workline and retires.
/// Git is the judge:
/// a missing branch, an ancestor branch, and a cherry-picked branch whose
/// patch is already in HEAD all count as merged; a dirty checkout, an
/// unmerged branch, or a worktree Pearl cannot prove safe is kept. It runs at
/// launch and the runner sweeps periodically while serving, because lines made
/// before `owned` existed, or lines whose merge happened outside the runner,
/// would otherwise sit empty until the next launch.
///
/// A planned fork that never materialized has neither a worktree directory nor
/// a branch; no draft survives a restart, so launch cleanup forgets it. A line
/// whose checkout was materialized and later vanished is retired once git
/// proves there is nothing left to lose.
///
/// Returns how many lines were retired.
pub fn cleanup_empty_lines(queue: &Queue) -> usize {
    pearl_runner::cleanup_empty_lines(queue)
}

/// Reclaim empty merged worklines left by the run before a fresh start.
///
/// `--fresh` drops the old queue, so its line list is never restored and the
/// launch cleanup on the new queue cannot see its lines. Read the old list
/// first and run the same git-judged sweep over it before the fresh launch
/// mark is written; a line holding a row, an unmerged branch or a dirty
/// checkout stays. Returns how many worklines were retired.
pub fn cleanup_before_fresh(path: &std::path::Path) -> usize {
    let previous = Queue::new();
    match restore_queue_at(path, &previous) {
        Ok(_) => cleanup_empty_lines(&previous),
        Err(_) => 0,
    }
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
    pearl_host::ground(store, root, policy, network)
}

pub fn restore_queue(store: &Store, queue: &Queue) -> Result<Option<usize>, pearl_log::StoreError> {
    pearl_host::restore_queue(store, queue)
}

/// The same restore from a log path, read without opening a store or taking
/// its lease.
pub fn restore_queue_at(
    path: &std::path::Path,
    queue: &Queue,
) -> Result<Option<usize>, pearl_log::StoreError> {
    pearl_host::restore_queue_at(path, queue)
}

/// Write the list down, so a run with no surface still leaves one.
pub fn keep(queue: &Queue, store: Store) {
    pearl_host::keep(queue, store);
}

/// What a one-shot run prints when its row settles: the row's own words.
pub fn spoken(queue: &Queue, id: pearl_core::NodeId) -> Option<String> {
    pearl_host::spoken(queue, id)
}

/// Keep the log's newest queue snapshot in step with the list the human is
/// editing. The queue is the surface's state, so it is written whenever it
/// changes -- not only when a task runs, or a list built at the keyboard and
/// closed without a run would be lost.
pub fn watch_queue(queue: Queue, store: Store) -> tokio::task::JoinHandle<()> {
    let live = queue.clone();
    let state_path = store.state_path();
    let started = queue.state_revision();
    let mut journal: Option<pearl_log::StateLog> = None;
    pearl_runtime::watch(
        std::time::Duration::from_millis(250),
        started,
        move || live.state_revision(),
        move |_| {
            let _store = &store;
            if journal.is_none() {
                journal = pearl_log::StateLog::open(&state_path).ok();
            }
            if let Some(journal) = journal.as_mut() {
                let _ = journal.apply(&queue.log_snapshot());
            }
        },
    )
}
