//! Stories for what a row says its work will cost before it spends it.
//!
//! The human's attention is the scarce thing: a wall after the spend is a
//! person deciding what the machine should try next. So the first message of a
//! row is the estimate and the round after it is the work; what the price buys
//! is not a gate but a promise the row, its report and the rows after it are
//! read against.

use pearl_core::{Cost, NodeState, Plan, Queue, Settings};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const SMALL: &str = "one edit in one file.\n\n```plan\nrounds: 2\ntokens: 20k\nminutes: 1\n```";

/// One round of a scripted conversation: words, the calls it asks for, or
/// both at once -- a round that prices its work and starts reading in the same
/// message.
enum Step {
    Say(&'static str),
    Call(Vec<(&'static str, &'static str)>),
    SayAndCall(&'static str, Vec<(&'static str, &'static str)>),
}

/// A provider that answers from a script, one round at a time, and keeps every
/// request it was asked so a story can read what the model would have read.
struct Script {
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
    round: AtomicUsize,
    steps: Vec<Step>,
}

impl Script {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            asked: Arc::new(Mutex::new(Vec::new())),
            round: AtomicUsize::new(0),
            steps,
        }
    }
}

impl Provider for Script {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        match self.steps.get(n) {
            Some(Step::Say(text)) => Ok(Completion {
                usage: Usage {
                    prompt_tokens: 6_000,
                    completion_tokens: 60,
                    cached_tokens: 0,
                    ..Usage::default()
                },
                ..Completion::text(*text, "mock")
            }),
            Some(Step::SayAndCall(text, calls)) => {
                let tool_calls = calls
                    .iter()
                    .enumerate()
                    .map(|(i, (name, args))| ToolCall {
                        id: format!("c{n}_{i}"),
                        kind: "function".into(),
                        function: Function {
                            name: (*name).into(),
                            arguments: (*args).into(),
                        },
                    })
                    .collect();
                Ok(Completion {
                    content: String::from(*text),
                    tool_calls,
                    usage: Usage {
                        prompt_tokens: 6_000,
                        completion_tokens: 60,
                        cached_tokens: 0,
                        ..Usage::default()
                    },
                    ..Completion::text(*text, "mock")
                })
            }
            Some(Step::Call(calls)) => {
                let tool_calls = calls
                    .iter()
                    .enumerate()
                    .map(|(i, (name, args))| ToolCall {
                        id: format!("c{n}_{i}"),
                        kind: "function".into(),
                        function: Function {
                            name: (*name).into(),
                            arguments: (*args).into(),
                        },
                    })
                    .collect();
                Ok(Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls,
                    usage: Usage {
                        prompt_tokens: 6_000,
                        completion_tokens: 60,
                        cached_tokens: 0,
                        ..Usage::default()
                    },
                })
            }
            None => Ok(Completion::text("answered", "mock")),
        }
    }
}

