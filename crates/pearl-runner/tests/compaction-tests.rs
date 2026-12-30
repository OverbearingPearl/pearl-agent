//! Stories for automatic summary compaction and the editable normal-row
//! transcript: both harnesses compress at the fixed threshold, keep the 20k
//! safety tail, and a tool edit to transcript.json reaches the next request.

use pearl_core::{NodeState, Position, Queue, Request};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall,
};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const SUMMARY: &str = "SUMMARY OF EARLIER WORK";

struct HeavyProvider {
    severe_calls: AtomicUsize,
    summary_calls: AtomicUsize,
    asked: Mutex<Vec<CompletionRequest>>,
}

impl HeavyProvider {
    fn new() -> Self {
        Self {
            severe_calls: AtomicUsize::new(0),
            summary_calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
        }
    }
}

/// Whether a request is one of the two compaction requests: the normal row
/// appends `NORMAL_SUMMARY_SYSTEM` and the oneshot row appends its own prompt
/// after the conversation it is summarizing.
fn is_summary(request: &CompletionRequest) -> bool {
    request.messages.last().is_some_and(|message| {
        message.role == Role::User
            && (message
                .content
                .contains("You are a context summarization assistant.")
                || message
                    .content
                    .starts_with("Your context window is almost full"))
    })
}

impl Provider for HeavyProvider {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request.clone());
        if is_summary(&request) {
            self.summary_calls.fetch_add(1, Ordering::SeqCst);
            return Ok(Completion::text(SUMMARY, "mock"));
        }
        if request
            .messages
            .iter()
            .any(|message| message.content.contains(SUMMARY))
        {
            if request.tools.len() == 1 {
                return Ok(Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![ToolCall {
                        id: "submit".into(),
                        kind: "function".into(),
                        function: Function {
                            name: "bash".into(),
                            arguments: r#"{"command":"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\nfinished after summary\n'"}"#.into(),
                        },
                    }],
                    usage: Default::default(),
                });
            }
            return Ok(Completion::text("continued after summary", "mock"));
        }
        let n = self.severe_calls.fetch_add(1, Ordering::SeqCst);
        if n < 4 {
            // A huge assistant turn grows the conversation without any tool
            // truncation getting in the way.
            return Ok(Completion {
                content: "x".repeat(120_000),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("call-{n}"),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"true"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("finished", "mock"))
    }
}

#[tokio::test]
async fn given_a_normal_row_over_the_threshold_when_it_asks_again_then_it_compacts_with_a_summary()
{
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), HeavyProvider::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner.queue.append("work through the long task");
    runner.run().await.unwrap();

    let node = runner.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(
        node.notices
            .iter()
            .any(|notice| notice.contains("compression threshold")),
        "no threshold alert was recorded: {:?}",
        node.notices
    );
    assert!(
        node.notices
            .iter()
            .any(|notice| notice.contains("summarized")),
        "no compaction was recorded: {:?}",
        node.notices
    );
    let provider = runner.provider();
    assert_eq!(provider.summary_calls.load(Ordering::SeqCst), 1);
    let asked = provider.asked.lock().unwrap();
    let main = asked
        .iter()
        .find(|request| !is_summary(request))
        .expect("the row never sent a normal request");
    let summary = asked
        .iter()
        .find(|request| is_summary(request))
        .expect("the row never sent a summary request");
    assert_eq!(
        summary.messages[0], main.messages[0],
        "the summary request rewrote the system prompt and lost the cached prefix"
    );
    assert_eq!(
        summary.tools, main.tools,
        "the summary request dropped the tools and lost the cached prefix"
    );
    assert_eq!(
        &summary.messages[1..main.messages.len()],
        &main.messages[1..],
        "the summary request is not a prefix of the conversation"
    );
    assert!(
        asked
            .iter()
            .filter(|request| !is_summary(request))
            .any(|request| request
                .messages
                .iter()
                .any(|message| message.content.contains(SUMMARY))),
        "the summary never reached the next model request"
    );
}

/// A provider that returns a bash command which rewrites transcript.json.
struct EditsTranscript {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: AtomicUsize,
}

impl EditsTranscript {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        }
    }
}

