//! Stories for round ceilings, PEARL-opened rows and oneshot rows: a cautious
//! answer leaves its next move as an offer, only the hard limit, a dispatch
//! continuation or an aggressive row turns that move into the next row, and a
//! oneshot row keeps working inside itself until it finishes or reaches a
//! ceiling the human set. Duplicate work is refused structurally, not by a
//! chain budget.

use pearl_core::node::Oneshot;
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_cost::Cost;
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use pearl_settings::{Flow, Settings};
use rstest::rstest;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const WITH_A_MOVE: &str =
    "went as far as I could.\n\n```next\nleft: the rest of the work\nfix: do the thing\n```";
const FINISHED: &str = "finished the work.";

/// A provider that keeps asking for a read until the runner stops it.
struct AlwaysReads {
    calls: AtomicUsize,
}

impl Provider for AlwaysReads {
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
                    name: "read".into(),
                    arguments: r#"{"path":"a.txt"}"#.into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

/// A provider that answers immediately, always ending with a next move.
struct Moves {
    calls: AtomicUsize,
}

impl Provider for Moves {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion::text(WITH_A_MOVE, "mock"))
    }
}

/// A provider that replays a fixed list of answers, repeating the last one
/// after the list runs out.
struct Scripted {
    calls: AtomicUsize,
    answers: Mutex<VecDeque<Completion>>,
}

impl Scripted {
    fn new(answers: Vec<Completion>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            answers: Mutex::new(answers.into()),
        }
    }
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut answers = self.answers.lock().unwrap();
        Ok(answers
            .pop_front()
            .unwrap_or_else(|| Completion::text(FINISHED, "mock")))
    }
}

/// A provider that reads once and then finishes, keeping every request it was
/// sent so a story can read the status line the model was given.
struct Asked {
    calls: AtomicUsize,
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Provider for Asked {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let round = self.calls.fetch_add(1, Ordering::SeqCst);
        if round == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call-0".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text(WITH_A_MOVE, "mock"))
    }
}

fn answer_with_usage(
    content: &str,
    prompt_tokens: u32,
    cached_tokens: u32,
    cost_nano_usd: Option<u64>,
) -> Completion {
    let mut completion = Completion::text(content, "mock");
    completion.usage = Usage {
        prompt_tokens,
        completion_tokens: 10,
        cost_nano_usd,
        cached_tokens,
    };
    completion
}

fn runner<P: Provider + Send + Sync + 'static>(
    dir: &TempDir,
    provider: P,
    flow: Flow,
) -> Runner<P> {
    let settings = Settings::new("mock");
    settings.set_flow(flow);
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite)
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

gwt! {
    #[tokio::test]
    async
    given "an aggressive row that read a file and is asked again"
    when "the follow-up request is sent"
    then "its status line promises the chain takes the next move and does not hand every move to the human" {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
        let mut a = runner(
            &dir,
            Asked {
                calls: AtomicUsize::new(0),
                asked: Mutex::new(Vec::new()),
            },
            Flow::Aggressive,
        );
        let (id, _) = a.queue.append("do the work");

        a.step().await.unwrap();

        assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
        let asked = a.provider().asked.lock().unwrap();
        let status = asked
            .last()
            .expect("the row never asked a second question")
            .messages
            .iter()
            .rev()
            .find(|m| m.role == pearl_provider::Role::User && m.content.contains("aggressive:"))
            .map(|m| m.content.clone())
            .expect("the aggressive row was never given an aggressive status line");
        assert!(
            status.contains("the chain takes that move"),
            "the status line does not say the chain takes the next move: {status}"
        );
        assert!(
            !status.contains("budget"),
            "the status line still talks about a chain budget: {status}"
        );
        assert!(
            !status.contains("so the human can start it"),
            "the status line hands every next move to the human instead of the chain: {status}"
        );
        assert!(
            status.contains("need: no"),
            "the status line never tells an aggressive row how to hand an optional move back: {status}"
        );
    }
}

#[rstest]
#[case(Flow::Aggressive, 32)]
#[case(Flow::Cautious, 16)]
#[tokio::test]
async fn given_a_row_that_keeps_calling_tools_when_it_runs_then_it_stops_at_the_flow_hard_limit(
    #[case] flow: Flow,
    #[case] expected: usize,
) {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    let mut a = runner(
        &dir,
        AlwaysReads {
            calls: AtomicUsize::new(0),
        },
        flow,
    );
    let (id, _) = a.queue.append("read forever");
    a.step().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let calls = a.queue.get(id).unwrap().bills.len();
    assert_eq!(
        calls, expected,
        "the row used a different number of rounds than the {flow:?} budget"
    );
}