fn setup(dir: &TempDir, script: Script, preset: Option<&str>) -> Runner<Script> {
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let settings = Settings::new("mock");
    if let Some(line) = preset {
        settings.apply(line).unwrap();
    }
    Runner::new(Queue::new(), script, store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

fn said(request: &CompletionRequest) -> String {
    request
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_priced_a_small_change_when_it_is_run_then_the_work_starts_without_a_key()
{
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(SMALL),
        Step::Say("changed the view, and the line reads `❯`"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    let (id, _) = a.queue.append("move the cursor mark");
    a.run().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done, "a small price should not wait");
    assert_eq!(row.plan.map(|p| p.tokens), Some(20_000));
    assert_eq!(
        row.result.as_deref(),
        Some("changed the view, and the line reads `❯`")
    );

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "the estimate is a round, not the answer");
    let second = said(&asked[1]);
    assert!(
        second.contains("the plan is taken"),
        "the round after the price did not say it was taken: {second}"
    );
}

// The price this story carries is the third shape a real row wrote: all three
// counts on one line, separated by commas. The row settled unpriced and Done
// after one round, having announced the work it never did. The price is the
// one a person reads, so it has to be the one the loop reads.
#[rstest]
#[tokio::test]
async fn given_a_row_that_priced_its_work_on_one_line_when_it_is_run_then_the_work_starts() {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(
            "我先查一下仓库里 pre-commit 的实际行为。\n\n\
             ```plan\nrounds: 3, tokens: 25k, minutes: 3\n```",
        ),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Say("the hook formats one file at a time"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    let (id, _) = a.queue.append("check the hook");
    a.run().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(
        row.plan,
        Some(pearl_core::Plan::new(3, 25_000, 3)),
        "the price on one line was not read"
    );
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.cost.rounds, 3,
        "the price, the work it priced, and the answer: three rounds"
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 3, "price, work, answer");
}

// The price this story carries is the one the first real row wrote, word
// before number, and the row answered without the work ever starting: the
// estimate had been read as prose. A price a person would read is a price.
#[rstest]
#[tokio::test]
async fn given_a_row_that_priced_a_small_change_count_first_when_it_is_run_then_the_work_starts() {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(
            "I'll search ci/ for the workflow and answer in a file and a line.\n\n\
             ```plan\n2 rounds\n12k tokens\n2 minutes\n```",
        ),
        Step::Say("`ci/status.yml` has a cron trigger and sends the counts"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    let (id, _) = a.queue.append("does anything send the download counts?");
    a.run().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.plan.map(|p| p.tokens),
        Some(12_000),
        "the price was read as prose"
    );

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "the estimate is a round, not the answer");
    assert!(said(&asked[1]).contains("the plan is taken"));
}

#[rstest]
#[tokio::test]
async fn given_two_rows_that_promised_and_spent_when_a_third_is_priced_then_its_first_request_carries_their_bills()
 {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(SMALL),
        Step::Say("first done"),
        Step::Say(SMALL),
        Step::Say("second done"),
        Step::Say(SMALL),
        Step::Say("third done"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    a.queue.append("the first row");
    a.queue.append("the second row");
    a.queue.append("the third row");
    a.run().await.unwrap();

    // A row in a line reads the log of the rows above it, so the third row's
    // request carries the other two as well -- the ledger is what it carries
    // that they cannot: their price against their bill.
    let asked = asked.lock().unwrap();
    let first_of_the_third = said(asked.last().unwrap());
    assert!(first_of_the_third.contains("the third row"));
    assert!(
        first_of_the_third.contains("[the last 2 rows on this tree, promised -> spent:"),
        "the third row priced without the bills of the two before it: {first_of_the_third}"
    );
    assert!(
        first_of_the_third.contains("~2r/20.0k -> 2r/12.0k"),
        "the bills of the two rows before it are not on the line: {first_of_the_third}"
    );
    // A pair of numbers is something the model has to divide; the quotient is
    // what it acts on. So the line carries the quotient, and the task the bill
    // was earned on, because a miss nobody can name is a miss nobody learns.
    assert!(
        first_of_the_third.contains("\"the first row\" ~2r/20.0k -> 2r/12.0k")
            && first_of_the_third.contains("(rounds 1.0x, tokens 0.6x, minutes 0.0x)"),
        "the line does not say whose bill it is or how far off it ran: {first_of_the_third}"
    );
    // A quotient is not a starting point: the row about to price itself still
    // has to turn two rows of history into numbers it can copy. The anchor
    // names the price those rows actually paid, in the whole-row units the
    // promise is written in.
    assert!(
        first_of_the_third.contains(
            "[price anchor: the last 2 rows ran 2 rounds, 6.0k tokens a round and 12.0k tokens the whole row; their prices named 2 rounds and ran 1.0x that. Price the whole row: each round re-sends the conversation.]"
        ),
        "the third row was not given the price the rows before it paid: {first_of_the_third}"
    );
}

// The first rows wrote the price the model keeps writing by instinct: two
// rounds, twenty thousand tokens. They each ran to six rounds. A ledger that
// only reports the miss leaves the next row to guess again; the anchor has to
// carry the correction into the numbers, or the same price is written a third
// time.
#[rstest]
#[tokio::test]
async fn given_rows_that_ran_three_times_their_price_when_a_third_is_priced_then_the_anchor_names_the_correction()
 {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(SMALL),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Say("first done"),
        Step::Say(SMALL),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Say("second done"),
        Step::Say(SMALL),
        Step::Say("third done"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    a.queue.append("the first row");
    a.queue.append("the second row");
    a.queue.append("the third row");
    a.run().await.unwrap();

    let asked = asked.lock().unwrap();
    let first_of_the_third = said(asked.last().unwrap());
    assert!(
        first_of_the_third.contains(
            "[price anchor: the last 2 rows ran 6 rounds, 6.0k tokens a round and 36.0k tokens the whole row; their prices named 2 rounds and ran 3.0x that. Price the whole row: each round re-sends the conversation.]"
        ),
        "the anchor did not carry the miss into a price the third row can use: {first_of_the_third}"
    );
}

// Most rows never write a price. An anchor built only from the rows that did
// would name the last two priced rows as "the last two rows" when an unpriced
// row stands between them and the human, and its number would be days old.
// The bill is there whether or not the row wrote a price, so it counts.
#[rstest]
#[tokio::test]
async fn given_an_unpriced_row_between_two_priced_rows_when_a_fourth_is_priced_then_the_anchor_counts_it()
 {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::Say(SMALL),
        Step::Say("first done"),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Call(vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Say("second done"),
        Step::Say(SMALL),
        Step::Say("third done"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    a.queue.append("the first row");
    a.queue.append("the second row");
    a.queue.append("the third row");
    a.run().await.unwrap();

    let asked = asked.lock().unwrap();
    let first_of_the_third = said(asked.last().unwrap());
    assert!(
        first_of_the_third.contains(
            "[price anchor: the last 2 rows ran 4 rounds, 6.0k tokens a round and 24.0k tokens the whole row; their prices named 2 rounds and ran 1.0x that. Price the whole row: each round re-sends the conversation.]"
        ),
        "the unpriced row's bill was left out of the anchor: {first_of_the_third}"
    );
}

// The price is a round, and a round is a line. It was billed as `answer`, the
// same word as the round that does the work, so the line that spends the most
// -- the whole request before a single file is read -- said the least, and the
// human reading the report could not tell a row's promise from its answer.
#[rstest]
#[tokio::test]
async fn given_a_row_that_priced_its_work_when_the_first_round_is_billed_then_the_line_says_it_was_a_price()
 {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![Step::Say(SMALL), Step::Say("changed the view")]);
    let mut a = setup(&dir, script, None);
    let (id, _) = a.queue.append("move the cursor mark");
    a.run().await.unwrap();

    let row = a.queue.get(id).unwrap();
    let first = row.bills.first().expect("the price was not billed at all");
    assert_eq!(
        first.note, "plan",
        "the round that priced the work was billed as {:?}",
        first.note
    );
}

// A row can price its work and start reading in the same message -- the price
// read the tree, and the model put the first read in the same answer instead
// of spending a round on words alone. That round asked for a tool, so it went
// down the tool branch and the price block below it was never reached: the row
// ran its whole life against nothing, and its handover said `promised nothing`
// about a promise the model had made.
#[rstest]
#[tokio::test]
async fn given_a_row_that_priced_its_work_and_read_in_one_message_when_it_is_run_then_the_promise_is_recorded()
 {
    let dir = TempDir::new().unwrap();
    let script = Script::new(vec![
        Step::SayAndCall(SMALL, vec![("read", r#"{"path":"a.txt"}"#)]),
        Step::Say("read it, and it is one line"),
    ]);
    let asked = script.asked.clone();
    let mut a = setup(&dir, script, None);
    let (id, _) = a.queue.append("say what the file holds");
    a.run().await.unwrap();

    let row = a.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.plan,
        Some(pearl_core::Plan::new(2, 20_000, 1)),
        "the price was in the message that read the file, and the row lost it"
    );
    // The round did a read, so its line still says the read; the promise has a
    // line of its own above the rounds.
    let first = row.bills.first().expect("the round was not billed");
    assert!(
        first.note.starts_with("read"),
        "the round that read was billed as {:?}",
        first.note
    );
    let asked = asked.lock().unwrap();
    assert!(
        said(asked.last().unwrap()).contains("the plan is taken"),
        "the round after the read was not told the price had landed"
    );
}

// The log has a median promise of six minutes against a row clock of about
// one. The ledger and the anchor named rounds and tokens only, so the next
// row had no number to correct the one estimate that was always wrong.
#[rstest]
fn given_rows_whose_clock_ran_longer_than_their_minutes_when_a_next_row_is_priced_then_the_anchor_names_the_clock()
 {
    let rows = vec![
        (
            String::from("first"),
            None,
            Some(Plan::new(4, 40_000, 2)),
            Cost {
                up: 60_000,
                down: 2_000,
                ms: 180_000,
                rounds: 6,
                ..Default::default()
            },
        ),
        (
            String::from("second"),
            None,
            Some(Plan::new(6, 60_000, 3)),
            Cost {
                up: 90_000,
                down: 3_000,
                ms: 270_000,
                rounds: 9,
                ..Default::default()
            },
        ),
        (
            String::from("third"),
            None,
            Some(Plan::new(8, 80_000, 4)),
            Cost {
                up: 120_000,
                down: 4_000,
                ms: 360_000,
                rounds: 12,
                ..Default::default()
            },
        ),
    ];
    let said = pearl_runner::facts::price_anchor(&rows);
    assert!(
        said.contains("4m on the clock"),
        "the anchor did not name what the rows' clocks actually said: {said}"
    );
    assert!(
        said.contains(
            "their prices named 6 rounds and 3 min and ran 1.5x rounds and 1.5x minutes that"
        ),
        "the anchor did not say how far the minutes missed: {said}"
    );
}
