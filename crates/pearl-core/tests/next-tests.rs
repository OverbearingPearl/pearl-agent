//! Stories for reading the block an answer ends with: the gap it names, the
//! kinds its moves wear, and the kinds a block may not wear twice.

use pearl_core::next::split;
use rstest::rstest;

#[rstest]
fn given_a_block_with_two_moves_of_one_kind_when_it_is_read_then_no_key_takes_them() {
    let answer =
        "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\nfix: drop the loop\n```";
    let (said, offer) = split(answer);
    assert!(offer.is_empty(), "a repeated kind was offered: {offer:?}");
    assert!(
        said.contains("fix: tighten the loop"),
        "the block's words were dropped:\n{said}"
    );
}

#[rstest]
fn given_a_block_whose_moves_wear_different_kinds_when_it_is_read_then_all_three_are_offered() {
    let answer = "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\ncheck: run the lane stories\ncommit: land the loop\n```";
    let (said, offer) = split(answer);
    assert_eq!(said, "done");
    let kinds: Vec<Option<&str>> = offer.moves.iter().map(|mv| mv.kind).collect();
    assert_eq!(kinds, vec![Some("fix"), Some("check"), Some("commit")]);
    assert_eq!(offer.moves[0].said, "tighten the loop");
}

#[rstest]
fn given_a_block_with_two_moves_of_kindless_prose_when_it_is_read_then_both_are_offered() {
    let answer = "done\n\n```next\nleft: the retry loop\none way\nanother way\n```";
    let (_, offer) = split(answer);
    assert_eq!(offer.moves.len(), 2);
    assert!(offer.moves.iter().all(|mv| mv.kind.is_none()));
}