#[tokio::test]
async fn given_a_row_pearl_opened_in_cautious_mode_when_its_answer_names_a_move_then_the_move_stays_an_offer()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Moves {
            calls: AtomicUsize::new(0),
        },
        Flow::Cautious,
    );
    let (mine, _) = a.queue.append("do the work");
    a.queue.start(mine).unwrap();
    a.queue.complete(mine, "done").unwrap();
    let (ours, _) = a.queue.continue_after(mine, "the first move").unwrap();

    a.step().await.unwrap();

    let row = a.queue.get(ours).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        2,
        "a cautious row started another row before the hard limit"
    );
    assert!(
        row.result.unwrap_or_default().contains("```next"),
        "the move was taken out of an answer that still had to offer it"
    );
}

#[tokio::test]
async fn given_a_row_pearl_opened_in_aggressive_mode_when_its_answer_names_a_move_then_the_chain_opens_the_next_row()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Moves {
            calls: AtomicUsize::new(0),
        },
        Flow::Aggressive,
    );
    let (mine, _) = a.queue.append("do the work");
    a.queue.start(mine).unwrap();
    a.queue.complete(mine, "done").unwrap();
    let (ours, _) = a.queue.continue_after(mine, "the first move").unwrap();

    a.step().await.unwrap();

    let row = a.queue.get(ours).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        3,
        "an aggressive answer did not open the next row"
    );
    let nodes = a.queue.all_nodes();
    assert_eq!(
        nodes[2].title, "do the thing",
        "the next row was not opened with the move the answer named"
    );
    assert!(
        !row.result.unwrap_or_default().contains("```next"),
        "the move was left in an answer that opened the next row"
    );
    assert_eq!(
        row.bills.len(),
        1,
        "the row kept working after its answer offered the move"
    );
    assert_eq!(
        a.provider().calls.load(Ordering::SeqCst),
        1,
        "the next row was billed before it was ever stepped"
    );
}

/// The human's clue was that thinking effort was raised to max. Effort
/// changes how long the model thinks, not whether an aggressive answer opens
/// the next row.
#[tokio::test]
async fn given_an_aggressive_row_at_max_effort_when_its_answer_names_a_move_then_the_chain_opens_the_next_row()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("mock");
    settings.set_flow(Flow::Aggressive);
    settings.apply("effort max").unwrap();
    assert_eq!(settings.effort(), Some(pearl_settings::Effort::Max));
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Moves {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (mine, _) = a.queue.append("do the work");
    a.queue.start(mine).unwrap();
    a.queue.complete(mine, "done").unwrap();
    let (ours, _) = a.queue.continue_after(mine, "the first move").unwrap();

    a.step().await.unwrap();

    let row = a.queue.get(ours).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        3,
        "max effort stopped an aggressive answer from opening the next row"
    );
    let nodes = a.queue.all_nodes();
    assert_eq!(
        nodes[2].title, "do the thing",
        "the next row was not opened with the move the answer named"
    );
    assert!(
        !row.result.unwrap_or_default().contains("```next"),
        "the move was left in an answer that opened the next row"
    );
}

gwt! {
    #[tokio::test]
    async
    given "an aggressive chain whose rows have billed heavily"
    when "the last row's answer names a new move"
    then "the chain still opens the next row" {
        let dir = TempDir::new().unwrap();
        let settings = Settings::new("mock");
        settings.set_flow(Flow::Aggressive);
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut a = Runner::new(
            Queue::new(),
            Moves {
                calls: AtomicUsize::new(0),
            },
            store,
            "mock",
        )
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite);
        let (mine, _) = a.queue.append("do the work");
        a.queue.start(mine).unwrap();
        a.queue.complete(mine, "done").unwrap();
        let mut behind = mine;
        for i in 0..21 {
            a.queue.charge(behind, Cost::round(20_000, 10, 1));
            let (next, _) = a.queue.continue_after(behind, "the first move").unwrap();
            if i + 1 < 21 {
                a.queue.start(next).unwrap();
                a.queue.complete(next, "done").unwrap();
            }
            behind = next;
        }
        let before = a.queue.all_nodes().len();

        a.step().await.unwrap();

        let row = a.queue.get(behind).unwrap();
        assert_eq!(row.state, NodeState::Done);
        assert_eq!(
            a.queue.all_nodes().len(),
            before + 1,
            "cost accounting stopped a genuinely new move from opening a row"
        );
        assert!(
            !row.result.unwrap_or_default().contains("```next"),
            "the move was left as an offer even though it was new work"
        );
    }
}

