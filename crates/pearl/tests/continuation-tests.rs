//! Stories for the surface staying awake while a settled dispatch batch still
//! owes its origin line a continuation: the submodule rows finish, nothing on
//! the queue is running, and the human presses no key.

use pearl_core::{NodeId, Queue};
use pearl_gwt::gwt;
use pearl_ui::{App, screen, surface_moving, surface_tick};

/// A superproject whose default line fanned out onto the tokenizer and parser
/// submodule baselines, with both members settled and nothing else running.
fn settled_fan_out() -> (Queue, NodeId) {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let (tokenizer, _) = q.ensure_baseline_line("tokenizer", "/repo/vendored/tks", "main", true);
    let (parser, _) = q.ensure_baseline_line("parser", "/repo/deps/parser", "main", true);
    let (parent, _) = q.append("sync tokenizer with parser");
    q.start(parent).unwrap();
    q.complete(parent, "split into 2 lines").unwrap();
    let group = NodeId::new();
    let (a, _) = q
        .place_split(group, parent, tokenizer, "sync tokenizer with parser")
        .unwrap();
    let (b, _) = q
        .place_split(group, parent, parser, "sync tokenizer with parser")
        .unwrap();
    q.start(a).unwrap();
    q.complete(a, "settled").unwrap();
    q.start(b).unwrap();
    q.complete(b, "settled").unwrap();
    let default = q.default_line();
    (q, default)
}

gwt! {
    given "both submodule rows of a dispatch batch have settled and the human presses no key"
    when "the surface asks whether it still has to wake on its own"
    then "the loop keeps ticking until the superproject line's Continue after row lands" {
        let (q, _default) = settled_fan_out();
        assert!(!q.moving(), "the settled batch must leave nothing running");
        let app = App::new(q.clone());
        assert!(
            surface_moving(&app),
            "a settled batch owed its continuation must not park the loop"
        );
        assert!(
            surface_tick(&app) < std::time::Duration::from_secs(1),
            "the owed continuation asks for the busy tick, not the slow one"
        );
    }
}

gwt! {
    given "both submodule rows of a dispatch batch have settled and the human presses no key"
    when "the next frame draws what the origin line now holds"
    then "the Continue after row is on the superproject line without a key pressed" {
        let (q, default) = settled_fan_out();
        let app = App::new(q.clone());
        let opened = q.coordinate_dispatches();
        assert_eq!(opened.len(), 1, "the settled batch owed one continuation");
        let drawn = screen(&app, 140, 40);
        assert!(
            drawn.contains("Continue after"),
            "no Continue after row reached the surface:\n{drawn}"
        );
        let row = q.get(opened[0]).expect("the continuation row is missing");
        assert_eq!(row.line, Some(default), "the row landed off the origin line");
        assert!(
            row.title.contains("Continue after")
                && row.title.contains("tokenizer")
                && row.title.contains("parser"),
            "the continuation does not say what settled: {}",
            row.title
        );
        assert!(
            surface_moving(&app),
            "the continuation row itself keeps the loop moving until it is picked up"
        );
    }
}
