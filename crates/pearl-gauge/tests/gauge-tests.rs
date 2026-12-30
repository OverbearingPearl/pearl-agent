//! Stories for the window being visible.
//!
//! The human is owed the fill of the window while they are looking at the
//! queue rather than after they quit.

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
fn given_a_gauge_and_a_window_when_it_is_filled_then_it_reads_as_fill() {
    let gauge = Gauge::new();
    gauge.spent(48_000);
    assert_eq!(gauge.fill(128_000), "48k/128k");
}

#[rstest]
fn given_no_cost_yet_when_it_is_filled_then_it_says_nothing_is_measured() {
    let gauge = Gauge::new();
    assert_eq!(gauge.fill(128_000), "0k/128k");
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

/// The status row reads all three windows in one pass instead of cloning
/// three copies of the ledger. The one pass and the three cloned windows have
/// to name the same bills for the same spans, or a cheaper reading would be a
/// different reading.
#[rstest]
fn given_bills_at_every_span_boundary_when_windowed_once_then_the_mask_matches_the_three_windows() {
    let gauge = Gauge::new();
    let now = 2_000_000_000_000i64;
    let ages = [
        1_000i64, 299_999, 300_000, 3_599_999, 3_600_000, 86_399_999, 86_400_000,
    ];
    for (at, age) in ages.into_iter().enumerate() {
        gauge.charge_at(
            pearl_cost::Cost {
                up: 1_000 + at as u32,
                down: 10,
                rounds: 1,
                ms: 100,
                ..pearl_cost::Cost::default()
            },
            now - age,
        );
    }
    // A future bill is not spent yet and lands in no window.
    gauge.charge_at(pearl_cost::Cost::round(100, 10, 100), now + 1);
    let windows = gauge.window_charges(now);
    // Collect each bill's mask by matching its unique prompt count.
    let mut masks = std::collections::HashMap::new();
    gauge.for_each_windowed(now, |charge, mask| {
        masks.insert(charge.cost.up, mask);
    });
    for (window, charges) in windows.iter().enumerate() {
        for charge in charges {
            let mask = masks.get(&charge.cost.up).copied().unwrap_or(0);
            assert_ne!(
                mask & (1 << window),
                0,
                "window {window} held a bill the one pass did not put there"
            );
        }
    }
    for (up, mask) in &masks {
        for window in 0..3 {
            let present = windows[window].iter().any(|charge| charge.cost.up == *up);
            assert_eq!(
                mask & (1 << window) != 0,
                present,
                "bill {up} disagreed on window {window}"
            );
        }
    }
    assert!(!masks.contains_key(&100), "a future bill entered a window");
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
fn given_nothing_billed_when_the_cache_window_is_read_then_it_is_unknown() {
    let gauge = Gauge::new();
    assert_eq!(gauge.cache_window(), None);
    gauge.spent(12_000);
    assert_eq!(
        gauge.cache_window(),
        None,
        "a prompt size with no cache report invented a rate"
    );
}

#[rstest]
fn given_two_rounds_when_the_launch_cache_rate_is_read_then_it_sums_every_billed_prompt() {
    let gauge = Gauge::new();
    gauge.spent_with_cache(10_000, 9_500);
    gauge.spent_with_cache(20_000, 10_000);
    assert_eq!(
        gauge.cache_rate(),
        Some(65),
        "the launch total no longer sums every billed prompt"
    );
}

#[rstest]
fn given_a_round_that_served_nothing_from_cache_then_the_rate_is_zero() {
    let gauge = Gauge::new();
    gauge.spent_with_cache(1_000, 0);
    assert_eq!(
        gauge.cache_window(),
        Some(pearl_gauge::CacheWindow { average: 0 })
    );
    assert_eq!(gauge.cache_rate(), Some(0));
}

#[rstest]
fn given_a_cache_count_larger_than_the_prompt_then_the_rate_is_capped() {
    let gauge = Gauge::new();
    gauge.spent_with_cache(1_000, 1_200);
    assert_eq!(
        gauge.cache_window(),
        Some(pearl_gauge::CacheWindow { average: 100 })
    );
}

/// The bills are read off the log beside the surface now, so the meter must
/// say out loud that the ledger is not yet whole. A first frame that painted
/// the spend row empty looked like a launch that had spent nothing.
#[rstest]
fn given_a_seeding_read_when_it_is_announced_then_the_meter_says_it_is_pending_until_the_bills_land()
 {
    let gauge = Gauge::new();
    let surface = gauge.clone();
    assert!(!surface.seed_pending(), "a fresh gauge is not waiting");
    gauge.begin_seed();
    assert!(
        surface.seed_pending(),
        "the surface must see the read the launch started"
    );
    gauge.seed_bills(&[], 2_000_000_000_000);
    assert!(
        !surface.seed_pending(),
        "the bills landing must end the wait"
    );
}

/// The wait ends only when the bills are in: a read still walking the log
/// keeps the flag up so the surface cannot park before the spend paints.
#[rstest]
fn given_a_seeding_read_when_no_bills_are_written_yet_then_the_wait_stays() {
    let gauge = Gauge::new();
    gauge.begin_seed();
    let now = 2_000_000_000_000i64;
    assert!(gauge.seed_pending());
    gauge.seed_bills(
        &[pearl_cost::Bill {
            at: Some(now),
            house: Some(String::from("deepseek")),
            model: Some(String::from("deepseek-chat")),
            cost: pearl_cost::Cost::round(1_000, 0, 0),
            ..pearl_cost::Bill::default()
        }],
        now,
    );
    assert!(!gauge.seed_pending(), "the landed bill clears the wait");
}

/// A long log is parsed and seeded in bounded chunks so the whole ledger is
/// never held twice. The wait must last until the last chunk lands, and the
/// landed ledger must read exactly as the one-shot seed did.
#[rstest]
fn given_bills_seeded_in_chunks_when_the_last_chunk_lands_then_the_ledger_matches_a_one_shot_seed()
{
    let now = 2_000_000_000_000i64;
    let bills: Vec<pearl_cost::Bill> = (0..5)
        .map(|n| pearl_cost::Bill {
            at: Some(now - n * 1_000),
            house: Some(String::from("deepseek")),
            model: Some(String::from("deepseek-chat")),
            cost: pearl_cost::Cost::round((1_000 + n * 100) as u32, 0, 0),
            ..pearl_cost::Bill::default()
        })
        .collect();

    let one_shot = Gauge::new();
    one_shot.seed_bills(&bills, now);

    let chunked = Gauge::new();
    chunked.begin_seed();
    chunked.seed_bills_chunk(bills.iter().cloned().take(2));
    assert!(chunked.seed_pending(), "the wait ended before the read did");
    chunked.seed_bills_chunk(bills.iter().cloned().skip(2));
    chunked.finish_seed();

    assert!(!chunked.seed_pending(), "the last chunk left the wait up");
    assert_eq!(chunked.bill_count(), one_shot.bill_count());
    assert_eq!(chunked.charges().len(), one_shot.charges().len());
    assert_eq!(chunked.cost().rounds, one_shot.cost().rounds);
    assert_eq!(chunked.cost().up, one_shot.cost().up);
    assert_eq!(chunked.cost().down, one_shot.cost().down);
}

/// A launch that read a night of bills back off the log has spent nothing
/// yet. The ledger keeps those bills for the windows and the dashboard, while
/// the launch's own total starts at zero until a round is charged.
#[rstest]
fn given_a_seeded_log_when_nothing_is_charged_then_the_launch_total_is_empty() {
    let gauge = Gauge::new();
    let now = 2_000_000_000_000i64;
    gauge.seed_bills(
        &[pearl_cost::Bill {
            at: Some(now - 1_000),
            house: Some(String::from("deepseek")),
            model: Some(String::from("deepseek-chat")),
            cost: pearl_cost::Cost::round(10_000, 1_000, 500),
            ..pearl_cost::Bill::default()
        }],
        now,
    );
    assert_eq!(gauge.cost().rounds, 1, "the ledger lost the seeded bill");
    assert!(
        gauge.launched().is_empty(),
        "a seeded bill was counted as spend of this launch: {:?}",
        gauge.launched()
    );

    gauge.charge_at(pearl_cost::Cost::round(2_000, 200, 300), now);
    assert_eq!(
        gauge.launched(),
        pearl_cost::Cost {
            up: 2_000,
            down: 200,
            ms: 300,
            rounds: 1,
            ..pearl_cost::Cost::default()
        },
        "the launch total did not count only the round it charged"
    );
}

/// The status row reads the peak fill of the last minute rather than the latest
/// reply alone: a compaction or a shorter round should not wipe the climb out
/// of sight before an eye reads it, and a minute that saw no reply keeps the
/// last reading instead of blanking the row.
#[rstest]
fn given_two_fills_inside_a_minute_when_the_peak_is_read_then_it_names_the_fuller() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    gauge.spent_with_cache_at(20_000, 19_000, at);
    gauge.spent_with_cache_at(40_000, 38_000, at + 10_000);
    gauge.spent_with_cache_at(25_000, 24_000, at + 20_000);
    assert_eq!(gauge.peak_prompt_tokens_at(at + 20_000), 40_000);
    assert_eq!(
        gauge.prompt_tokens(),
        25_000,
        "the latest reply's own count moved with the peak"
    );
    // The window slides with the samples, it does not refresh on a tick.
    assert_eq!(
        gauge.peak_prompt_tokens_at(at + 70_001),
        25_000,
        "the sample at the start of the minute was still counted past sixty seconds"
    );
    // A minute without a reply holds the last reading rather than zeroing it.
    assert_eq!(gauge.peak_prompt_tokens_at(at + 200_000), 25_000);
    // A fresh sample starts the next minute.
    gauge.spent_with_cache_at(18_000, 17_000, at + 200_000);
    assert_eq!(gauge.peak_prompt_tokens_at(at + 200_000), 18_000);
}

/// The status row reads the cache share as a sliding minute, held past the
/// last sample until the next one arrives, and a cold round is averaged in
/// rather than kept as a worst sample of its own.
#[rstest]
fn given_a_cold_round_inside_the_minute_when_the_cache_window_is_read_then_it_averages_it_in() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    gauge.spent_with_cache_at(10_000, 9_800, at);
    gauge.spent_with_cache_at(10_000, 5_000, at + 5_000);
    gauge.spent_with_cache_at(10_000, 9_900, at + 10_000);
    assert_eq!(
        gauge.cache_window_at(at + 10_000),
        Some(pearl_gauge::CacheWindow { average: 82 })
    );
    assert_eq!(
        gauge.cache_window_at(at + 120_000),
        Some(pearl_gauge::CacheWindow { average: 82 })
    );
    gauge.spent_with_cache_at(10_000, 9_900, at + 120_000);
    assert_eq!(
        gauge.cache_window_at(at + 120_000),
        Some(pearl_gauge::CacheWindow { average: 99 })
    );
}

