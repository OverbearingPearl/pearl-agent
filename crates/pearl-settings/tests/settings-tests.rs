//! Stories for configuration that takes effect while the runner is working.
//!
//! A knob you can only set before launch is not a knob: the human notices the
//! model is wrong mid-task, and restarting throws the log away. The surface
//! and the runner hold the same settings, so an edit is felt by the next round.

use pearl_settings::{Dialect, Effort, Settings};
use rstest::rstest;

#[rstest]
fn given_a_shared_settings_when_one_holder_changes_the_model_then_the_other_sees_it() {
    let settings = Settings::new("deepseek-chat");
    let runner = settings.clone();
    settings.set_model("deepseek-reasoner");
    assert_eq!(runner.model(), "deepseek-reasoner");
}

#[rstest]
fn given_a_settings_line_when_the_model_is_named_then_it_changes_and_says_so() {
    let settings = Settings::new("deepseek-chat");
    let said = settings.apply("model deepseek-reasoner").unwrap();
    assert_eq!(settings.model(), "deepseek-reasoner");
    assert!(said.contains("deepseek-reasoner"), "{said}");
}

#[rstest]
fn given_a_deepseek_house_when_the_dialect_is_read_then_it_keeps_the_deepseek_dialect() {
    let settings = Settings::new("deepseek-flash");
    assert_eq!(
        settings.dialect(),
        Dialect::DeepSeek,
        "the DeepSeek house was silently downgraded to the compatibility dialect"
    );
    settings.apply("effort high").unwrap();
    assert_eq!(settings.effort(), Some(Effort::High));
}

#[rstest]
fn given_a_settings_line_when_the_effort_is_named_then_it_changes() {
    let settings = Settings::new("m");
    settings.apply("dialect openai").unwrap();
    settings.apply("effort high").unwrap();
    assert_eq!(settings.effort(), Some(Effort::High));
    settings.apply("effort off").unwrap();
    assert_eq!(
        settings.effort(),
        Some(Effort::Off),
        "off is a rung, not the absence of one"
    );
    settings.apply("effort auto").unwrap();
    assert_eq!(settings.effort(), None, "auto is the absence: send nothing");
}

#[rstest]
fn given_a_settings_line_when_the_window_is_named_then_the_threshold_moves_with_it() {
    let settings = Settings::new("m");
    let before = settings.fold_at();
    settings.apply("window 64000").unwrap();
    assert_eq!(settings.window(), 64_000);
    assert_eq!(
        settings.fold_at(),
        before / 2,
        "the fold point kept its fraction of the window"
    );
}

/// The context threshold is one product decision: three eighths of the window.
/// The window is the only size the human sets, so there is no trigger or
/// separate budget that can disagree with it.
#[rstest]
fn given_the_defaults_when_the_fold_point_is_read_then_it_is_three_eighths_of_the_window() {
    let settings = Settings::new("m");
    assert_eq!(pearl_settings::DEFAULT_WINDOW, 128_000);
    assert_eq!(settings.window(), pearl_settings::DEFAULT_WINDOW);
    assert_eq!(settings.fold_at(), 48_000);
}

#[rstest]
fn given_the_trigger_or_budget_when_it_is_named_then_it_says_the_ratio_is_fixed() {
    let settings = Settings::new("m");
    for line in ["trigger 0.5", "trigger 2", "budget 32000"] {
        let err = settings.apply(line).unwrap_err();
        assert!(err.contains("3/8"), "{line}: {err}");
        assert!(err.contains("window"), "{line}: {err}");
    }
    assert_eq!(settings.window(), 128_000);
    assert_eq!(settings.fold_at(), 48_000);
}

#[rstest]
fn given_a_window_when_it_answers_then_it_names_the_fold_point() {
    let settings = Settings::new("m");
    let said = settings.apply("window 16000").unwrap();
    assert!(said.contains("6000"), "{said}");
    assert_eq!(settings.fold_at(), 6_000);
}

#[rstest]
fn given_a_settings_when_it_is_described_then_the_fold_point_is_the_number_in_force() {
    let settings = Settings::new("m");
    let line = settings.describe();
    assert!(line.contains("window 128000"), "{line}");
    assert!(line.contains("folds at 48000"), "{line}");
}

