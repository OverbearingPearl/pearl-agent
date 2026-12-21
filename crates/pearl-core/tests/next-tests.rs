//! Stories for the moves an answer ends with: read out of the block the model
//! writes, or the answer left as the model said it.
//!
//! The block is the model's, the keys are the surface's, and a sentence the
//! model miscounts costs nothing: an answer with no block is an answer. The
//! block has to name the gap it is filling and the kinds of the moves it
//! offers, because three offers the human cannot tell apart are a question
//! rather than an answer, and a block written to fill its own three lines is
//! work nobody asked for.

use pearl_core::next::{Move, Offer, split};
use pearl_gwt::gwt;

/// The sentences a block names, with the kinds dropped: what most stories read.
fn said(offer: &Offer) -> Vec<&str> {
    offer.moves.iter().map(|mv| mv.said.as_str()).collect()
}

gwt! {
    given "an answer that ends with a block of moves"
    when "the answer is read"
    then "the moves come out and the words are the ones the model meant" {
        let answer = "The test failed on line 3.\n\nThe fix is in the loop.\n\n\
                      ```next\nleft: the loop still skips the last item\n\
                      1. fix: apply the fix\n2. check: run the tests\n3. read: show the diff\n```\n";
        let (body, offer) = split(answer);
        assert_eq!(body, "The test failed on line 3.\n\nThe fix is in the loop.");
        assert_eq!(offer.left, "the loop still skips the last item");
        assert_eq!(said(&offer), ["apply the fix", "run the tests", "show the diff"]);
        assert_eq!(
            offer.moves.iter().map(|mv| mv.kind).collect::<Vec<_>>(),
            [Some("fix"), Some("check"), Some("read")]
        );
    }
}

gwt! {
    given "an answer with no block"
    when "the answer is read"
    then "it is read as it stands" {
        let answer = "Nothing to do: the file already says what the message asked for.\n";
        let (body, offer) = split(answer);
        assert_eq!(body, answer);
        assert!(offer.is_empty());
        assert_eq!(offer.left, "");
    }
}

gwt! {
    given "a block that names no gap it is filling"
    when "the answer is read"
    then "it is no offer, and its lines stay in the answer as words" {
        // A finished row has nothing to write under `left:`, so the block it
        // padded out is not a block: the human reads it, and no key takes it.
        let answer = "The file already says what the message asked for.\n\n\
                      ```next\n1. run the tests anyway\n2. show the diff\n```\n";
        let (body, offer) = split(answer);
        assert_eq!(body, answer);
        assert!(offer.is_empty());
        assert!(said(&offer).is_empty());
    }
}

gwt! {
    given "a block whose gap line says nothing after the colon"
    when "the answer is read"
    then "it is no offer" {
        let answer = "done\n```next\nleft:\n1. run the tests\n```\n";
        let (_, offer) = split(answer);
        assert!(offer.is_empty());
    }
}

gwt! {
    given "a block with prose after it"
    when "the answer is read"
    then "the block was the answer talking and the words stay" {
        let answer = "Here is the shape:\n\n```next\nleft: the rest\n1. one\n```\n\nand that is all.\n";
        let (body, offer) = split(answer);
        assert_eq!(body, answer);
        assert!(offer.is_empty());
    }
}

gwt! {
    given "a block shown inside another fence"
    when "the answer is read"
    then "it is a sample of a block, not an offer" {
        let answer = "The ground asks for this:\n\n````text\n```next\nleft: a gap\n1. a move\n```\n````\n";
        let (body, offer) = split(answer);
        assert_eq!(body, answer);
        assert!(offer.is_empty());
    }
}

gwt! {
    given "a block that bullets some of its moves and numbers the rest"
    when "the answer is read"
    then "the markers come off and the fourth move is the one not offered" {
        let answer = "done\n```next\nleft: three of them\n- fix: first\n* check: second\n+ read: third\n4. commit: fourth\n```\n";
        let (_, offer) = split(answer);
        assert_eq!(said(&offer), ["first", "second", "third"]);
    }
}

gwt! {
    given "a block the answer never closed"
    when "the answer is read"
    then "it still names its moves" {
        let answer = "done\n\n```next\nleft: the rest\n1) check: run it\n2) read: read it\n";
        let (body, offer) = split(answer);
        assert_eq!(body, "done");
        assert_eq!(said(&offer), ["run it", "read it"]);
    }
}

gwt! {
    given "a block that names its gap and no move"
    when "the answer is read"
    then "the gap is said and no key is offered" {
        let answer = "done\n```next\nleft: the migration is still unwritten\n```\n";
        let (body, offer) = split(answer);
        assert_eq!(body, "done");
        assert_eq!(offer.left, "the migration is still unwritten");
        assert!(offer.is_empty());
    }
}

gwt! {
    given "a move that begins with a number"
    when "the answer is read"
    then "the number is part of the sentence, not a list marker" {
        let answer = "done\n```next\nleft: two of them\nread: 3 moves are left\n```\n";
        let (_, offer) = split(answer);
        assert_eq!(offer.moves, [Move { kind: Some("read"), said: String::from("3 moves are left") }]);
    }
}

gwt! {
    given "a move whose first word is not one of the four kinds"
    when "the answer is read"
    then "the word is part of the sentence and the move has no kind" {
        let answer = "done\n```next\nleft: the rest\nfix the parser: it skips the last item\n```\n";
        let (_, offer) = split(answer);
        assert_eq!(offer.moves.len(), 1);
        assert_eq!(offer.moves[0].kind, None);
        assert_eq!(offer.moves[0].said, "fix the parser: it skips the last item");
    }
}

gwt! {
    given "a move whose kind is written in capitals"
    when "the answer is read"
    then "the kind is read and the sentence keeps its words" {
        let answer = "done\n```next\nleft: the rest\nCHECK: run the tests\n```\n";
        let (_, offer) = split(answer);
        assert_eq!(offer.moves[0].kind, Some("check"));
        assert_eq!(offer.moves[0].said, "run the tests");
    }
}

gwt! {
    given "a block whose first line is a Chinese sentence rather than left:"
    when "the answer is read"
    then "it is no offer and reading it does not panic on a character boundary" {
        let answer = "done\n\n```next\n工作区里还有未提交的修改\n1. fix: 提交\n```\n";
        let (body, offer) = split(answer);
        assert_eq!(body, answer);
        assert!(offer.is_empty());
    }
}