#[tokio::test]
async fn given_an_unconstrained_oneshot_row_when_it_names_a_next_move_then_it_keeps_working_in_the_same_row()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        Completion::text(WITH_A_MOVE, "mock"),
        Completion::text(FINISHED, "mock"),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(&a, Oneshot::default());

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "a oneshot row opened another row instead of finishing inside itself"
    );
    // The provider is behind the runner, so the call count is checked through
    // the bills: one per answer, and the second answer is the final one.
    assert_eq!(row.bills.len(), 2, "the oneshot row did not loop itself");
}

#[tokio::test]
async fn given_a_oneshot_round_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![Completion::text(WITH_A_MOVE, "mock"); 5]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(
        &a,
        Oneshot {
            rounds: Some(2),
            ..Default::default()
        },
    );

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.bills.len(), 2, "the round ceiling did not stop the row");
    assert!(
        !row.result.unwrap_or_default().contains("```next"),
        "the completed answer still carried a next block"
    );
    assert!(
        row.notices.iter().any(|n| n.contains("rounds")),
        "the row did not say why it stopped"
    );
}

#[tokio::test]
async fn given_a_oneshot_fresh_token_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        // 60 fresh tokens per round, never cached: 100 is crossed in round 2.
        answer_with_usage(WITH_A_MOVE, 60, 0, None),
        answer_with_usage(WITH_A_MOVE, 60, 0, None),
        answer_with_usage(FINISHED, 60, 0, None),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(
        &a,
        Oneshot {
            tokens: Some(100),
            ..Default::default()
        },
    );

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.bills.len(),
        2,
        "the fresh-token ceiling did not stop the row"
    );
    assert!(
        row.notices.iter().any(|n| n.contains("fresh-token")),
        "the row did not say why it stopped"
    );
}

#[tokio::test]
async fn given_a_oneshot_spend_ceiling_in_usd_when_the_invoice_reaches_it_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    // $0.05 per round against a $0.08 ceiling: round 2 crosses it.
    let provider = Scripted::new(vec![
        answer_with_usage(WITH_A_MOVE, 10, 0, Some(50_000_000)),
        answer_with_usage(WITH_A_MOVE, 10, 0, Some(50_000_000)),
        answer_with_usage(FINISHED, 10, 0, Some(50_000_000)),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(
        &a,
        Oneshot {
            spend: Some(80_000_000),
            spend_unit: Some(String::from("USD")),
            ..Default::default()
        },
    );

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.bills.len(), 2, "the spend ceiling did not stop the row");
    assert!(
        row.notices.iter().any(|n| n.contains("spend")),
        "the row did not say why it stopped"
    );
}

#[tokio::test]
async fn given_an_unpriceable_oneshot_spend_unit_when_no_card_matches_then_the_row_does_not_false_stop()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![Completion::text(WITH_A_MOVE, "mock"); 5]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(
        &a,
        Oneshot {
            model: Some(String::from("no-card-for-this-model")),
            spend: Some(1),
            spend_unit: Some(String::from("credits")),
            rounds: Some(3),
            ..Default::default()
        },
    );

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.bills.len(),
        3,
        "a spend ceiling in an unpriceable unit stopped the row early"
    );
    assert!(
        row.notices.iter().any(|n| n.contains("rounds")),
        "the row should stop at the round ceiling, not the unpriceable spend ceiling"
    );
}

