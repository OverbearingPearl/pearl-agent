//! Stories for the context policy: older outputs fold to a line, the seam
//! stays put across rounds, and a cache fall is named once per row.

use pearl_context::{Budget, CacheWatch, Fold, fold_results};
use rstest::rstest;

#[derive(Clone)]
struct Output {
    seq: u64,
    body: String,
}

fn night(count: u64, bytes: usize) -> Vec<Output> {
    (0..count)
        .map(|seq| Output {
            seq,
            body: format!("[op {seq}] {}\n", "x".repeat(bytes)),
        })
        .collect()
}

fn fold(outputs: &mut [Output], at: u32) -> usize {
    fold_results(
        outputs,
        |m| Some((Some(m.seq), m.body.as_str())),
        |m| &mut m.body,
        &Fold::new(12, 16, at),
    )
    .folded
}

#[rstest]
fn given_a_night_of_outputs_when_one_more_round_lands_then_the_older_lines_are_the_same_bytes() {
    let mut before = night(40, 2_000);
    fold(&mut before, 48_000);
    let mut after = night(41, 2_000);
    fold(&mut after, 48_000);
    for (i, old) in before.iter().enumerate() {
        assert_eq!(
            old.body, after[i].body,
            "output {i} changed under the cache"
        );
    }
    assert!(before[0].body.starts_with("[folded:"));
    assert!(before[16].body.contains(&"x".repeat(2_000)));
}

#[rstest]
fn given_a_tail_heavier_than_its_budget_when_outputs_fold_then_the_newest_is_still_carried_whole() {
    let mut outputs = night(40, 40_000);
    let at = 48_000;
    let folded = fold_results(
        &mut outputs,
        |m| Some((Some(m.seq), m.body.as_str())),
        |m| &mut m.body,
        &Fold::new(12, 16, at),
    );
    assert!(folded.whole < 12);
    assert!(folded.carried <= Budget::of(at).tokens());
    assert!(outputs[39].body.contains(&"x".repeat(40_000)));
}

#[rstest]
fn given_a_row_riding_its_cache_when_a_round_falls_off_the_cliff_then_it_is_told_once() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(false, 600, 600), None);
    assert_eq!(watch.observe(true, 600, 600), None);
    assert_eq!(watch.observe(true, 5_000, 500), Some(10));
    assert_eq!(watch.observe(true, 5_000, 500), None);
    assert!(watch.told());
}

#[rstest]
fn given_a_row_that_never_held_cache_when_a_fresh_round_arrives_then_no_fall_is_named() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(true, 600, 0), None);
    assert_eq!(watch.observe(true, 5_000, 0), None);
    assert!(!watch.told());
}

#[rstest]
fn given_a_row_whose_cache_held_to_the_end_when_rounds_land_then_no_fall_is_named() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(false, 600, 600), None);
    assert_eq!(watch.observe(true, 5_000, 4_800), None);
    assert!(!watch.told());
}