impl Provider for EditsTranscript {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request.clone());
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            let system = &request.messages[0].content;
            let marker = "Your editable context is stored in ";
            let start = system.find(marker).unwrap() + marker.len();
            let end = system[start..].find(". The framework writes it").unwrap() + start;
            let path = &system[start..end];
            let edit = format!(
                "printf '%s' '{{\"items\":[{{\"role\":\"assistant\",\"content\":\"EDITED BY THE MODEL\"}}]}}' > '{}'",
                path
            );
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "edit-transcript".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: serde_json::json!({"command": edit}).to_string(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("after edit", "mock"))
    }
}

#[tokio::test]
async fn given_a_tool_that_edits_the_transcript_when_the_next_turn_asks_then_the_edit_is_sent() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), EditsTranscript::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner.queue.append("original words");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = runner.provider().asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(
        asked[1]
            .messages
            .iter()
            .any(|message| message.content == "EDITED BY THE MODEL"),
        "the edited transcript never reached the second request: {:?}",
        asked[1]
            .messages
            .iter()
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        asked[1]
            .messages
            .iter()
            .any(|message| message.content.contains("exit 0")),
        "the current turn's tool result was lost after the edit"
    );
}

#[tokio::test]
async fn given_a_oneshot_row_over_the_threshold_when_it_asks_again_then_it_compacts_with_a_summary()
{
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), HeavyProvider::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner
        .queue
        .place(
            Request::task("long oneshot").with_oneshot(Default::default()),
            Position::Last,
        )
        .unwrap();
    runner.run().await.unwrap();
    let node = runner.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(
        node.notices
            .iter()
            .any(|notice| notice.contains("compacted")),
        "oneshot compaction was not recorded: {:?}",
        node.notices
    );
    let provider = runner.provider();
    assert_eq!(provider.summary_calls.load(Ordering::SeqCst), 1);
    let asked = provider.asked.lock().unwrap();
    let main = asked
        .iter()
        .find(|request| !is_summary(request))
        .expect("the oneshot row never sent a normal request");
    let summary = asked
        .iter()
        .find(|request| is_summary(request))
        .expect("the oneshot row never sent a summary request");
    assert_eq!(
        summary.tools, main.tools,
        "the oneshot summary dropped the bash tool and lost the cached prefix"
    );
    assert_eq!(
        summary.messages[0], main.messages[0],
        "the oneshot summary changed its system prompt"
    );
    assert_eq!(
        summary.messages[1], main.messages[1],
        "the oneshot summary changed its original task message"
    );
    assert!(asked.iter().filter(|r| !is_summary(r)).any(|request| {
        request.messages.iter().any(|message| {
            message.content.contains("[Context compaction]") && message.content.contains(SUMMARY)
        })
    }));
}

/// A oneshot row whose summary comes back larger than the history it was
/// meant to replace must keep the history instead of paying for an even larger
/// request. The summary is still billed and recorded, so its own call count is
/// the evidence that the guard ran.
struct BloatedSummary {
    main_calls: AtomicUsize,
    summary_calls: AtomicUsize,
}

impl Provider for BloatedSummary {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if is_summary(&request) {
            self.summary_calls.fetch_add(1, Ordering::SeqCst);
            return Ok(Completion::text("z".repeat(600_000), "mock"));
        }
        let n = self.main_calls.fetch_add(1, Ordering::SeqCst);
        if n < 4 {
            return Ok(Completion {
                content: "x".repeat(120_000),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("grow-{n}"),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"true"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: "submit".into(),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: r#"{"command":"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\nfinished\n'"}"#.into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_oneshot_summary_that_does_not_shrink_the_context_then_the_history_is_kept() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        BloatedSummary {
            main_calls: AtomicUsize::new(0),
            summary_calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner
        .queue
        .place(
            Request::task("long oneshot").with_oneshot(Default::default()),
            Position::Last,
        )
        .unwrap();
    runner.run().await.unwrap();
    let node = runner.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(
        node.notices
            .iter()
            .any(|notice| notice.contains("summary would not shrink")),
        "the non-shrinking summary was not named: {:?}",
        node.notices
    );
    assert_eq!(
        runner.provider().summary_calls.load(Ordering::SeqCst),
        1,
        "the row paid for more than one summary attempt"
    );
    let asked = runner.provider().main_calls.load(Ordering::SeqCst);
    assert!(
        asked >= 5,
        "the row never continued after refusing the summary"
    );
}
