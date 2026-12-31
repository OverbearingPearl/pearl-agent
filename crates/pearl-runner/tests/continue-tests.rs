//! Stories for oneshot rows and the end of a normal row: a oneshot runs
//! mini-swe-agent's loop until the sentinel or one of its own ceilings, and a
//! normal row ends when the model answers without a tool call.

use pearl_core::node::Oneshot;
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const FINISHED: &str = "finished the work.";

/// A provider that emits a bash call every turn, so a oneshot row runs until a
/// ceiling stops it. The bash command is harmless and exits zero.
struct AlwaysBash {
    calls: AtomicUsize,
    usage: Usage,
}

impl AlwaysBash {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            usage: Usage::default(),
        }
    }

    fn billing(prompt_tokens: u32, cached_tokens: u32, cost_nano_usd: Option<u64>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            usage: Usage {
                prompt_tokens,
                completion_tokens: 10,
                cost_nano_usd,
                cached_tokens,
            },
        }
    }
}

impl Provider for AlwaysBash {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion {
            content: String::new(),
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
            usage: self.usage.clone(),
        })
    }
}

/// A provider that answers with a malformed response every call.
struct BadFormat {
    calls: AtomicUsize,
}

impl Provider for BadFormat {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion::text("no tool call here", "mock"))
    }
}

/// A provider that submits a sentinel through mini-swe-agent's bash tool.
struct Submits {
    calls: AtomicUsize,
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Provider for Submits {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{n}"),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: format!(
                        "{{\"command\":\"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\\\\nthe answer\\\\n'\"}}"
                    ),
                },
            }],
            usage: Default::default(),
        })
    }
}

/// A provider that wraps one completion in a caller-defined request list.
struct Scripted {
    calls: AtomicUsize,
    answers: Mutex<Vec<Completion>>,
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let answers = self.answers.lock().unwrap();
        Ok(answers
            .get(n)
            .cloned()
            .unwrap_or_else(|| Completion::text(FINISHED, "mock")))
    }
}

fn runner<P: Provider + Send + Sync + 'static>(dir: &TempDir, provider: P) -> Runner<P> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

/// A runner with a live surface attached, the shape an interactive launch
/// gives the normal loop: progress updates and silence reminders are on.
fn live_runner<P: Provider + Send + Sync + 'static>(dir: &TempDir, provider: P) -> Runner<P> {
    runner(dir, provider).with_surface(Arc::new(|_: &str| Ok(String::new())))
}

fn place_oneshot<P: Provider + Send + Sync + 'static>(
    runner: &Runner<P>,
    oneshot: Oneshot,
) -> pearl_core::NodeId {
    runner
        .queue
        .place(
            Request::task("solve it in one row").with_oneshot(oneshot),
            Position::Last,
        )
        .unwrap()
        .0
}

#[tokio::test]
async fn given_a_oneshot_round_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysBash::new());
    let id = place_oneshot(
        &a,
        Oneshot {
            rounds: Some(2),
            ..Oneshot::default()
        },
    );
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(
        node.result.clone().unwrap().contains("round ceiling"),
        "{node:?}"
    );
}

#[tokio::test]
async fn given_a_oneshot_fresh_token_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysBash::billing(10_000, 9_000, None));
    let id = place_oneshot(
        &a,
        Oneshot {
            tokens: Some(4_000),
            ..Oneshot::default()
        },
    );
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(node.result.clone().unwrap().contains("fresh-token ceiling"));
}

#[tokio::test]
async fn given_a_oneshot_spend_ceiling_in_usd_when_the_invoice_reaches_it_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysBash::billing(10_000, 0, Some(500_000_000)));
    let id = place_oneshot(
        &a,
        Oneshot {
            spend: Some(1_000_000_000),
            spend_unit: Some(String::from("USD")),
            ..Oneshot::default()
        },
    );
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert!(node.result.clone().unwrap().contains("spend ceiling"));
}

