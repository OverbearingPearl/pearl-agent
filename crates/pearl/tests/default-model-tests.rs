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
    assert_eq!(
        settings.context_window(),
        1_000_000,
        "deepseek-flash publishes a million-token window"
    );
    assert_eq!(settings.context_budget().compress_at, 900_000);
}

#[rstest]
fn given_a_config_without_a_window_when_knobs_load_then_the_model_decides_the_context() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("config");
    std::fs::write(&path, "candidate - deepseek-chat\nchoose 1\neffort low\n").unwrap();
    let settings = pearl_agent::knobs_at("deepseek-flash", "deepseek", &path);
    assert_eq!(settings.model(), "deepseek-chat");
    assert_eq!(
        settings.context_window(),
        128_000,
        "deepseek-chat's window is 128k, and no config line changes it"
    );
    assert_eq!(settings.context_budget().compress_at, 108_000);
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
    assert_eq!(line.branch, "main");
    assert!(line.is_baseline());
    assert!(line.worktree_path().is_none());
    assert!(line.owned);
    assert!(line.submodule);
}

#[rstest]
fn submodule_lines_stay_when_the_submodule_disappears_even_when_empty() {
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
    let line = queue.lines().into_iter().find(|l| l.name == "sub").unwrap();
    assert!(line.owned, "auto-discovered submodule line was not owned");
    let linked = queue.add_line(
        pearl_core::Line::new(
            "linked",
            "/work/rust/gone",
            "/work/rust/gone-wt",
            "pearl/linked",
            "",
            true,
        )
        .owned(),
    );
    let manual = queue.add_line(pearl_core::Line::new(
        "manual",
        "/work/rust/gone",
        "",
        "pearl/manual",
        "",
        false,
    ));
    assert!(
        line.submodule,
        "auto-discovered submodule line was not marked"
    );
    assert_eq!(
        pearl_agent::auto_lines(&queue, &repos[..1]),
        0,
        "a gone submodule should not add a line"
    );
    assert!(
        queue.has_line(line.id),
        "a submodule line was removed when its submodule disappeared"
    );
    assert!(queue.has_line(linked), "a linked worktree line was pruned");
    assert!(queue.has_line(manual), "a manually adopted line was pruned");
}

#[cfg(not(windows))]
#[rstest]
fn submodule_auto_line_tracks_the_checkouts_actual_branch() {
    let dir = pearl_git::testkit::repo();
    pearl_git::testkit::git(dir.path(), &["checkout", "-q", "-b", "feature"]);
    let queue = pearl_core::Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let repos = vec![
        ("rust".to_string(), std::path::PathBuf::from("/work/rust")),
        ("sub".to_string(), dir.path().to_path_buf()),
    ];
    assert_eq!(pearl_agent::auto_lines(&queue, &repos), 1);
    let line = queue.lines().into_iter().find(|l| l.name == "sub").unwrap();
    assert_eq!(
        line.branch, "feature",
        "a submodule line used a guessed branch instead of the checkout's HEAD"
    );
}
