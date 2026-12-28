//! Stories for round ceilings, PEARL-opened rows and oneshot rows: the round
//! ceiling is the one objective sign the work is unfinished, so an aggressive
//! row opens the next row on the same line by itself (within a chain budget),
//! a cautious row stops at the ceiling and hands the line back to the human,
//! and every row ends when the model answers. A oneshot row keeps working
//! inside itself only until it answers or reaches a ceiling the human set.

use pearl_core::node::Oneshot;
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_cost::Cost;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use pearl_settings::{Flow, Settings};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const ANSWER: &str = "went as far as I could and answered.";
const FINISHED: &str = "finished the work.";

/// A provider that keeps asking for a read until the runner stops it: a row
/// that never answers and is only ever cut off by its round ceiling.
struct AlwaysReads {
    calls: AtomicUsize,
    usage: Usage,
}

impl AlwaysReads {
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
            usage: self.usage.clone(),
        })
    }
}

/// A provider that keeps writing a file until the runner stops it: a row that
/// leaves work on the tree every round, so its chain has progress to read.
struct AlwaysWrites {
    calls: AtomicUsize,
}

impl AlwaysWrites {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}

impl Provider for AlwaysWrites {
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
                    name: "write".into(),
                    arguments: format!(r#"{{"path":"work.txt","content":"round {n}\n"}}"#),
                },
            }],
            usage: Usage::default(),
        })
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

/// A provider that reads once and then answers, keeping every request it was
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
        Ok(Completion::text(ANSWER, "mock"))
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

/// A oneshot row is cut off by the ceiling the human typed: it does not answer
/// its way past it, and the row says why it stopped.
#[tokio::test]
async fn given_a_oneshot_round_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Aggressive);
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
        row.notices.iter().any(|n| n.contains("rounds")),
        "the row did not say why it stopped"
    );
}

#[tokio::test]
async fn given_a_oneshot_fresh_token_ceiling_when_it_is_reached_then_the_row_stops() {
    let dir = TempDir::new().unwrap();
    // 60 fresh tokens per round, never cached: 100 is crossed in round 2.
    let provider = AlwaysReads::billing(60, 0, None);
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
    let provider = AlwaysReads::billing(10, 0, Some(50_000_000));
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
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Aggressive);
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

/// An aggressive row never hands the decision back to a human, and it is not
/// asked for a next block: the model decides when the task is delivered.
#[tokio::test]
async fn given_an_aggressive_row_that_read_a_file_and_is_asked_again_when_the_follow_up_request_is_sent_then_its_status_line_keeps_the_work_with_indecision_and_promises_no_next_block()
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
        status.contains("do not hand the decision back to the human"),
        "the status line does not keep the decision in the row: {status}"
    );
    assert!(
        !status.contains("next block"),
        "the status line still asks for a next block: {status}"
    );
}

/// An aggressive row that answers before its ceiling is the model deciding the
/// task is delivered: the row ends there, nothing opens after it.
#[tokio::test]
async fn given_an_aggressive_row_that_answers_before_its_ceiling_when_it_stops_then_no_row_opens() {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![Completion::text(FINISHED, "mock")]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("deliver the work");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(FINISHED));
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "an answered row opened another row after it"
    );
}

/// The round ceiling is the objective sign the work is unfinished: an
/// aggressive row cut off by it opens the next row on the same line itself.
#[tokio::test]
async fn given_an_aggressive_row_cut_off_by_its_round_ceiling_when_it_stops_then_the_next_row_opens_on_the_same_line()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Aggressive);
    let (id, _) = a.queue.append("do the work that takes long");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let next = a
        .queue
        .all_nodes()
        .into_iter()
        .find(|n| n.id != id)
        .expect("the cut-off aggressive row opened no next row");
    assert_eq!(next.opened_after, Some(id), "the next row was not chained");
    assert!(
        next.title.contains("Continue") && next.title.contains("round limit"),
        "the next row does not say it continues a cut-off row: {}",
        next.title
    );
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("round ceiling") && n.contains("continues the work")),
        "the cut-off row did not say why a row followed it: {:?}",
        row.notices
    );
    assert_eq!(
        a.queue.line_of(next.id),
        a.queue.line_of(id),
        "the continuation left the row's line"
    );
}

/// A commit row runs a short hand-off: cut off by its four-round ceiling, it
/// opens no continuation, so an aggressive run never hands a commit job a
/// full row's budget to wander over work it did not do.
#[tokio::test]
async fn given_an_aggressive_commit_row_cut_off_by_its_round_ceiling_when_it_stops_then_no_row_opens()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Aggressive);
    let (blocker, _) = a.queue.append("work that left changes");
    a.queue.start(blocker).unwrap();
    a.queue.complete(blocker, FINISHED).unwrap();
    let commit = a
        .queue
        .resolve_before(blocker, "Commit the 1 path(s) row left uncommitted: a.txt")
        .unwrap();
    a.queue.commit_of_to(commit, blocker).unwrap();

    a.step().await.unwrap();

    let row = a.queue.get(commit).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.bills.len(),
        4,
        "the commit row did not stop at its short hand-off budget"
    );
    assert_eq!(
        a.queue.all_nodes().len(),
        2,
        "a commit row cut off by its ceiling opened a continuation"
    );
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("commit row") && n.contains("opens no row")),
        "the commit row did not say why no row followed it: {:?}",
        row.notices
    );
}

