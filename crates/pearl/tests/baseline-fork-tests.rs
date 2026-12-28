//! Story for the baseline belonging to PEARL's own dispatch rows: a human who
//! presses `a` while the cursor rests on the baseline gets a workline forked
//! off it, a notice naming that line, and a screen that still shows both lines.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_ui::{App, key, screen};

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

fn bound_app() -> App {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc123");
    App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("pearl-agent".into(), "/work/rust/pearl-agent".into()),
    ])
}

gwt! {
    given "the cursor rests on the baseline and the human types a task there"
    when "they press a, write the words and hand them in"
    then "the row lands on a forked workline, the notice names that line and the screen shows it beside the baseline" {
        let mut app = bound_app();
        assert_eq!(app.display_line().map(|line| line.name), Some(String::from("rust")));
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "port the dispatcher");
        let drawn = screen(&app, 150, 36);
        let row = app
            .queue
            .view()
            .into_iter()
            .find(|n| n.title == "port the dispatcher")
            .expect("the row was not placed");
        let line = app.queue.line_of(row.id).expect("the row has no line");
        assert_ne!(line, app.queue.default_line(), "the typed row joined the baseline");
        let held = app.queue.line(line).expect("the row's line is gone");
        assert!(held.is_workline(), "the row did not get a workline: {}", held.name);
        assert_eq!(
            app.queue
                .view_ids()
                .iter()
                .filter(|id| app.queue.line_of(**id) == Some(app.queue.default_line()))
                .count(),
            0,
            "the baseline still holds a human row"
        );
        let notice = app.notice.clone().unwrap_or_default();
        assert!(
            notice.contains("the baseline keeps PEARL's dispatch rows"),
            "the notice did not say why the line was made: {notice}"
        );
        assert!(
            notice.contains(&format!("created line:{}", held.name))
                && notice.contains(&format!("branch ⎇ {}", held.branch)),
            "the notice does not name the line and branch: {notice}"
        );
        assert_eq!(
            app.flashing_line(),
            Some(line),
            "the new workline did not flash"
        );
        let needles = [
            String::from("view:all"),
            String::from("▾ ⑂ line:rust"),
            format!("line:{}", held.name),
            String::from("port the dispatcher"),
        ];
        for needle in needles {
            assert!(drawn.contains(&needle), "the screen lacks `{needle}`:\n{drawn}");
        }
    }
}
