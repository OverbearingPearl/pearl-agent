//! Stories for what the model is handed about the rest of the list.
//! A topic keeps its messages to itself, so a task in another line of work
//! would otherwise see nothing of it. It sees the rows instead: what is done,
//! one sentence each, and what still waits.

use std::sync::Mutex;

use pearl_core::Queue;
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::Runner;
use rstest::rstest;
use tempfile::TempDir;

/// A provider that never uses a tool and remembers every request it saw.
struct Recorder {
    requested: Mutex<Vec<CompletionRequest>>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            requested: Mutex::new(Vec::new()),
        }
    }

    fn last_messages(&self) -> Vec<String> {
        self.requested
            .lock()
            .unwrap()
            .last()
            .map(|r| r.messages.iter().map(|m| m.content.clone()).collect())
            .unwrap_or_default()
    }
}

impl Provider for Recorder {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.requested.lock().unwrap().push(request);
        Ok(Completion {
            content: "the task is done".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Usage {
                prompt_tokens: 100,
                completion_tokens: 10,
                cached_tokens: 0,
                ..Usage::default()
            },
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_work_done_in_another_topic_when_a_task_runs_then_it_reads_the_rows_not_the_talk() {
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();

    // One line of work, finished, with words of its own.
    let (topic, _) = queue.topic("parser").unwrap();
    let (lexer, _) = queue.add_child(topic, "write the lexer").unwrap();
    queue.start(lexer).unwrap();
    queue.complete(lexer, "tokens come out").unwrap();
    store.in_topic(Some(topic.to_string()));
    store
        .append(Role::User, "SECRET-OF-PARSER: a long dead end")
        .unwrap();
    store
        .append(Role::Assistant, "SECRET-OF-PARSER: how it was reached")
        .unwrap();

    // Another line of work, about to ask the model something.
    store.in_topic(None);
    let (other, _) = queue.topic("docs").unwrap();
    queue.add_child(other, "write the guide").unwrap();

    let recorder = Recorder::new();
    let mut runner = Runner::new(queue, recorder, store, "mock");
    runner.run().await.unwrap();

    let shown = runner.provider().last_messages().join("\n");
    assert!(
        shown.contains("✚ parser (1/1)"),
        "the finished line is not named: {shown}"
    );
    assert!(
        shown.contains("tokens come out"),
        "its conclusion is not in the digest: {shown}"
    );
    assert!(
        shown.contains("write the guide"),
        "the row in flight's level is missing: {shown}"
    );
    assert!(
        !shown.contains("SECRET-OF-PARSER"),
        "another topic's talk reached the wire: {shown}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_finished_shared_row_when_a_task_in_a_topic_runs_then_the_shared_talk_stays_off_the_wire()
 {
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();

    // A settled row on the shared line, with its own conversation in the log.
    let (shared, _) = queue.append("shared row");
    queue.start(shared).unwrap();
    queue.complete(shared, "the shared row is settled").unwrap();
    store.in_topic(None);
    store.in_task(Some(shared.to_string()));
    store
        .append(Role::User, "SHARED-TALK: a long argument")
        .unwrap();
    store
        .append(Role::Assistant, "SHARED-TALK: and its conclusion")
        .unwrap();

    // Another line of work, about to ask the model something.
    let (topic, _) = queue.topic("console").unwrap();
    let (part, _) = queue.add_child(topic, "the console question").unwrap();

    let recorder = Recorder::new();
    let mut runner = Runner::new(queue, recorder, store, "mock");
    assert_eq!(runner.step().await.unwrap(), Some(part));

    let shown = runner.provider().last_messages().join("\n");
    assert!(
        !shown.contains("SHARED-TALK"),
        "the shared line's talk reached a topic's wire: {shown}"
    );
    assert!(
        shown.contains("shared row"),
        "the digest no longer names the settled row: {shown}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_queued_row_below_the_cursor_when_the_earlier_row_runs_then_the_later_row_is_not_uploaded()
 {
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();

    let (topic, _) = queue.topic("console").unwrap();
    let (earlier, _) = queue.add_child(topic, "earlier row").unwrap();
    let (later, _) = queue.add_child(topic, "later queued row").unwrap();
    store.in_topic(Some(topic.to_string()));
    store.in_task(Some(later.to_string()));
    store
        .append(Role::User, "LATER-TALK: analysis of the later row")
        .unwrap();
    store
        .append(Role::Assistant, "LATER-TALK: its conclusion")
        .unwrap();

    let recorder = Recorder::new();
    let mut runner = Runner::new(queue, recorder, store, "mock");
    assert_eq!(runner.step().await.unwrap(), Some(earlier));

    let shown = runner.provider().last_messages().join("\n");
    assert!(
        !shown.contains("LATER-TALK"),
        "a later row's talk reached the wire: {shown}"
    );
    assert!(
        !shown.contains("later queued row"),
        "a later row was named in the digest: {shown}"
    );
}