#[rstest]
#[case("effort enormous")]
#[case("window wide")]
#[case("window 0")]
#[case("trigger 2")]
#[case("trigger 0")]
#[case("colour blue")]
#[case("")]
fn given_a_settings_line_that_does_not_parse_when_it_is_applied_then_it_says_why(
    #[case] line: &str,
) {
    let settings = Settings::new("m");
    let err = settings.apply(line).unwrap_err();
    assert!(!err.is_empty(), "a refused setting said nothing");
    assert_eq!(settings.model(), "m", "a refused line changed something");
}

#[rstest]
fn given_a_settings_when_it_is_described_then_the_line_names_what_is_in_force() {
    let settings = Settings::new("deepseek-chat");
    settings.apply("dialect openai").unwrap();
    settings.apply("effort low").unwrap();
    let line = settings.describe();
    assert!(line.contains("deepseek-chat"), "{line}");
    assert!(line.contains("low"), "{line}");
    assert!(line.contains("128000") || line.contains("128k"), "{line}");
}

#[rstest]
fn given_defaults_when_ttl_is_read_then_four_results_ride_whole() {
    let settings = Settings::new("m");
    assert_eq!(pearl_settings::DEFAULT_TTL, 4);
    assert_eq!(settings.ttl(), 4);
    assert!(
        settings.describe().contains("ttl 4"),
        "{}",
        settings.describe()
    );
}

#[rstest]
fn given_a_settings_line_when_ttl_is_named_then_it_changes_and_validates() {
    let settings = Settings::new("m");
    let said = settings.apply("ttl 8").unwrap();
    assert_eq!(settings.ttl(), 8);
    assert!(said.contains("8"), "{said}");
    for bad in ["ttl 0", "ttl 65", "ttl wide", "ttl"] {
        assert!(settings.apply(bad).is_err(), "{bad} was accepted");
        assert_eq!(settings.ttl(), 8, "{bad} changed the ttl");
    }
}

#[rstest]
fn given_a_ttl_when_it_is_cycled_then_it_walks_the_ladder_and_wraps() {
    let s = Settings::new("m");
    let first = s.ttl();
    s.cycle_ttl();
    assert_ne!(s.ttl(), first);
    let mut steps = 1;
    while s.ttl() != first && steps < 32 {
        s.cycle_ttl();
        steps += 1;
    }
    assert_eq!(s.ttl(), first, "the ttl ladder did not wrap");
    assert!(steps > 2, "the ladder stopped at {steps} steps");
}

#[rstest]
fn given_a_ttl_when_saved_and_loaded_then_it_comes_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-chat");
    s.apply("ttl 16").unwrap();
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().any(|l| l == "ttl 16"), "{text}");
    let back = Settings::new("deepseek-chat");
    back.load(&path).unwrap();
    assert_eq!(back.ttl(), 16);
}

#[rstest]
fn given_a_model_when_it_is_cycled_then_it_moves_to_the_next_and_wraps() {
    let s = Settings::new("deepseek-chat");
    s.apply("add - deepseek-reasoner").unwrap();
    s.cycle_model();
    assert_eq!(s.model(), "deepseek-reasoner");
    s.cycle_model();
    assert_eq!(s.model(), "deepseek-chat");
}

#[rstest]
fn given_no_effort_when_it_is_cycled_then_it_steps_through_the_ladder_and_back_to_auto() {
    let s = Settings::new("m");
    s.apply("dialect openai").unwrap();
    assert!(s.effort().is_none());
    for rung in s.dialect().rungs() {
        s.cycle_effort();
        assert_eq!(s.effort().map(|e| e.as_str()), Some(rung.as_str()));
    }
    s.cycle_effort();
    assert!(s.effort().is_none(), "the ladder did not return to auto");
}

#[rstest]
fn given_a_window_when_it_is_cycled_then_it_steps_through_the_ladder() {
    let s = Settings::new("m");
    let first = s.window();
    s.cycle_window();
    assert_ne!(s.window(), first);
    let mut steps = 1;
    while s.window() != first && steps < 32 {
        s.cycle_window();
        steps += 1;
    }
    assert_eq!(s.window(), first, "the window ladder did not wrap");
    assert!(
        steps > 4,
        "the ladder stopped at {steps} steps: it cannot reach a large window"
    );
}

