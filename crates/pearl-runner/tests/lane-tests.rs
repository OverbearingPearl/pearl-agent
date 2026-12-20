//! Stories for the write lane: one row writes the trunk at a time, and a row
//! that wants to write waits in place where the human can see the wait.

use pearl_core::{NodeId, Queue};
use pearl_runner::WriteLane;
use rstest::rstest;
use std::time::Duration;

fn running(q: &Queue, title: &str) -> NodeId {
    let (id, _) = q.append(title);
    q.start(id).unwrap();
    id
}

#[rstest]
#[tokio::test]
async fn given_another_row_is_writing_when_this_row_asks_for_the_write_lane_then_it_waits_and_reports_why()
 {
    let q = Queue::new();
    let a = running(&q, "writer");
    let b = running(&q, "waiter");
    let lane = WriteLane::new();
    let held = lane
        .acquire(&q, a, "writer", Duration::from_secs(5))
        .await
        .unwrap();
    let waiting = lane.clone();
    let q2 = q.clone();
    let mut asked = tokio::spawn(async move {
        waiting
            .acquire(&q2, b, "waiter", Duration::from_secs(5))
            .await
            .map(|_| ())
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(
        q.get(b)
            .unwrap()
            .activity
            .as_deref()
            .is_some_and(|s| s.contains("waiting for the write lane"))
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut asked)
            .await
            .is_err()
    );
    drop(held);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), asked)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_waiting_for_the_write_lane_when_the_human_stops_it_then_the_wait_ends_without_the_lane()
 {
    let q = Queue::new();
    let a = running(&q, "writer");
    let b = running(&q, "waiter");
    let lane = WriteLane::new();
    let held = lane
        .acquire(&q, a, "writer", Duration::from_secs(5))
        .await
        .unwrap();
    let waiting = lane.clone();
    let q2 = q.clone();
    let asked = tokio::spawn(async move {
        waiting
            .acquire(&q2, b, "waiter", Duration::from_secs(5))
            .await
            .map(|_| ())
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    q.hold(b, "paused by hand").unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(1), asked)
        .await
        .unwrap()
        .unwrap();
    assert!(ended.is_err(), "a row taken away still held the wait open");
    drop(held);
    let c = running(&q, "another waiter");
    assert!(
        lane.acquire(&q, c, "another waiter", Duration::from_millis(100))
            .await
            .is_ok(),
        "a cancelled wait left the lane held"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_writer_that_holds_the_lane_past_the_words_bound_when_this_row_keeps_waiting_then_it_is_still_waiting_and_the_lane_is_still_said()
 {
    // The wait used to end at the bound and hand the round back to the model as
    // a failed call, and the only call the model could make was the same one
    // again -- three rounds bought to be told the same sentence. Now the wait
    // goes on inside the call, and the bound only says again who holds it.
    let q = Queue::new();
    let a = running(&q, "writer");
    let b = running(&q, "waiter");
    let lane = WriteLane::new();
    let held = lane
        .acquire(&q, a, "writer", Duration::from_secs(5))
        .await
        .unwrap();
    let waiting = lane.clone();
    let q2 = q.clone();
    let asked = tokio::spawn(async move {
        waiting
            .acquire(&q2, b, "waiter", Duration::from_millis(40))
            .await
            .map(|_| ())
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !asked.is_finished(),
        "a bound ended a wait the model would only ask again"
    );
    assert_eq!(
        q.get(b).unwrap().activity.as_deref(),
        Some("waiting for the write lane: writer is writing"),
        "the row stopped saying who holds the lane"
    );
    drop(held);
    let ended = tokio::time::timeout(Duration::from_secs(1), asked)
        .await
        .unwrap()
        .unwrap();
    assert!(
        ended.is_ok(),
        "the lane arrived and the waiting row was never told"
    );
}
