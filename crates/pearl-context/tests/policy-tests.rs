//! Stories for the context policy: token estimation and the per-row cache
//! fall watch.

use pearl_context::CacheWatch;
use rstest::rstest;

#[rstest]
fn given_a_row_riding_its_cache_when_a_round_falls_off_the_cliff_then_it_is_told_once() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(false, 5_000, 4_500), None);
    assert_eq!(watch.observe(true, 5_600, 4_500), None);
    assert_eq!(watch.observe(true, 20_000, 1_000), Some(5));
    assert_eq!(watch.observe(true, 20_000, 1_000), None);
    assert!(watch.told());
}

/// A big new tool output makes the cached share fall even though the old
/// prefix is still cached. That is not a cache cliff.
#[rstest]
fn given_a_growing_tail_when_the_cached_tokens_also_grow_then_no_fall_is_named() {
    let mut watch = CacheWatch::default();
    assert_eq!(watch.observe(false, 2_888, 1_280), None);
    assert_eq!(watch.observe(true, 4_241, 3_072), None);
    assert_eq!(watch.observe(true, 9_842, 4_480), None);
    assert!(!watch.told(), "a larger fresh tail was named a cache fall");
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