#[rstest]
fn given_a_model_off_the_ladder_when_it_is_cycled_then_it_joins_the_ladder() {
    let s = Settings::new("some-local-model");
    s.apply("add - another").unwrap();
    s.apply("choose 1").unwrap();
    s.cycle_model();
    assert_ne!(s.model(), "some-local-model");
}

#[rstest]
fn given_no_config_file_when_it_is_loaded_then_the_defaults_stand() {
    let dir = tempfile::TempDir::new().unwrap();
    let s = Settings::new("deepseek-chat");
    assert_eq!(s.load(dir.path().join("absent")).unwrap(), 0);
    assert_eq!(s.model(), "deepseek-chat");
    assert_eq!(
        s.window(),
        128_000,
        "a launch with no config file must start at the 128k default"
    );
    assert_eq!(s.fold_at(), 48_000);
}

#[rstest]
fn given_a_config_without_a_window_when_it_is_loaded_then_the_128k_default_stands() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    std::fs::write(
        &path,
        "candidate - deepseek-chat\nchoose 1\nmode cautious\nkeys vim\n",
    )
    .unwrap();
    let s = Settings::new("deepseek-chat");
    s.load(&path).unwrap();
    assert_eq!(s.model(), "deepseek-chat");
    assert_eq!(
        s.window(),
        128_000,
        "a config that never named a window must not change the context default"
    );
    assert_eq!(s.fold_at(), 48_000);
}

#[rstest]
fn given_a_saved_config_when_it_is_read_as_text_then_it_is_the_same_language_as_the_prompt() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-chat");
    s.apply("dialect openai").unwrap();
    s.apply("effort low").unwrap();
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().any(|l| l == "effort low"), "{text}");
    assert!(
        text.lines().any(|l| l == "window 128000"),
        "a config written before the window was set must name the 128k default: {text}"
    );
}

#[rstest]
fn given_the_default_keyboard_when_the_style_is_cycled_then_it_goes_plain_vim_emacs() {
    use pearl_settings::Keys;
    let s = Settings::new("m");
    assert_eq!(s.keys(), Keys::Plain);
    s.cycle_keys();
    assert_eq!(s.keys(), Keys::Vim);
    s.cycle_keys();
    assert_eq!(s.keys(), Keys::Emacs);
    s.cycle_keys();
    assert_eq!(s.keys(), Keys::Plain);
}

#[rstest]
fn given_a_chosen_keyboard_when_the_defaults_are_saved_and_loaded_then_it_returns() {
    use pearl_settings::Keys;
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("m");
    s.apply("keys emacs").unwrap();
    s.save(&path).unwrap();
    let back = Settings::new("m");
    back.load(&path).unwrap();
    assert_eq!(back.keys(), Keys::Emacs);
}

#[rstest]
fn given_the_window_when_it_is_saved_and_loaded_then_the_fold_point_comes_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-chat");
    s.apply("window 32000").unwrap();
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text
            .lines()
            .any(|l| l.starts_with("trigger ") || l.starts_with("budget ")),
        "a second context knob leaked into the config: {text}"
    );
    let back = Settings::new("deepseek-chat");
    back.load(&path).unwrap();
    assert_eq!(back.window(), 32_000);
    assert_eq!(
        back.fold_at(),
        12_000,
        "the point is three eighths of the window"
    );
}

#[rstest]
fn given_a_legacy_config_with_trigger_and_budget_when_it_is_loaded_then_only_the_window_is_taken() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    std::fs::write(&path, "window 64000\ntrigger 0.875\nbudget 32000\n").unwrap();
    let s = Settings::new("deepseek-chat");
    assert_eq!(s.load(&path).unwrap(), 1);
    assert_eq!(s.window(), 64_000);
    assert_eq!(s.fold_at(), 24_000);
}

