//! Stories for what a launch carries: a conversation, or the one it resumed.
//!
//! The log file is every run in a directory. What a request carries is the
//! conversation this launch began, because a queue that starts empty and a
//! context that starts full is the muddiness a person feels as "it remembers
//! the wrong thing".

use std::path::Path;

use pearl_sandbox::{Network, Policy};
use rstest::{fixture, rstest};
use tempfile::TempDir;

/// Given a fresh directory for a log file.
#[fixture]
fn dir() -> TempDir {
    TempDir::new().unwrap()
}

/// A log file that an earlier run wrote, with its own launch mark.
fn earlier(path: &Path) {
    let mut store = pearl_log::Store::open(path).unwrap();
    store.append_launch("").unwrap();
    store
        .append(pearl_log::Role::User, "last week's task")
        .unwrap();
    store
        .append(pearl_log::Role::Assistant, "last week's answer")
        .unwrap();
}

/// What the model would be sent: the view of the log, as the wire reads it.
fn carried(path: &Path, resumed: bool) -> Vec<String> {
    let store = pearl_agent::log(path, resumed, Network::Loopback).unwrap();
    pearl_runner::replay(&pearl_log::view(&store.read().unwrap()))
        .into_iter()
        .map(|m| m.content)
        .collect()
}

#[rstest]
fn given_a_log_file_from_an_earlier_run_when_a_launch_opens_it_then_the_conversation_is_empty(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    earlier(&path);
    let sent = carried(&path, false);
    assert!(sent.is_empty(), "a launch carried an earlier run: {sent:?}");
}

#[rstest]
fn given_a_log_file_from_an_earlier_run_when_a_resume_opens_it_then_the_conversation_is_that_run(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    earlier(&path);
    let sent = carried(&path, true);
    assert_eq!(sent, ["last week's task", "last week's answer"]);
}

#[rstest]
fn given_a_log_file_from_an_earlier_run_when_a_launch_opens_it_then_the_file_keeps_that_run(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    earlier(&path);
    let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let kept: Vec<String> = store
        .read()
        .unwrap()
        .into_iter()
        .map(|e| e.content)
        .collect();
    assert!(
        kept.iter().any(|c| c == "last week's answer"),
        "the earlier run was dropped from the file: {kept:?}"
    );
}

#[rstest]
fn given_a_fresh_start_after_an_empty_merged_workline_when_it_cleans_then_the_line_and_worktree_are_gone()
 {
    use pearl_core::{Position, Queue, Request};

    let dir = pearl_git::testkit::repo();
    let path = dir.path().join("pearl-log.jsonl");
    let line_worktree = pearl_git::testkit::worktree(&dir, "line-b");
    let queue = Queue::new();
    let repo_text = dir.path().to_string_lossy().to_string();
    queue.set_default_line(
        &repo_text,
        &repo_text,
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    queue.add_line(pearl_core::Line::new(
        "line-b",
        repo_text.clone(),
        line_worktree.to_string_lossy(),
        "line-b",
        "",
        true,
    ));
    {
        let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
        pearl_agent::keep(&queue, store);
    }

    assert_eq!(
        pearl_agent::cleanup_before_fresh(&path),
        1,
        "the fresh start kept the old run's empty merged workline"
    );
    assert!(
        !line_worktree.exists(),
        "the old line's worktree stayed after a fresh start"
    );
    assert!(
        !pearl_git::worktree::branch_exists(dir.path(), "line-b"),
        "the old line's branch stayed after a fresh start"
    );

    // A workline with a row stays: `--fresh` drops the row, not the checkout
    // the human may still have work in.
    let used_worktree = pearl_git::testkit::worktree(&dir, "line-used");
    let used_queue = Queue::new();
    used_queue.set_default_line(
        &repo_text,
        &repo_text,
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    let used = used_queue.add_line(pearl_core::Line::new(
        "line-used",
        repo_text,
        used_worktree.to_string_lossy(),
        "line-used",
        "",
        true,
    ));
    used_queue
        .place(Request::task("still here").with_line(used), Position::Last)
        .unwrap();
    let second = dir.path().join("second.jsonl");
    {
        let store = pearl_agent::log(&second, false, Network::Loopback).unwrap();
        pearl_agent::keep(&used_queue, store);
    }
    assert_eq!(
        pearl_agent::cleanup_before_fresh(&second),
        0,
        "the fresh start retired a workline that still held a row"
    );
    assert!(
        used_worktree.exists(),
        "the fresh start removed a worktree that still held a row"
    );
    for other in [&used_worktree] {
        let text = other.to_string_lossy().to_string();
        let _ = pearl_git::testkit::git_out(dir.path(), &["worktree", "remove", "--force", &text]);
    }
}

#[rstest]
fn given_a_path_nothing_was_ever_written_to_when_it_is_resumed_then_it_says_so() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nothing.jsonl");
    let refused = pearl_agent::log(&path, true, Network::Loopback);
    assert!(
        refused.is_err(),
        "an empty file was resumed into a fresh log without a word"
    );
    let said = refused
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        said.contains("nothing to resume"),
        "the refusal does not name the problem: {said}"
    );
    assert!(
        !path.exists(),
        "the refusal created the file it refused to read"
    );
}

