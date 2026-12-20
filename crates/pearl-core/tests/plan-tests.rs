//! Stories for reading a price off a row's first message.
//!
//! The first model to write one wrote `2 rounds` rather than `rounds: 2`, and
//! the row went on to answer without ever having been priced: the price was
//! said, and the reader did not take it. Both are one sentence to a person,
//! so both are one price to this reader.

use pearl_core::Plan;

#[test]
fn given_a_plan_that_counts_before_it_names_when_it_is_read_then_the_price_is_the_one_that_was_said()
 {
    let said = "I'll search the tree for the workflow and answer in a file and a line.\n\n\
                ```plan\n2 rounds\n12k tokens\n2 minutes\n```\n";

    assert_eq!(Plan::parse(said), Some(Plan::new(2, 12_000, 2)));
}

#[test]
fn given_a_plan_that_names_before_it_counts_when_it_is_read_then_the_price_is_the_one_that_was_said()
 {
    let said = "Three edits, then the suite.\n\n```plan\nrounds: 3\ntokens: 60k\nminutes: 9\n```\n";

    assert_eq!(Plan::parse(said), Some(Plan::new(3, 60_000, 9)));
}

#[test]
fn given_a_plan_that_names_two_of_three_things_when_it_is_read_then_there_is_no_price() {
    let said = "```plan\n2 rounds\n12k tokens\n```\n";

    assert_eq!(Plan::parse(said), None, "half a price is not a price");
}

#[test]
fn given_a_plan_outside_its_fence_when_the_answer_is_read_then_it_is_prose_and_not_a_price() {
    let said = "This will take 2 rounds, 12k tokens and 2 minutes.\n";

    assert_eq!(Plan::parse(said), None);
}

/// The third shape a price arrives in: all three on one line, separated by
/// commas, which reads as one sentence to a person and as one line to a reader
/// that takes a number per line. This is the text a row actually wrote on this
/// repository's own log, and the row settled unpriced: `promised nothing` on
/// the line it left behind, one round later.
#[test]
fn given_a_plan_whose_three_counts_share_one_line_when_it_is_read_then_the_price_is_the_one_that_was_said()
 {
    let said = "我先查一下仓库里 pre-commit / checks hook 的实际行为。\n\n\
                ```plan\nrounds: 3, tokens: 25k, minutes: 3\n```\n";

    assert_eq!(Plan::parse(said), Some(Plan::new(3, 25_000, 3)));
}

/// An estimate is a guess, and a row that knows it writes the guess-mark:
/// `~26k`. This is the text a row actually wrote on this repository's own log,
/// and the mark was enough to lose the whole price: the row ran unpriced and
/// its line stayed `promised nothing`.
#[test]
fn given_a_plan_whose_counts_carry_the_guess_mark_when_it_is_read_then_the_price_is_the_one_that_was_said()
 {
    let said = "```plan\n\
                rounds: 12, tokens: ~26k, minutes: ~10 (spent 12r / ~700k up, hit the turn cap)\n\
                ```\n";

    assert_eq!(Plan::parse(said), Some(Plan::new(12, 26_000, 10)));
}

/// The word a person says "roughly" with, beside the mark they draw for it.
#[test]
fn given_a_plan_that_hedges_its_numbers_with_words_when_it_is_read_then_the_price_is_the_one_that_was_said()
 {
    let said = "```plan\nrounds: about 3\ntokens: approx 40k\nminutes: ~ 9\n```\n";

    assert_eq!(Plan::parse(said), Some(Plan::new(3, 40_000, 9)));
}

#[test]
fn given_a_plan_inside_an_answer_when_the_answer_is_stripped_then_the_promise_is_gone_and_the_words_remain()
 {
    let said =
        "Price first.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 2\n```\n\nThe real answer.";
    assert_eq!(Plan::strip(said), "Price first.\n\nThe real answer.");
}
