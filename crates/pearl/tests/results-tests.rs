//! Stories for what a long task carries: the newest tool outputs whole, the
//! older ones a line, and the human told that is what happened.
//!
//! A night of shell work is mostly output. On the log this was read from, tool
//! results were four fifths of every request and the model's own answers were
//! under a fiftieth. The human pays for the same `grep` forty times because
//! each round re-reads the whole conversation -- and the fortieth reading of
//! the first `grep` is worth nothing that the first reading was not.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use pearl_core::{NodeState, Queue, Settings};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use tempfile::TempDir;

/// The shell's own way of printing a file. `cat` on Windows is an MSYS
/// program, and the sandbox cannot start one (ADR 19), so a story that asks
/// for it there measures the cage instead of the feature it names.
fn read_work() -> String {
    let verb = if cfg!(windows) { "type" } else { "cat" };
    format!(r#"{{"command":"{verb} work.txt"}}"#)
}

/// Twelve files written by one command in the shell each platform runs. A
/// POSIX loop on Windows is a syntax error in cmd.exe, and the story would
/// then measure the shell instead of the report; the batch file's own loop
/// variable carries two per cent signs because cmd parses it as a script.
#[cfg(not(windows))]
const WRITE_TWELVE: &str =
    "for i in 01 02 03 04 05 06 07 08 09 10 11 12; do echo $i > f$i.txt; done";
#[cfg(windows)]
const WRITE_TWELVE: &str =
    "for %%i in (01 02 03 04 05 06 07 08 09 10 11 12) do @echo %%i > f%%i.txt";

/// The rows as text, the way the pane would read them.
macro_rules! rows_text {
    ($rows:expr) => {
        $rows
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<String>>()
            .join("\n")
    };
}

/// A provider that runs one shell command and then answers.
struct ShellWriter {
    calls: AtomicUsize,
    command: &'static str,
}

impl Provider for ShellWriter {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: format!(r#"{{"command":"{}"}}"#, self.command),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

/// A night of reading the same file: `rounds` rounds of `cat`, then an answer.
struct Printer {
    rounds: usize,
    asked: Mutex<Vec<CompletionRequest>>,
    done: AtomicUsize,
}

impl Printer {
    fn new(rounds: usize) -> Self {
        Self {
            rounds,
            asked: Mutex::new(Vec::new()),
            done: AtomicUsize::new(0),
        }
    }

    fn last(&self) -> CompletionRequest {
        self.asked.lock().unwrap().last().unwrap().clone()
    }
}

impl Provider for Printer {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let round = self.done.fetch_add(1, Ordering::SeqCst);
        let mut done = if round < self.rounds {
            Completion {
                content: if round == 0 {
                    String::from("do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```")
                } else {
                    String::new()
                },
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "bash".into(),
                        arguments: read_work().into(),
                    },
                }],
                usage: Usage::default(),
            }
        } else {
            Completion::text("the file is the same every time", "mock")
        };
        done.usage = Usage {
            prompt_tokens: 1_000,
            completion_tokens: 20,
            cached_tokens: 0,
            ..Usage::default()
        };
        Ok(done)
    }
}

/// An answer that keeps the row at work long enough for the report to be
/// read while it waits. The flag says the request is in flight, so the story
/// does not guess at the provider's timing.
struct Waiting {
    entered: Arc<AtomicBool>,
}

