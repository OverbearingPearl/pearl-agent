//! Stories for the window being visible.
//!
//! A fold that happens silently is indistinguishable from a model that forgot.
//! The human is owed the fill of the window and the fact that history folded,
//! while they are looking at the queue rather than after they quit.

use pearl_core::NodeId;
use pearl_gauge::Gauge;
use rstest::rstest;

#[rstest]
fn given_a_shared_gauge_when_the_runner_reports_a_cost_then_the_surface_sees_it() {
    let gauge = Gauge::new();
    let surface = gauge.clone();
    gauge.spent(12_000);
    assert_eq!(surface.prompt_tokens(), 12_000);
}

#[rstest]
fn given_a_fold_when_it_is_recorded_then_the_count_rises() {
    let gauge = Gauge::new();
    let id = NodeId::new();
    assert_eq!(gauge.folds(id), 0);
    gauge.folded(id);
    gauge.folded(id);
    assert_eq!(gauge.folds(id), 2);
}

/// A fold is one line's own history written down, so it belongs to that line
/// and to no other. A directory-wide count told the human the row under the
/// cursor had folded when a different row had, and told them nothing about
/// which row gave its history up.
#[rstest]
fn given_folds_on_two_rows_when_each_row_is_read_then_each_counts_its_own() {
    let gauge = Gauge::new();
    let (one, two) = (NodeId::new(), NodeId::new());
    gauge.folded(one);
    gauge.folded(two);
    gauge.folded(two);
    assert_eq!(gauge.folds(one), 1);
    assert_eq!(gauge.folds(two), 2);
    assert_eq!(gauge.beside(Some(one)), vec![String::from("folded 1x")]);
    assert!(gauge.beside(Some(NodeId::new())).is_empty());
}

#[rstest]
fn given_a_gauge_and_a_window_when_it_is_described_then_it_reads_as_fill_and_folds() {
    let gauge = Gauge::new();
    let id = NodeId::new();
    gauge.spent(48_000);
    gauge.folded(id);
    let line = gauge.describe(128_000, Some(id));
    assert!(line.contains("48"), "{line}");
    assert!(line.contains("128"), "{line}");
    assert!(line.contains("folded 1x"), "{line}");
}

#[rstest]
fn given_no_cost_yet_when_it_is_described_then_it_says_nothing_is_measured() {
    let gauge = Gauge::new();
    let line = gauge.describe(128_000, None);
    assert!(line.contains("0k/128k"), "{line}");
    assert!(
        !line.contains("folded"),
        "an empty gauge claimed a summary: {line}"
    );
}

#[rstest]
fn given_a_bill_older_than_a_day_when_the_ledger_is_read_then_the_session_keeps_it_and_the_windows_do_not()
 {
    let gauge = Gauge::new();
    let now = 2_000_000_000_000i64;
    gauge.charge_at(
        pearl_cost::Cost {
            up: 2_000,
            down: 100,
            rounds: 1,
            ms: 500,
            ..pearl_cost::Cost::default()
        },
        now - 25 * 3_600_000,
    );
    assert_eq!(
        gauge.charges().len(),
        1,
        "the session ledger dropped an old bill"
    );
    assert_eq!(
        gauge.cost().rounds,
        1,
        "the session total dropped an old bill"
    );
    let windows = gauge.window_charges(now);
    assert!(
        windows.iter().all(|window| window.is_empty()),
        "a bill older than a day landed in a spend window"
    );
}

#[rstest]
fn given_a_directory_of_two_tasks_when_the_gauge_is_read_then_it_holds_both() {
    let g = Gauge::new();
    g.charge(pearl_cost::Cost::round(1000, 100, 500));
    g.charge(pearl_cost::Cost::round(2000, 200, 1500));
    assert_eq!(
        g.cost(),
        pearl_cost::Cost {
            up: 3000,
            down: 300,
            ms: 2000,
            rounds: 2,
            cached: 0,
            ..pearl_cost::Cost::default()
        }
    );
}

#[rstest]
fn given_a_fold_when_the_row_is_forgotten_then_the_count_is_gone() {
    let gauge = Gauge::new();
    let id = NodeId::new();
    gauge.folded(id);
    gauge.forget(id);
    assert_eq!(gauge.folds(id), 0);
}