#[tokio::test]
async fn given_a_oneshot_row_that_asks_a_question_then_it_answers_itself_and_keeps_going() {
    let dir = TempDir::new().unwrap();
    let ask = Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-ask".into(),
            kind: "function".into(),
            function: Function {
                name: "ask".into(),
                arguments: r#"{"question":"which file?"}"#.into(),
            },
        }],
        usage: Default::default(),
    };
    let provider = Scripted::new(vec![ask, Completion::text(FINISHED, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(&a, Oneshot::default());

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        row.bills.len(),
        2,
        "the oneshot row waited for a human instead of answering itself"
    );
}

#[tokio::test]
async fn given_a_oneshot_row_that_asks_for_a_picture_then_it_proceeds_with_what_it_has() {
    let dir = TempDir::new().unwrap();
    let image = Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-image".into(),
            kind: "function".into(),
            function: Function {
                name: "request_image".into(),
                arguments: r#"{"reason":"need the screenshot"}"#.into(),
            },
        }],
        usage: Default::default(),
    };
    let provider = Scripted::new(vec![image, Completion::text(FINISHED, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(&a, Oneshot::default());

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        row.bills.len(),
        2,
        "the oneshot row waited for a picture instead of proceeding"
    );
}

#[tokio::test]
async fn given_an_aggressive_row_that_asks_a_question_then_it_answers_itself_and_keeps_going() {
    let dir = TempDir::new().unwrap();
    let ask = Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-ask".into(),
            kind: "function".into(),
            function: Function {
                name: "ask".into(),
                arguments: r#"{"question":"which file?"}"#.into(),
            },
        }],
        usage: Default::default(),
    };
    let provider = Scripted::new(vec![ask, Completion::text(FINISHED, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("solve it without asking");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        row.bills.len(),
        2,
        "an aggressive row waited for a human instead of deciding for itself"
    );
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("ask (self-answered): which file?")),
        "the self-answered question was lost from the record: {:?}",
        row.notices
    );
}

#[tokio::test]
async fn given_an_aggressive_row_that_asks_for_a_picture_then_it_proceeds_with_what_it_has() {
    let dir = TempDir::new().unwrap();
    let image = Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-image".into(),
            kind: "function".into(),
            function: Function {
                name: "request_image".into(),
                arguments: r#"{"reason":"need the screenshot"}"#.into(),
            },
        }],
        usage: Default::default(),
    };
    let provider = Scripted::new(vec![image, Completion::text(FINISHED, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("solve it without asking for a picture");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        row.bills.len(),
        2,
        "an aggressive row waited for a picture instead of proceeding"
    );
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("request_image (self-answered): need the screenshot")),
        "the self-answered picture reason was lost from the record: {:?}",
        row.notices
    );
}

/// A row at its own hard ceiling hands its first next move to the next row.
/// Cost accounting is not a fuse and does not turn that new move into an offer.
#[tokio::test]
async fn given_an_aggressive_row_at_the_hard_limit_after_heavy_billing_when_its_answer_names_a_move_then_the_move_opens_the_next_row()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("mock");
    settings.set_flow(Flow::Aggressive);
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Moves {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (mine, _) = a.queue.append("do the work");
    a.queue.start(mine).unwrap();
    a.queue.complete(mine, "done").unwrap();
    let (behind, _) = a.queue.continue_after(mine, "the first move").unwrap();
    // The row already ran 31 rounds, so the next answer is the 32nd and hits
    // the hard ceiling. It has also billed heavily, which must not act as a
    // fuse.
    for _ in 0..31 {
        a.queue.charge(behind, Cost::round(20_000, 10, 1));
    }
    let before = a.queue.all_nodes().len();

    a.step().await.unwrap();

    let row = a.queue.get(behind).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        before + 1,
        "heavy billing or the hard ceiling stopped a new move from opening a row"
    );
    assert!(
        !row.result.unwrap_or_default().contains("```next"),
        "the move was left as an offer even though it was new work"
    );
}

