//! pearl --- the command line: shape a queue, run it, watch it flow.
//!
//! The model is chosen per request and the key resolved at use. DeepSeek is the
//! first endpoint; the queue is the subject you shape while the agent works.
//!
//! The surface and the runner share one run: both hold the same queue,
//! the surface edits it and the runner drains it. Where a request goes and who
//! pays for it are read per request, so a model chosen at the keyboard reaches
//! its own endpoint -- and a local server that wants no key is not a reason to
//! refuse to run.

use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::{Context, Result};
use pearl_core::{Position, Queue, Request};
use pearl_protocols::{Client, Protocol};
use pearl_provider::Houses;
use pearl_runner::{Policy, Runner};
use pearl_sandbox::Network;
use pearl_tools::Scope;
use pearl_ui::App;

#[tokio::main]
async fn main() -> Result<()> {
    let plan = match pearl_agent::plan(std::env::args()) {
        Ok(plan) => plan,
        Err(e) => e.exit(),
    };
    match plan {
        pearl_agent::Plan::DevHelp => {
            print!("{}", pearl_agent::dev_help());
            Ok(())
        }
        pearl_agent::Plan::Run {
            task,
            model,
            log,
            root,
            resumed,
            named,
            network,
            policy,
        } => run(task, model, log, root, resumed, named, policy, network).await,
        pearl_agent::Plan::Surface {
            log,
            root,
            resumed,
            named,
            network,
            policy,
        } => surface(log, root, resumed, named, policy, network),
        pearl_agent::Plan::Render {
            log,
            root,
            width,
            height,
            part,
        } => render(log, root, width, height, &part),
        pearl_agent::Plan::Usage { log } => usage(&log),
        pearl_agent::Plan::Compact { log } => compact(&log),
        pearl_agent::Plan::Price {} => price_refresh().await,
    }
}

/// Resolve the launch root once, before anything reads it. The ground and
/// the tools must name the same absolute directory; a relative `--root` in
/// the prompt is how a model came to spend its first rounds guessing where
/// it was.
fn absolute_root(root: PathBuf) -> Result<PathBuf> {
    let path = std::fs::canonicalize(&root)
        .with_context(|| format!("opening workspace root {}", root.display()))?;
    if !path.is_dir() {
        anyhow::bail!("--root {} is not a directory", root.display());
    }
    pearl_git::worktree::require(&path).map_err(anyhow::Error::new)?;
    Ok(path)
}

/// State, once and loudly, when a developer launch turned the sandbox off.
/// The surface header says `full-access`, but a launch that runs before the
/// screen opens (or never opens one) must not be quiet about it either.
fn announce_no_sandbox(policy: Policy) {
    if policy == Policy::Full {
        eprintln!(
            "WARNING: sandbox disabled by --no-sandbox (developer launch); every command and write runs unconfined as the current user"
        );
    }
}

/// Keep Pearl's own log, state and scratch files out of the human's git.
///
/// The check runs before the surface takes the terminal: ordinary line mode
/// can ask two yes/no questions, and a launch without a terminal is not
/// stopped by a prompt nobody can answer.
fn check_ignored(root: &std::path::Path) {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return;
    }
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    if let Err(e) = pearl_git::ignore::offer(root, &mut input, &mut out) {
        eprintln!("ignore check: {e}");
    }
}

/// Draw the log's list as the surface would, and print it.
///
/// No terminal opens and no lease is taken: the log is read through the same
/// restore a resume uses, so a build under test can look at the state a
/// running PEARL holds while that PEARL keeps writing. This is how a change
/// to the surface is seen with the real list instead of a fixture.
fn render(path: PathBuf, root: PathBuf, width: u16, height: u16, part: &str) -> Result<()> {
    let root = absolute_root(root)?;
    let queue = Queue::new();
    pearl_agent::restore_queue_at(&path, &queue)
        .with_context(|| format!("reading {}", path.display()))?;
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let settings = pearl_agent::knobs("deepseek-flash", &house);
    let app = App::new(queue)
        .with_scope(Scope::new(&root))
        .with_settings(settings)
        .with_launch(base_url())
        .with_place(root, pearl_agent::RUNNER_POLICY)
        .with_net(Network::Loopback);
    let snapshot = pearl_ui::snapshot(&app, width, height);
    let text = pearl_ui::snapshot_text(&snapshot, part).map_err(anyhow::Error::msg)?;
    println!("{text}");
    Ok(())
}

