//! Stories for context bounds: a large result is cut once, deterministically,
//! and a cache fall is named once per row.

use pearl_context::{CacheWatch, OUTPUT_LIMIT, truncate_output};
use rstest::rstest;

#[rstest]
fn given_a_large_tool_result_when_it_is_bounded_then_head_and_tail_are_kept_and_the_bytes_are_stable()
 {
    let text = format!("HEAD\n{}\nTAIL", "x".repeat(OUTPUT_LIMIT * 2));
    let once = truncate_output(&text);
    let twice = truncate_output(&text);
    assert!(once.starts_with("HEAD"));
    assert!(once.ends_with("TAIL"));
    assert!(once.contains("truncated"));
    assert!(once.chars().count() < text.chars().count());
    assert_eq!(once, twice, "one result must project to one stable prefix");
}

#[rstest]
fn given_a_small_tool_result_when_it_is_bounded_then_it_is_unchanged() {
    let text = String::from("short output");
    assert_eq!(truncate_output(&text), text);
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
fn given_a_fold_when_the_request_after_it_is_billed_whole_then_no_fall_is_named_and_the_new_shape_is_the_baseline()
 {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(false, 600, 600), None);
    assert_eq!(watch.observe(true, 600, 600), None);
    watch.after_fold();
    // The shape the fold made is billed whole by design: the row had no cache
    // to lose, so this round is the new baseline and not news.
    assert_eq!(watch.observe(true, 5_000, 500), None);
    assert!(!watch.told(), "a fold is a designed cost, not a cache fall");
    // Rounds after it ride the new prefix; a cliff there is still a fall.
    assert_eq!(watch.observe(true, 5_000, 4_500), None);
    assert_eq!(watch.observe(true, 5_100, 400), Some(7));
    assert_eq!(watch.observe(true, 5_200, 400), None);
}

#[rstest]
fn given_a_row_told_its_cache_fell_when_it_folds_then_the_once_per_row_promise_stands() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(true, 600, 600), None);
    assert_eq!(watch.observe(true, 5_000, 500), Some(10));
    watch.after_fold();
    assert_eq!(watch.observe(true, 600, 600), None);
    assert_eq!(
        watch.observe(true, 9_000, 100),
        None,
        "one notice per row, not one per fold"
    );
}

#[rstest]
fn given_a_row_that_never_held_cache_when_a_fresh_round_arrives_then_no_fall_is_named() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(true, 600, 0), None);
    assert_eq!(watch.observe(true, 5_000, 0), None);
    assert!(!watch.told());
}

#[rstest]
fn given_a_fixed_billed_ratio_when_the_meter_learns_round_after_round_then_the_weight_converges() {
    use pearl_context::Meter;

    let raw = 5_000u32;
    let billed = 6_500u32;
    let mut meter = Meter::new();
    let mut weights = Vec::new();
    for _ in 0..8 {
        let estimated = (f64::from(raw) * meter.weight()).round() as u32;
        meter.observe(estimated, billed);
        weights.push(meter.weight());
    }
    for pair in weights.windows(2) {
        assert!(
            (pair[0] - pair[1]).abs() < 1e-6,
            "the weight bounced between samples: {weights:?}"
        );
    }
    assert!(
        (meter.weight() - 1.3).abs() < 1e-6,
        "the meter did not learn the billed scale: {}",
        meter.weight()
    );
    assert_eq!(meter.samples(), 8);
}

#[rstest]
fn given_a_calibrated_meter_when_a_sample_arrives_then_the_weight_is_corrected_by_the_ratio() {
    use pearl_context::Meter;

    let mut meter = Meter::new();
    meter.observe(4_000, 6_000);
    assert!((meter.weight() - 1.5).abs() < 1e-9);
    meter.observe(4_000, 5_600);
    assert!(
        (meter.weight() - 2.1).abs() < 1e-9,
        "the sample replaced the current weight instead of correcting it: {}",
        meter.weight()
    );
    assert_eq!(meter.samples(), 2);
}

#[rstest]
fn given_an_out_of_band_sample_when_the_meter_learns_then_it_is_ignored() {
    use pearl_context::Meter;

    let mut meter = Meter::new();
    meter.observe(4_000, 40_000);
    meter.observe(4_000, 100);
    meter.observe(1_999, 3_000);
    meter.observe(4_000, 0);
    assert_eq!(meter.weight(), 1.0);
    assert_eq!(meter.samples(), 0, "an impossible sample taught the meter");
}

#[rstest]
fn given_samples_past_the_band_when_the_meter_learns_then_the_weight_stays_clamped() {
    use pearl_context::Meter;

    let mut meter = Meter::new();
    meter.observe(2_000, 8_000);
    meter.observe(2_000, 8_000);
    assert_eq!(meter.weight(), 4.0);

    let mut low = Meter::new();
    low.observe(4_000, 1_000);
    low.observe(4_000, 1_000);
    assert_eq!(low.weight(), 0.25);
}
