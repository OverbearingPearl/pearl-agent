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
fn given_the_model_when_the_context_window_is_read_then_the_model_decides_it() {
    let settings = Settings::new("m");
    assert_eq!(settings.context_window(), 128_000);
    assert_eq!(settings.context_budget().compress_at, 108_000);
    settings.set_model("deepseek-flash");
    assert_eq!(settings.context_window(), 1_000_000);
    settings.set_model("gpt-6-astra");
    assert_eq!(settings.context_window(), 272_000);
    assert_eq!(settings.context_budget().compress_at, 244_800);
}

#[rstest]
fn given_a_window_line_when_it_is_applied_then_it_is_refused_because_the_model_decides() {
    let settings = Settings::new("m");
    let err = settings.apply("window 64000").unwrap_err();
    assert!(err.contains("model"), "{err}");
    assert_eq!(settings.context_window(), 128_000);
}

#[rstest]
fn given_the_trigger_budget_ttl_or_mode_when_it_is_named_then_it_says_the_loop_is_fixed() {
    let settings = Settings::new("m");
    for line in [
        "trigger 0.5",
        "trigger 2",
        "budget 32000",
        "ttl 16",
        "mode aggressive",
    ] {
        let err = settings.apply(line).unwrap_err();
        assert!(!err.is_empty(), "{line}: {err}");
    }
    assert_eq!(settings.context_window(), 128_000);
}

#[rstest]
fn given_a_settings_when_it_is_described_then_it_names_the_window() {
    let settings = Settings::new("m");
    let line = settings.describe();
    assert!(line.contains("window 128000"), "{line}");
    assert!(!line.contains("folds at"), "{line}");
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
        s.context_window(),
        128_000,
        "an unknown model starts from the conservative default"
    );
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
        s.context_window(),
        128_000,
        "a config line cannot change the model's window"
    );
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
        !text.lines().any(|l| l.starts_with("window ")),
        "the context window is a model fact, not a saved knob: {text}"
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
fn given_a_window_line_in_a_legacy_config_when_it_is_loaded_then_it_is_ignored() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    std::fs::write(
        &path,
        "window 64000\ntrigger 0.875\nbudget 32000\nmode aggressive\nttl 16\noneshot ttl 8\n",
    )
    .unwrap();
    let s = Settings::new("deepseek-chat");
    assert_eq!(s.load(&path).unwrap(), 0);
    assert_eq!(s.context_window(), 128_000);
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

#[rstest]
fn given_a_removed_flow_mode_when_it_is_applied_then_it_is_refused() {
    let s = Settings::new("deepseek-flash");
    for line in [
        "mode aggressive",
        "mode cautious",
        "ttl 16",
        "flow aggressive",
    ] {
        assert!(s.apply(line).is_err(), "{line} was accepted");
    }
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
    assert!(!said.contains("window"), "{said}");
    assert!(!said.contains("aggressive"), "{said}");
    assert!(!said.contains("ttl"), "{said}");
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
    assert!(s.apply("oneshot window 64000").is_err());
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
    assert!(
        !text.lines().any(|l| l.starts_with("oneshot window ")),
        "{text}"
    );
}

#[rstest]
fn given_candidates_on_two_endpoints_when_oneshot_model_is_picked_then_its_endpoint_travels_with_it()
 {
    let s = Settings::new("deepseek-flash");
    let dubai = "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1";
    s.apply(&format!("add {dubai} deepseek-v4.1-flash-1214"))
        .unwrap();
    s.apply("choose 1").unwrap();

    let said = s.apply("oneshot model deepseek-v4.1-flash-1214").unwrap();
    assert!(
        said.contains("dashscope/deepseek-v4.1-flash-1214"),
        "the house was not named: {said}"
    );
    assert_eq!(
        s.oneshot_model().as_deref(),
        Some("deepseek-v4.1-flash-1214")
    );
    assert_eq!(s.oneshot_endpoint().as_deref(), Some(dubai));
    assert_eq!(
        s.house_for_endpoint(s.oneshot_endpoint().as_deref().unwrap()),
        "dashscope"
    );
    assert!(
        s.describe_oneshot()
            .contains("dashscope/deepseek-v4.1-flash-1214"),
        "{}",
        s.describe_oneshot()
    );

    s.apply("oneshot model follow").unwrap();
    assert_eq!(s.oneshot_model(), None);
    assert_eq!(s.oneshot_endpoint(), None);
}

#[rstest]
fn given_a_candidate_label_when_oneshot_model_is_typed_then_model_and_endpoint_are_taken_together()
{
    let s = Settings::new("deepseek-flash");
    let dubai = "https://dashscope.aliyuncs.com/compatible-mode/v1";
    s.apply(&format!("add {dubai} qwen-max")).unwrap();
    s.apply("oneshot model dashscope/qwen-max").unwrap();
    assert_eq!(s.oneshot_model().as_deref(), Some("qwen-max"));
    assert_eq!(s.oneshot_endpoint().as_deref(), Some(dubai));
}

#[rstest]
fn given_a_model_on_two_endpoints_when_oneshot_model_is_ambiguous_then_it_is_refused() {
    let s = Settings::new("deepseek-flash");
    s.apply("add https://api.deepseek.com shared-model")
        .unwrap();
    s.apply("add https://dashscope.aliyuncs.com/compatible-mode/v1 shared-model")
        .unwrap();
    let err = s.apply("oneshot model shared-model").unwrap_err();
    assert!(err.contains("more than one endpoint"), "{err}");
    assert_eq!(s.oneshot_model(), None);
}