#[rstest]
fn given_a_log_a_night_old_when_it_is_resumed_then_it_opens() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    pearl_agent::log(&path, false, Network::Loopback).unwrap();
    assert!(
        pearl_agent::log(&path, true, Network::Loopback).is_ok(),
        "a written log was refused"
    );
}

#[rstest]
fn given_a_run_that_left_a_list_when_it_is_resumed_then_the_queue_comes_back_held() {
    use pearl_core::{NodeState, Queue};

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    {
        let queue = Queue::new();
        queue.append("write the parser");
        queue.append("run the suite");
        let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
        store.append_queue(queue.snapshot()).unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let queue = Queue::new();
    let held = pearl_agent::restore_queue(&store, &queue).unwrap();

    assert_eq!(
        held,
        Some(2),
        "the restored list is not the one that was left"
    );
    assert_eq!(queue.len(), 2);
    assert!(
        queue
            .view()
            .iter()
            .all(|task| task.held && task.state == NodeState::Queued)
    );
}

#[rstest]
fn given_a_list_edited_at_the_keyboard_when_nothing_ran_then_the_log_still_has_it() {
    use pearl_core::Queue;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let queue = Queue::new();
    queue.append("a task typed and never run");
    store.append_queue(queue.snapshot()).unwrap();
    assert!(
        store
            .last_queue()
            .unwrap()
            .unwrap()
            .contains("a task typed and never run")
    );
}

#[rstest]
fn given_a_second_window_on_one_directory_when_it_opens_then_it_is_told_the_directory_is_taken() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("busy.jsonl");
    let _first = pearl_agent::log(&path, false, Network::Loopback).unwrap();

    let second = pearl_agent::log(&path, false, Network::Loopback);

    let said = second.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(said.contains("one window per directory"), "{said}");
    assert!(
        said.contains("busy.lock"),
        "the words do not name the file to remove: {said}"
    );
}

#[rstest]
fn given_a_last_run_that_left_a_list_when_a_fresh_launch_reads_it_then_the_list_belongs_to_the_old_run()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("old.jsonl");
    {
        let mut first = pearl_agent::log(&path, false, Network::Loopback).unwrap();
        first.append_queue(r#"{"nodes":{},"roots":[]}"#).unwrap();
    }
    let fresh = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    assert_eq!(
        fresh.last_queue().unwrap(),
        None,
        "a fresh launch read the run before it"
    );
}

#[rstest]
fn given_a_claim_left_by_a_window_that_died_when_the_next_one_opens_then_it_is_cleared() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("killed.jsonl");
    std::fs::write(path.with_extension("lock"), "999999\n").unwrap();

    let opened = pearl_agent::log(&path, false, Network::Loopback);

    assert!(
        opened.is_ok(),
        "a claim nobody holds kept the next window out: {:?}",
        opened.err().map(|e| e.to_string())
    );
}

#[rstest]
fn given_a_claim_that_names_no_process_when_the_next_one_opens_then_it_is_told_the_directory_is_taken()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("half.jsonl");
    std::fs::write(path.with_extension("lock"), "a line nobody fini\n").unwrap();

    let opened = pearl_agent::log(&path, false, Network::Loopback);

    let said = opened.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        said.contains("one window per directory"),
        "a claim it could not read was cleared: {said}"
    );
    assert!(
        said.contains("half.lock"),
        "the words do not name the file to remove: {said}"
    );
}

