//! Stories for reading where an answer says the work belongs: the path-like
//! words it names, the line whose worktree each one lands in, and the title a
//! carrier opened there would wear.

use pearl_core::carry::{offers, title};
use pearl_core::{Line, Node, NodeId};
use rstest::rstest;

fn line(name: &str, path: &str) -> Line {
    Line::new(name, "/repo", path, name, "", true)
}

fn row(line: Option<NodeId>, answer: &str) -> Node {
    let mut node = Node::new(NodeId::new(), line, "the source row");
    node.result = Some(answer.to_string());
    node
}

#[rstest]
fn given_an_answer_that_names_two_worktrees_when_offers_are_read_then_both_lines_are_offered_in_order()
 {
    let alpha = line("alpha", "/repo");
    let tui = line("tui", "/repo/crates/pearl-tui");
    let keys = line("keys", "/work/keys-playground");
    let answer = "the plan touches `crates/pearl-tui` and /work/keys-playground, both here.\n\n```next\nleft: wire the picker key\ncheck: run the lane stories\n```";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, tui, keys]);
    let names: Vec<&str> = found.iter().map(|offer| offer.name.as_str()).collect();
    assert_eq!(names, vec!["tui", "keys"]);
    assert_eq!(found[0].title, "wire the picker key");
}

#[rstest]
fn given_an_answer_that_names_a_sibling_checkout_by_its_directory_name_when_it_is_offered() {
    let alpha = line("alpha", "/repo");
    let tui = line("tui", "/work/pearl-tui");
    let answer = "see pearl-tui for the render path";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, tui]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "tui");
    assert_eq!(
        found[0].title, "the source row",
        "no block, so the row's title"
    );
}

#[rstest]
fn given_a_source_whose_own_line_is_named_when_offers_are_read_then_its_line_is_not_offered() {
    let alpha = line("alpha", "/repo");
    let answer = "changed inside /repo/crates/pearl-core";
    let found = offers(&row(Some(alpha.id), answer), &[alpha]);
    assert!(found.is_empty());
}

#[rstest]
fn given_an_answer_that_names_more_lines_than_the_keys_when_offers_are_read_then_all_are_offered() {
    let alpha = line("alpha", "/repo");
    let lines = vec![
        alpha.clone(),
        line("one", "/one-wt"),
        line("two", "/two-wt"),
        line("three", "/three-wt"),
        line("four", "/four-wt"),
    ];
    let answer = "/one-wt then /two-wt then /three-wt then /four-wt";
    let found = offers(&row(Some(alpha.id), answer), &lines);
    let names: Vec<&str> = found.iter().map(|offer| offer.name.as_str()).collect();
    assert_eq!(names, vec!["one", "two", "three", "four"]);
}

#[rstest]
fn given_a_plain_word_that_spells_a_directory_when_offers_are_read_then_no_offer_is_made() {
    let alpha = line("alpha", "/repo");
    let beta = line("beta", "/repo/crates");
    let answer = "the crates build fine after the change";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, beta]);
    assert!(found.is_empty(), "prose was read as a place: {found:?}");
}

#[rstest]
fn given_two_lines_whose_worktrees_nest_when_offers_are_read_then_only_the_deeper_one_is_offered() {
    let alpha = line("alpha", "/repo");
    let outer = line("crates", "/repo/crates");
    let inner = line("tui", "/repo/crates/pearl-tui");
    let answer = "/repo/crates/pearl-tui/src/view.rs";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, outer, inner]);
    let names: Vec<&str> = found.iter().map(|offer| offer.name.as_str()).collect();
    assert_eq!(names, vec!["tui"]);
}

#[rstest]
fn given_a_row_with_no_answer_when_offers_are_read_then_nothing_is_offered() {
    let alpha = line("alpha", "/repo");
    let beta = line("beta", "/repo-beta");
    let mut node = Node::new(NodeId::new(), Some(alpha.id), "still running");
    node.result = None;
    assert!(offers(&node, &[alpha, beta]).is_empty());
}

#[rstest]
fn given_a_title_with_no_answer_when_a_carrier_title_is_made_then_it_is_the_one_line_row_title() {
    assert_eq!(title(None, "  a   loose\ntitle "), "a loose title");
    assert_eq!(title(Some("done"), ""), "carried by hand");
}

#[cfg(windows)]
#[rstest]
fn given_a_windows_answer_that_names_a_worktree_with_backslashes_when_offered_then_it_lands() {
    let alpha = line("alpha", r"C:\repo");
    let tui = line("tui", r"\\?\C:\Repo\crates\pearl-tui");
    let answer =
        r"the plan touches `C:\Repo\crates\pearl-tui\src` and C:/repo/crates/pearl-tui, both here.";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, tui]);
    let names: Vec<&str> = found.iter().map(|offer| offer.name.as_str()).collect();
    assert_eq!(names, vec!["tui"]);
}

#[cfg(windows)]
#[rstest]
fn given_two_windows_worktrees_that_nest_when_offered_then_only_the_deeper_one_is_offered() {
    let alpha = line("alpha", r"C:\repo");
    let outer = line("crates", r"C:\repo\crates");
    let inner = line("tui", r"\\?\C:\Repo\crates\pearl-tui");
    let answer = r"see C:\repo\crates\pearl-tui\src\view.rs";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, outer, inner]);
    let names: Vec<&str> = found.iter().map(|offer| offer.name.as_str()).collect();
    assert_eq!(names, vec!["tui"]);
}

#[cfg(not(windows))]
#[rstest]
fn given_a_unix_worktree_when_a_backslash_spelling_is_named_then_it_does_not_land() {
    let alpha = line("alpha", "/repo");
    let tui = line("tui", "/work/pearl-tui");
    let answer = r"see \work\pearl-tui";
    let found = offers(&row(Some(alpha.id), answer), &[alpha, tui]);
    assert!(
        found.is_empty(),
        "a Unix backslash is part of a name: {found:?}"
    );
}