#[rstest]
fn given_a_oneshot_model_with_an_endpoint_when_settings_are_saved_then_it_round_trips() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let s = Settings::new("deepseek-flash");
    let dubai = "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1";
    s.apply(&format!("add {dubai} deepseek-v4.1-flash-1214"))
        .unwrap();
    s.apply("oneshot model deepseek-v4.1-flash-1214").unwrap();
    s.save(&path).unwrap();
    let back = Settings::new("deepseek-flash");
    back.load(&path).unwrap();
    assert_eq!(
        back.oneshot_model().as_deref(),
        Some("deepseek-v4.1-flash-1214")
    );
    assert_eq!(back.oneshot_endpoint().as_deref(), Some(dubai));
}

#[rstest]
fn given_the_config_that_mixed_dashscope_model_with_deepseek_chosen_when_loaded_then_the_oneshot_carries_its_own_endpoint()
 {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    let dubai = "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1";
    std::fs::write(
        &path,
        format!(
            "candidate - deepseek-flash\ncandidate {dubai} deepseek-v4.1-flash-1214\nchoose 1\noneshot model deepseek-v4.1-flash-1214\n"
        ),
    )
    .unwrap();
    let s = Settings::new("deepseek-flash");
    s.load(&path).unwrap();
    // The status bar still asks DeepSeek for its own model.
    assert_eq!(s.chosen().model, "deepseek-flash");
    assert_eq!(s.endpoint(), "");
    // The oneshot row carries the model and the endpoint it belongs to.
    assert_eq!(
        s.oneshot_model().as_deref(),
        Some("deepseek-v4.1-flash-1214")
    );
    assert_eq!(s.oneshot_endpoint().as_deref(), Some(dubai));
    assert_eq!(s.house_for_endpoint(dubai), "dashscope");
}

#[rstest]
fn given_a_bar_effort_when_the_oneshot_ladder_is_read_then_it_starts_at_auto_and_ignores_the_bar() {
    let s = Settings::new("deepseek-flash");
    s.apply("effort high").unwrap();
    let ladder: Vec<Option<Effort>> = s.oneshot_effort_ladder();
    assert_eq!(
        ladder.first().copied(),
        Some(None),
        "the oneshot ladder did not start at auto: {ladder:?}"
    );
    assert!(
        ladder.iter().any(|e| *e == Some(Effort::Low)),
        "the oneshot ladder lost a rung below the bar's: {ladder:?}"
    );
    // Stepping the ladder never writes the bar.
    s.cycle_oneshot_effort(true);
    assert_eq!(s.oneshot().effort, Some(Effort::Off));
    assert_eq!(
        s.effort(),
        Some(Effort::High),
        "cycling the oneshot effort moved the status bar's effort"
    );
}

#[rstest]
fn given_a_oneshot_model_on_another_house_when_the_ladder_is_read_then_that_house_decides_it() {
    let s = Settings::new("deepseek-flash");
    let local = "http://localhost:11434";
    s.apply(&format!("add {local} qwen3")).unwrap();
    s.apply("oneshot model qwen3").unwrap();
    assert_eq!(s.oneshot_endpoint().as_deref(), Some(local));
    let ladder = s.oneshot_effort_ladder();
    assert!(
        ladder.contains(&Some(Effort::Low)),
        "a rung the row's endpoint can say was missing: {ladder:?}"
    );
    assert!(
        !ladder.contains(&Some(Effort::Max)),
        "a word-only endpoint was offered a rung it has no word for: {ladder:?}"
    );
    // The bar's own ladder is unchanged by what the oneshot picked.
    assert_eq!(s.dialect(), Dialect::DeepSeek);
}

#[rstest]
fn given_a_oneshot_effort_when_it_is_typed_then_its_own_house_judges_it() {
    let s = Settings::new("deepseek-flash");
    s.apply("add http://localhost:11434 qwen3").unwrap();
    s.apply("oneshot model qwen3").unwrap();
    let err = s.apply("oneshot effort max").unwrap_err();
    assert!(err.contains("nothing to hear"), "{err}");
    s.apply("oneshot effort low").unwrap();
    assert_eq!(s.oneshot().effort, Some(Effort::Low));
    assert_eq!(s.effort(), None, "the oneshot effort wrote the bar");
}

#[rstest]
fn given_a_oneshot_effort_auto_when_it_is_described_then_it_does_not_borrow_the_bar() {
    let s = Settings::new("deepseek-flash");
    s.apply("effort high").unwrap();
    assert!(
        s.describe_oneshot().contains("effort auto"),
        "{}",
        s.describe_oneshot()
    );
}

#[rstest]
fn given_a_oneshot_rung_the_next_model_cannot_say_when_the_model_changes_then_it_falls_back_to_auto()
 {
    let s = Settings::new("deepseek-flash");
    s.apply("oneshot effort max").unwrap();
    assert_eq!(s.oneshot().effort, Some(Effort::Max));
    s.apply("add http://localhost:11434 qwen3").unwrap();
    let said = s.apply("oneshot model qwen3").unwrap();
    assert!(
        said.contains("effort auto"),
        "the model change did not say the rung was dropped: {said}"
    );
    assert_eq!(
        s.oneshot().effort,
        None,
        "the row kept a rung its new endpoint has no word for"
    );
    // A rung the new house can say is kept.
    s.apply("oneshot effort low").unwrap();
    s.apply("oneshot model deepseek-flash").unwrap();
    assert_eq!(s.oneshot().effort, Some(Effort::Low));
}