/// A split sends work off the aggressive chain's own line. Even after the
/// batch billed heavily, a genuinely new next move still opens the next row:
/// dispatch collaboration is free and duplicate work, not cost, stops a loop.
#[tokio::test]
async fn given_an_aggressive_chain_with_a_heavily_billed_dispatch_batch_when_its_continuation_names_a_new_move_then_the_next_row_opens()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Scripted::new(vec![
            Completion::text(WITH_A_MOVE, "mock"),
            Completion::text(WITH_A_MOVE, "mock"),
        ]),
        Flow::Aggressive,
    );
    a.queue.set_default_line("/repo", "/repo", "main", "abc");
    let default = a.queue.default_line();
    let (tokenizer, _) =
        a.queue
            .ensure_baseline_line("tokenizer", "/repo/vendored/tks", "main", true);
    let (parser, _) = a
        .queue
        .ensure_baseline_line("parser", "/repo/deps/parser", "main", true);

    // A parent that fanned out onto both submodule lines. The children are off
    // the opened_after walk: they link to the parent by split_from only.
    let (parent, _) = a
        .queue
        .place(
            Request::task("sync tokenizer with parser").with_line(default),
            Position::Last,
        )
        .unwrap();
    a.queue.start(parent).unwrap();
    a.queue.complete(parent, "split into 2 lines").unwrap();
    let mut children = a
        .queue
        .fan_out(parent, &[tokenizer, parser], "sync tokenizer with parser");
    let second = children.pop().unwrap();
    let first = children.pop().unwrap();
    for member in [first, second] {
        a.queue.start(member).unwrap();
        a.queue.complete(member, "settled").unwrap();
    }
    // The off-chain rows alone billed heavily.
    a.queue.charge(
        first,
        Cost {
            up: 210_000,
            ..Default::default()
        },
    );
    a.queue.charge(
        second,
        Cost {
            up: 210_000,
            ..Default::default()
        },
    );

    // One step opens and runs the batch's continuation, whose new next move
    // opens the next row. Heavy billing is accounting, never a fuse.
    let before = a.queue.all_nodes().len();
    a.step().await.unwrap();
    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        before + 2,
        "the continuation's new move did not open the next row"
    );
    let continuation = rows
        .iter()
        .find(|node| node.dispatch_continuation)
        .expect("the settled batch never opened a continuation");
    assert_eq!(continuation.state, NodeState::Done);
    assert!(
        !continuation
            .result
            .clone()
            .unwrap_or_default()
            .contains("```next"),
        "the new move was left as an offer instead of opening the next row"
    );
    assert!(
        rows.iter().any(|node| node.title == "do the thing"),
        "the next row was not opened with the named move: {:?}",
        rows.iter().map(|node| &node.title).collect::<Vec<_>>()
    );
}

const LEFT_ONLY: &str = "went as far as I could.\n\n```next\nleft: the rest of the work\n```";

#[tokio::test]
async fn given_an_aggressive_row_whose_next_block_names_no_move_then_it_nudges_in_place_and_finishes()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        Completion::text(LEFT_ONLY, "mock"),
        Completion::text(FINISHED, "mock"),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("solve it");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        row.bills.len(),
        2,
        "the row completed on an empty next block instead of nudging in place"
    );
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "the no-move nudge opened another row"
    );
}

#[tokio::test]
async fn given_an_aggressive_row_that_never_names_a_move_then_the_nudge_is_bounded() {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        Completion::text(LEFT_ONLY, "mock"),
        Completion::text(LEFT_ONLY, "mock"),
        Completion::text(LEFT_ONLY, "mock"),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("solve it");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.bills.len(),
        3,
        "the no-move nudge did not stop after two attempts"
    );
    assert!(
        row.result.unwrap_or_default().contains("```next"),
        "the bounded nudge swallowed the model's offer"
    );
    assert_eq!(a.queue.all_nodes().len(), 1);
}

#[tokio::test]
async fn given_an_aggressive_chain_that_repeats_one_move_then_the_repeat_is_left_as_an_offer() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Moves {
            calls: AtomicUsize::new(0),
        },
        Flow::Aggressive,
    );
    let (start, _) = a.queue.append("do the work");

    // The first answer opens a row carrying "do the thing"; that row's answer
    // names the same work again, which the structural guard refuses.
    a.step().await.unwrap();
    a.step().await.unwrap();

    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        2,
        "a repeated next move kept opening rows: {:?}",
        rows.iter().map(|row| &row.title).collect::<Vec<_>>()
    );
    assert!(rows.iter().any(|row| row.id == start));
    let last = rows.into_iter().max_by_key(|row| row.serial).unwrap();
    assert_eq!(last.state, NodeState::Done);
    assert!(
        last.result.unwrap_or_default().contains("```next"),
        "the repeated move was taken out of the answer instead of being offered"
    );
    assert!(
        last.notices
            .iter()
            .any(|said| said.contains("next move repeats work already in this chain")),
        "the repeated-move stop was not recorded: {:?}",
        last.notices
    );
}

