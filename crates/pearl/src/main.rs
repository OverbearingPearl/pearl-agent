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

use std::path::PathBuf;

use anyhow::{Context, Result};
use pearl_core::{Position, Queue, Request};
use pearl_protocols::{Client, Protocol};
use pearl_provider::Houses;
use pearl_runner::{Policy, Runner};
use pearl_sandbox::Network;
use pearl_tools::Scope;
use pearl_tui::App;

#[tokio::main]
async fn main() -> Result<()> {
    let plan = match pearl_agent::plan(std::env::args()) {
        Ok(plan) => plan,
        Err(e) => e.exit(),
    };
    match plan {
        pearl_agent::Plan::Run {
            task,
            model,
            log,
            root,
            resumed,
            named,
            network,
        } => run(task, model, log, root, resumed, named, network).await,
        pearl_agent::Plan::Surface {
            log,
            root,
            resumed,
            named,
            network,
        } => surface(log, root, resumed, named, network),
        pearl_agent::Plan::Render {
            log,
            root,
            width,
            height,
            part,
        } => render(log, root, width, height, &part),
        pearl_agent::Plan::Usage { log } => usage(&log),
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
    pearl_tools::worktree::require(&path).map_err(anyhow::Error::new)?;
    Ok(path)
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
    let settings = pearl_agent::knobs("deepseek-chat", &house);
    let app = App::new(queue)
        .with_scope(Scope::new(&root))
        .with_settings(settings)
        .with_launch(base_url())
        .with_place(root, pearl_agent::RUNNER_POLICY)
        .with_net(Network::Loopback);
    let snapshot = pearl_tui::snapshot(&app, width, height);
    let text = pearl_tui::snapshot_text(&snapshot, part).map_err(anyhow::Error::msg)?;
    println!("{text}");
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
    // Read, never open: a report must not claim the directory, or a PEARL
    // running in another window would be refused for a look at its log.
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
            // A line nobody could read is said out loud: a key called unpressed
            // may be a key whose count was on the line that was torn.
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
            // A line this reader cannot parse is said out loud: a key reported
            // as never pressed may simply be a line nobody read.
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
    // The other half: the keys the screen names and this log never saw, by the
    // group the screen puts them in. Read from the surface's own tables, so the
    // report names what is offered rather than what someone remembered.
    // The row this machine would print: the same config file a launch reads,
    // so a key the human's own style spells is not reported as one the row
    // lacks. The terminal answers nothing here -- a report opens no screen --
    // and a legacy encoding is the smaller, surer set.
    //
    // Asked, not guessed: `keys_capable` writes a query to the terminal and
    // reads the answer back off `/dev/tty`, which is how a report comes to
    // stop a shell that ran it in the background -- the read is the one a
    // process group without the terminal is not allowed to make. A report
    // says what the row names without asking the row's owner anything.
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let style = pearl_agent::knobs("deepseek-chat", &house).keys();
    let offered = pearl_tui::offered_keys(style, false);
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
    // And the presses that answer nothing the screen names: the editors' own
    // keys, a chord counted by the letter, and a stray key that hit no arm.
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
/// terminal and the same queue. The aside answerer is a second handle on the
/// log -- a reader, never a writer -- because a side question must not
/// wait behind the task in flight.
fn surface(
    path: PathBuf,
    root: PathBuf,
    resumed: bool,
    named: bool,
    network: Network,
) -> Result<()> {
    let root = absolute_root(root)?;
    announce_large_log(&path);
    let queue = Queue::new();
    // One set of knobs for the surface, the runner and the aside: a change at
    // the keyboard is in force for the next request, not the next process.
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let settings = pearl_agent::knobs("deepseek-chat", &house);
    let cred = credential();
    // A balance is fetched off the loop. The fetcher owns the target, the
    // one-in-flight rule and the generation guard; the surface only reads its
    // slot while drawing. Changing the selected row changes the target, and a
    // late answer from the old house is dropped rather than shown (ADR 98).
    let balance_slot: pearl_balance::Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let balance_signal = pearl_balance::Signal::default();
    let live = settings.clone();
    let fetcher = pearl_balance::Fetcher::new(
        balance_slot.clone(),
        balance_signal.clone(),
        std::sync::Arc::new(move || {
            let chosen = live.endpoint();
            let houses = Houses::new(base_url(), move || chosen.clone());
            // House and key must come from the same address. A row with no
            // endpoint of its own speaks to the launch base; deriving the
            // house from the empty string would name it `local` and hide a
            // balance the launch base can answer.
            let endpoint = houses.endpoint();
            let house =
                pearl_core::catalog::house_of(&endpoint).unwrap_or_else(|| String::from("local"));
            let key = houses.credential().map(|c| c.key);
            (house, key)
        }),
    );
    pearl_balance::spawn_driver(fetcher);
    let gauge = pearl_core::Gauge::new();
    let scope = Scope::new(&root);
    // The live reading a task can ask for: the loop publishes each frame,
    // and the runner's `surface` tool reads the last one.
    let feed = pearl_tui::SurfaceFeed::new();
    let reading: pearl_runner::SurfaceRead = {
        let feed = feed.clone();
        std::sync::Arc::new(move |part: &str| feed.read(part))
    };
    let mut app = App::new(queue.clone())
        .with_scope(scope.clone())
        .with_settings(settings.clone())
        .with_launch(base_url())
        .with_gauge(gauge.clone())
        .with_balance_slot(balance_slot)
        .with_balance_signal(balance_signal)
        .with_place(root.clone(), pearl_agent::RUNNER_POLICY)
        .with_net(network);
    if let Some(c) = &cred {
        app = app.with_provider(c.provider.clone());
    }
    // The list says which rows can be paid for. Asking is the provider's
    // business, so the surface is handed the question rather than the answer.
    app = app
        .with_suggested_endpoints(suggested_endpoints())
        .with_key_probe(|endpoint| {
            Houses::new(endpoint.to_string(), String::new)
                .credential()
                .is_some()
        })
        // Paste keys and yank mirroring ask the one shared system clipboard.
        // Installed at launch so a story can install fixed values instead and
        // never touch a real one (ADR 110).
        .with_clipboard(std::sync::Arc::new(pearl_clipboard::SystemClipboard));
    // Coming back to a directory carries on with it; only `--fresh` begins
    // again. A directory with nothing in it is a beginning either way.
    //
    // A fresh start hides every run before its mark from the view: the file
    // is append-only, but nothing reads across the mark, so the way back is a
    // file rather than a repair. Keep the one being left, and name it.
    let kept = if resumed {
        None
    } else {
        pearl_agent::keep_before_fresh(&path).context("keeping the log before a fresh start")?
    };
    let (store, resumed) = match pearl_agent::log(&path, resumed, network) {
        Ok(store) => (store, resumed),
        Err(pearl_log::StoreError::Nothing { .. }) if resumed && named => {
            return Err(no_log(&path));
        }
        Err(pearl_log::StoreError::Nothing { .. }) if resumed => (
            pearl_agent::log(&path, false, network).context("opening a fresh log")?,
            false,
        ),
        Err(e) => return Err(e).context("opening the log"),
    };
    // Bills from earlier launches are still money spent in this directory.
    // Only stamped ones can join a window: an old bill with no time is a
    // number nobody can place, and is left in the log rather than guessed at.
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let bills: Vec<pearl_core::Bill> = store
            .contents_of(pearl_log::Role::Bill)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|content| serde_json::from_str(&content).ok())
            .collect();
        gauge.seed_bills(&bills, now);
    }
    // A price snapshot is read, never fetched here. Refreshing cards is an
    // explicit act (ADR 87); a launch must not reach the network to draw a
    // number on the status line. The whole snapshot is handed to the surface,
    // which picks the card for the selected row at draw time: a house is
    // priced only by cards that name it, and `m`/`M` cannot leave an old
    // model's price on the line.
    if let Some(snapshot) = pearl_price::load_snapshot(&pearl_price::snapshot_path()) {
        app = app.with_cards(snapshot.cards);
    }
    // The ground, said once: what the model may touch is a promise the header
    // prints and the OS enforces, and a model that has to probe for it pays
    // for the answer with rounds.
    match pearl_agent::ground(&store, &root, pearl_agent::RUNNER_POLICY, network) {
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
    // The list is a projection of the same log: carrying on puts the last
    // run's queue back, with everything unfinished held so nothing is spent by
    // coming back.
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
        pearl_tui::prime_worktree_labels(&queue);
    }
    pearl_agent::watch_queue(queue.clone(), store.clone());
    // The aside reads the log; it never appends, so a clone of the store is a
    // second reader rather than a second writer.
    let aside = Runner::new(
        queue.clone(),
        houses(&settings),
        store.clone(),
        settings.model(),
    )
    .with_settings(settings.clone())
    // The aside is billed like any other round: it has to charge the same
    // gauge the surface reads, or the directory total excludes a charge the
    // aside line still shows.
    .with_gauge(gauge.clone());
    // One ledger of takeable writes: the runner records, the keyboard undoes.
    let ops = pearl_tools::Ops::new();
    let (halter, runner_handle) = pearl_agent::spawn_runner_with_surface(
        root.clone(),
        queue.clone(),
        houses(&settings),
        store.clone(),
        settings.clone(),
        ops.clone(),
        gauge.clone(),
        scope,
        network,
        reading,
    );
    let undo_ops = ops.clone();
    // The row is the unit: a surface has a row in hand, not an op id, and the
    // ops of one row write over each other (ADR 66).
    let undo = move |row: pearl_core::NodeId| {
        undo_ops
            .take_back(&row.to_string())
            .map(|undone| {
                format!(
                    "taken back: {} path(s) restored{}",
                    undone.paths,
                    undone.note()
                )
            })
            .map_err(|e| e.to_string())
    };
    // The aside waits off the loop. Called here, `btw` held every key and
    // every frame behind one round trip, which is the freeze a side question is
    // meant not to cause; called from a task, the loop keeps drawing the
    // countdown and Esc keeps meaning something. The channel is the contract --
    // the asker hands back where the answer will land, and the loop polls it
    // once a frame -- and the task's own handle is the rest of it: dropping the
    // reply aborts the task, so Escape recalls the ask instead of only ending
    // the wait.
    //
    // Shared rather than moved, because the runner is the same reader between
    // questions; a lock is enough since the surface allows one aside at a time.
    // An aborted task drops its guard where it stood, so the next question
    // never waits on a lock held by a task that is gone.
    let aside = std::sync::Arc::new(tokio::sync::Mutex::new(aside));
    let answer = move |question: &str| -> Result<pearl_tui::Reply, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let aside = aside.clone();
        let question = question.to_string();
        let task = tokio::spawn(async move {
            let asked = {
                let mut aside = aside.lock().await;
                aside.btw(&question).await.map_err(|e| e.to_string())
            };
            // A closed receiver is Escape: nobody is waiting, and the answer is
            // thrown away rather than shown against a question that is gone.
            let _ = tx.send(asked.map(|(text, cost)| pearl_tui::Answered {
                text,
                cost: Some(cost),
            }));
        });
        Ok(pearl_tui::Reply::new(rx, move || task.abort()))
    };
    let saved = settings.clone();
    let save = move || {
        saved
            .save(pearl_agent::config_path())
            .map(|()| pearl_agent::config_path().display().to_string())
            .map_err(|e| e.to_string())
    };
    let file_ops = ops.clone();
    let files = move |tasks: &[String]| -> Result<String, String> {
        Ok(file_ops
            .report(tasks)
            .unwrap_or_else(|| String::from("nothing yet: this task has not touched a file")))
    };
    let mut usage_store = store.clone();
    let saved_queue = queue.clone();
    let done = move |app: &pearl_tui::App| {
        let _ = usage_store.append(pearl_log::Role::Usage, app.usage_json());
        // The list is written before the terminal is handed back, so a quit
        // never loses the last key edit or a pending merge request.
        let _ = usage_store.append_queue(saved_queue.snapshot());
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
    let ran = pearl_tui::run_with_stop(
        &mut app,
        answer,
        undo,
        save,
        files,
        done,
        feed,
        halt,
        runner_done,
    )
    .context("running the queue surface");
    let _ = halter.send(true);
    ran
}

