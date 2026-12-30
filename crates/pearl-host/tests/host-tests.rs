//! Stories for the embedding face: one run, its structured outcome, and the
//! key that survives a restore.

use pearl_core::{NodeState, Queue};
use pearl_host::{RunRequest, ground, restore_queue, run_once, spoken};
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use tempfile::TempDir;

struct Sayer;

impl Provider for Sayer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion::text("triage done", "mock"))
    }
}

#[tokio::test]
async fn given_a_scenario_run_when_it_settles_then_the_outcome_is_structured_and_restorable() {
    let dir = TempDir::new().unwrap();
    let request = RunRequest::new(dir.path(), "mock", "triage PROJ-1")
        .with_launch("pearl-jira")
        .with_system("SCENARIO SKILL")
        .with_key("jira:PROJ-1:u1");
    let outcome = run_once(Sayer, request).await.unwrap();
    assert_eq!(outcome.state, NodeState::Done);
    assert_eq!(outcome.state_name(), "done");
    assert_eq!(outcome.answer.as_deref(), Some("triage done"));
    assert_eq!(outcome.error, None);

    let log = dir.path().join("pearl-log.jsonl");
    let store = Store::open(&log).unwrap();
    let entries = store.read().unwrap();
    assert!(entries.iter().any(|e| e.role == Role::Launch));
    let system = entries
        .iter()
        .find(|e| e.role == Role::System)
        .expect("a system entry");
    assert!(system.content.contains("SCENARIO SKILL"));
    assert!(system.content.contains("You are a coding agent"));
    let queue = Queue::new();
    restore_queue(&store, &queue).unwrap();
    assert_eq!(queue.find_by_key("jira:PROJ-1:u1"), Some(outcome.id));
    assert_eq!(spoken(&queue, outcome.id).as_deref(), Some("triage done"));
}

#[test]
fn given_the_same_ground_when_written_twice_then_it_is_one_system_entry() {
    let dir = TempDir::new().unwrap();
    let log = dir.path().join("pearl-log.jsonl");
    let store = Store::open(&log).unwrap();
    assert!(
        ground(
            &store,
            dir.path(),
            pearl_runner::Policy::ReadOnly,
            pearl_runner::Network::Loopback
        )
        .unwrap()
    );
    assert!(
        !ground(
            &store,
            dir.path(),
            pearl_runner::Policy::ReadOnly,
            pearl_runner::Network::Loopback
        )
        .unwrap()
    );
    let systems = store
        .read()
        .unwrap()
        .into_iter()
        .filter(|e| e.role == Role::System)
        .count();
    assert_eq!(systems, 1);
}