#[tokio::test]
async fn given_an_aggressive_row_whose_chain_billed_heavily_then_the_status_still_promises_the_chain_takes_the_next_move()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    let mut a = runner(
        &dir,
        Asked {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
        },
        Flow::Aggressive,
    );
    let (id, _) = a.queue.append("do the work");
    // Heavy billing is accounting, not a fuse: the status still says the
    // chain takes the next move.
    for _ in 0..20 {
        a.queue.charge(id, Cost::round(20_000, 10, 1));
    }

    a.step().await.unwrap();

    let asked = a.provider().asked.lock().unwrap();
    let status = asked
        .iter()
        .flat_map(|request| request.messages.iter())
        .rev()
        .find(|message| {
            message.role == pearl_provider::Role::User && message.content.contains("aggressive:")
        })
        .map(|message| message.content.clone())
        .expect("the aggressive row was never given an aggressive status line");
    assert!(
        status.contains("the chain takes that move"),
        "the status did not promise the chain takes the next move: {status}"
    );
    assert!(
        !status.contains("budget"),
        "the status still talks about a chain budget: {status}"
    );
}

fn write_round(arguments: &str) -> Completion {
    Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-0".into(),
            kind: "function".into(),
            function: Function {
                name: "write".into(),
                arguments: arguments.into(),
            },
        }],
        usage: Default::default(),
    }
}

fn bash_round(arguments: &str) -> Completion {
    Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: "call-0".into(),
            kind: "function".into(),
            function: Function {
                name: "bash".into(),
                arguments: arguments.into(),
            },
        }],
        usage: Default::default(),
    }
}

#[tokio::test]
async fn given_a_row_whose_command_failed_when_its_next_move_reruns_it_then_the_move_is_left_as_an_offer()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        bash_round(r#"{"command":"sh -c 'exit 1'"}"#),
        Completion::text(
            "the command failed.\n\n```next\nleft: the environment\ncheck: 再跑一遍 `sh -c 'exit 1'` 确认环境\n```",
            "mock",
        ),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("probe the environment");
    a.step().await.unwrap();

    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        1,
        "the failed command was rerun as a new row: {:?}",
        rows.iter().map(|row| &row.title).collect::<Vec<_>>()
    );
    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert!(
        row.result
            .as_deref()
            .unwrap_or_default()
            .contains("```next"),
        "the repeated move was swallowed instead of left as an offer"
    );
    assert!(
        row.notices.iter().any(|said| said
            .contains("next move repeats an action this chain already failed with no progress")),
        "the failed-action stop was not recorded: {:?}",
        row.notices
    );
}

#[tokio::test]
async fn given_a_row_whose_command_failed_when_its_next_move_is_different_work_then_a_second_row_opens()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        bash_round(r#"{"command":"sh -c 'exit 1'"}"#),
        Completion::text(
            "the command failed.\n\n```next\nleft: the environment\ncheck: 运行 /bin/echo done 确认环境\n```",
            "mock",
        ),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("probe the environment");
    a.step().await.unwrap();

    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        2,
        "a genuinely different next move was refused: {:?}",
        rows.iter().map(|row| &row.title).collect::<Vec<_>>()
    );
    assert!(
        rows.iter().any(|row| row.opened_after == Some(id)),
        "the second row did not follow the finished row"
    );
    assert!(
        !a.queue
            .get(id)
            .unwrap()
            .notices
            .iter()
            .any(|said| said.contains("already failed with no progress")),
        "a fresh move was misread as a failed-action repeat"
    );
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

