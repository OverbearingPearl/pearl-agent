//! Stories for what a queue task's cost ledger holds.
//!
//! The queue owns the per-task bill; the cost crate owns its arithmetic. The
//! two meet here so pearl-cost does not need a dev-dependency back on core.

use pearl_core::Queue;
use pearl_cost::Cost;
use rstest::rstest;

#[rstest]
fn given_a_task_that_ran_twice_when_its_cost_is_read_then_it_holds_both_rounds() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    q.start(id).unwrap();
    q.charge(id, Cost::round(1000, 100, 500));
    q.charge(id, Cost::round(500, 50, 250));
    let cost = q.get(id).unwrap().cost;
    assert_eq!(
        cost,
        Cost {
            up: 1500,
            down: 150,
            ms: 750,
            rounds: 2,
            cached: 0,
            ..Cost::default()
        }
    );
}

#[rstest]
fn given_a_task_that_never_ran_when_its_cost_is_read_then_there_is_none() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    assert!(q.get(id).unwrap().cost.is_empty());
}
