//! Stories for reading the surface without a terminal.
//!
//! The frame a human sees and the documents that run past the window are one
//! reading of the `App`: a model can ask for what is on the glass, and a new
//! build can replay a log against the same drawing without opening a terminal.

use pearl_core::Queue;
use pearl_ui::{App, SurfaceFeed, draw_for_test, snapshot, snapshot_text, test_terminal};

fn long_answer() -> String {
    (1..=60)
        .map(|n| format!("answer line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn queue_with_long_answer() -> Queue {
    let queue = Queue::new();
    let (id, _) = queue.append("check the report scrollback");
    queue.start(id).unwrap();
    queue.complete(id, long_answer()).unwrap();
    queue
}

fn drawn_feed(app: &App, width: u16, height: u16) -> SurfaceFeed {
    let mut terminal = test_terminal(width, height);
    terminal
        .draw(|frame| draw_for_test(app, frame))
        .expect("draw");
    let feed = SurfaceFeed::new();
    feed.publish(app, terminal.backend().buffer());
    feed
}

#[test]
fn given_a_long_report_when_the_surface_is_snapshotted_then_the_frame_stops_at_the_window_and_the_report_runs_on()
 {
    let app = App::new(queue_with_long_answer());
    let shot = snapshot(&app, 100, 18);

    assert!(
        shot.frame.contains("check the report scrollback"),
        "the frame on the glass does not show the row:\n{}",
        shot.frame
    );
    assert!(
        !shot.frame.contains("answer line 60"),
        "the last line is past the window and cannot be in the frame:\n{}",
        shot.frame
    );
    assert!(
        shot.report.contains("answer line 60"),
        "the snapshot's report stops at the page instead of carrying the whole document:\n{}",
        shot.report
    );
    assert!(
        shot.list.contains("check the report scrollback"),
        "the snapshot's list does not carry the row:\n{}",
        shot.list
    );
}

#[test]
fn given_a_snapshot_when_each_part_is_asked_for_then_the_text_says_which_screen_and_which_rows() {
    let app = App::new(queue_with_long_answer());
    let shot = snapshot(&app, 100, 18);

    let screen = snapshot_text(&shot, "screen").unwrap();
    assert!(screen.starts_with("surface 100x18 view=normal"));
    assert!(screen.contains("check the report scrollback"));

    let report = snapshot_text(&shot, "report").unwrap();
    assert!(report.contains("answer line 60"));
    assert!(!report.contains("--- screen ---"));

    let all = snapshot_text(&shot, "all").unwrap();
    assert!(all.contains("--- screen ---"));
    assert!(all.contains("--- report ("));
    assert!(all.contains("--- list ("));

    let refused = snapshot_text(&shot, "grid").unwrap_err();
    assert!(refused.contains("unknown part `grid`"), "{refused}");
}

#[test]
fn given_no_frame_yet_when_the_live_feed_is_read_then_it_says_nothing_has_been_drawn() {
    let feed = SurfaceFeed::new();
    let said = feed.read("all").unwrap_err();
    assert!(said.contains("no frame has been drawn yet"), "{said}");
}

#[test]
fn given_a_drawn_frame_when_the_live_feed_is_read_then_it_hands_back_the_frame_and_the_report_past_it()
 {
    let app = App::new(queue_with_long_answer());
    let feed = drawn_feed(&app, 100, 18);

    let screen = feed.read("screen").unwrap();
    assert!(screen.contains("check the report scrollback"), "{screen}");
    assert!(!screen.contains("answer line 60"), "{screen}");

    let report = feed.read("report").unwrap();
    assert!(
        report.contains("answer line 60"),
        "the feed's report did not carry the page past the glass:\n{report}"
    );

    let live = feed.snapshot().expect("a published frame");
    assert_eq!(live, snapshot(&app, 100, 18));
    assert_eq!(feed.read("list").unwrap(), live.list);
    assert_eq!(
        feed.read("screen").unwrap(),
        snapshot_text(&live, "screen").unwrap()
    );
}

#[test]
fn given_a_wide_glyph_on_the_glass_when_the_frame_is_read_back_then_the_placeholder_cell_is_not_counted()
 {
    let queue = Queue::new();
    let (id, _) = queue.append("中中中");
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    let app = App::new(queue);
    let shot = snapshot(&app, 120, 30);

    assert!(
        shot.frame.contains("中中中"),
        "the wide title was not read back whole:\n{}",
        shot.frame
    );
    assert!(
        !shot.frame.contains("中 中"),
        "a wide character's placeholder cell was counted as a column:\n{}",
        shot.frame
    );
}

#[test]
fn given_a_oneshot_row_when_the_report_is_read_then_it_names_the_row_s_readings_and_what_follows_the_bar()
 {
    use pearl_core::node::{Oneshot, Position, Request};

    let queue = Queue::new();
    let spec = Oneshot {
        model: None,
        endpoint: None,
        effort: None,
        rounds: Some(12),
        tokens: None,
        spend: None,
        spend_unit: None,
    };
    let (id, _) = queue
        .place(
            Request::task("settle this in one row").with_oneshot(spec),
            Position::Last,
        )
        .unwrap();
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    let app = App::new(queue);
    // The status bar's own rung: a oneshot row's effort is its own reading, so
    // this must not ride the row.
    app.settings.apply("effort high").unwrap();
    let report = snapshot_text(&snapshot(&app, 120, 30), "report").unwrap();

    assert!(
        report.contains("settles in this row"),
        "the report does not say the row is a oneshot run:\n{report}"
    );
    assert!(
        !report.contains("aggressive"),
        "the removed flow label remains in the report:\n{report}"
    );
    assert!(
        report.contains("model   deepseek-flash · the status bar"),
        "the model that follows the bar is not told apart from the row's own:\n{report}"
    );
    assert!(
        report.contains("effort  auto · the endpoint decides"),
        "the oneshot row took the status bar's effort:\n{report}"
    );
    assert!(
        !report.contains("effort  high"),
        "the status bar's effort rode a oneshot row:\n{report}"
    );
    assert!(
        report.contains("window  1000000 · the model"),
        "the report did not use the model's own context window:\n{report}"
    );
    assert!(
        report.contains("rounds  12 · this row"),
        "the row's round ceiling is missing:\n{report}"
    );
    assert!(
        report.contains("tokens  ∞"),
        "the absent fresh-token ceiling is not spelled ∞:\n{report}"
    );
    assert!(
        !report.contains("spend"),
        "a spend ceiling was shown with no cost reading to name its unit:\n{report}"
    );
}