#[rstest]
fn given_a_provider_with_its_own_models_when_the_model_is_cycled_then_it_stays_on_that_house() {
    let s = Settings::new("deepseek-chat");
    s.set_models(["gpt-4o", "gpt-4o-mini"]);
    assert_eq!(
        s.model(),
        "gpt-4o",
        "a model the endpoint does not have was kept"
    );
    s.cycle_model();
    assert_eq!(s.model(), "gpt-4o-mini");
    s.cycle_model();
    assert_eq!(s.model(), "gpt-4o");
}

#[rstest]
fn given_an_unknown_endpoint_when_models_are_offered_then_the_chosen_one_is_left_alone() {
    let s = Settings::new("my-local-model");
    s.set_models(Vec::<String>::new());
    s.cycle_model();
    assert_eq!(
        s.model(),
        "my-local-model",
        "a local model was replaced by a guess"
    );
}

#[test]
fn given_the_window_ladder_when_it_is_walked_then_it_reaches_the_windows_models_actually_have() {
    let s = Settings::new("m");
    let mut seen = vec![s.window()];
    for _ in 0..16 {
        s.cycle_window();
        if seen.contains(&s.window()) {
            break;
        }
        seen.push(s.window());
    }
    assert!(
        seen.contains(&200_000),
        "no 200k step for a Claude-sized window: {seen:?}"
    );
    assert!(
        seen.contains(&1_000_000),
        "no million step for a Gemini-sized window: {seen:?}"
    );
}

#[rstest]
fn given_cautious_mode_when_saved_and_loaded_it_survives() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-flash");
    assert_eq!(s.flow(), pearl_settings::Flow::Cautious);
    s.apply("mode aggressive").unwrap();
    assert_eq!(s.flow(), pearl_settings::Flow::Aggressive);
    s.save(&path).unwrap();
    let loaded = Settings::new("deepseek-flash");
    loaded.load(&path).unwrap();
    assert_eq!(loaded.flow(), pearl_settings::Flow::Aggressive);
}

#[rstest]
fn given_defaults_when_lanes_is_read_then_two_lines_may_run_at_once() {
    let settings = Settings::new("m");
    assert_eq!(pearl_settings::DEFAULT_LANES, 2);
    assert_eq!(settings.lanes(), 2);
    assert!(
        settings.describe().contains("lanes 2"),
        "{}",
        settings.describe()
    );
}

#[rstest]
fn given_a_settings_line_when_lanes_is_named_then_it_changes_and_validates() {
    let settings = Settings::new("m");
    let said = settings.apply("lanes 4").unwrap();
    assert_eq!(settings.lanes(), 4);
    assert!(said.contains("4"), "{said}");
    for bad in ["lanes 0", "lanes 9", "lanes wide", "lanes"] {
        assert!(settings.apply(bad).is_err(), "{bad} was accepted");
        assert_eq!(settings.lanes(), 4, "{bad} changed the lanes");
    }
}

#[rstest]
fn given_lanes_when_it_is_cycled_then_it_walks_the_ladder_and_wraps() {
    let s = Settings::new("m");
    let first = s.lanes();
    s.cycle_lanes();
    assert_ne!(s.lanes(), first);
    let mut steps = 1;
    while s.lanes() != first && steps < 32 {
        s.cycle_lanes();
        steps += 1;
    }
    assert_eq!(s.lanes(), first, "the lanes ladder did not wrap");
    assert!(steps > 2, "the ladder stopped at {steps} steps");
}

#[rstest]
fn given_lanes_when_it_is_saved_and_loaded_then_it_comes_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-chat");
    s.apply("lanes 6").unwrap();
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().any(|l| l == "lanes 6"), "{text}");
    let back = Settings::new("deepseek-chat");
    back.load(&path).unwrap();
    assert_eq!(back.lanes(), 6);
}

#[rstest]
fn given_a_fresh_settings_when_oneshot_is_read_then_every_ceiling_is_infinity() {
    let s = Settings::new("deepseek-chat");
    assert_eq!(s.oneshot_rounds(), None);
    assert_eq!(s.oneshot_tokens(), None);
    assert_eq!(s.oneshot_spend(), None);
    assert_eq!(s.oneshot_spend_unit(), None);
    let said = s.describe_oneshot();
    assert!(said.contains("rounds ∞"), "{said}");
    assert!(said.contains("tokens ∞"), "{said}");
    assert!(said.contains("spend ∞"), "{said}");
    assert!(said.contains("aggressive"), "{said}");
    assert!(!said.contains("lanes"), "{said}");
}

