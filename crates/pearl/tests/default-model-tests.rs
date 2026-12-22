//! Default without config: official DeepSeek endpoint and flash.

use rstest::rstest;

#[rstest]
fn given_no_config_file_when_knobs_load_then_official_deepseek_flash_is_chosen() {
    let dir = tempfile::TempDir::new().unwrap();
    let settings = pearl_agent::knobs_at(
        "deepseek-flash",
        "deepseek",
        &dir.path().join("missing-config"),
    );
    assert_eq!(settings.model(), "deepseek-flash");
    assert_eq!(settings.candidates()[0].model, "deepseek-flash");
    assert!(
        settings.candidates()[0].endpoint.is_empty(),
        "official endpoint should be the launch fallback"
    );
}

#[rstest]
fn submodules_get_one_pending_auto_line_and_second_launch_adds_none() {
    let queue = pearl_core::Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let repos = vec![
        ("rust".to_string(), std::path::PathBuf::from("/work/rust")),
        (
            "sub".to_string(),
            std::path::PathBuf::from("/work/rust/sub"),
        ),
    ];
    assert_eq!(pearl_agent::auto_lines(&queue, &repos), 1);
    assert_eq!(pearl_agent::auto_lines(&queue, &repos), 0);
    let line = queue.lines().into_iter().find(|l| l.name == "sub").unwrap();
    assert_eq!(line.branch, "pearl/sub");
    assert!(line.path.is_empty());
}