#[tokio::test]
async fn given_a_row_that_committed_in_a_shell_when_its_next_move_reruns_the_failed_command_then_it_is_allowed()
 {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    git(dir.path(), &["config", "user.name", "test"]);
    git(dir.path(), &["commit", "--allow-empty", "-q", "-m", "init"]);

    let command = "git commit --allow-empty -q -m progress; exit 1";
    let provider = Scripted::new(vec![
        bash_round(&format!(r#"{{"command":"{command}"}}"#)),
        Completion::text(
            "committed the work; the command still failed.\n\n```next\nleft: the check\ncheck: 再跑一遍 `git commit --allow-empty -q -m progress; exit 1`\n```",
            "mock",
        ),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("commit then verify");
    a.step().await.unwrap();

    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        2,
        "a row that committed in the shell had its retry refused: {:?}",
        rows.iter().map(|row| &row.title).collect::<Vec<_>>()
    );
    assert!(
        rows.iter().any(|row| row.opened_after == Some(id)),
        "the second row did not follow the row that committed"
    );
}

#[tokio::test]
async fn given_a_row_whose_tools_the_sandbox_refuses_thrice_then_the_model_is_told_to_change_course()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        write_round(r#"{"path":"../a.txt","content":"x"}"#),
        write_round(r#"{"path":"../b.txt","content":"x"}"#),
        write_round(r#"{"path":"../c.txt","content":"x"}"#),
        Completion::text(
            "stopped: the boundary blocks that path.\n\n```next\nleft: the file outside the tree\nfix: write ../d.txt from a new row\n```",
            "mock",
        ),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("write outside the tree");
    a.step().await.unwrap();

    let entries = a.log().read().unwrap();
    assert!(
        entries
            .iter()
            .any(|entry| entry.content.contains("[harness] sandbox stop:")),
        "the model was never told to change course: {:?}",
        entries
            .iter()
            .map(|entry| &entry.content)
            .collect::<Vec<_>>()
    );
    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert!(
        row.result
            .as_deref()
            .unwrap_or_default()
            .contains("```next"),
        "the next move was swallowed instead of left as an offer"
    );
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("asked the model to abandon this direction")),
        "the sandbox stop was not recorded: {:?}",
        row.notices
    );
    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        1,
        "a fused row opened another row: {:?}",
        rows.iter().map(|row| &row.title).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn given_a_row_that_probes_the_boundary_again_after_the_stop_notice_then_the_row_ends_without_another_request()
 {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![
        write_round(r#"{"path":"../a.txt","content":"x"}"#),
        write_round(r#"{"path":"../b.txt","content":"x"}"#),
        write_round(r#"{"path":"../c.txt","content":"x"}"#),
        write_round(r#"{"path":"../d.txt","content":"x"}"#),
        Completion::text("never reached", "mock"),
    ]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("probe the boundary");
    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let result = row.result.unwrap_or_default();
    assert!(
        result.contains("stopped: the sandbox refused 4 tool call(s)"),
        "the repeated refusal did not end the row: {result}"
    );
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("sandbox refusal repeated after the stop notice")),
        "the repeated sandbox stop was not recorded: {:?}",
        row.notices
    );
    assert_eq!(
        a.provider().calls.load(Ordering::SeqCst),
        4,
        "another request was sent after the repeated refusal"
    );
    assert_eq!(a.queue.all_nodes().len(), 1);
}

/// A model that delivered the task may still name the polish it would do
/// next. `need: no` says so, and an aggressive row leaves it as an offer
/// instead of opening another row for work nobody asked for.
#[tokio::test]
async fn given_an_aggressive_row_whose_next_block_says_need_no_then_the_move_is_left_as_an_offer() {
    let dir = TempDir::new().unwrap();
    let answer = "delivered the keybinding.\n\n```next\nleft: optional polish\nneed: no\nfix: tidy the round loop\n```";
    let provider = Scripted::new(vec![Completion::text(answer, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("do the work");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "a move the model marked optional opened another row"
    );
    let result = row.result.unwrap_or_default();
    assert!(
        result.contains("```next") && result.contains("need: no"),
        "the optional move was taken out of the answer that still had to offer it: {result}"
    );
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("next block says need: no")),
        "the optional stop was not recorded: {:?}",
        row.notices
    );
}

#[tokio::test]
async fn given_an_aggressive_row_whose_next_block_says_need_yes_then_the_chain_still_opens_the_next_row()
 {
    let dir = TempDir::new().unwrap();
    let answer =
        "still working.\n\n```next\nleft: the retry loop\nneed: yes\nfix: tighten the loop\n```";
    let provider = Scripted::new(vec![Completion::text(answer, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("do the work");

    a.step().await.unwrap();

    let rows = a.queue.all_nodes();
    assert_eq!(rows.len(), 2, "a needed move did not open the next row");
    assert_eq!(rows[1].title, "tighten the loop");
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
}

#[tokio::test]
async fn given_a_oneshot_row_whose_next_block_says_need_no_then_it_completes_without_another_request()
 {
    let dir = TempDir::new().unwrap();
    let answer = "delivered the work.\n\n```next\nleft: optional polish\nneed: no\ncheck: rerun the lanes\n```";
    let provider = Scripted::new(vec![Completion::text(answer, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(&a, Oneshot::default());

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.bills.len(),
        1,
        "a oneshot row kept working for a move the model marked optional"
    );
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "a oneshot row opened another row"
    );
}
