//! Stories for what a row says when its cache lets go.
//!
//! A conversation that grows round by round rides the endpoint's cache: the
//! bills show the share served from cache sitting near the top. On the log
//! these stories were measured from, twenty-six rounds fell off that cliff
//! mid-task and paid 462k tokens at full price -- a sixth of all full-price
//! spend -- and no line ever said the fall had happened.

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use std::sync::Mutex;
use tempfile::TempDir;

/// A provider that reads a plan of reads, one round at a time, answers when
/// the plan runs out, and bills each round from a plan of `(up, cached)`:
/// a row riding its cache, until a round where it does not.
struct Trend {
    plan: Mutex<Vec<(u32, u32)>>,
}

impl Trend {
    fn new(plan: Vec<(u32, u32)>) -> Self {
        Self {
            plan: Mutex::new(plan),
        }
    }
}

impl Provider for Trend {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let next = {
            let mut plan = self.plan.lock().unwrap();
            if plan.is_empty() {
                None
            } else {
                Some(plan.remove(0))
            }
        };
        let (up, cached) = next.unwrap_or((600, 600));
        let tool_calls = if next.is_some() {
            vec![pearl_provider::ToolCall {
                id: "c".into(),
                kind: "function".into(),
                function: pearl_provider::Function {
                    name: "read".into(),
                    arguments: r#"{"path":"a.txt"}"#.into(),
                },
            }]
        } else {
            vec![]
        };
        Ok(Completion {
            content: if next.is_some() {
                String::new()
            } else {
                "answered".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Usage {
                prompt_tokens: up,
                completion_tokens: 20,
                cached_tokens: cached,
                ..Usage::default()
            },
        })
    }
}

fn setup(dir: &TempDir, plan: Trend) -> Runner<Trend> {
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), plan, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

fn cache_notices(runner: &Runner<Trend>, id: pearl_core::NodeId) -> Vec<String> {
    runner
        .queue
        .get(id)
        .map(|node| {
            node.notices
                .iter()
                .filter(|n| n.contains("cache:"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

#[rstest]
#[tokio::test]
async fn given_a_row_whose_cache_held_when_one_round_is_billed_mostly_fresh_then_the_row_is_told_once()
 {
    let dir = TempDir::new().unwrap();
    let plan = Trend::new(vec![(600, 600), (600, 600), (5_000, 500), (5_000, 500)]);
    let mut a = setup(&dir, plan);
    let (id, _) = a.queue.append("read it while the cache holds");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    let said = cache_notices(&a, id);
    assert!(said.len() == 1, "one collapse is one notice, got {said:?}");
    assert!(
        said[0].contains("cache: 10% of 5.0k was served from cache -- the rest was full price"),
        "the notice does not say the share that fell or what it cost: {:?}",
        said[0]
    );
    assert!(
        said[0].contains("the prefix was rewritten or the endpoint's cache let it go"),
        "the notice says a number but not what could have happened: {:?}",
        said[0]
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_whose_cache_held_to_the_end_when_it_settles_then_no_cache_notice_stands() {
    let dir = TempDir::new().unwrap();
    let plan = Trend::new(vec![(600, 600), (600, 600), (5_000, 4_800)]);
    let mut a = setup(&dir, plan);
    let (id, _) = a.queue.append("read it while the cache holds");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    assert!(
        cache_notices(&a, id).is_empty(),
        "a row whose cache held to the end was told it fell: {:?}",
        a.queue.get(id).unwrap().notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_never_had_cache_when_a_fresh_billed_round_arrives_then_nothing_is_said() {
    let dir = TempDir::new().unwrap();
    let plan = Trend::new(vec![(600, 0), (600, 0), (5_000, 0)]);
    let mut a = setup(&dir, plan);
    let (id, _) = a.queue.append("read it cold");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    assert!(
        cache_notices(&a, id).is_empty(),
        "a row that never held a cache was told it lost one: {:?}",
        a.queue.get(id).unwrap().notices
    );
}
