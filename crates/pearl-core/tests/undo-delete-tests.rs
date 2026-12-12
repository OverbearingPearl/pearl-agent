//! Stories for the edge between putting a move back and taking a row off the
//! list. `Z` owns a move, not a deletion, but the level a move came from can
//! disappear while the move is still waiting to be put back.

use pearl_core::{Position, Queue, Request};
use pearl_gwt::gwt;

gwt! {
    given "a part moved out of a topic"
    when "the topic is dissolved"
    then "Z still puts the part where the topic stood" {
        let q = Queue::new();
        let (topic, _) = q.topic("the group").unwrap();
        let (part, _) = q
            .place(Request::task("the part"), Position::Into(topic))
            .unwrap();
        q.take(part).unwrap();
        q.place_node(part, Position::Root).unwrap();
        assert!(q.can_undo_move());

        q.dissolve(topic).unwrap();

        assert!(
            q.can_undo_move(),
            "the level the part left is gone, so Z must find the topic's place"
        );
        q.undo_move().unwrap();
        let view: Vec<_> = q.view().iter().map(|n| n.id).collect();
        assert_eq!(view, vec![part], "Z did not put the part back on the level");
    }
}

gwt! {
    given "a part moved out of a topic"
    when "the part itself is dropped"
    then "Z is not offered any more" {
        let q = Queue::new();
        let (topic, _) = q.topic("the group").unwrap();
        let (part, _) = q
            .place(Request::task("the part"), Position::Into(topic))
            .unwrap();
        q.take(part).unwrap();
        q.place_node(part, Position::Root).unwrap();
        q.cancel(part).unwrap();

        q.withdraw(part).unwrap();

        assert!(
            !q.can_undo_move(),
            "the row Z would put back is no longer on the list"
        );
    }
}

gwt! {
    given "a moved row and a topic with no work"
    when "the other topic is dropped"
    then "Z still puts the row back" {
        let q = Queue::new();
        let (other, _) = q.topic("unrelated").unwrap();
        let (row, _) = q.append("the row");
        q.take(row).unwrap();
        q.place_node(row, Position::Root).unwrap();

        q.cancel(other).unwrap();
        q.withdraw(other).unwrap();

        assert!(q.can_undo_move(), "an unrelated drop took the move with it");
        q.undo_move().unwrap();
        let view: Vec<_> = q.view().iter().map(|n| n.id).collect();
        assert_eq!(view, vec![row], "Z forgot the row after an unrelated drop");
    }
}

gwt! {
    given "a row moved into a topic"
    when "that topic is dropped"
    then "Z is not offered any more" {
        let q = Queue::new();
        let (topic, _) = q.topic("the group").unwrap();
        let (row, _) = q.append("the row");
        q.take(row).unwrap();
        q.place_node(row, Position::Into(topic)).unwrap();

        q.cancel(topic).unwrap();
        q.withdraw(topic).unwrap();

        assert!(
            !q.can_undo_move(),
            "the row Z would put back went away with the topic"
        );
    }
}