/// The router the loop asks through. DeepSeek unless `PEARL_BASE_URL` names
/// another OpenAI-compatible one, and whichever endpoint the chosen candidate
/// names once the human chooses one: the endpoint is part of the choice, so it
/// is read per request rather than fixed at launch.
fn houses(settings: &pearl_core::Settings) -> Client<impl Fn() -> String + use<>> {
    let live = settings.clone();
    Client::new(Protocol::OpenAiChatCompletions, base_url(), move || {
        live.endpoint()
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
        .filter_map(|host| pearl_core::catalog::base_for_host(host))
        .collect()
}

/// The endpoint's base URL, whether or not a key was found for it.
fn base_url() -> String {
    match std::env::var("PEARL_BASE_URL") {
        Ok(url) if !url.is_empty() => url.trim().to_string(),
        // DeepSeek takes its requests at `/chat/completions` on either base;
        // the bare one is what they document first, and what the picker's
        // published list names, so the launch endpoint is not offered twice.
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
    network: Network,
) -> Result<()> {
    let root = absolute_root(root)?;
    announce_large_log(&log);
    let house = pearl_provider::auth::provider_name(&pearl_provider::auth::host_of(&base_url()));
    let settings = pearl_agent::knobs(&model, &house);
    let provider = houses(&settings);
    let kept = if resumed {
        None
    } else {
        pearl_agent::keep_before_fresh(&log).context("keeping the log before a fresh start")?
    };
    let store = match pearl_agent::log(&log, resumed, network) {
        Ok(store) => store,
        Err(pearl_log::StoreError::Nothing { .. }) if resumed && named => {
            return Err(no_log(&log));
        }
        Err(pearl_log::StoreError::Nothing { .. }) if resumed => {
            pearl_agent::log(&log, false, network).context("opening a fresh log")?
        }
        Err(e) => return Err(e).context("opening the log"),
    };
    pearl_agent::ground(&store, &root, Policy::WorkspaceWrite, network).ok();
    if let Some(kept) = kept {
        eprintln!(
            "fresh: the run before this mark is kept at {}; `--log` it to go back",
            kept.display()
        );
    }
    let queue = Queue::new();
    // The same door the surface uses, so `pearl run ""` says what is missing
    // rather than running a request with no question in it.
    let (id, _) = queue.place(Request::task(task), Position::Last)?;
    let mut runner = Runner::new(queue.clone(), provider, store, model)
        .with_settings(settings.clone())
        .with_tools(root, Policy::WorkspaceWrite)
        .with_net(network);
    runner.run().await.context("running the queue")?;
    // The row's words, not the newest entry: a settled row's newest entry is
    // its bill, and a command that prints a price has not answered anything.
    if let Some(said) = pearl_agent::spoken(&queue, id) {
        println!("{said}");
    }
    pearl_agent::keep(&queue, runner.log().clone());
    Ok(())
}
