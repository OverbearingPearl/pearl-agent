//! Stories for reading the block an answer ends with: the gap it names, the
//! kinds its moves wear, and the kinds a block may not wear twice.

use pearl_core::next::{Need, split};
use pearl_gwt::gwt;
use rstest::rstest;

gwt! {
    given "a model writes a block that wears one kind twice"
    when "the answer is read for the moves it offers"
    then "the first move of that kind keeps its key and the repeat is dropped" {
        let answer = "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\nfix: drop the loop\ncommit: land the loop\n```";
        let (said, offer) = split(answer);
        assert_eq!(said, "done");
        let kinds: Vec<Option<&str>> = offer.moves.iter().map(|mv| mv.kind).collect();
        assert_eq!(kinds, vec![Some("fix"), Some("commit")]);
        assert_eq!(offer.moves[0].said, "tighten the loop");
    }
}

gwt! {
    given "a model writes a block whose repeat is followed by two moves of other kinds"
    when "the answer is read for the moves it offers"
    then "three keys are offered and the repeat does not use one of them up" {
        let answer = "done\n\n```next\nleft: the retry loop\ncheck: write the story\ncheck: run the lanes\ncommit: land the loop\nread: look at the log\n```";
        let (_, offer) = split(answer);
        let kinds: Vec<Option<&str>> = offer.moves.iter().map(|mv| mv.kind).collect();
        assert_eq!(kinds, vec![Some("check"), Some("commit"), Some("read")]);
    }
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

gwt! {
    given "a model writes a block whose kind is dressed in backticks and bold, with a wide colon"
    when "the answer is read for the moves it offers"
    then "each key carries the kind the model named and the sentence without the dressing" {
        let answer = "done\n\n```next\nleft: the retry loop\n`fix:` tighten the loop\n**check:** run the lane stories\nread：look at the log\n```";
        let (_, offer) = split(answer);
        assert_eq!(offer.left, "the retry loop");
        let kinds: Vec<Option<&str>> = offer.moves.iter().map(|mv| mv.kind).collect();
        assert_eq!(kinds, vec![Some("fix"), Some("check"), Some("read")]);
        let said: Vec<&str> = offer.moves.iter().map(|mv| mv.said.as_str()).collect();
        assert_eq!(
            said,
            vec!["tighten the loop", "run the lane stories", "look at the log"]
        );
    }
}

gwt! {
    given "a model dresses the left line itself in backticks or writes its colon wide"
    when "the answer is read for the gap it names"
    then "the line still opens the block and the gap is named" {
        let answer = "done\n\n```next\n`left:` the retry loop\nfix: tighten the loop\n```";
        let (said, offer) = split(answer);
        assert_eq!(said, "done");
        assert_eq!(offer.left, "the retry loop");
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, Some("fix"));

        let wide = "done\n\n```next\nleft： the retry loop\nfix: tighten the loop\n```";
        let (_, offer) = split(wide);
        assert_eq!(offer.left, "the retry loop");
    }
}

gwt! {
    given "a model writes a kindless sentence with an underscore inside it"
    when "the answer is read for the moves it offers"
    then "the sentence is offered as the model wrote it, underscore and all" {
        let answer = "done\n\n```next\nleft: the retry loop\nrename the loop_var and rerun\n```";
        let (_, offer) = split(answer);
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, None);
        assert_eq!(offer.moves[0].said, "rename the loop_var and rerun");
    }
}

gwt! {
    given "a model writes a block and then prose after it"
    when "the answer is read for the moves it offers"
    then "the block is prose about moves and no key is offered" {
        let answer = "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\n```\n\n下一轮我接着收尾。";
        let (said, offer) = split(answer);
        assert_eq!(said, answer);
        assert!(offer.is_empty());
        assert_eq!(offer.left, "");
    }
}

gwt! {
    given "a model tags its fence with the words next block, as the statement tells it to"
    when "the answer is read for the moves it offers"
    then "the block is still an offer and its gap, kinds and sentences are read" {
        let answer = "done\n\n```next block\nleft: the retry loop\nfix: tighten the loop\ncheck: run the lane stories\n```";
        let (said, offer) = split(answer);
        assert_eq!(said, "done");
        assert_eq!(offer.left, "the retry loop");
        let kinds: Vec<Option<&str>> = offer.moves.iter().map(|mv| mv.kind).collect();
        assert_eq!(kinds, vec![Some("fix"), Some("check")]);
        assert_eq!(offer.moves[0].said, "tighten the loop");
    }
}

gwt! {
    given "a model writes a block and only blank lines after it"
    when "the answer is read for the moves it offers"
    then "the block is the answer's end and its moves are offered" {
        let answer = "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\n```\n\n\n";
        let (said, offer) = split(answer);
        assert_eq!(said, "done");
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, Some("fix"));
    }
}

gwt! {
    given "a model marks its block's move optional with need: no"
    when "the answer is read for the moves it offers"
    then "the move is still offered and the block says the work need not continue" {
        let answer = "done\n\n```next\nleft: optional polish\nneed: no\nfix: tidy the loop\n```";
        let (said, offer) = split(answer);
        assert_eq!(said, "done");
        assert_eq!(offer.need, Need::No);
        assert!(!offer.needed());
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, Some("fix"));
        assert_eq!(offer.moves[0].said, "tidy the loop");
    }
}

gwt! {
    given "a model writes a block with no need line"
    when "the answer is read for the moves it offers"
    then "the move is still needed, as it was before the line existed" {
        let answer = "done\n\n```next\nleft: the retry loop\nfix: tighten the loop\n```";
        let (_, offer) = split(answer);
        assert_eq!(offer.need, Need::Yes);
        assert!(offer.needed());
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].said, "tighten the loop");
    }
}

gwt! {
    given "a model dresses the need line in backticks or writes its colon wide"
    when "the answer is read for the moves it offers"
    then "the line is never offered as a move and its word is still read" {
        let dressed = "done\n\n```next\nleft: optional polish\n**need:** no\nfix: tidy the loop\n```";
        let (_, offer) = split(dressed);
        assert_eq!(offer.need, Need::No);
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].said, "tidy the loop");

        let wide = "done\n\n```next\nleft: optional polish\nneed： no\ncheck: rerun the lanes\n```";
        let (_, offer) = split(wide);
        assert_eq!(offer.need, Need::No);
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, Some("check"));
    }
}

#[rstest]
fn given_a_block_whose_need_word_is_not_a_verdict_when_it_is_read_then_the_move_is_still_needed() {
    let answer = "done\n\n```next\nleft: the retry loop\nneed: maybe\nfix: tighten the loop\n```";
    let (_, offer) = split(answer);
    assert_eq!(offer.need, Need::Yes);
    assert!(offer.needed());
    assert!(
        offer.moves.iter().all(|mv| !mv.said.contains("need:")),
        "a need line leaked into the offered moves: {:?}",
        offer.moves
    );
    assert_eq!(offer.moves.len(), 1);
}
