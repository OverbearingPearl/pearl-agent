//! Stories for the side question: an answer that leaves no trace in the record.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pearl_core::{Gauge, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::Runner;
use rstest::rstest;
use tempfile::TempDir;

/// A provider that answers a fixed string and remembers the last message it
/// was asked, so a story can prove the question reached the model.
struct CapturingProvider {
    answer: &'static str,
    last: Mutex<Option<String>>,
}

impl Provider for CapturingProvider {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let last = request.messages.last().map(|m| m.content.clone());
        *self.last.lock().unwrap() = last;
        Ok(Completion {
            content: self.answer.to_string(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

fn runner(dir: &TempDir) -> Runner<CapturingProvider> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = CapturingProvider {
        answer: "the side answer",
        last: Mutex::new(None),
    };
    Runner::new(Queue::new(), provider, store, "mock")
}

#[rstest]
#[tokio::test]
async fn given_a_log_when_btw_then_answer_returns_and_nothing_is_recorded() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir);
    let (id, _) = a.queue.append("the real work");
    a.run().await.unwrap();
    let before = a.log().read().unwrap().len();
    let view_before = a.queue.view().len();

    let (answer, bill) = a.btw("by the way, why?").await.unwrap();

    assert_eq!(answer, "the side answer");
    // The question was billed, and the bill came back with it: nothing writes
    // an aside down, so the surface has to be handed the figure it will show.
    assert!(
        !bill.describe().is_empty(),
        "the aside was charged but the charge was not handed back"
    );
    // The question reached the model as the last message.
    assert_eq!(
        a.provider().last.lock().unwrap().as_deref(),
        Some("by the way, why?")
    );
    // The log did not grow, and the queue did not gain a node.
    assert_eq!(a.log().read().unwrap().len(), before);
    assert_eq!(a.queue.view().len(), view_before);
    assert_eq!(a.queue.get(id).unwrap().state, pearl_core::NodeState::Done);
}

#[rstest]
#[tokio::test]
async fn given_an_empty_log_when_btw_then_the_question_still_reaches_the_model() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir);
    let (answer, bill) = a.btw("a cold question").await.unwrap();
    assert_eq!(answer, "the side answer");
    assert!(!bill.describe().is_empty(), "the ask went out unbilled");
    assert_eq!(
        a.provider().last.lock().unwrap().as_deref(),
        Some("a cold question")
    );
    assert!(a.log().read().unwrap().is_empty());
}

/// A provider that loses the first socket and then answers.
struct FlakyProvider {
    calls: AtomicUsize,
    answer: &'static str,
}

impl Provider for FlakyProvider {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Err(ProviderError::Transport(String::from("lost socket")));
        }
        Ok(Completion {
            content: self.answer.to_string(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

/// A provider that keeps the whole conversation it was asked, so a story can
/// say which conversations the aside read and which it left out.
struct HistoryProvider {
    seen: Mutex<Vec<String>>,
}

impl Provider for HistoryProvider {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let mut seen = self.seen.lock().unwrap();
        *seen = request.messages.iter().map(|m| m.content.clone()).collect();
        Ok(Completion {
            content: "the side answer".to_string(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_shared_gauge_when_btw_then_the_charge_is_on_it() {
    // The aside line shows the bill; the surface total must hold the same
    // charge, or the money exists in one place and not the other.
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = CapturingProvider {
        answer: "the side answer",
        last: Mutex::new(None),
    };
    let gauge = Gauge::new();
    let mut a = Runner::new(Queue::new(), provider, store, "mock").with_gauge(gauge.clone());
    let (_, bill) = a.btw("why?").await.unwrap();
    let charged = gauge.cost();
    assert_eq!(
        charged.up, bill.up,
        "the prompt tokens never reached the gauge"
    );
    assert_eq!(
        charged.down, bill.down,
        "the completion tokens never reached the gauge"
    );
    assert_eq!(
        charged.rounds, 1,
        "the gauge did not count the aside's round"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_lost_socket_when_btw_then_it_is_retried_and_answers() {
    // A side question waits out a transient failure the way a round does
    // instead of failing on the first dropped connection.
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = FlakyProvider {
        calls: AtomicUsize::new(0),
        answer: "recovered",
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock");
    let (answer, _) = a.btw("why?").await.unwrap();
    assert_eq!(answer, "recovered");
    assert_eq!(
        a.provider().calls.load(Ordering::SeqCst),
        2,
        "the ask was not retried"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_focused_row_when_btw_then_it_reads_that_row_s_conversation_only() {
    // A side question asked while looking at one row is about that row's
    // conversation; another row's transcript is not its context.
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let (first, _) = queue.append("first row");
    let (second, _) = queue.append("second row");
    store.in_task(Some(first.to_string()));
    store
        .append(pearl_log::Role::User, "the first conversation")
        .unwrap();
    store.in_task(Some(second.to_string()));
    store
        .append(pearl_log::Role::User, "the second conversation")
        .unwrap();
    queue.focus_on(first).unwrap();
    let provider = HistoryProvider {
        seen: Mutex::new(Vec::new()),
    };
    let mut a = Runner::new(queue, provider, store, "mock");
    a.btw("why?").await.unwrap();
    let seen = a.provider().seen.lock().unwrap().join("\n");
    assert!(seen.contains("the first conversation"), "{seen}");
    assert!(!seen.contains("the second conversation"), "{seen}");
}
