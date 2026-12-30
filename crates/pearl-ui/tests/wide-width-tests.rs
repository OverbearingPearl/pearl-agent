//! A console that draws East Asian Ambiguous glyphs two cells wide.
//!
//! The mode is settled once per process, so this lives in its own test binary
//! and sets `PEARL_AMBIGUOUS_WIDTH` before anything measures a column.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_ui::{App, fit, key, snapshot};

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

#[test]
fn given_a_wide_console_when_a_report_holds_a_table_then_its_columns_stay_aligned_and_inside_the_window()
 {
    unsafe { std::env::set_var("PEARL_AMBIGUOUS_WIDTH", "wide") };
    let queue = Queue::new();
    let (id, _) = queue.append("summarise the cost — per line · today");
    queue.start(id).unwrap();
    queue
        .complete(
            id,
            "| line — day | spent · now | note |\n|---|---:|---|\n| alpha | 12 | unchanged |\n| beta | 3 | … |",
        )
        .unwrap();
    queue.focus_on(id).unwrap();
    let app = App::new(queue);

    let shot = snapshot(&app, 100, 24);
    let rows: Vec<&str> = shot
        .report
        .lines()
        .filter(|line| {
            line.contains("alpha") || line.contains("beta") || line.contains("line — day")
        })
        .collect();
    assert_eq!(rows.len(), 3, "the table lost a row:\n{}", shot.report);
    let widths: Vec<usize> = rows.iter().map(|row| fit::width_of(row)).collect();
    assert!(
        widths.windows(2).all(|w| w[0] == w[1]),
        "the rows of the table no longer share a width in wide mode: {widths:?}\n{}",
        shot.report
    );
    let at = |needle: &str| {
        let row = rows.iter().find(|r| r.contains(needle)).unwrap();
        fit::width_of(&row[..row.find(needle).unwrap()])
    };
    assert_eq!(
        at("unchanged"),
        at("…"),
        "the third column starts at two different columns:\n{}",
        shot.report
    );
    for line in shot.frame.lines() {
        assert!(
            fit::width_of(line) <= 100,
            "a wide-mode line ran past the window: {line:?}"
        );
    }
    for line in shot.report.lines() {
        assert!(
            fit::width_of(line) <= 100,
            "a wide-mode report line ran past the window: {line:?}"
        );
    }
}

#[test]
fn given_a_wide_console_when_the_files_card_is_drawn_then_every_path_and_edge_stays_inside_the_window()
 {
    unsafe { std::env::set_var("PEARL_AMBIGUOUS_WIDTH", "wide") };
    let queue = Queue::new();
    let (id, _) = queue.append("halve the files screen");
    queue
        .changed_to(
            id,
            vec![
                "crates/pearl-ui/src/app/文件.rs".into(),
                "crates/pearl-ui/src/surface.rs".into(),
            ],
        )
        .unwrap();
    queue.focus_on(id).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('f')));
    let shot = snapshot(&app, 100, 12);
    for line in shot.frame.lines() {
        assert!(
            fit::width_of(line) <= 100,
            "a wide-mode files line ran past the window ({:?} columns):\n{line}",
            fit::width_of(line)
        );
    }
    assert!(
        shot.frame.contains("╰─ 2 files") && shot.frame.contains("─╯"),
        "the files card lost its rounded footer:\n{}",
        shot.frame
    );
}

#[test]
fn given_a_wide_console_when_the_queue_frame_is_drawn_then_the_badge_legend_stays_inside_the_window()
 {
    unsafe { std::env::set_var("PEARL_AMBIGUOUS_WIDTH", "wide") };
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (id, _) = queue.append("read the badge legend");
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    let app = App::new(queue);

    let shot = snapshot(&app, 140, 30);
    for line in shot.frame.lines() {
        assert!(
            fit::width_of(line) <= 140,
            "a wide-mode queue line ran past the window ({:?} columns):\n{line}",
            fit::width_of(line)
        );
    }
    let bottom = shot
        .frame
        .lines()
        .find(|line| line.contains('╰') && line.contains('╯'))
        .expect("the queue frame's bottom rule is not on screen");
    assert!(
        bottom.contains("queued") && bottom.contains("landed"),
        "the wide console dropped the badge legend:\n{bottom}"
    );
    assert!(
        bottom.trim_end().ends_with("──╯"),
        "the legend did not close into the corner on a wide console:\n{bottom}"
    );
}