#[rstest]
#[case("oneshot rounds 12", Some(12))]
#[case("oneshot rounds 0", None)]
#[case("oneshot rounds -7", None)]
#[case("oneshot rounds inf", None)]
#[case("oneshot rounds ∞", None)]
#[case("oneshot rounds infinity", None)]
#[case("oneshot rounds INFINITY", None)]
fn given_a_round_ceiling_when_it_is_applied_then_it_reads_back(
    #[case] line: &str,
    #[case] want: Option<usize>,
) {
    let s = Settings::new("deepseek-chat");
    s.apply("oneshot rounds 7").unwrap();
    s.apply(line).unwrap();
    assert_eq!(s.oneshot_rounds(), want);
}

#[rstest]
#[case("oneshot tokens 50000", Some(50_000))]
#[case("oneshot tokens 0", None)]
#[case("oneshot tokens -3", None)]
#[case("oneshot tokens inf", None)]
#[case("oneshot tokens infinity", None)]
fn given_a_token_ceiling_when_it_is_applied_then_it_reads_back(
    #[case] line: &str,
    #[case] want: Option<u64>,
) {
    let s = Settings::new("deepseek-chat");
    s.apply("oneshot tokens 1000").unwrap();
    s.apply(line).unwrap();
    assert_eq!(s.oneshot_tokens(), want);
}

#[rstest]
#[case("oneshot spend 2.5", Some(2_500_000_000), None)]
#[case("oneshot spend 1.25 CNY", Some(1_250_000_000), Some("CNY"))]
#[case("oneshot spend 0", None, None)]
#[case("oneshot spend -0.5", None, None)]
#[case("oneshot spend ∞", None, None)]
#[case("oneshot spend infinity", None, None)]
fn given_a_spend_ceiling_when_it_is_applied_then_it_is_in_nano_units(
    #[case] line: &str,
    #[case] want: Option<u64>,
    #[case] unit: Option<&str>,
) {
    let s = Settings::new("deepseek-chat");
    let said = s.apply(line).unwrap();
    assert!(!said.is_empty(), "{said}");
    assert_eq!(s.oneshot_spend(), want);
    assert_eq!(s.oneshot_spend_unit().as_deref(), unit);
}

#[rstest]
fn given_an_unusable_oneshot_line_when_it_is_applied_then_it_is_refused() {
    let s = Settings::new("deepseek-chat");
    assert!(s.apply("oneshot rounds 1.5").is_err());
    assert!(s.apply("oneshot rounds lots").is_err());
    assert!(s.apply("oneshot tokens 1.5").is_err());
    assert!(s.apply("oneshot spend 1.2.3").is_err());
    assert!(s.apply("oneshot spend lots").is_err());
    assert!(s.apply("oneshot ttl 999").is_err());
    assert!(s.apply("oneshot lanes 2").is_err());
    assert_eq!(s.oneshot_rounds(), None);
    assert_eq!(s.oneshot_tokens(), None);
    assert_eq!(s.oneshot_spend(), None);
}

#[rstest]
fn given_a_oneshot_setting_when_it_is_saved_and_loaded_then_it_comes_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-chat");
    s.apply("oneshot window 64000").unwrap();
    s.apply("oneshot rounds 9").unwrap();
    s.apply("oneshot tokens 123456").unwrap();
    s.apply("oneshot spend 1.25 USD").unwrap();
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("oneshot tokens 123456"), "{text}");
    assert!(text.contains("oneshot spend 1.25 USD"), "{text}");
    let back = Settings::new("deepseek-chat");
    back.load(&path).unwrap();
    assert_eq!(back.oneshot_rounds(), Some(9));
    assert_eq!(back.oneshot_tokens(), Some(123_456));
    assert_eq!(back.oneshot_spend(), Some(1_250_000_000));
    assert_eq!(back.oneshot_spend_unit().as_deref(), Some("USD"));
    assert_eq!(back.oneshot().window, Some(64_000));
}