/// Rewrite the log smaller and report the bytes saved.
fn compact(path: &std::path::Path) -> Result<()> {
    let mut store =
        pearl_log::Store::open(path).with_context(|| format!("opening {}", path.display()))?;
    let (before, after) = store.compact()?;
    println!(
        "{}: {} -> {} bytes ({:.0}% smaller)",
        path.display(),
        before,
        after,
        if before > 0 {
            (before.saturating_sub(after)) as f64 * 100.0 / before as f64
        } else {
            0.0
        }
    );
    Ok(())
}

/// Print what the log says about key use, then leave.
///
/// The report is deliberately dull: presses per key and their share, the keys
/// screen names that the log never saw, the presses that land on nothing the
/// screen names, and the lines this reader could not read. It never suggests a
/// deletion -- a key nobody pressed may be a key nobody could find, and only a
/// human reading the screen can tell those apart.
fn usage(path: &std::path::Path) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
            println!("no usage recorded: {} does not exist yet", path.display());
            return Ok(());
        }
        Err(why) => return Err(why).context("reading the log"),
    };
    let mut counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut launches = 0u64;
    let mut unread = 0u64;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            unread += 1;
            continue;
        };
        if entry.get("role").and_then(|r| r.as_str()) != Some("usage") {
            continue;
        }
        launches += 1;
        let pressed = entry
            .get("content")
            .and_then(|c| c.as_str())
            .and_then(|c| serde_json::from_str::<std::collections::BTreeMap<String, u64>>(c).ok());
        match pressed {
            Some(pressed) => {
                for (key, times) in pressed {
                    *counts.entry(key).or_insert(0) += times;
                }
            }
            None => unread += 1,
        }
    }
    if counts.is_empty() {
        println!("no usage recorded in this log");
        return Ok(());
    }
    let all: u64 = counts.values().sum();
    println!("keys, over {launches} launch(es)");
    for (key, times) in &counts {
        let share = *times as f64 * 100.0 / all as f64;
        println!("  {key:<8} {times:>6}  {share:>5.1}%");
    }
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let style = pearl_agent::knobs("deepseek-flash", &house).keys();
    let offered = pearl_ui::offered_keys(style, false);
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (group, key) in &offered {
        if counts.contains_key(key) {
            continue;
        }
        match groups.iter_mut().find(|(name, _)| name == group) {
            Some((_, keys)) => keys.push(key),
            None => groups.push((group, vec![key])),
        }
    }
    if groups.is_empty() {
        println!("every key the screen names was pressed");
    } else {
        println!("never pressed, among the keys the screen names");
        for (group, keys) in &groups {
            println!("  {group:<7} {}", keys.join(", "));
        }
    }
    let outside: Vec<&str> = counts
        .keys()
        .map(String::as_str)
        .filter(|pressed| !offered.iter().any(|(_, key)| key == *pressed))
        .collect();
    if !outside.is_empty() {
        println!("pressed, not a key the screen names: {}", outside.join(" "));
    }
    if unread > 0 {
        println!("{unread} line(s) could not be read");
    }
    Ok(())
}

/// Fetch rate cards, once, because the human asked for it.
///
/// Each house is read from its own published source: DeepSeek from its own
/// pricing page in CNY with Beijing peak hours, OpenRouter from its public
/// models endpoint in USD. The parsed cards are kept with their provenance so
/// a later reader sees exactly which house each price belongs to. A source
/// that cannot be parsed is skipped; a snapshot with no cards at all is
/// refused rather than written over one that worked.
async fn price_refresh() -> Result<()> {
    let dir = pearl_price::config_dir();
    let count = pearl_price::refresh_catalog(&dir)
        .await
        .context("refreshing the price snapshot")?;
    println!(
        "kept {count} rate card(s) from each house's own source in {}; refresh again when prices change",
        dir.join("prices.json").display()
    );
    Ok(())
}