/// A continuation is titled after the chain's root, not after the row cut off
/// just now: wrapping `Continue "..."` in another pair of quotes grows a
/// nested title the surface cannot read.
#[tokio::test]
async fn given_a_row_that_continues_a_continuation_when_it_is_cut_off_then_the_next_title_names_the_chain_root()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysWrites::new(), Flow::Aggressive);
    let (id, _) = a.queue.append("do the work that takes long");

    for _ in 0..7 {
        a.step().await.unwrap();
    }

    let rows = a.queue.all_nodes();
    assert!(
        rows.len() >= 3,
        "the chain did not open past one continuation: {} rows",
        rows.len()
    );
    let expected = "Continue \"do the work that takes long\" after it reached its round limit";
    for row in rows.iter().filter(|n| n.id != id) {
        assert_eq!(
            row.title, expected,
            "a continuation title nested its parent's Continue title: {}",
            row.title
        );
        assert!(
            !row.title.contains("Continue \"Continue"),
            "the continuation title nested a quoted quote: {}",
            row.title
        );
    }
}

/// A cautious row cut off by its ceiling hands the line back to the human: no
/// row opens after it.
#[tokio::test]
async fn given_a_cautious_row_cut_off_by_its_round_ceiling_when_it_stops_then_no_row_opens() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Cautious);
    let (id, _) = a.queue.append("do the work that takes long");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        1,
        "a cautious row opened a continuation the human did not ask for"
    );
}

/// A chain of cut-off aggressive rows is bounded: two 16-round rows (32
/// rounds) and then the row answers and the line rests.
#[tokio::test]
async fn given_an_aggressive_chain_when_its_round_budget_is_spent_then_no_further_row_opens() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, AlwaysReads::new(), Flow::Aggressive);
    let (first, _) = a.queue.append("do the work that takes forever");

    for _ in 0..6 {
        a.step().await.unwrap();
    }

    let mut rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        2,
        "the chain did not stop at its round budget: {} rows",
        rows.len()
    );
    assert!(
        rows.iter()
            .any(|row| row.notices.iter().any(|n| n.contains("chain budget spent"))),
        "no row said the chain budget ran out"
    );
    rows.sort_by_key(|row| row.serial);
    let last = rows.pop().expect("no row settled");
    assert_ne!(last.id, first, "the first row was the last one");
    assert_eq!(
        last.bills.len(),
        16,
        "the last continuation row did not run its own rounds"
    );
}

/// An ordinary aggressive work row at a realistic size (30k uplink tokens a
/// round) still reaches its 16-round ceiling and opens the next row: the
/// chain token budget does not stop the first handover.
#[tokio::test]
async fn given_an_aggressive_row_at_a_realistic_size_when_it_hits_its_ceiling_then_it_still_auto_advances()
 {
    let dir = TempDir::new().unwrap();
    let provider = AlwaysReads::billing(30_000, 28_500, None);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let (id, _) = a.queue.append("do a normal day's work");

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let next = a
        .queue
        .all_nodes()
        .into_iter()
        .find(|n| n.id != id)
        .expect("a realistic aggressive row did not auto-advance at its ceiling");
    assert_eq!(next.opened_after, Some(id), "the next row was not chained");
    assert!(
        next.title.contains("round limit"),
        "the continuation title does not say it continues a cut-off row: {}",
        next.title
    );
}

/// The uplink token budget is a second fuse: a fat row (260k tokens a round)
/// spends the whole 4M token cap in its own 16 rounds, so no continuation
/// opens and a chain of expensive rows cannot run on and on.
#[tokio::test]
async fn given_a_fat_aggressive_chain_when_its_uplink_budget_is_spent_then_no_further_row_opens() {
    let dir = TempDir::new().unwrap();
    let provider = AlwaysReads::billing(260_000, 250_000, None);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let _ = a.queue.append("do expensive work forever");

    for _ in 0..5 {
        a.step().await.unwrap();
    }

    let rows = a.queue.all_nodes();
    assert_eq!(
        rows.len(),
        1,
        "the token budget did not stop the chain at the one fat row: {} rows",
        rows.len()
    );
    assert!(
        rows.iter()
            .any(|row| row.notices.iter().any(|n| n.contains("chain budget spent"))),
        "no row said the chain budget ran out"
    );
}

/// A oneshot row's own answer ends it: no keep-going loop reads a next block.
#[tokio::test]
async fn given_a_oneshot_row_that_answers_early_when_it_stops_then_it_stopped_at_its_own_answer() {
    let dir = TempDir::new().unwrap();
    let provider = Scripted::new(vec![answer_with_usage(ANSWER, 10, 0, None); 5]);
    let mut a = runner(&dir, provider, Flow::Aggressive);
    let id = place_oneshot(&a, Oneshot::default());

    a.step().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(row.result.as_deref(), Some(ANSWER));
    assert_eq!(
        row.bills.len(),
        1,
        "a oneshot row kept going after its answer"
    );
}

/// A charge on a row is a bill on its clock; kept as a tiny helper so a story
/// that needs a row already near its ceiling reads as one line.
#[allow(dead_code)]
fn charge_rounds<P: Provider + Send + Sync + 'static>(
    runner: &Runner<P>,
    id: pearl_core::NodeId,
    rounds: usize,
) {
    for _ in 0..rounds {
        runner.queue.charge(id, Cost::round(20_000, 10, 1));
    }
}
