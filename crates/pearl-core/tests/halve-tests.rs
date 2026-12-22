//! Stories for the efficiency pass: ids minted cheaply, placement keeping the
//! words the human typed, and the single-read views the surface relies on.

use pearl_core::{NodeState, Position, Queue, Request};
use pearl_gwt::gwt;

gwt! {
    given "a process minting task identifiers"
    when "it makes two ids and writes one through JSON"
    then "both are distinct valid UUID v4 values that survive the round trip" {
        let first = pearl_core::NodeId::new();
        let second = pearl_core::NodeId::new();
        assert_ne!(first, second, "two minted ids collided");
        let parsed = uuid::Uuid::parse_str(&first.to_string()).expect("id is not a UUID");
        assert_eq!(parsed.get_version_num(), 4, "minted id is not version 4");
        assert_eq!(parsed.get_variant(), uuid::Variant::RFC4122, "minted id has the wrong variant");
        let json = serde_json::to_string(&first).unwrap();
        let back: pearl_core::NodeId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, first, "id did not survive JSON");
        assert!(serde_json::from_str::<pearl_core::NodeId>("\"not-a-uuid\"").is_err());
    }
}

gwt! {
    given "a request carrying words a human typed"
    when "it is placed at the end of the queue"
    then "the row keeps those words and the borrowed view reports its line and focus" {
        let queue = Queue::new();
        let (id, _) = queue.place(Request::task("ship the halving pass"), Position::Last).unwrap();
        assert_eq!(queue.get(id).unwrap().title, "ship the halving pass");
        let (rows, lines, ids) = queue.with_view_rows(|view| (view.len(), view.line_count(), view.ids().to_vec()));
        assert_eq!(rows, 1);
        assert_eq!(lines, 1);
        assert_eq!(ids, vec![id]);
        let focused = queue.with_focused_task(|node| node.map(|n| (n.id, n.state)));
        assert_eq!(focused, Some((id, NodeState::Queued)));
    }
}

gwt! {
    given "an empty queue"
    when "the surface asks what is focused"
    then "it reads none without inventing a row" {
        let queue = Queue::new();
        assert!(queue.with_focused_task(|node| node.is_none()));
        assert_eq!(queue.with_view_rows(|view| view.line_count()), 0, "an empty queue invented a line");
    }
}