/// Open the live surface: the default entry point.
///
/// One runner serves the queue on a background task; the surface keeps the
/// terminal and the same queue.
fn surface(
    path: PathBuf,
    root: PathBuf,
    resumed: bool,
    named: bool,
    policy: Policy,
    network: Network,
) -> Result<()> {
    let root = absolute_root(root)?;
    announce_no_sandbox(policy);
    check_ignored(&root);
    announce_large_log(&path);
    let queue = Queue::new();
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let settings = pearl_agent::knobs("deepseek-flash", &house);
    let cred = credential();
    let balance_slot: pearl_balance::Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let balance_signal = pearl_balance::Signal::default();
    let live = settings.clone();
    let fetcher = pearl_balance::Fetcher::new(
        balance_slot.clone(),
        balance_signal.clone(),
        std::sync::Arc::new(move || {
            let chosen = live.endpoint();
            let houses = Houses::new(base_url(), move || chosen.clone());
            let endpoint = houses.endpoint();
            let house = pearl_settings::catalog::house_of(&endpoint)
                .unwrap_or_else(|| String::from("local"));
            let key = houses.credential().map(|c| c.key);
            (house, key)
        }),
    );
    pearl_balance::spawn_driver(fetcher);
    let gauge = pearl_gauge::Gauge::new();
    let scope = Scope::new(&root);
    let feed = pearl_ui::SurfaceFeed::new();
    let reading: pearl_runner::SurfaceRead = {
        let feed = feed.clone();
        std::sync::Arc::new(move |part: &str| feed.read(part))
    };
    // Repository discovery reads `.gitmodules`; keep one list for both the
    // line chooser and the submodule auto-provisioning below.
    let line_repos = pearl_git::submodule::repositories(&root);
    let mut app = App::new(queue.clone())
        .with_line_repos(line_repos.clone())
        .with_scope(scope.clone())
        .with_settings(settings.clone())
        .with_launch(base_url())
        .with_gauge(gauge.clone())
        .with_balance_slot(balance_slot)
        .with_balance_signal(balance_signal)
        .with_place(root.clone(), policy)
        .with_net(network);
    if let Some(c) = &cred {
        app = app.with_provider(c.provider.clone());
    }
    app = app
        .with_suggested_endpoints(suggested_endpoints())
        .with_key_probe(|endpoint| {
            Houses::new(endpoint.to_string(), String::new)
                .credential()
                .is_some()
        })
        .with_clipboard(std::sync::Arc::new(pearl_clipboard::SystemClipboard));
    let kept = if resumed {
        None
    } else {
        pearl_agent::keep_before_fresh(&path).context("keeping the log before a fresh start")?
    };
    // The fresh launch replaces the queue, so the launch cleanup below runs
    // over an empty list. Reclaim the old run's empty merged worklines before
    // its list is dropped.
    let retired_before = if resumed {
        0
    } else {
        pearl_agent::cleanup_before_fresh(&path)
    };
    let (store, resumed) = match pearl_agent::log_with_policy(&path, resumed, policy, network) {
        Ok(store) => (store, resumed),
        Err(pearl_log::StoreError::Nothing { .. }) if resumed && named => {
            return Err(no_log(&path));
        }
        Err(pearl_log::StoreError::Nothing { .. }) if resumed => (
            pearl_agent::log_with_policy(&path, false, policy, network)
                .context("opening a fresh log")?,
            false,
        ),
        Err(e) => return Err(e).context("opening the log"),
    };
    {
        // Reading the bills back off the log walks every record the last run
        // wrote, which grows with the log; it runs beside the surface so the
        // first frame does not wait for it, and the meter fills on the first
        // frame after the read lands.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        gauge.begin_seed();
        let store = store.clone();
        let writer = gauge.clone();
        let spawned = std::thread::Builder::new()
            .name(String::from("pearl-bills"))
            .spawn(move || {
                // Parse and seed in bounded chunks: a night's log has thousands
                // of bills, and collecting every content string and every Bill
                // before seeding held the ledger twice while the surface read
                // it. The chunk is drained into the gauge, so its allocation is
                // reused for the next batch.
                let mut chunk: Vec<pearl_cost::Bill> = Vec::with_capacity(512);
                let _ = store.for_each_content(pearl_log::Role::Bill, &mut |content| {
                    if let Ok(bill) = serde_json::from_str::<pearl_cost::Bill>(&content) {
                        chunk.push(bill);
                        if chunk.len() == 512 {
                            writer.seed_bills_chunk(chunk.drain(..));
                        }
                    }
                });
                writer.seed_bills_chunk(chunk.drain(..));
                writer.finish_seed();
            });
        if spawned.is_err() {
            gauge.seed_bills(&[], now);
        }
    }
    if let Some(snapshot) = pearl_price::load_snapshot(&pearl_price::snapshot_path()) {
        app = app.with_cards(snapshot.cards);
    }
    match pearl_agent::ground(&store, &root, policy, network) {
        Ok(_) => {}
        Err(e) => app.notice = Some(format!("the ground could not be written: {e}")),
    }
    if let Some(kept) = kept {
        let said = format!(
            "fresh: the run before this mark is kept at {}; `--log` it to go back",
            kept.display()
        );
        app.notice = Some(match app.notice.take() {
            Some(problem) => format!("{problem}; {said}"),
            None => said,
        });
    }
    if retired_before > 0 {
        let said = format!("cleaned up {retired_before} empty merged line(s) from the run before");
        app.notice = Some(match app.notice.take() {
            Some(prev) => format!("{prev}; {said}"),
            None => said,
        });
    }
    if resumed {
        match pearl_agent::restore_queue(&store, &queue) {
            Ok(Some(count)) if count > 0 => {
                app.notice = Some(format!(
                    "restored {count} task(s) from the last run; none of them run until you say so",
                ));
            }
            Ok(_) => {}
            Err(e) => app.notice = Some(format!("the last queue could not be read: {e}")),
        }
    }
    let added_lines = pearl_agent::auto_lines(&queue, &line_repos);
    if added_lines > 0 {
        app.notice = Some(match app.notice.take() {
            Some(prev) => format!("{prev}; auto-discovered {added_lines} submodule line(s)"),
            None => format!("auto-discovered {added_lines} submodule line(s); use l to choose"),
        });
    }
    let retired_lines = pearl_agent::cleanup_empty_lines(&queue);
    if retired_lines > 0 {
        app.notice = Some(match app.notice.take() {
            Some(prev) => format!("{prev}; cleaned up {retired_lines} empty merged line(s)"),
            None => format!("cleaned up {retired_lines} empty merged line(s)"),
        });
    }
    pearl_agent::watch_queue(queue.clone(), store.clone());
    let (halter, runner_handle) = pearl_agent::spawn_runner_with_surface(
        root.clone(),
        queue.clone(),
        houses(&settings),
        store.clone(),
        settings.clone(),
        gauge.clone(),
        scope,
        policy,
        network,
        reading,
    );
    let saved = settings.clone();
    let save = move || {
        saved
            .save(pearl_agent::config_path())
            .map(|()| pearl_agent::config_path().display().to_string())
            .map_err(|e| e.to_string())
    };
    let mut usage_store = store.clone();
    let saved_queue = queue.clone();
    let done = move |app: &pearl_ui::App| {
        let _ = usage_store.append(pearl_log::Role::Usage, app.usage_json());
        if let Ok(mut journal) = pearl_log::StateLog::open(usage_store.state_path()) {
            let _ = journal.apply(&saved_queue.log_snapshot());
        }
    };
    let halt = {
        let halter = halter.clone();
        move || {
            let _ = halter.send(true);
        }
    };
    let runner_done = {
        let handle = runner_handle;
        move || handle.is_finished()
    };
    let ran = pearl_ui::run_with_stop(&mut app, save, done, feed, halt, runner_done)
        .context("running the queue surface");
    let _ = halter.send(true);
    ran
}