/// The endpoint's state as the row reads it: the average and slowest
/// first-token wait and the time-weighted decode rate inside the minute, held
/// after it until a new reply arrives.
#[rstest]
fn given_a_slow_reply_inside_the_minute_when_the_endpoint_window_is_read_then_it_holds_the_worst() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    let reply = |ttft: u64, decode_ms: u64, down: u32| pearl_cost::Cost {
        ttft_ms: Some(ttft),
        gen_ms: Some(decode_ms),
        down,
        rounds: 1,
        ..pearl_cost::Cost::default()
    };
    gauge.charge_at(reply(800, 2_000, 500), at);
    assert_eq!(
        gauge.endpoint_window_at(at),
        Some(pearl_gauge::EndpointWindow {
            ttft_avg_ms: 800,
            ttft_worst_ms: 800,
            decode_avg_per_s: Some(250),
        })
    );
    gauge.charge_at(reply(5_200, 5_000, 750), at + 5_000);
    assert_eq!(
        gauge.endpoint_window_at(at + 5_000),
        Some(pearl_gauge::EndpointWindow {
            ttft_avg_ms: 3_000,
            ttft_worst_ms: 5_200,
            decode_avg_per_s: Some(179),
        })
    );
    assert_eq!(
        gauge.endpoint_window_at(at + 120_000),
        Some(pearl_gauge::EndpointWindow {
            ttft_avg_ms: 3_000,
            ttft_worst_ms: 5_200,
            decode_avg_per_s: Some(179),
        }),
        "a quiet minute dropped the slow reading"
    );
    gauge.charge_at(reply(700, 2_000, 540), at + 120_000);
    assert_eq!(
        gauge.endpoint_window_at(at + 120_000),
        Some(pearl_gauge::EndpointWindow {
            ttft_avg_ms: 700,
            ttft_worst_ms: 700,
            decode_avg_per_s: Some(270),
        }),
        "the slow minute outlived its own window"
    );
}