impl Provider for Waiting {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.entered.store(true, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(250)).await;
        Ok(Completion {
            content: String::from(
                "the work is done.\n\n```plan\nrounds: 1\ntokens: 1k\nminutes: 1\n```",
            ),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Usage::default(),
        })
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row whose first round is still waiting for the model"
    when "the report is read"
    then "it says how long this round has been at work" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let entered = Arc::new(AtomicBool::new(false));
        let mut runner = Runner::new(
            queue.clone(),
            Waiting {
                entered: entered.clone(),
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"));
        let (id, _) = queue.append("answer the question");
        let running = tokio::spawn(async move { runner.step().await });

        while !entered.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Give the clock something to count before the answer lands.
        tokio::time::sleep(Duration::from_millis(60)).await;

        let app = pearl_tui::App::new(queue.clone());
        let report = rows_text!(pearl_tui::report_lines(&app, 80));
        assert!(
            report.contains("round 1") && report.contains("so far"),
            "the round in flight had no clock in the report:\n{report}"
        );
        assert_eq!(
            queue.get(id).map(|n| n.state),
            Some(NodeState::Running),
            "the story did not read the report while work was in flight"
        );
        running.await.unwrap().unwrap();
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row that wrote a file through a shell command"
    when "the report is read"
    then "it names the path that the shell wrote" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let mut runner = Runner::new(
            queue.clone(),
            ShellWriter {
                calls: AtomicUsize::new(0),
                command: "echo made > made.txt",
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("make a file");
        runner.run().await.unwrap();

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        assert!(
            report.contains("one path changed: made.txt"),
            "the count did not name the shell's path:\n{report}"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row whose one command wrote more files than a line can hold"
    when "the report is read"
    then "it names a few and says how many it did not name" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let mut runner = Runner::new(
            queue.clone(),
            ShellWriter {
                calls: AtomicUsize::new(0),
                command: WRITE_TWELVE,
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("make a dozen files");
        runner.run().await.unwrap();

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        assert!(
            report.contains(
                "12 paths changed: f01.txt, f02.txt, f03.txt, f04.txt, f05.txt, and 7 more"
            ),
            "the report did not bound the names it printed:\n{report}"
        );
        assert!(
            !report.contains("f12.txt"),
            "a name past the bound still reached the line:\n{report}"
        );
    }
}

// Thirty readings of one file. The newest few are the work in hand; the rest
// are a line saying how much was there, and the person is told so rather than
// left to wonder why the agent stopped quoting its first command.
#[rstest]
#[tokio::test]
async fn given_a_night_of_reading_one_file_when_the_report_is_read_then_the_older_outputs_are_a_line_and_the_row_says_so()
 {
    let dir = TempDir::new().unwrap();
    let body = "x".repeat(2_000);
    std::fs::write(dir.path().join("work.txt"), format!("{body}\n")).unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(queue.clone(), Printer::new(30), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
    // Thirty reads of one file are also thirty rounds that only looked, which
    // no longer stops a row: the story is about a folded output's words.
    queue.append("read work.txt until you are sure");

    runner.run().await.unwrap();

    let last = runner.provider().last();
    let outputs: Vec<&str> = last
        .messages
        .iter()
        .filter(|m| m.tool_call_id.is_some())
        .map(|m| m.content.as_str())
        .collect();
    assert!(
        outputs.len() >= 30,
        "the night did not happen: {}",
        outputs.len()
    );
    assert!(
        outputs[0].starts_with("[folded:"),
        "the first output was carried whole on the last request: {}",
        outputs[0]
    );
    assert!(
        outputs.last().unwrap().contains(&body),
        "the newest output is the work in hand and must be whole"
    );
    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("the log keeps them whole"),
        "the row never says what became of the older outputs:\n{report}"
    );
    let notice = report
        .lines()
        .find(|line| line.contains("results: folded"))
        .expect("the report has no line about the folded outputs");
    // The hour it happened at leads, the round follows: a row read back after
    // a resume is a list of things that happened at different times, and the
    // round is a count, not a clock.
    let said = notice.trim_start().trim_start_matches('·').trim_start();
    assert!(
        said.len() > "00:00 round 1: ".len()
            && said.as_bytes()[2] == b':'
            && said["00:00".len()..].starts_with(" round "),
        "the line says what happened but not when, or not which round it happened in:\n{report}"
    );
}

// A row that read and changed nothing says so before its answer, because that
// is the fact a human checks first: the answer is words, and the tree is what
// happened.
#[rstest]
#[tokio::test]
async fn given_a_row_that_read_the_tree_and_changed_nothing_when_the_report_is_read_then_it_says_the_tree_is_as_it_was()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "the same every time\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(queue.clone(), Printer::new(2), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    queue.append("read work.txt and say what it holds");
    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("nothing in the tree changed"),
        "the report did not say the tree was untouched: {report}"
    );
    assert!(
        report.contains("the file is the same every time"),
        "the answer did not follow the fact: {report}"
    );
}

// The line is a promise to the row after it, so it is on the screen the human
// reads: what the next row will be told, next to what this one did.
#[rstest]
#[tokio::test]
async fn given_a_row_that_settled_when_the_report_is_read_then_it_shows_the_line_it_left() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "the same every time\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(queue.clone(), Printer::new(2), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    queue.append("read work.txt and say what it holds");
    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("handed on: read work.txt and say what it holds"),
        "the report does not say what the row left: {report}"
    );
    assert!(
        report.contains("nothing in the tree changed"),
        "the line it left does not say the tree was untouched: {report}"
    );
}

/// A row that prices three rounds and answers in one is the shape a human
/// cannot tell from a question answered well -- so the line states the two
/// numbers and leaves the judgement to the person reading it.
struct Pricer {
    rounds: AtomicUsize,
}

impl Provider for Pricer {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        let said = if self.rounds.fetch_add(1, Ordering::SeqCst) == 0 {
            "I will find where the downloads are wired.\n\n\
             ```plan\nrounds: 3, tokens: 25k, minutes: 3\n```\n"
        } else {
            "the manifest names no trigger for it"
        };
        let mut done = Completion::text(said, "mock");
        done.usage = Usage {
            prompt_tokens: 4_500,
            completion_tokens: 60,
            cached_tokens: 0,
            ..Usage::default()
        };
        Ok(done)
    }
}

// The row promised three rounds, spent two, and touched nothing: on the screen
// that is one line saying so, next to the answer it produced instead.
#[rstest]
#[tokio::test]
async fn given_a_row_that_promised_more_than_it_spent_when_the_report_is_read_then_the_line_names_both_numbers()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(
        queue.clone(),
        Pricer {
            rounds: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    queue.append("where is the downloads workflow wired");
    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("nothing in the tree changed; promised ~3 rounds, spent 2"),
        "the report does not put the promise beside what was spent: {report}"
    );
}

/// The answer a row gives once the tools are gone, and the three moves it
/// names in the block the surface reads out.
const CLOSING: &str = "The glyph is not on disk yet; what is left is to write it.

```next
finish the cursor glyph in view.rs
split the row between the cursor and the topic
stop and ask which glyph reads as a cursor
```";

/// A provider that reads for `rounds` rounds and then answers in words: the
/// shape a row settles in when it reads drunk.
struct Naming {
    round: AtomicUsize,
    rounds: usize,
}

impl Provider for Naming {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        if n >= self.rounds {
            return Ok(Completion::text(CLOSING, "mock"));
        }
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![pearl_provider::ToolCall {
                id: format!("c{n}"),
                kind: "function".into(),
                function: pearl_provider::Function {
                    name: "read".into(),
                    arguments: r#"{"path":"work.txt"}"#.into(),
                },
            }],
            usage: Usage::default(),
        })
    }
}