#[tokio::test]
async fn given_a_oneshot_row_when_run_then_it_uses_mini_prompts_and_only_the_bash_tool() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Submits {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
        },
    );
    let id = place_oneshot(&a, Oneshot::default());
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert_eq!(node.result.as_deref(), Some("the answer"));
    let asked = a.provider().asked.lock().unwrap();
    let first = asked.first().expect("the model was never asked");
    assert_eq!(first.messages[0].role, pearl_provider::Role::System);
    assert_eq!(
        first.messages[0].content,
        "You are a helpful assistant that can interact with a computer."
    );
    assert!(
        first.messages[1]
            .content
            .starts_with("Please solve this issue:")
    );
    assert_eq!(first.tools.len(), 1);
    assert_eq!(first.tools[0].name, "bash");
}

#[tokio::test]
async fn given_three_invalid_responses_on_a_oneshot_then_the_row_ends_as_repeated_format_error() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        BadFormat {
            calls: AtomicUsize::new(0),
        },
    );
    let id = place_oneshot(&a, Oneshot::default());
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Failed);
    assert!(
        node.error
            .clone()
            .unwrap_or_default()
            .contains("RepeatedFormatError"),
        "{node:?}"
    );
    assert_eq!(a.provider().calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn given_a_normal_row_when_it_answers_then_no_continuation_row_opens() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Scripted {
            calls: AtomicUsize::new(0),
            answers: Mutex::new(vec![Completion::text(FINISHED, "mock")]),
        },
    );
    let (id, _) = a.queue.append("do the thing");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    assert_eq!(a.queue.len(), 1, "a normal answer opened another row");
}

/// A provider that records the endpoint the request is scoped to and then
/// submits through the sentinel, so the story can tell which server a oneshot
/// row asked.
struct RecordsEndpoint {
    seen: Mutex<Vec<Option<String>>>,
    calls: AtomicUsize,
}

impl Provider for RecordsEndpoint {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.seen
            .lock()
            .unwrap()
            .push(pearl_runtime::current_endpoint());
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{n}"),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: format!(
                        "{{\"command\":\"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\\\\nthe answer\\\\n'\"}}"
                    ),
                },
            }],
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_oneshot_row_with_its_own_endpoint_when_it_asks_then_the_request_is_scoped_to_it() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        RecordsEndpoint {
            seen: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        },
    );
    let dubai = "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1";
    let id = place_oneshot(
        &a,
        Oneshot {
            model: Some(String::from("deepseek-v4.1-flash-1214")),
            endpoint: Some(String::from(dubai)),
            ..Oneshot::default()
        },
    );
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let seen = a.provider().seen.lock().unwrap();
    assert!(
        seen.iter().any(|e| e.as_deref() == Some(dubai)),
        "the oneshot row's request was not scoped to its own endpoint: {seen:?}"
    );
}

/// A provider that runs six tool rounds with no progress prose and then
/// answers, or writes one progress sentence on the first round. It records
/// every request so the story can see whether a reminder rode the sixth one.
struct QuietRounds {
    calls: AtomicUsize,
    asked: Mutex<Vec<CompletionRequest>>,
    speak_first: bool,
}

impl Provider for QuietRounds {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n >= 6 {
            return Ok(Completion::text("finished", "mock"));
        }
        Ok(Completion {
            content: if n == 0 && self.speak_first {
                String::from("inspecting the row")
            } else {
                String::new()
            },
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
        })
    }
}

fn has_progress_reminder(request: &CompletionRequest) -> bool {
    request.messages.iter().any(|message| {
        message.role == pearl_provider::Role::User
            && message
                .content
                .starts_with("[harness] The user hasn't heard from you in a while.")
    })
}