/// A round whose first and last deltas landed a millisecond apart reports a
/// huge rate on its own. The minute's decode rate is weighted by the time each
/// round ran, so the short round is a drop in the bucket rather than the whole
/// reading, and a slow round still pulls the rate down.
#[rstest]
fn given_a_tiny_round_and_a_long_one_when_the_decode_window_is_read_then_the_long_round_governs() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    let reply = |decode_ms: u64, down: u32| pearl_cost::Cost {
        ttft_ms: Some(500),
        gen_ms: Some(decode_ms),
        down,
        rounds: 1,
        ..pearl_cost::Cost::default()
    };
    gauge.charge_at(reply(2_000, 500), at);
    gauge.charge_at(reply(1, 200), at + 1_000);
    let window = gauge.endpoint_window_at(at + 1_000).expect("a window");
    assert_eq!(
        window.decode_avg_per_s,
        Some(350),
        "a one-millisecond round outweighed a two-second one: {window:?}"
    );
}

#[rstest]
fn given_a_reply_that_never_streamed_when_the_endpoint_window_is_read_then_it_is_unknown() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    gauge.charge_at(pearl_cost::Cost::round(1_000, 100, 500), at);
    assert_eq!(gauge.endpoint_window_at(at), None);
}

/// The status row shows the steady average of a reading over the last minute,
/// which is also what its alert reads.
#[rstest]
fn given_cache_samples_inside_a_minute_the_window_reports_the_average() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    gauge.spent_with_cache_at(10_000, 9_000, at);
    gauge.spent_with_cache_at(10_000, 5_000, at + 1_000);
    gauge.spent_with_cache_at(10_000, 9_900, at + 2_000);
    assert_eq!(
        gauge.cache_window_at(at + 2_000),
        Some(pearl_gauge::CacheWindow { average: 80 })
    );
}

