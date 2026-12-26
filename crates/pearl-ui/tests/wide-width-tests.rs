//! A console that draws East Asian Ambiguous glyphs two cells wide.
//!
//! The mode is settled once per process, so this lives in its own test binary
//! and sets `PEARL_AMBIGUOUS_WIDTH` before anything measures a column.

use pearl_core::Queue;
use pearl_ui::{App, fit, snapshot};

#[test]
fn given_a_wide_console_when_the_help_card_is_drawn_then_the_rounded_edge_lands_inside_the_window()
{
    // The only test in this binary, and it runs before any `fit` measurement.
    unsafe { std::env::set_var("PEARL_AMBIGUOUS_WIDTH", "wide") };
    assert_eq!(
        fit::width(),
        fit::Width::Wide,
        "the wide override was not read"
    );
    assert_eq!(
        fit::width_of("╭"),
        2,
        "an ambiguous glyph is still one column"
    );

    let queue = Queue::new();
    let (id, _) = queue.append("check the report scrollback");
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    let mut app = App::new(queue);
    app.help = true;

    let shot = snapshot(&app, 100, 30);
    for line in shot.frame.lines() {
        assert!(
            fit::width_of(line) <= 100,
            "a wide-mode line ran past the window ({:?} columns):\n{line}",
            fit::width_of(line)
        );
    }
    assert!(
        shot.frame.contains("╭─"),
        "the help card lost its rounded edge:\n{}",
        shot.frame
    );
    assert!(
        !shot.frame.contains("+-"),
        "the help card is still drawn in ASCII edges:\n{}",
        shot.frame
    );
}