// A row that reads drunk has work left it knows how to start, and the screen
// says so by opening that work as the row after it. The alternative -- three
// keys under the answer -- is the run handing the decision back to the human
// and stopping there, which is where the row already was.
#[rstest]
#[tokio::test]
async fn given_a_row_that_reads_drunk_when_the_report_is_read_then_the_work_is_a_row_and_not_a_key()
{
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(
        queue.clone(),
        Naming {
            round: AtomicUsize::new(0),
            rounds: 12,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("find the cursor glyph");
    for _ in 0..20 {
        if queue.get(id).unwrap().is_settled() {
            break;
        }
        runner.step().await.unwrap();
    }

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        !report.contains("Alt-1") && !report.contains("M-1"),
        "the settled row still offers a key to press: {report}"
    );
    let screen = pearl_tui::screen(&app, 100, 24);
    assert!(
        screen.contains("finish the cursor glyph in view.rs"),
        "the work it left is not on the screen as a row: {screen}"
    );
}

/// A row that says what it did and what is left, and then answers the human.
/// The page comes first and no tool runs with it: the model folded because the
/// room line asked, not after a round of work.
struct FoldsThenAnswers {
    asked: Mutex<Vec<CompletionRequest>>,
    page: &'static str,
}

impl Provider for FoldsThenAnswers {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let n = self.asked.lock().unwrap().len();
        self.asked.lock().unwrap().push(request);
        if n == 0 {
            return Ok(Completion::text(
                "I will read it.\n\n```plan\nrounds: 3\ntokens: 18k\nminutes: 2\n```",
                "mock",
            ));
        }
        if n == 1 {
            return Ok(Completion::text(self.page, "mock"));
        }
        Ok(Completion::text("the answer is alpha", "mock"))
    }
}

// A round may answer with a page, and the page is worth keeping -- but it
// stands in for the rounds above it, not for the answer. The row that settled
// on its own page showed the human a bill where their question's answer
// belonged, and nothing in the log said otherwise.
#[rstest]
#[tokio::test]
async fn given_a_round_that_writes_a_page_and_answers_nothing_when_the_report_is_read_then_the_person_reads_the_answer_and_what_the_page_replaced()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let provider = FoldsThenAnswers {
        asked: Mutex::new(Vec::new()),
        page: "```carry\nread work.txt;\nstill owed: the answer.\n```\n",
    };
    let mut runner = Runner::new(queue.clone(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("what does work.txt say?");

    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100)).replace('\n', "");
    assert!(
        report.contains("the answer is alpha"),
        "the person was shown a bill where the answer belongs:\n{report}"
    );
    assert!(
        !report.contains("still owed: the answer"),
        "the page stands on the screen as if it were the answer:\n{report}"
    );
    assert!(
        report.contains("would have replaced nothing"),
        "the person was not told why the page was not taken:\n{report}"
    );
}