#[tokio::test]
async fn given_five_silent_tool_rounds_when_the_sixth_request_goes_out_then_it_carries_the_progress_reminder()
 {
    let dir = TempDir::new().unwrap();
    let mut a = live_runner(
        &dir,
        QuietRounds {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            speak_first: false,
        },
    );
    let (id, _) = a.queue.append("work quietly");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let asked = a.provider().asked.lock().unwrap();
    assert!(
        asked.len() >= 6,
        "the provider did not take six requests: {}",
        asked.len()
    );
    assert!(!has_progress_reminder(&asked[4]));
    assert!(
        has_progress_reminder(&asked[5]),
        "the sixth request did not carry the reminder after five silent rounds"
    );
}

#[tokio::test]
async fn given_a_progress_sentence_when_later_rounds_are_silent_then_the_sentence_resets_the_reminder()
 {
    let dir = TempDir::new().unwrap();
    let mut a = live_runner(
        &dir,
        QuietRounds {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            speak_first: true,
        },
    );
    let (id, _) = a.queue.append("work with one update");
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert_eq!(
        node.bills[0].turns[0].said, "inspecting the row",
        "the progress sentence did not reach the bill's first turn"
    );
    let asked = a.provider().asked.lock().unwrap();
    assert!(
        !has_progress_reminder(&asked[5]),
        "one progress sentence did not reset the silence count"
    );
}

/// A provider that records every request and then submits through the
/// sentinel, so a story can read what one oneshot round actually asked for.
struct RecordsEffort {
    asked: Mutex<Vec<Option<pearl_settings::Effort>>>,
    calls: AtomicUsize,
}

impl Provider for RecordsEffort {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request.effort);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{n}"),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: format!(
                        "{{\"command\":\"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\\\\nthe answer\\\\n'\"}}"
                    ),
                },
            }],
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_status_bar_effort_when_a_oneshot_row_asks_then_it_sends_only_its_own() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let settings = Settings::new("mock");
    settings.apply("effort high").unwrap();
    let mut a = Runner::new(
        Queue::new(),
        RecordsEffort {
            asked: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);

    // The row reads `auto`: the status bar's `high` must not ride it.
    let id = place_oneshot(&a, Oneshot::default());
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    {
        let asked = a.provider().asked.lock().unwrap();
        assert!(
            asked.iter().all(|e| e.is_none()),
            "a oneshot row with auto asked with the status bar's rung: {asked:?}"
        );
    }

    // And the row's own rung is what goes on the wire when it has one.
    let id = place_oneshot(
        &a,
        Oneshot {
            effort: Some(String::from("low")),
            ..Oneshot::default()
        },
    );
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let asked = a.provider().asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|e| *e == Some(pearl_settings::Effort::Low)),
        "the oneshot row's own rung never reached the endpoint: {asked:?}"
    );
    assert_eq!(
        a.settings().effort(),
        Some(pearl_settings::Effort::High),
        "a oneshot row moved the status bar's effort"
    );
}

#[tokio::test]
async fn given_a_headless_row_when_it_asks_then_no_progress_prompt_or_reminder_is_sent() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        QuietRounds {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            speak_first: false,
        },
    );
    let (id, _) = a.queue.append("work quietly");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let asked = a.provider().asked.lock().unwrap();
    let system = &asked[0].messages[0].content;
    assert!(
        !system.contains("## Progress updates"),
        "a headless normal prompt asked for surface progress"
    );
    assert!(
        !asked.iter().any(has_progress_reminder),
        "a headless row received a progress reminder"
    );
}

#[tokio::test]
async fn given_a_live_surface_when_the_row_asks_then_the_progress_prompt_is_on() {
    let dir = TempDir::new().unwrap();
    let mut a = live_runner(
        &dir,
        QuietRounds {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            speak_first: true,
        },
    );
    let (id, _) = a.queue.append("work with a watcher");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let asked = a.provider().asked.lock().unwrap();
    assert!(
        asked[0].messages[0].content.contains("## Progress updates"),
        "the interactive normal prompt lost FreeHand's progress updates"
    );
}