#[rstest]
fn given_a_new_conversation_when_the_ground_is_written_then_the_model_is_told_where_writes_land() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("ground.jsonl");
    let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();

    let wrote =
        pearl_agent::ground(&store, &root, pearl_agent::RUNNER_POLICY, Network::Loopback).unwrap();

    assert!(wrote, "the ground was not written");
    let shown = store.read().unwrap();
    let said = shown
        .iter()
        .find(|e| e.content.contains("You are a coding agent"))
        .map(|e| e.content.clone())
        .expect("the conversation does not carry FreeHand's statement");
    assert!(
        said.contains(&root.display().to_string()),
        "the transcript path under the root is missing: {said}"
    );
    assert!(
        said.contains(
            "Tools: read, look, search, edit, write, bash, commit, ask, request_image, skill."
        ),
        "{said}"
    );
}

#[rstest]
fn given_a_conversation_that_already_says_the_ground_when_it_is_written_again_then_nothing_is_added()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("once.jsonl");
    let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    pearl_agent::ground(
        &store,
        dir.path(),
        pearl_agent::RUNNER_POLICY,
        Network::Loopback,
    )
    .unwrap();

    let again = pearl_agent::ground(
        &store,
        dir.path(),
        pearl_agent::RUNNER_POLICY,
        Network::Loopback,
    )
    .unwrap();

    assert!(!again, "the ground was written a second time");
}

#[rstest]
fn given_a_message_that_asks_for_no_work_when_the_ground_is_written_then_it_says_the_answer_needs_no_tool()
 {
    let dir = TempDir::new().unwrap();
    let store =
        pearl_agent::log(&dir.path().join("ground.jsonl"), false, Network::Loopback).unwrap();

    pearl_agent::ground(
        &store,
        dir.path(),
        pearl_agent::RUNNER_POLICY,
        Network::Loopback,
    )
    .unwrap();

    let said = store
        .read()
        .unwrap()
        .iter()
        .find(|e| e.content.contains("You are a coding agent"))
        .map(|e| e.content.clone())
        .expect("the conversation does not carry FreeHand's statement");
    assert!(
        said.contains("reply without calling a tool"),
        "the model is not told how a task ends: {said}"
    );
    assert!(
        said.contains("efficiently and accurately"),
        "the model is not told to act efficiently: {said}"
    );
}

#[rstest]
fn given_a_log_whose_ground_was_written_by_an_older_build_when_it_is_opened_then_the_current_ground_is_written()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("older.jsonl");
    let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    {
        use pearl_log::Role;
        store
            .clone()
            .append(
                Role::System,
                "You work inside /tmp/moved. This launch does not write files.",
            )
            .unwrap();
    }

    let wrote = pearl_agent::ground(
        &store,
        dir.path(),
        pearl_agent::RUNNER_POLICY,
        Network::Loopback,
    )
    .unwrap();

    assert!(wrote, "the log kept the words it was born with");
    let shown = store.read().unwrap();
    let grounds: Vec<&pearl_log::Entry> = shown
        .iter()
        .filter(|e| e.role == pearl_log::Role::System)
        .collect();
    assert_eq!(grounds.len(), 2, "the log lost or multiplied its ground");
    let current = grounds[1].content.clone();
    assert!(
        current.contains("You are a coding agent")
            && current.contains("reply without calling a tool"),
        "the newest ground is not the current one: {current}"
    );
}

/// A provider that thought before answering, and was billed for it.
struct Spender;