/// The router the loop asks through. DeepSeek unless `PEARL_BASE_URL` names
/// another OpenAI-compatible one, and whichever endpoint the chosen candidate
/// names once the human chooses one: the endpoint is part of the choice, so it
/// is read per request rather than fixed at launch.
fn houses(settings: &pearl_settings::Settings) -> Client<impl Fn() -> String + use<>> {
    let live = settings.clone();
    Client::new(Protocol::OpenAiChatCompletions, base_url(), move || {
        // A row that named its own endpoint (a oneshot model whose candidate
        // lives at another house) wins for the request in flight; everything
        // else goes where the chosen candidate points.
        pearl_runtime::current_endpoint().unwrap_or_else(|| live.endpoint())
    })
}

/// The addresses the human already holds a key for, completed with the
/// vendor's own path. A machine in authinfo is a place they can send to; the
/// path after it is the vendor's, and remembering it is not their job.
fn suggested_endpoints() -> Vec<String> {
    let Some(path) = pearl_provider::auth::default_path() else {
        return Vec::new();
    };
    pearl_provider::auth::machines(&path)
        .iter()
        .filter_map(|host| pearl_settings::catalog::base_for_host(host))
        .collect()
}

/// The endpoint's base URL, whether or not a key was found for it.
fn base_url() -> String {
    match std::env::var("PEARL_BASE_URL") {
        Ok(url) if !url.is_empty() => url.trim().to_string(),
        _ => String::from("https://api.deepseek.com"),
    }
}