#[rstest]
fn given_endpoint_samples_inside_a_minute_the_window_reports_averages_and_worst_cases() {
    let gauge = Gauge::new();
    let at = 2_000_000_000_000i64;
    let reply = |ttft: u64, decode_ms: u64, down: u32| pearl_cost::Cost {
        ttft_ms: Some(ttft),
        gen_ms: Some(decode_ms),
        down,
        rounds: 1,
        ..pearl_cost::Cost::default()
    };
    gauge.charge_at(reply(800, 2_000, 500), at);
    gauge.charge_at(reply(5_200, 5_000, 750), at + 1_000);
    gauge.charge_at(reply(700, 2_000, 540), at + 2_000);
    assert_eq!(
        gauge.endpoint_window_at(at + 2_000),
        Some(pearl_gauge::EndpointWindow {
            ttft_avg_ms: 2_233,
            ttft_worst_ms: 5_200,
            decode_avg_per_s: Some(199),
        })
    );
}

/// Tool-output characters are volume, not cache: seed them from bills and keep
/// counting live ones so the dashboard can show what the model actually read.
#[rstest]
fn given_seeded_and_live_tool_output_when_the_gauge_is_read_then_the_volume_adds_up() {
    let gauge = Gauge::new();
    let now = 2_000_000_000_000i64;
    let seeded = pearl_cost::Bill {
        at: Some(now - 1_000),
        tool_output_chars: 12_000,
        turns: vec![pearl_cost::Turn {
            result: String::from("ignored because the bill carries the sum"),
            ..Default::default()
        }],
        ..pearl_cost::Bill::default()
    };
    let old = pearl_cost::Bill {
        at: Some(now - 2_000),
        turns: vec![pearl_cost::Turn {
            result: String::from("abcdef"),
            ..Default::default()
        }],
        ..pearl_cost::Bill::default()
    };
    gauge.seed_bills(&[seeded, old], now);
    assert_eq!(gauge.tool_output_chars(), 12_006);
    gauge.note_tool_output(1_000);
    assert_eq!(gauge.tool_output_chars(), 13_006);
}