impl pearl_provider::Provider for Spender {
    async fn stream(
        &self,
        _request: pearl_provider::CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<pearl_provider::Completion, pearl_provider::ProviderError> {
        let mut done = pearl_provider::Completion::text("the parser is written", "mock");
        done.reasoning = Some("I will read the grammar first".to_string());
        done.usage = pearl_provider::Usage {
            prompt_tokens: 864,
            completion_tokens: 199,
            ..Default::default()
        };
        Ok(done)
    }
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_answered_and_spent_when_the_window_is_reopened_then_the_report_comes_back()
 {
    use pearl_core::Queue;
    use pearl_settings::Settings;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    {
        let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
        let mut runner = pearl_runner::Runner::new(Queue::new(), Spender, store, "mock")
            .with_settings(Settings::new("mock"));
        runner.queue.append("write the parser");
        runner.run().await.unwrap();
        runner
            .log()
            .clone()
            .append_queue(runner.queue.snapshot())
            .unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let back = Queue::new();
    pearl_agent::restore_queue(&store, &back).unwrap();
    let view = back.view();
    let row = view
        .iter()
        .find(|task| task.title == "write the parser")
        .expect("the task did not come back");

    assert_eq!(row.result.as_deref(), Some("the parser is written"));
    assert_eq!(
        row.reasoning.as_deref(),
        Some("I will read the grammar first"),
        "the thinking beside the answer did not come back"
    );
    assert_eq!(row.bills.len(), 1, "the answer was not billed");
    assert_eq!(row.bills[0].cost.up, 864);
    assert_eq!(row.bills[0].cost.down, 199);
    assert_eq!(row.cost.up, 864, "the row's total did not come back");
}

#[rstest]
fn given_a_night_of_answered_tasks_when_the_list_is_written_all_night_then_the_log_holds_the_list()
{
    use pearl_core::Queue;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let night = Queue::new();
    for i in 0..24 {
        let (id, _) = night.append(format!("task {i}"));
        night.start(id).unwrap();
        night.complete(id, "答".repeat(1400)).unwrap();
    }
    for _ in 0..200 {
        store.append_queue(night.snapshot()).unwrap();
    }

    let logged = std::fs::metadata(&path).unwrap().len();
    assert!(
        logged < 4 * 1024 * 1024,
        "the list was written 200 times and cost {} MiB: it is carrying the answers again",
        logged / (1024 * 1024)
    );
}

#[rstest]
#[tokio::test]
async fn given_a_task_asking_the_model_over_and_over_when_the_list_is_watched_then_the_log_holds_the_list()
 {
    use pearl_core::Queue;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("read the whole tree");
    queue.start(id).unwrap();
    let watcher = pearl_agent::watch_queue(queue.clone(), store);

    for round in 0..120 {
        queue
            .note(id, format!("asking the model, pass {round}"))
            .unwrap();
        queue.charge(id, pearl_cost::Cost::round(900, 40, 300));
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    queue.complete(id, "the tree is read").unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    watcher.abort();
    let _ = watcher.await;

    let logged = std::fs::read_to_string(&path).unwrap();
    let writes = logged
        .lines()
        .filter(|l| l.contains("\"role\":\"queue\""))
        .count();
    assert!(
        writes <= 3,
        "three seconds of asking wrote the list {writes} times"
    );

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let back = Queue::new();
    pearl_agent::restore_queue(&store, &back).unwrap();
    let view = back.view();
    let row = view.first().expect("the list did not come back");
    assert_eq!(row.title, "read the whole tree");
    assert_eq!(row.state, pearl_core::NodeState::Done);
    assert_eq!(row.cost.up, 120 * 900, "the row's total did not come back");
}

#[rstest]
fn given_a_launch_that_may_reach_the_network_when_the_log_is_read_then_its_mark_says_so() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("open.jsonl");
    {
        let _launch = pearl_agent::log(&path, false, Network::Any).unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let marks: Vec<String> = store
        .read()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.role == pearl_log::Role::Launch)
        .map(|entry| entry.content)
        .collect();

    assert_eq!(
        marks,
        ["net:on"],
        "the launch that may reach the network left no trace of it"
    );
}

#[rstest]
fn given_a_launch_without_the_sandbox_when_the_log_is_read_then_its_mark_says_so() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("open.jsonl");
    {
        let _launch =
            pearl_agent::log_with_policy(&path, false, Policy::Full, Network::Any).unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let marks: Vec<String> = store
        .read()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.role == pearl_log::Role::Launch)
        .map(|entry| entry.content)
        .collect();

    assert_eq!(
        marks,
        ["sandbox:off net:on"],
        "the launch without the sandbox left no trace of it"
    );
}

// A tree says how its work is to be done in AGENTS.md. The ground is where a
// task is born, so it has to carry those words: without them the model re-
// learns the contract of the tree from the log of another night.
#[rstest]
fn given_a_tree_with_instructions_when_the_ground_is_written_then_the_model_is_told_what_the_tree_says()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("AGENTS.md"),
        "Always run the suite before you answer.\n",
    )
    .unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    assert!(
        told.contains("Always run the suite before you answer."),
        "the tree's instructions never reached the model: {told}"
    );
    assert!(
        told.contains("AGENTS.md"),
        "the instructions do not say which file they came from: {told}"
    );
}