/// Resolve the key at use: the environment for this run, else the authinfo line
/// that names this machine. The same `Houses` the loop holds does the reading,
/// so the house shown at launch and the key a request finds cannot disagree --
/// and a machine with only a variable and no authinfo still names its house.
fn credential() -> Option<pearl_provider::auth::Credential> {
    Houses::new(base_url(), base_url).credential()
}

/// Say how long a very large log may take to read before the screen opens.
///
/// The first history read indexes the whole file once; a multi-gigabyte log
/// pauses the launch while that happens, and silence during the pause reads as
/// a hang. The estimate uses the measured ~125 MB/s restore rate with margin.
fn announce_large_log(path: &std::path::Path) {
    const LARGE_LOG_BYTES: u64 = 128 * 1024 * 1024;
    const READ_BYTES_PER_SECOND: u64 = 120 * 1024 * 1024;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() < LARGE_LOG_BYTES {
        return;
    }
    let mb = meta.len() / (1024 * 1024);
    let seconds = meta.len().div_ceil(READ_BYTES_PER_SECOND).max(1);
    eprintln!(
        "log {} is {mb} MB: reading its history can take about {seconds} s before the screen opens",
        path.display()
    );
}

/// The launch a human asked to carry on, at a file that holds nothing to carry.
///
/// A path they named is a promise that something is already written there. The
/// default may open in an empty directory -- that is how a first run starts --
/// but a named file that is missing (or empty) is a typo, a wrong tree, or the
/// wrong moment, and it has to be said rather than answered with a new
/// conversation in a place they were not looking.
fn no_log(path: &std::path::Path) -> anyhow::Error {
    if path.exists() {
        anyhow::anyhow!(
            "no conversation in {}; `--fresh` starts one",
            path.display()
        )
    } else {
        anyhow::anyhow!("no log at {}; `--fresh` starts one", path.display())
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    task: String,
    model: String,
    log: PathBuf,
    root: PathBuf,
    resumed: bool,
    named: bool,
    policy: Policy,
    network: Network,
) -> Result<()> {
    let root = absolute_root(root)?;
    announce_no_sandbox(policy);
    check_ignored(&root);
    announce_large_log(&log);
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let settings = pearl_agent::knobs(&model, &house);
    let provider = houses(&settings);
    let kept = if resumed {
        None
    } else {
        pearl_agent::keep_before_fresh(&log).context("keeping the log before a fresh start")?
    };
    let retired_before = if resumed {
        0
    } else {
        pearl_agent::cleanup_before_fresh(&log)
    };
    let store = match pearl_agent::log_with_policy(&log, resumed, policy, network) {
        Ok(store) => store,
        Err(pearl_log::StoreError::Nothing { .. }) if resumed && named => {
            return Err(no_log(&log));
        }
        Err(pearl_log::StoreError::Nothing { .. }) if resumed => {
            pearl_agent::log_with_policy(&log, false, policy, network)
                .context("opening a fresh log")?
        }
        Err(e) => return Err(e).context("opening the log"),
    };
    pearl_agent::ground(&store, &root, policy, network).ok();
    if let Some(kept) = kept {
        eprintln!(
            "fresh: the run before this mark is kept at {}; `--log` it to go back",
            kept.display()
        );
    }
    if retired_before > 0 {
        eprintln!("cleaned up {retired_before} empty merged line(s) from the run before");
    }
    let queue = Queue::new();
    let (id, _) = queue.place(Request::task(task), Position::Last)?;
    let mut runner = Runner::new(queue.clone(), provider, store, model)
        .with_settings(settings.clone())
        .with_tools(root, policy)
        .with_net(network);
    runner.run().await.context("running the queue")?;
    if let Some(said) = pearl_agent::spoken(&queue, id) {
        println!("{said}");
    }
    pearl_agent::keep(&queue, runner.log().clone());
    Ok(())
}
