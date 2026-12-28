//! Stories for the developer sandbox switch: hidden from the public help,
//! refused without a developer confirmation, and planned as full access only
//! when the confirmation is present.

use pearl_agent::Plan;
use pearl_sandbox::Policy;
use rstest::rstest;
use tempfile::TempDir;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_string()).collect()
}

#[rstest]
#[case::debug_build(true, None, true)]
#[case::release_with_pearl_dev(false, Some("1"), true)]
#[case::release_without_confirmation(false, None, false)]
#[case::release_with_another_value(false, Some("yes"), false)]
fn given_a_build_and_dev_variable_when_no_sandbox_is_asked_for_then_only_the_confirmed_pair_allows_it(
    #[case] debug_build: bool,
    #[case] pearl_dev: Option<&str>,
    #[case] allowed: bool,
) {
    assert_eq!(
        pearl_agent::no_sandbox_allowed(debug_build, pearl_dev),
        allowed
    );
}

#[rstest]
fn given_the_public_help_when_it_is_read_then_the_developer_switch_is_not_shown() {
    let error = pearl_agent::plan(args(&["pearl", "--help"])).unwrap_err();
    let text = error.to_string();
    assert!(
        !text.contains("no-sandbox"),
        "the developer switch leaked into the public help: {text}"
    );
}

#[rstest]
fn given_a_plain_launch_when_it_is_planned_then_the_policy_is_the_workspace_write_default() {
    let dir = TempDir::new().unwrap();
    let plan = pearl_agent::plan(args(&["pearl", "--root", dir.path().to_str().unwrap()])).unwrap();
    match plan {
        Plan::Surface { policy, .. } => assert_eq!(policy, Policy::WorkspaceWrite),
        other => panic!("expected a surface plan, got {other:?}"),
    }
}

#[cfg(debug_assertions)]
#[rstest]
fn given_a_debug_build_when_no_sandbox_is_asked_for_then_the_launch_is_full_access() {
    let dir = TempDir::new().unwrap();
    let plan = pearl_agent::plan(args(&[
        "pearl",
        "--no-sandbox",
        "--root",
        dir.path().to_str().unwrap(),
    ]))
    .unwrap();
    match plan {
        Plan::Surface { policy, .. } => assert_eq!(policy, Policy::Full),
        other => panic!("expected a surface plan, got {other:?}"),
    }
}

#[rstest]
fn given_no_sandbox_with_a_report_command_when_it_is_planned_then_it_is_refused() {
    let error = pearl_agent::plan(args(&["pearl", "--no-sandbox", "usage"])).unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("opens none"),
        "a report accepted a process switch: {text}"
    );
}