#[rstest]
fn given_a_tree_with_two_instruction_files_when_the_ground_is_written_then_the_nearer_one_speaks_last()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(root.join("crates/x")).unwrap();
    std::fs::write(root.join("AGENTS.md"), "root words").unwrap();
    std::fs::write(root.join("crates/x/AGENTS.md"), "nearer words").unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    let root_at = told.find("root words").expect("the root file was not read");
    let near_at = told
        .find("nearer words")
        .expect("the nearer file was not read");
    assert!(
        root_at < near_at,
        "the nearer file does not speak after the root one: {told}"
    );
    assert!(
        told.contains("crates/x/AGENTS.md"),
        "the nearer file is not named: {told}"
    );
}

#[rstest]
fn given_an_empty_instruction_file_when_the_ground_is_written_then_nothing_is_said_about_instructions()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("AGENTS.md"), "  \n\r\n").unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    assert!(
        !told.contains("Instructions this tree carries"),
        "an empty file was said aloud: {told}"
    );
}

#[rstest]
fn given_a_tree_whose_instructions_sit_in_build_output_when_the_ground_is_written_then_they_are_not_read()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(root.join("target/debug")).unwrap();
    std::fs::write(
        root.join("target/debug/AGENTS.md"),
        "words from inside target",
    )
    .unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    assert!(
        !told.contains("words from inside target"),
        "instructions were read out of build output: {told}"
    );
    assert!(
        !told.contains("Instructions this tree carries"),
        "the ground promised instructions the tree does not carry: {told}"
    );
}

// The ground carries the name and one line of each skill the tree offers, and
// never the body: the body is what the `skill` tool returns when the work asks
// for it, so a task pays for only the skills it calls for.
#[rstest]
fn given_a_tree_with_a_skill_when_the_ground_is_written_then_its_name_is_said_and_not_its_body() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(root.join(".agents/skills/commit")).unwrap();
    std::fs::write(
        root.join(".agents/skills/commit/SKILL.md"),
        "---\nname: commit\ndescription: commit with named paths\n---\n\
         never use git commit -a\n",
    )
    .unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    assert!(
        told.contains("commit with named paths"),
        "the skill's name is not in the ground: {told}"
    );
    assert!(
        told.contains("`skill` tool"),
        "the ground does not say how to ask for the skill: {told}"
    );
    assert!(
        !told.contains("never use git commit -a"),
        "the skill's body was sent before it was asked for: {told}"
    );
}

#[rstest]
fn given_no_skills_when_the_ground_is_written_then_nothing_is_said_about_skills() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();

    let told = pearl_runner::ground::words(&root, pearl_agent::RUNNER_POLICY, Network::Loopback);

    assert!(
        !told.contains("Skills this work may call by name"),
        "a tree with no skills was given a list of skills: {told}"
    );
}

#[rstest]
fn given_a_launch_nobody_opened_when_the_log_is_read_then_its_mark_says_nothing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("shut.jsonl");
    {
        let _launch = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let marks: Vec<String> = store
        .read()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.role == pearl_log::Role::Launch)
        .map(|entry| entry.content)
        .collect();

    assert_eq!(
        marks,
        [""],
        "a launch nobody opened says it may reach the network"
    );
}

#[rstest]
fn given_a_superproject_when_the_launch_ground_is_written_then_a_submodule_contract_waits_for_its_own_row(
    dir: TempDir,
) {
    let superproject = dir.path().join("super");
    let submodule = superproject.join("pkg");
    std::fs::create_dir_all(submodule.join(".git")).unwrap();
    std::fs::write(superproject.join("AGENTS.md"), "superproject words").unwrap();
    std::fs::write(submodule.join("AGENTS.md"), "submodule words").unwrap();

    let store = pearl_log::Store::open(dir.path().join("ground.jsonl")).unwrap();
    pearl_agent::ground(
        &store,
        &superproject,
        pearl_agent::RUNNER_POLICY,
        Network::Loopback,
    )
    .unwrap();

    let told = store
        .read()
        .unwrap()
        .into_iter()
        .find(|entry| entry.role == pearl_log::Role::System)
        .expect("the ground was not written")
        .content;
    assert!(
        told.contains("superproject words"),
        "the superproject lost its own contract: {told}"
    );
    assert!(
        !told.contains("submodule words"),
        "the launch ground charged every row for a submodule's contract: {told}"
    );
}
