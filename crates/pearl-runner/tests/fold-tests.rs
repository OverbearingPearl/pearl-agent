//! Stories for a row that folds its history into a page: the page has to make
//! the request the next round sends lighter, measured in the same units the
//! wire is billed in.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use std::sync::Mutex;
use tempfile::TempDir;

/// Reads one large file per round, then writes a carry page, then answers.
struct PagesAfterReads {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
    reads: usize,
}

impl Provider for PagesAfterReads {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        if round < self.reads {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: String::from("mock"),
                tool_calls: vec![ToolCall {
                    id: format!("c{round}"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("read"),
                        arguments: format!(r#"{{"path":"f{round}.txt"}}"#),
                    },
                }],
                usage: Default::default(),
            });
        }
        if round == self.reads {
            return Ok(Completion {
                content: "```carry\nPAGE: the files were read; carry on.\n```".into(),
                reasoning: None,
                model: String::from("mock"),
                tool_calls: Vec::new(),
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

/// Token figures in a notice, back to counts, so one number can be compared
/// with another without depending on how the formatter rounded.
fn count(label: &str) -> u32 {
    let label = label.trim();
    if let Some(k) = label.strip_suffix('k') {
        let n: f64 = k.trim().parse().expect("token figure");
        (n * 1000.0).round() as u32
    } else {
        label.parse().expect("token figure")
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row whose stub folds already shrank its request"
    when "it writes a carry page"
    then "the page is weighed on the wire and never enlarges the request" {
        let dir = TempDir::new().unwrap();
        for n in 0..6 {
            std::fs::write(dir.path().join(format!("f{n}.txt")), "x".repeat(6000)).unwrap();
        }
        let settings = Settings::new("mock");
        settings.apply("window 4000").unwrap();
        let store = Store::open(dir.path().join("fold.jsonl")).unwrap();
        let provider = PagesAfterReads {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
            reads: 6,
        };
        let mut runner = Runner::new(Queue::new(), provider, store, "mock")
            .with_settings(settings)
            .with_tools(dir.path(), Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("read the files");

        runner.run().await.unwrap();

        let row = runner.queue.get(id).unwrap();
        assert_eq!(row.state, NodeState::Done);
        assert!(
            row.notices
                .iter()
                .any(|notice| notice.contains("older tool outputs to stubs")),
            "the scenario never reached stub folding: {:?}",
            row.notices
        );
        let pages: Vec<&String> = row
            .notices
            .iter()
            .filter(|notice| notice.contains("rounds into a page"))
            .collect();
        assert!(!pages.is_empty(), "no page was folded: {:?}", row.notices);
        for page in pages {
            let figures = page
                .split_once("into a page, ")
                .and_then(|(_, rest)| rest.split_once(", "))
                .map(|(_, figures)| figures)
                .and_then(|figures| figures.strip_suffix(", to fit the window"))
                .unwrap_or_else(|| panic!("unreadable page notice: {page}"));
            let (before, after) = figures
                .split_once(" -> ")
                .unwrap_or_else(|| panic!("unreadable page notice: {page}"));
            assert!(
                count(after) <= count(before),
                "the fold made the request heavier: {page}"
            );
        }
        assert!(
            !row.notices
                .iter()
                .any(|notice| notice.contains("would not shrink the request")),
            "the page was wrongly refused: {:?}",
            row.notices
        );
    }
}