// Thirteen readings of one eight-kilobyte file: twenty-six thousand tokens of
// output, which is more than the work in hand may carry. The count of twelve
// would have carried all thirteen -- and folded nothing, because the seam had
// not moved. The budget is what makes the tail small enough to answer from.
/// A night of reading one big file, billing what it was sent. `Printer` bills
/// a flat thousand tokens, which teaches the meter that an eight-kilobyte
/// output costs a tenth of what it does; a story about a budget would then be
/// measuring the lie.
struct Reader {
    rounds: usize,
    asked: Mutex<Vec<CompletionRequest>>,
    done: AtomicUsize,
}

impl Reader {
    fn last(&self) -> CompletionRequest {
        self.asked.lock().unwrap().last().unwrap().clone()
    }
}

impl Provider for Reader {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let billed = request
            .messages
            .iter()
            .map(|m| m.content.chars().count() as u32)
            .sum::<u32>()
            .div_ceil(4);
        self.asked.lock().unwrap().push(request);
        let round = self.done.fetch_add(1, Ordering::SeqCst);
        let mut done = if round < self.rounds {
            Completion {
                content: if round == 0 {
                    String::from("do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```")
                } else {
                    String::new()
                },
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: read_work().into(),
                    },
                }],
                usage: Usage::default(),
            }
        } else {
            Completion::text("the file is the same every time", "mock")
        };
        done.usage = Usage {
            prompt_tokens: billed,
            completion_tokens: 20,
            cached_tokens: 0,
            ..Usage::default()
        };
        Ok(done)
    }
}

#[rstest]
#[tokio::test]
async fn given_a_night_of_outputs_heavier_than_the_work_in_hand_holds_when_the_report_is_read_then_the_older_ones_are_a_line_and_the_row_says_what_the_tail_weighed()
 {
    let dir = TempDir::new().unwrap();
    let body = "x".repeat(6_000);
    std::fs::write(dir.path().join("work.txt"), format!("{body}\n")).unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let reader = Reader {
        rounds: 13,
        asked: Mutex::new(Vec::new()),
        done: AtomicUsize::new(0),
    };
    let mut runner = Runner::new(queue.clone(), reader, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
    queue.append("read work.txt until you are sure");

    runner.run().await.unwrap();

    let last = runner.provider().last();
    let outputs: Vec<&str> = last
        .messages
        .iter()
        .filter(|m| m.tool_call_id.is_some())
        .map(|m| m.content.as_str())
        .collect();
    // The seam sits at sixteen, and thirteen outputs never reach it. Every one
    // of them is older than the work in hand, so every one of them is a line:
    // the budget wins, because the alternative is a request past the point the
    // fold was aiming at.
    assert_eq!(outputs.len(), 13, "the night did not happen");
    let stubs = outputs
        .iter()
        .filter(|out| out.starts_with("[folded:"))
        .count();
    let whole = outputs.len() - stubs;
    assert!(
        stubs > 0,
        "thirteen outputs of six kilobytes were all carried whole: {:?}",
        outputs
            .iter()
            .map(|o| &o[..o.len().min(40)])
            .collect::<Vec<_>>()
    );
    assert!(
        whole < 12,
        "the work in hand was still counted rather than weighed: {whole} outputs"
    );
    assert!(
        outputs[12].contains(&body),
        "the round was not shown the output it had just asked for"
    );

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 200));
    // The newest notice is the fold as it stood when the count last grew: a row
    // is not interrupted every round to say the same budget again.
    let notice = report
        .lines()
        .rev()
        .find(|line| line.contains("kept the newest"))
        .unwrap_or_else(|| panic!("the row never said what the tail weighed:\n{report}"));
    let tail: usize = notice
        .split("kept the newest ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the notice names no count: {notice}"));
    assert!(
        tail < 12,
        "the notice says twelve outputs were carried whatever they weighed: {notice}"
    );
    assert!(
        notice.contains("of 12000 tokens"),
        "the notice does not say what the tail was bounded by: {notice}"
    );
}
