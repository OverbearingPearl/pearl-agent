//! User-flow stories: the lazy vibe coder sees the default line, creates a
//! submodule line without knowing git, and always knows where new work goes.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{Line, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::{App, Input, InputKind, Mode, key, screen};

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
    given "a lazy user opens PEARL in a dirty superproject"
    when "they add and hold a task"
    then "the default line, its worktree and branch are visible without pressing any line key" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "hello");
        let drawn = screen(&app, 140, 32);
        for needle in ["⑂ line:rust", "⎇ main", "▣ /work/rust"] {
            assert!(drawn.contains(needle), "missing {needle} on the default-line surface:\n{drawn}");
        }
        assert!(
            drawn.lines().any(|line| line.contains("▾ ⑂ line:rust")),
            "the single default line has no group header:\n{drawn}"
        );
        assert!(
            drawn.contains("lines ›⑂ line:rust"),
            "the single default line has no overview strip:\n{drawn}"
        );
        assert!(app.line_banner().unwrap().contains("line:rust"));
        assert!(drawn.contains("ctx "), "context window missing from status bar:\n{drawn}");
        assert!(!drawn.contains("aggr"), "flow mode survived in the status bar:\n{drawn}");
        app.handle_key(key(KeyCode::Char('m')));
        assert!(app.flash.is_active("model"));
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.flash.is_active("effort"));
    }
}

gwt! {
    given "only the baseline exists and the user types a task on it"
    when "the user looks at the queue"
    then "the task sits on the baseline under the cursor and no line is forked" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "hello");
        let drawn = screen(&app, 140, 32);
        let row = app.queue.view_ids()[0];
        let line = app.queue.line_of(row).expect("the row has no line");
        assert_eq!(
            line,
            app.queue.default_line(),
            "a typed task left the baseline under the cursor"
        );
        assert_eq!(app.queue.lines().len(), 1, "the surface forked a line for a typed task");
        assert!(
            drawn.contains("▾ ⑂ line:rust"),
            "no group header for the baseline:\n{drawn}"
        );
        assert!(
            !drawn.contains("line:rust-2"),
            "a forked line appeared on screen:\n{drawn}"
        );
        let overview = drawn
            .lines()
            .find(|line| line.contains("lines ") && line.contains("line:") && !line.contains("view:"))
            .unwrap_or_else(|| panic!("no overview strip for the lines:\n{drawn}"));
        assert!(overview.contains("line:rust"), "overview lacks the baseline: {overview}");
    }
}

gwt! {
    given "a task touches a submodule before the user knew it needed its own line"
    when "the user adds it from the superproject baseline"
    then "the row lands on that baseline and no line is forked or invented" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "update pearl-agent submodule");
        let rows = app.queue.view();
        let row = rows
            .iter()
            .find(|n| n.title == "update pearl-agent submodule")
            .expect("the row was not placed");
        let line = app.queue.line_of(row.id).expect("the row has no line");
        assert_eq!(line, app.queue.default_line(), "the row left the baseline under the cursor");
        assert_eq!(
            app.queue.lines().len(),
            1,
            "the surface forked a line for the row"
        );
        assert!(
            !app.notice.clone().unwrap_or_default().contains("auto line:"),
            "the notice claimed a move the surface did not make: {:?}",
            app.notice
        );
    }
}

gwt! {
    given "a task already sits on the default line and the cursor is on it"
    when "the user presses L to fork a new line and types the task"
    then "the empty new line is on screen and the caret is already in a draft aimed at it" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "first task on main");
        app.handle_key(key(KeyCode::Char('L')));
        assert_eq!(app.line_view.as_str(), "all lines");
        // The first task sits on the baseline, so `L` on it opens the next
        // numbered workline, rust-2.
        let newest = app
            .queue
            .lines()
            .into_iter()
            .filter(|l| l.is_workline())
            .max_by_key(|l| l.name.clone())
            .expect("the baseline has no fork");
        assert_eq!(newest.name, "rust-2", "L did not fork the next sibling");
        let after_l = screen(&app, 150, 34);
        assert!(after_l.contains(&format!("line:{}", newest.name)), "the new line is nowhere on screen after L:\n{after_l}");
        assert!(app.notice.as_deref().unwrap_or_default().contains("⏎ adds it"), "empty target line has no hint: {:?}", app.notice);
        assert!(after_l.contains("view:all lines"), "the queue did not show every line:\n{after_l}");
        assert!(after_l.contains(&format!("❯ ▾ ⑂ line:{}", newest.name)), "the target line is not marked as where new work goes:\n{after_l}");
        let Mode::Input(draft) = &app.mode else {
            panic!("L did not open a draft on the line it just forked");
        };
        assert_eq!(draft.kind, pearl_ui::InputKind::Append, "the draft after L is not an add");
        typed(&mut app, "second task on the fork");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "second task on the fork").expect("second row");
        assert_eq!(app.queue.line(second.line.unwrap()).expect("line").name, newest.name);
        let after_a = screen(&app, 150, 34);
        assert!(after_a.contains("second task on the fork"), "the new row vanished:\n{after_a}");
    }
}

gwt! {
    given "two work lines exist and a docs row is focused"
    when "the user opens the line picker and moves that row onto main"
    then "the picker lists both lines with worktree/merge hints and the row changes line" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('L')));
        typed(&mut app, "first fork task");
        let row = app.queue.view_ids()[0];
        let docs = app.queue.line_of(row).unwrap();
        app.handle_key(key(KeyCode::Char('l')));
        assert!(app.picker.is_some(), "l did not open the line list");
        let listed = screen(&app, 150, 32);
        assert!(
            listed.contains("line:") && listed.contains("first question: first fork task") && listed.contains("row(s)") && listed.contains("merge: git merge pearl/rust-2"),
            "line list lacks context:\n{listed}"
        );
        app.handle_key(key(KeyCode::Up));
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(app.queue.line_of(row), Some(app.queue.default_line()));
        assert_ne!(app.queue.line_of(row), Some(docs));
        let notice = app.notice.clone().unwrap_or_default();
        assert!(notice.contains("moved focused row to line rust"), "{notice}");
        app.handle_key(key(KeyCode::Char('l')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.queue.focus_line(), Some(app.queue.default_line()));
        assert!(app.notice.as_deref().unwrap_or_default().contains("focused line:"));
    }
}

gwt! {
    given "a lazy user never presses L: the baseline holds the first task and is running"
    when "they add two more tasks on the baseline"
    then "each typed task joins the baseline under the cursor and no line is forked" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "first work");
        let rows = app.queue.view();
        let first = rows.iter().find(|n| n.title == "first work").expect("first row").id;
        let line = app.queue.line_of(first).expect("the first row has no line");
        assert_eq!(line, app.queue.default_line(), "a typed task left the baseline");
        app.queue.start(first).unwrap();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "second parallel work");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "second parallel work").expect("second row");
        assert_eq!(
            app.queue.line_of(second.id),
            Some(line),
            "a task on the baseline left the line the cursor was on"
        );
        app.queue.focus_line_on(app.queue.default_line()).unwrap();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "fix pearl-agent tests");
        let rows = app.queue.view();
        let sub = rows.iter().find(|n| n.title == "fix pearl-agent tests").expect("sub row");
        let sub_line = app.queue.line_of(sub.id).expect("the sub row has no line");
        assert_eq!(sub_line, app.queue.default_line(), "`a` on the baseline left it");
        assert_eq!(app.queue.lines().len(), 1, "the surface forked a line for a typed task");
        let all = screen(&app, 150, 40);
        for needle in ["view:all", "⑂ line:rust", "first work", "second parallel work", "fix pearl-agent tests"] {
            assert!(all.contains(needle), "all-lines view missing {needle}:\n{all}");
        }
    }
}

gwt! {
    given "a user forked one line by hand with L while main was running"
    when "they walk back onto the main row and add a task"
    then "the task joins the line the cursor is on, running or not" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "first work");
        let first = app.queue.view_ids()[0];
        app.queue.start(first).unwrap();
        app.handle_key(key(KeyCode::Char('L')));
        typed(&mut app, "work on the fork");
        let fork_row = app
            .queue
            .view()
            .into_iter()
            .find(|n| n.title == "work on the fork")
            .expect("fork row");
        let hand = app.queue.line_of(fork_row.id).expect("fork row has no line");
        let hand_line = app.queue.line(hand).unwrap();
        assert!(hand_line.is_workline(), "the hand fork is not a workline");
        assert_ne!(hand, app.queue.default_line(), "L left the row on the baseline");
        assert_ne!(
            hand,
            app.queue.line_of(first).expect("the first row has no line"),
            "L reused the line the cursor named instead of forking a sibling"
        );

        // A hand-chosen line keeps its tasks: adding on the fork joins it.
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "second on the fork");
        let again = app
            .queue
            .view()
            .into_iter()
            .find(|n| n.title == "second on the fork")
            .expect("second fork row");
        assert_eq!(
            app.queue.line_of(again.id),
            Some(hand),
            "the line chosen by hand did not answer its own task"
        );

        // Walking back onto the running line adds to it, running or not: the
        // cursor named it, and the human has `L` for a fork.
        for _ in 0..8 {
            if app.queue.focus() == Some(first) {
                break;
            }
            app.handle_key(key(KeyCode::Up));
        }
        assert_eq!(app.queue.focus(), Some(first), "the cursor never reached the first row");
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "parallel work on the fork");
        let parallel = app
            .queue
            .view()
            .into_iter()
            .find(|n| n.title == "parallel work on the fork")
            .expect("parallel row");
        let main_line = app.queue.line_of(first).expect("the first row has no line");
        assert_eq!(main_line, app.queue.default_line(), "the first task left the baseline");
        assert_eq!(
            app.queue.line_of(parallel.id),
            Some(main_line),
            "the running line under the cursor did not take its own task"
        );
    }
}

gwt! {
    given "a rust superproject discovers many work lines"
    when "the queue is drawn and the user opens l"
    then "the overview caps with +N more and the full line picker scrolls to the selected row" {
        let mut app = bound_app();
        for _ in 0..12 {
            app.handle_key(key(KeyCode::Char('L')));
            // L leaves the caret in the draft of the line it forked; Esc drops
            // the empty draft so the next L forks the next sibling.
            app.handle_key(key(KeyCode::Esc));
        }
        let queue_view = screen(&app, 100, 32);
        assert!(queue_view.contains("more") && queue_view.contains("l list"), "overflow hint missing:\n{queue_view}");
        app.handle_key(key(KeyCode::Char('l')));
        let picker_view = screen(&app, 100, 8);
        assert!(picker_view.contains("/13]"), "scroll range missing from line list:\n{picker_view}");
        assert!(picker_view.contains("line:rust-13"), "selected line is off-screen:\n{picker_view}");
    }
}

fn multi_repo_app() -> App {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc123");
    App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("tokenizer".into(), "/work/rust/vendored/tks".into()),
        ("parser".into(), "/work/rust/deps/parser".into()),
    ])
}

gwt! {
    given "a task on the superproject line names a file inside one submodule"
    when "the user adds it twice from the superproject line"
    then "both rows stay on the line the cursor named and the surface draws in no submodule" {
        let mut app = multi_repo_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "fix vendored/tks/src/lib.rs");
        let rows = app.queue.view();
        assert_eq!(rows.len(), 1, "the row was not placed: {rows:?}");
        let first_line = app.queue.line_of(rows[0].id).expect("the row has no line");
        assert_eq!(first_line, app.queue.default_line(), "`a` left the baseline");
        assert_eq!(
            app.queue.lines().len(),
            1,
            "the surface provisioned a submodule line of its own"
        );

        app.queue.focus_line_on(app.queue.default_line()).unwrap();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "support tokenizer streaming");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "support tokenizer streaming").expect("second row");
        let second_line = app.queue.line_of(second.id).expect("the second row has no line");
        assert_eq!(second_line, app.queue.default_line(), "the second row left the baseline");
    }
}

gwt! {
    given "a task names two submodules at once"
    when "the user adds it on the superproject line"
    then "the row is placed on that line and the runner fans it out to submodule baselines" {
        let mut app = multi_repo_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "sync tokenizer with parser");
        let rows = app.queue.view();
        assert_eq!(rows.len(), 1, "the row was not placed");
        assert_eq!(rows[0].title, "sync tokenizer with parser");
        let line = app.queue.line_of(rows[0].id).expect("the row has no line");
        assert_eq!(line, app.queue.default_line(), "the row left the baseline under the cursor");
        assert_eq!(app.queue.lines().len(), 1, "the UI must not fabricate lines");
        assert!(matches!(app.mode, Mode::Normal), "the row was not sent: {:?}", app.mode);
        let notice = app.notice.clone().unwrap_or_default();
        assert!(!notice.contains("split"), "the row was refused: {notice}");
    }
}

gwt! {
    given "two lines have running rows and the cursor is on the second line"
    when "the user switches to the running-lines view and back to all lines"
    then "the cursor stays on its line" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let other = queue.add_line(Line::new("tokenizer", "/work/rust/vendored/tks", "/work/rust/vendored/tks", "pearl/tokenizer", "abc", true));
        let (first, _) = queue.place(Request::task("default work").with_line(queue.default_line()), Position::Last).unwrap();
        let (second, _) = queue.place(Request::task("tokenizer work").with_line(other), Position::Last).unwrap();
        queue.start(first).unwrap();
        queue.start(second).unwrap();
        queue.focus_on(second).unwrap();
        let mut app = App::new(queue).with_line_repos(vec![
            ("rust".into(), "/work/rust".into()),
            ("tokenizer".into(), "/work/rust/vendored/tks".into()),
        ]);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.line_view.as_str(), "running lines");
        assert_eq!(app.queue.focus(), Some(second), "switching view jumped off the cursor's line");
        assert_eq!(app.queue.line_of(second), Some(other));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.line_view.as_str(), "all lines");
        assert_eq!(app.queue.focus(), Some(second), "switching back lost the cursor's line");
        assert_eq!(app.queue.line_of(second), Some(other));
    }
}

gwt! {
    given "the cursor's line is idle while another line is running"
    when "the user switches to the running-lines view"
    then "the cursor's pinned line stays visible rather than hiding its row" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let other = queue.add_line(Line::new("tokenizer", "/work/rust/vendored/tks", "/work/rust/vendored/tks", "pearl/tokenizer", "abc", true));
        let (first, _) = queue.place(Request::task("default work").with_line(queue.default_line()), Position::Last).unwrap();
        let (idle, _) = queue.place(Request::task("tokenizer idle").with_line(other), Position::Last).unwrap();
        queue.start(first).unwrap();
        queue.focus_on(idle).unwrap();
        let mut app = App::new(queue).with_line_repos(vec![
            ("rust".into(), "/work/rust".into()),
            ("tokenizer".into(), "/work/rust/vendored/tks".into()),
        ]);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.line_view.as_str(), "running lines");
        let focused = app.queue.focus().expect("no row focused");
        assert_eq!(focused, idle, "switching view jumped off the pinned cursor row");
        assert_eq!(app.queue.line_of(focused), Some(other));
        let drawn = screen(&app, 120, 24);
        assert!(drawn.contains("view:running lines"), "{drawn}");
        assert!(
            drawn.contains("tokenizer idle"),
            "the cursor's pinned line vanished from the running view:\n{drawn}"
        );
    }
}

gwt! {
    given "a line holds a row stopped on a question and the cursor is elsewhere"
    when "the user switches to the running-lines view"
    then "the line with the question stays, beside the waiting row" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let other = queue.add_line(Line::new("tokenizer", "/work/rust/vendored/tks", "/work/rust/vendored/tks", "pearl/tokenizer", "abc", true));
        let (quiet, _) = queue.place(Request::task("default work").with_line(queue.default_line()), Position::Last).unwrap();
        let (asking, _) = queue.place(Request::task("tokenizer work").with_line(other), Position::Last).unwrap();
        queue.start(asking).unwrap();
        queue.ask(asking, "which file?").unwrap();
        queue.focus_on(quiet).unwrap();
        let mut app = App::new(queue).with_line_repos(vec![
            ("rust".into(), "/work/rust".into()),
            ("tokenizer".into(), "/work/rust/vendored/tks".into()),
        ]);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.line_view.as_str(), "running lines");
        let drawn = screen(&app, 140, 30);
        assert!(
            drawn.contains("⑂ line:tokenizer"),
            "the line holding the question fell out of the running view:\n{drawn}"
        );
        assert!(
            drawn.contains("tokenizer work") && drawn.contains("which file?"),
            "the row waiting for an answer lost its question in the running view:\n{drawn}"
        );
    }
}

gwt! {
    given "a human on the queue's rule wondering how the list was narrowed"
    when "they look along the rule's hint, beside the keys that move the queue"
    then "the key that cycles the view is printed there, and stays after a cycle" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let mut app = App::new(queue);
        let drawn = screen(&app, 120, 24);
        assert!(
            drawn.contains("Tab view"),
            "the rule's hint does not name the key that cycles the view:\n{drawn}"
        );
        assert!(
            !drawn.contains("view:all lines (Tab)"),
            "the dim title still carries the key, where no one reads it:\n{drawn}"
        );
        app.handle_key(key(KeyCode::Tab));
        let cycled = screen(&app, 150, 24);
        assert!(
            cycled.contains("view:non-empty lines") && cycled.contains("Tab view"),
            "the hint dropped the key once the view changed:\n{cycled}"
        );
    }
}

gwt! {
    given "a launch whose earlier rounds rode the endpoint's cache and whose latest round was billed mostly fresh"
    when "the surface draws its status row"
    then "the cache reading shows the last minute's average and alerts on the average" {
        let gauge = pearl_gauge::Gauge::new();
        gauge.spent_with_cache(10_000, 9_500);
        gauge.spent_with_cache(20_000, 10_000);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let drawn = screen(&app, 160, 24);
        let head = drawn.lines().next().unwrap_or_default();
        assert!(
            head.contains("cache 73%"),
            "the status row did not show the average and the cold alert: {head:?}"
        );
    }
}

gwt! {
    given "a draft that opens with blank lines above its words"
    when "the user sends it"
    then "the queued task starts at the first word, not at a blank line" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        app.mode = Mode::Input(Input::new(InputKind::Append, "\n\nhello world"));
        app.handle_key(key(KeyCode::Enter));
        let rows = app.queue.view();
        let row = rows
            .iter()
            .find(|n| n.title.contains("hello world"))
            .unwrap_or_else(|| panic!("the words were not placed: {rows:#?}"));
        assert_eq!(
            row.title, "hello world",
            "the queued task kept the blank lines the draft opened with"
        );
        let drawn = screen(&app, 120, 24);
        assert!(
            drawn.contains("hello world"),
            "the row folded to a bare ellipsis instead of its first word:\n{drawn}"
        );
        assert!(
            !drawn.contains("↳ ◉ …") && !drawn.contains("↳ ● …"),
            "the row folded to a bare ellipsis instead of its words:\n{drawn}"
        );
    }
}

gwt! {
    given "a task whose stored title opens with a blank line"
    when "the surface draws its row"
    then "the folded subject is the first line that holds a word" {
        let queue = Queue::new();
        queue.append("\n\nstored title");
        let app = App::new(queue);
        let drawn = screen(&app, 120, 24);
        assert!(
            drawn.contains("stored title"),
            "a stored title with a leading blank line folded to an empty subject:\n{drawn}"
        );
        assert!(
            !drawn.contains("↳ …"),
            "the row still folds to a bare ellipsis:\n{drawn}"
        );
    }
}

gwt! {
    given "a settings surface at default effort with no list open"
    when "the user presses E"
    then "no list opens and the effort stays where it was" {
        let settings = pearl_settings::Settings::new("deepseek-chat");
        let mut app = App::new(Queue::new()).with_settings(settings);
        let before = app.settings.effort();
        app.handle_key(key(KeyCode::Char('E')));
        assert!(
            app.picker.is_none(),
            "E still opened a list for a setting that only steps"
        );
        assert_eq!(
            app.settings.effort(),
            before,
            "E moved the effort without opening a list"
        );
    }
}

gwt! {
    given "a settings surface with a model-selected window and no list open"
    when "the user presses W"
    then "no list opens and the window stays the model's fact" {
        let settings = pearl_settings::Settings::new("deepseek-chat");
        let mut app = App::new(Queue::new()).with_settings(settings);
        let before = app.settings.context_window();
        app.handle_key(key(KeyCode::Char('W')));
        assert!(app.picker.is_none(), "W opened a list for a removed setting");
        assert_eq!(
            app.settings.context_window(),
            before,
            "W moved a window the model owns"
        );
    }
}

gwt! {
    given "a settings surface at default effort and the model's window"
    when "the user steps the effort with e and tries to set the window by name"
    then "the effort moves and the window stays a fact about the model" {
        let settings = pearl_settings::Settings::new("deepseek-chat");
        let mut app = App::new(Queue::new()).with_settings(settings);
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.settings.effort().is_some(), "e did not step the effort");
        app.handle_key(key(KeyCode::Char(':')));
        typed(&mut app, "window 32000");
        assert_eq!(app.settings.context_window(), 128_000);
        assert!(app.picker.is_none(), "setting the window opened a list");
        assert!(
            app.notice.as_deref().unwrap_or_default().contains("model"),
            "the refusal did not explain that the model owns the window: {:?}",
            app.notice
        );
    }
}

/// A card with a chosen house, key, currency and prompt rate, so a story can
/// tell two snapshots apart without guessing what the formatter prints.
fn card_for(house: &str, key: &str, currency: &str, prompt: u64) -> pearl_price::Card {
    pearl_price::Card {
        house: house.into(),
        key: key.into(),
        currency: currency.into(),
        rate: pearl_price::Rate {
            prompt,
            completion: 600,
            cached: 6,
        },
        overrides: Vec::new(),
        source: String::from("test"),
        checked_at: None,
        vision: false,
    }
}

/// One billed round with a stable timestamp, at the card rates the stories
/// below compare against.
fn priced_bill(house: &str, model: &str) -> pearl_cost::Bill {
    pearl_cost::Bill::reading(
        pearl_cost::Cost::round(1_000_000, 0, 500),
        1_000_000,
        "read the manifest",
    )
    .at(1_700_000_000_000)
    .house(house)
    .model(model)
}

fn priced_card(currency: &str) -> pearl_price::Card {
    pearl_price::Card {
        house: String::from("deepseek"),
        key: String::from("deepseek-chat"),
        currency: currency.into(),
        rate: pearl_price::Rate {
            prompt: 150,     // 0.15 USD per 1M tokens, per token
            completion: 600, // 0.60 USD per 1M tokens
            cached: 6,
        },
        overrides: Vec::new(),
        source: String::from("test"),
        checked_at: None,
        vision: false,
    }
}

fn report_rows(app: &App, width: usize) -> Vec<String> {
    pearl_ui::report_lines(app, width)
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect()
}

/// A run whose one round billed a million prompt tokens at the card's rate.
fn billed_run(bill: pearl_cost::Bill) -> (Queue, pearl_core::NodeId) {
    let queue = Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    queue.charge(id, bill);
    queue.complete(id, "the answer").unwrap();
    (queue, id)
}

gwt! {
    given "a round priced by a rate card for the house and model that billed it"
    when "the user looks at the round's line in the report"
    then "the line shows the estimated money beside its tokens, marked with ≈" {
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "read the manifest",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 100);
        let line = rows
            .iter()
            .find(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        assert!(
            line.contains("≈$0.15"),
            "the priced round did not carry its estimate: {line:?}"
        );
        assert!(
            line.contains("read the manifest"),
            "the money cut the work's own words: {line:?}"
        );
    }
}

gwt! {
    given "a round whose vendor reported what it charged"
    when "the user looks at the round's line in the report"
    then "the line shows the invoiced amount with no ≈ and no card in the way" {
        let mut cost = pearl_cost::Cost::round(1_000_000, 0, 500);
        cost.actual_usd_nano = Some(900_000_000);
        let bill = pearl_cost::Bill::reading(cost, 1_000_000, "read the manifest")
            .at(1_700_000_000_000)
            .house("deepseek")
            .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        // No card at all: the reported amount needs none.
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));
        let rows = report_rows(&app, 100);
        let line = rows
            .iter()
            .find(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        assert!(
            line.contains("$0.90") && !line.contains("≈"),
            "an invoiced round was drawn as an estimate: {line:?}"
        );
    }
}

gwt! {
    given "a round no rate card can price"
    when "the user looks at the round's line in the report"
    then "the line stays tokens and says no amount at all" {
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "read the manifest",
        )
        .at(1_700_000_000_000)
        .house("someone-else")
        .model("other-model");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 100);
        let line = rows
            .iter()
            .find(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        assert!(
            !line.contains('$') && !line.contains('≈') && !line.contains('¥'),
            "an unpriced round invented a price: {line:?}"
        );
        assert!(line.contains("↑1.0m"), "the line lost its tokens: {line:?}");
    }
}

gwt! {
    given "a task whose rounds were priced by a rate card for the house and model that billed them"
    when "the user looks at the task's row in the list"
    then "the row's reading carries the task's estimated money beside its tokens" {
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "read the manifest",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let list = pearl_ui::snapshot(&app, 120, 30).list;
        let row = list
            .lines()
            .find(|row| row.contains("summarize the project"))
            .unwrap_or_else(|| panic!("no task row:\n{list:#?}"));
        assert!(
            row.contains("≈$0.15"),
            "the priced task did not carry its estimate: {row:?}"
        );
        assert!(
            row.contains("↑1.0m"),
            "the estimate did not stay in the same reading as the tokens: {row:?}"
        );
    }
}

gwt! {
    given "a task no rate card can price"
    when "the user looks at the task's row in the list"
    then "the row stays tokens and says no amount at all" {
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "read the manifest",
        )
        .at(1_700_000_000_000)
        .house("someone-else")
        .model("other-model");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let list = pearl_ui::snapshot(&app, 120, 30).list;
        let row = list
            .lines()
            .find(|row| row.contains("summarize the project"))
            .unwrap_or_else(|| panic!("no task row:\n{list:#?}"));
        assert!(
            !row.contains('$') && !row.contains('≈') && !row.contains('¥'),
            "an unpriced task invented a price: {row:?}"
        );
        assert!(row.contains("↑1.0m"), "the row lost its tokens: {row:?}");
    }
}

gwt! {
    given "a priced round and a pane too narrow for the work's words and its money together"
    when "the user looks at the round's lines in the report"
    then "the note is cut to the room beside the money with an ellipsis and the money stays on the row" {
        let said = "read the manifest and check every crate's licence";
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            said,
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let narrow = report_rows(&app, 44);
        let at = narrow
            .iter()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{narrow:#?}"));
        // A round ends where the next blank row puts it: every row of the round
        // is the round's, and the money is still there at the end of the last.
        let round: Vec<&String> = narrow[at..]
            .iter()
            .take_while(|row| !row.is_empty())
            .collect();
        let joined = round
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.starts_with("round 1  read"),
            "a narrow pane lost the start of the note: {round:#?}"
        );
        assert!(
            joined.contains('…'),
            "the note was dropped whole instead of cut with an ellipsis: {round:#?}"
        );
        assert!(
            round
                .last()
                .is_some_and(|row| row.contains("≈$0.15")),
            "a narrow pane dropped the money: {round:#?}"
        );
        assert!(
            !joined.contains(said),
            "the narrow pane kept the whole note, so it must be covering the money: {round:#?}"
        );
        for row in &round {
            assert!(
                pearl_tui::fit::width_of(row) <= 44,
                "a round row overflowed its pane: {row:?}"
            );
        }
    }
}

gwt! {
    given "a priced round whose tool failed"
    when "the user looks at the round's lines in the report"
    then "the failure mark leads the note and the estimate is still shown" {
        let mut bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "bash cargo test --all-targets",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        bill.outcome = Some(pearl_cost::RoundOutcome::Exit(101));
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 100);
        let line = rows
            .iter()
            .find(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        let mark = line.find("✗ 101");
        let work = line.find("bash cargo test");
        assert!(
            mark.is_some() && work.is_some() && mark < work,
            "the failure mark did not lead the round's work: {line:?}"
        );
        assert!(
            line.contains("≈$0.15"),
            "a failed round dropped the estimate that says what it cost: {line:?}"
        );
    }
}

gwt! {
    given "a round whose refusal runs longer than one row"
    when "the user looks at the round's lines in the report"
    then "the failure mark keeps its alert weight across every row it wraps onto" {
        use ratatui::style::Modifier;

        let mut bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "edit /Users/madachuan/Projects/rust/ci-rust/tools/src/config.rs",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        bill.outcome = Some(pearl_cost::RoundOutcome::Refused(String::from(
            "path escapes the root: /Users/madachuan/Projects/rust/ci-rust/tools/src/config.rs (workspace root is /Users/madachuan/Projects/.pearl-line-rust-rust-4) sandbox: a write was refused (outside the workspace); writes land under /Users/madachuan/Projects/.pearl-line-rust-rust-4 and the scratch roots",
        )));
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let lines = pearl_ui::report_lines(&app, 80);
        let round: Vec<_> = lines
            .iter()
            .skip_while(|line| {
                !line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .starts_with("round 1")
            })
            .take_while(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .contains('✗')
                    || line
                        .spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>()
                        .starts_with("         ")
            })
            .collect();
        assert!(
            round.len() >= 3,
            "the refusal did not wrap past its first row: {round:#?}"
        );
        let alert_spans: Vec<_> = round
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter(|span| {
                span.style.add_modifier.contains(Modifier::BOLD)
                    && !span.content.starts_with("round ")
            })
            .collect();
        assert!(
            alert_spans.len() >= 2,
            "the wrapped refusal lost its alert weight after the first row: {round:#?}"
        );
        let joined: String = alert_spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            joined.starts_with("✗ path escapes the root:"),
            "the alert weight did not cover the leading mark: {joined:?}"
        );
    }
}

gwt! {
    given "a round whose note is a long command"
    when "the user looks at the round's lines in the report"
    then "the note is cut to the room beside the readings with an ellipsis, never covering them" {
        let said = "bash cargo test --all-targets -- --nocapture | tee /tmp/log";
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            said,
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 40);
        let at = rows
            .iter()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        let round: Vec<&String> = rows[at..]
            .iter()
            .take_while(|row| !row.is_empty())
            .collect();
        let joined = round
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.starts_with("round 1  bash"),
            "the start of the command was lost: {round:#?}"
        );
        assert!(
            joined.contains('…'),
            "the long note was not cut with an ellipsis: {round:#?}"
        );
        assert!(
            joined.contains("↑1.0m+0 ↓0 0.5s ≈$0.15"),
            "the cut note covered or dropped the readings on the right: {round:#?}"
        );
        for row in &round {
            assert!(
                pearl_tui::fit::width_of(row) <= 40,
                "a round row overflowed its pane: {row:?}"
            );
        }
    }
}

gwt! {
    given "a working round in a pane too narrow to show a word beside its bill"
    when "the user looks at the round's lines in the report"
    then "the note keeps a row of its own and the readings close the row under it, flush right" {
        let bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "read the manifest",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 30);
        let at = rows
            .iter()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        let round: Vec<&String> = rows[at..]
            .iter()
            .take_while(|row| !row.is_empty())
            .collect();
        assert!(
            round.len() == 2,
            "a pane this narrow should fold the readings onto their own row: {round:#?}"
        );
        assert!(
            round[0].starts_with("round 1  read"),
            "the note was not given a row of its own: {round:#?}"
        );
        assert!(
            round[1].starts_with(' ') && round[1].ends_with("↑1.0m+0 ↓0 0.5s ≈$0.15"),
            "the readings did not close the round flush right: {round:#?}"
        );
        for row in &round {
            assert!(
                pearl_tui::fit::width_of(row) <= 30,
                "a round row overflowed its pane: {row:?}"
            );
        }
    }
}

gwt! {
    given "a failed round whose refusal is longer than the pane"
    when "the user looks at the round's lines in the report"
    then "the whole refusal is drawn across the rows it takes while the readings still stay on the right" {
        let refusal = "path escapes the root: /Users/ada/Projects/rust/pearl/tools/src/config.rs (workspace root is /Users/ada/Projects/.pearl-line-rust-rust-4) sandbox: a write was refused (outside the workspace)";
        let mut bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "edit /Users/ada/Projects/rust/pearl/tools/src/config.rs",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        bill.outcome = Some(pearl_cost::RoundOutcome::Refused(String::from(refusal)));
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let rows = report_rows(&app, 60);
        let at = rows
            .iter()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{rows:#?}"));
        let round: Vec<&String> = rows[at..]
            .iter()
            .take_while(|row| !row.is_empty())
            .collect();
        let joined = round
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains(refusal),
            "the failed round cut its own refusal: {round:#?}"
        );
        assert!(
            round.len() > 1,
            "the refusal did not wrap past one row: {round:#?}"
        );
        assert!(
            round
                .last()
                .is_some_and(|row| row.contains("↑1.0m+0 ↓0 0.5s ≈$0.15")),
            "the failed round lost its readings: {round:#?}"
        );
        for row in &round {
            assert!(
                pearl_tui::fit::width_of(row) <= 60,
                "a round row overflowed its pane: {row:?}"
            );
        }
    }
}

gwt! {
    given "a round whose model wrote a progress sentence beside its tool call"
    when "the user looks at the round's lines in the report"
    then "the sentence is drawn in normal ink, framed by a rule that closes at the pane's edge" {
        use ratatui::style::Modifier;

        let mut bill = pearl_cost::Bill::reading(
            pearl_cost::Cost::round(1_000_000, 0, 500),
            1_000_000,
            "bash cargo test",
        )
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
        bill.turns.push(pearl_cost::Turn {
            said: String::from("checking the endpoint routing"),
            call: String::from("bash cargo test"),
            result: String::new(),
        });
        let (queue, _id) = billed_run(bill);
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let lines = pearl_ui::report_lines(&app, 60);
        let said_line = lines
            .iter()
            .find(|line| {
                line.spans
                    .iter()
                    .any(|span| span.content.contains("checking the endpoint routing"))
            })
            .unwrap_or_else(|| panic!("no progress sentence in the report"));
        let text: String = said_line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            text.trim_start().starts_with("\u{251c}\u{2500} "),
            "the progress sentence did not open a rule: {text:?}"
        );
        assert!(
            text.ends_with('\u{2500}'),
            "the rule did not close at the pane's edge: {text:?}"
        );
        assert!(
            pearl_tui::fit::width_of(&text) <= 60,
            "the rule ran past the pane: {text:?}"
        );
        let body = said_line
            .spans
            .iter()
            .find(|span| span.content.contains("checking the endpoint routing"))
            .expect("the sentence is a span of its own");
        assert!(
            !body.style.add_modifier.contains(Modifier::DIM),
            "the progress sentence was drawn dim: {:?}",
            body.style
        );
    }
}

gwt! {
    given "a launch whose balance reading is minutes away from its next refresh and whose rounds are still landing"
    when "a round is billed"
    then "the surface asks the house for a fresh balance half a second after the burst of rounds goes quiet"
    {
        let gauge = pearl_gauge::Gauge::new();
        let signal = pearl_balance::Signal::default();
        let app = App::new(Queue::new())
            .with_gauge(gauge.clone())
            .with_balance_signal(signal.clone());
        app.balance_on_spend(1_000);
        assert!(
            !signal.take(),
            "a launch that has spent nothing here asked the house anyway"
        );
        gauge.charge_at(
            pearl_cost::Cost {
                up: 10_000,
                down: 1_000,
                rounds: 1,
                ms: 100,
                ..Default::default()
            },
            1_100,
        );
        app.balance_on_spend(1_200);
        assert!(
            !signal.take(),
            "one round asked mid-burst where the rounds of one task should share one question"
        );
        app.balance_on_spend(1_800);
        assert!(
            signal.take(),
            "the spend did not ask for a fresh balance, so the number still waits out the five-minute refresh"
        );
    }
}

gwt! {
    given "a launch that read yesterday's bills back from the log and has spent nothing since"
    when "the surface ticks a full refresh interval without a new round"
    then "no balance is asked for early, so an idle window sends nothing"
    {
        let gauge = pearl_gauge::Gauge::new();
        let signal = pearl_balance::Signal::default();
        let app = App::new(Queue::new())
            .with_gauge(gauge.clone())
            .with_balance_signal(signal.clone());
        gauge.seed_bills(
            &[pearl_cost::Bill {
                cost: pearl_cost::Cost {
                    up: 10_000,
                    down: 1_000,
                    rounds: 1,
                    ms: 100,
                    ..Default::default()
                },
                at: Some(1_000),
                ..Default::default()
            }],
            1_000,
        );
        app.balance_on_spend(2_000);
        app.balance_on_spend(302_000);
        assert!(
            !signal.take(),
            "the bills read back from the log were mistaken for a spend this launch made"
        );
    }
}

gwt! {
    given "a report already laid out under a rate card"
    when "the card snapshot is refreshed with a new rate and currency"
    then "the next report draws the round with the refreshed money" {
        let (queue, _id) = billed_run(priced_bill("deepseek", "deepseek-chat"));
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let first = report_rows(&app, 100).join("\n");
        assert!(first.contains("≈$0.15"), "the first card was not drawn: {first}");

        // The same app carries its laid-out report across the refresh, so the
        // second drawing only changes if the card generation moved the digest.
        let app = app.with_cards(vec![card_for(
            "deepseek",
            "deepseek-chat",
            "EUR",
            300,
        )]);
        let second = report_rows(&app, 100).join("\n");
        assert!(
            second.contains("≈€0.30"),
            "the refreshed card did not move the report: {second}"
        );
        assert!(
            !second.contains("≈$0.15"),
            "the report kept the old card's money: {second}"
        );
    }
}

gwt! {
    given "a task row already drawn under a rate card"
    when "the card snapshot is refreshed with a new rate and currency"
    then "the next screen draws the row with the refreshed money" {
        let (queue, _id) = billed_run(priced_bill("deepseek", "deepseek-chat"));
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")]);
        let first = screen(&app, 140, 32);
        assert!(first.contains("≈$0.15"), "the first row had no money:\n{first}");

        let app = app.with_cards(vec![card_for(
            "deepseek",
            "deepseek-chat",
            "EUR",
            300,
        )]);
        let second = screen(&app, 140, 32);
        assert!(
            second.contains("≈€0.30"),
            "a cached row kept the old card's money:\n{second}"
        );
        assert!(
            !second.contains("≈$0.15"),
            "the old money stayed on the row:\n{second}"
        );
    }
}

gwt! {
    given "two cards can price the same model, a suffix match first and an exact match second"
    when "the user looks at the round's line"
    then "the first card in snapshot order prices it, as the ordered scan always did" {
        let first = card_for("deepseek", "deepseek/deepseek-chat", "EUR", 150);
        let second = card_for("deepseek", "deepseek-chat", "USD", 150);
        let (queue, _id) = billed_run(priced_bill("deepseek", "deepseek-chat"));
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![first, second]);
        assert_eq!(
            app.round_money(&priced_bill("deepseek", "deepseek-chat")),
            Some(String::from("≈€0.15")),
            "the index did not preserve the snapshot's first-match order"
        );

        let reversed_first = card_for("deepseek", "deepseek-chat", "USD", 150);
        let reversed_second = card_for("deepseek", "deepseek/deepseek-chat", "EUR", 150);
        let (queue, _id) = billed_run(priced_bill("deepseek", "deepseek-chat"));
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![reversed_first, reversed_second]);
        assert_eq!(
            app.round_money(&priced_bill("deepseek", "deepseek-chat")),
            Some(String::from("≈$0.15")),
            "reversing the snapshot did not reverse which card wins"
        );
    }
}

gwt! {
    given "a pinned rate card and a snapshot holding another card"
    when "the user looks at a round billed by an unrelated house"
    then "the pinned card prices it, as a caller that already knows its rate expects" {
        let pinned = card_for("someone-else", "other-model", "GBP", 100);
        let (queue, _id) = billed_run(priced_bill("deepseek", "deepseek-chat"));
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_cards(vec![priced_card("USD")])
            .with_rate(pinned);
        assert_eq!(
            app.round_money(&priced_bill("deepseek", "deepseek-chat")),
            Some(String::from("≈£0.10")),
            "the pinned card was bypassed by the snapshot"
        );
    }
}

gwt! {
    given "a ledger with bills at the window boundaries and one from a future clock"
    when "the status row reads the three spend windows at one instant"
    then "each bill counts in exactly the half-open windows that hold it" {
        let gauge = pearl_gauge::Gauge::new();
        let now = 1_700_000_000_000i64;
        let cost = pearl_cost::Cost::round(1_000_000, 0, 0);

        // In all three windows.
        gauge.charge_for_model(cost, now - 120_000, "deepseek", "deepseek-chat");
        // Exactly on the five-minute edge: outside 5m, inside 1h and 1d.
        gauge.charge_for_model(cost, now - 300_000, "deepseek", "deepseek-chat");
        // Exactly on the day edge: outside every window.
        gauge.charge_for_model(cost, now - 86_400_000, "deepseek", "deepseek-chat");
        // From the future: not spent yet.
        gauge.charge_for_model(cost, now + 1, "deepseek", "deepseek-chat");
        // Another house: not this row's spend.
        gauge.charge_for_model(cost, now - 60_000, "someone-else", "deepseek-chat");

        let app = App::new(Queue::new())
            .with_launch("https://api.deepseek.com")
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_gauge(gauge)
            .with_cards(vec![priced_card("USD")]);
        assert_eq!(
            app.spend_items_at(now),
            vec![
                String::from("5m≈$0.15"),
                String::from("1h/1d≈$0.30"),
            ],
            "a bill landed in the wrong window or was counted twice"
        );
    }
}

gwt! {
    given "a window holding a bill no card can price and another bill that can"
    when "the status row reads its spend"
    then "the partial window is left off instead of reading as the whole cost" {
        let gauge = pearl_gauge::Gauge::new();
        let now = 1_700_000_000_000i64;
        let cost = pearl_cost::Cost::round(1_000_000, 0, 0);
        gauge.charge_for_model(cost, now - 1_000, "deepseek", "deepseek-chat");
        gauge.charge_for_model(cost, now - 2_000, "deepseek", "unpriced-model");
        let app = App::new(Queue::new())
            .with_launch("https://api.deepseek.com")
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_gauge(gauge)
            .with_cards(vec![priced_card("USD")]);
        assert!(
            app.spend_items_at(now).is_empty(),
            "a partial spend window was drawn as if it were the whole cost"
        );
    }
}

gwt! {
    given "a launch whose status row already read its spend under one card"
    when "the card snapshot or the ledger is replaced"
    then "the next reading reprices instead of reusing the stale line" {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let gauge = pearl_gauge::Gauge::new();
        gauge.charge_for_model(
            pearl_cost::Cost::round(1_000_000, 0, 0),
            now - 60_000,
            "deepseek",
            "deepseek-chat",
        );
        let app = App::new(Queue::new())
            .with_launch("https://api.deepseek.com")
            .with_settings(pearl_settings::Settings::new("deepseek-chat"))
            .with_gauge(gauge.clone())
            .with_cards(vec![priced_card("USD")]);
        assert_eq!(app.meter_items(), vec![String::from("5m/1h/1d≈$0.15")]);

        let app = app.with_cards(vec![card_for(
            "deepseek",
            "deepseek-chat",
            "EUR",
            300,
        )]);
        assert_eq!(
            app.meter_items(),
            vec![String::from("5m/1h/1d≈€0.30")],
            "a refreshed card did not move the cached status line"
        );

        let app = app.with_gauge(pearl_gauge::Gauge::new());
        assert!(
            app.meter_items().is_empty(),
            "a replacement ledger kept the previous ledger's spend line"
        );
    }
}

gwt! {
    given "a launch that read yesterday's bills off the log and has not run a round"
    when "the user looks at the header's total"
    then "the total is silent until this launch bills a round of its own" {
        let gauge = pearl_gauge::Gauge::new();
        let now = 2_000_000_000_000i64;
        gauge.seed_bills(
            &[pearl_cost::Bill {
                at: Some(now - 60_000),
                house: Some(String::from("deepseek")),
                model: Some(String::from("deepseek-chat")),
                cost: pearl_cost::Cost::round(10_000, 1_000, 500),
                ..pearl_cost::Bill::default()
            }],
            now,
        );
        let app = App::new(Queue::new()).with_gauge(gauge.clone());
        assert_eq!(
            app.money(),
            None,
            "a seeded bill was shown as this launch's spend"
        );

        gauge.charge_for_model(
            pearl_cost::Cost::round(2_000, 200, 300),
            now,
            "deepseek",
            "deepseek-chat",
        );
        let money = app.money().expect("this launch's bill was not shown");
        assert!(
            money.starts_with("↑2") && money.contains("↓200"),
            "the total carried the seeded bills instead of this launch's: {money:?}"
        );
    }
}

gwt! {
    given "a row that thought across two rounds and then answered, with the thinking closed"
    when "the report is laid out as a reader leaves it by default"
    then "the last round's own title is drawn on one dim row above the answer, without opening the thinking" {
        let queue = Queue::new();
        let (id, _) = queue.append("bound the chain by its budget");
        queue.start(id).unwrap();
        queue.thought(id, "Settled the baseline first").unwrap();
        queue.thought(id, "Just fmt. Run the linter again").unwrap();
        queue.complete(id, "the chain is bounded now").unwrap();
        let app = App::new(queue);
        assert!(!app.show_thinking, "the thinking starts closed");
        let rows: Vec<String> = pearl_ui::report_lines(&app, 80)
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect();
        let at = rows
            .iter()
            .position(|row| row.contains("Just fmt. Run the linter again"))
            .unwrap_or_else(|| panic!("the title row was not drawn:\n{rows:#?}"));
        assert!(
            rows[at].starts_with("◇ "),
            "the title is not marked on its row:\n{rows:#?}"
        );
        assert!(
            !rows.iter().any(|row| row.contains("Settled the baseline first")),
            "the earlier round's title was drawn instead of the last one:\n{rows:#?}"
        );
        let answer = rows
            .iter()
            .position(|row| row.contains("the chain is bounded now"))
            .expect("the answer was not drawn");
        assert!(at < answer, "the title sits below the answer it names:\n{rows:#?}");
    }
}

#[cfg(unix)]
gwt! {
    /// The draft widened past one row: a key hands the whole draft to the
    /// human's own editor, and whatever that program wrote comes back as one
    /// undo step, so `u`-shaped regret costs a single key, not a retyped
    /// paragraph.
    effects(env);
    given "a draft typed into a task, and an editor that rewrites the file it is given"
    when "the user presses C-g to hand the draft out and the editor comes back"
    then "the draft is the editor's words, and one undo puts the typed draft back" {
        use std::os::unix::fs::PermissionsExt;
        let script = story.file("editor.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf '%s' 'from the editor' > \"$1\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        story.env("VISUAL", &script);

        let mut app = App::new(Queue::new());
        app.handle_key(key(KeyCode::Char('a')));
        for c in "hello".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }

        app.handle_key(crossterm::event::KeyEvent::new(
            KeyCode::Char('g'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        assert!(app.pending_edit, "C-g did not ask the host for the editor");

        let handed = match &app.mode {
            Mode::Input(input) => input.draft.text().to_owned(),
            Mode::Normal => panic!("the draft was lost on the way to the editor"),
        };
        let outcome = pearl_ui::external::edit(&handed, false);
        app.settle_edit(outcome);

        let Mode::Input(input) = &app.mode else {
            panic!("the draft did not come back");
        };
        assert_eq!(
            input.draft.text(),
            "from the editor",
            "the draft did not take the editor's words"
        );
        assert!(
            app.notice
                .as_deref()
                .is_some_and(|n| n.contains("15 characters")),
            "the notice did not count the editor's words: {:?}",
            app.notice
        );

        app.handle_key(crossterm::event::KeyEvent::new(
            KeyCode::Char('z'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        let Mode::Input(input) = &app.mode else {
            panic!("the draft vanished on undo");
        };
        assert_eq!(
            input.draft.text(),
            "hello",
            "one undo did not put the typed draft back"
        );
    }
}

#[cfg(unix)]
gwt! {
    /// `emacs` opens a window of its own, `emacsclient` asks a frame to show
    /// the file, and `code` returns before the human has typed a word: none of
    /// them can see the draft's row or hand the terminal back to PEARL.
    /// Refusing each where it is named keeps the draft where the human typed
    /// it and points at a pair of editors that do hold the terminal.
    effects(env);
    given "a draft typed into a task, and an editor that takes no terminal named in $EDITOR"
    when "the user presses C-g to hand the draft out"
    then "the notice names the editor, says why, and asks for code --wait or emacsclient -t" {
        for (editor, why) in [
            ("emacs", "emacs opens its own window"),
            ("emacs --batch", "emacs runs no editor in batch mode"),
            ("emacsclient", "emacsclient opens no terminal"),
            ("emacsclient --batch", "emacsclient runs no editor in batch mode"),
            ("/usr/local/bin/code", "code returns before the file is edited"),
            ("code-insiders", "code returns before the file is edited"),
        ] {
            story.env("VISUAL", editor);
            story.env("EDITOR", editor);

            let mut app = App::new(Queue::new());
            app.handle_key(key(KeyCode::Char('a')));
            for c in "hello".chars() {
                app.handle_key(key(KeyCode::Char(c)));
            }

            app.handle_key(crossterm::event::KeyEvent::new(
                KeyCode::Char('g'),
                crossterm::event::KeyModifiers::CONTROL,
            ));
            assert!(app.pending_edit, "C-g did not ask the host for the editor");

            let handed = match &app.mode {
                Mode::Input(input) => input.draft.text().to_owned(),
                Mode::Normal => panic!("the draft was lost on the way to the editor"),
            };
            let outcome = pearl_ui::external::edit(&handed, false);
            assert!(
                outcome.is_err(),
                "{editor:?} was started although it takes no terminal"
            );
            app.settle_edit(outcome);

            let Mode::Input(input) = &app.mode else {
                panic!("the draft did not come back");
            };
            assert_eq!(
                input.draft.text(),
                "hello",
                "the draft changed although no editor ran ({editor:?})"
            );
            let notice = app.notice.as_deref().unwrap_or_default();
            assert!(
                notice.contains(why),
                "the notice did not say why {editor:?} was refused: {notice:?}"
            );
            assert!(
                notice.contains("code --wait") && notice.contains("emacsclient -t"),
                "the notice did not name an editor that holds the terminal: {notice:?}"
            );
        }
    }
}

#[cfg(unix)]
gwt! {
    /// The flags that keep an editor in the terminal pass the guard: the
    /// notice must not refuse `emacsclient -t`, `emacs -nw` or `code --wait`,
    /// which are the very lines the refusal asks the human to write. `PATH`
    /// holds no program, so the run fails at spawn rather than opening an
    /// editor, and the notice blames that instead of the guard.
    effects(env);
    given "a draft typed into a task, and emacsclient -t, emacs -nw or code --wait named in $EDITOR"
    when "the user presses C-g to hand the draft out"
    then "the notice does not refuse the editor and blames the missing program instead" {
        let empty = story.file("empty-path");
        std::fs::create_dir_all(&empty).unwrap();
        story.env("PATH", &empty);
        for editor in [
            "emacsclient -t",
            "emacsclient -nw",
            "emacs -nw",
            "emacs --no-window-system",
            "code --wait",
            "code-insiders -w",
            "vim",
        ] {
            story.env("VISUAL", editor);
            story.env("EDITOR", editor);

            let mut app = App::new(Queue::new());
            app.handle_key(key(KeyCode::Char('a')));
            for c in "hello".chars() {
                app.handle_key(key(KeyCode::Char(c)));
            }

            app.handle_key(crossterm::event::KeyEvent::new(
                KeyCode::Char('g'),
                crossterm::event::KeyModifiers::CONTROL,
            ));
            let handed = match &app.mode {
                Mode::Input(input) => input.draft.text().to_owned(),
                Mode::Normal => panic!("the draft was lost on the way to the editor"),
            };
            let outcome = pearl_ui::external::edit(&handed, false);
            app.settle_edit(outcome);

            let notice = app.notice.as_deref().unwrap_or_default();
            assert!(
                !notice.contains("$EDITOR to `code --wait` or `emacsclient -t`"),
                "{editor:?} was refused although it holds the terminal: {notice:?}"
            );
            assert!(
                notice.contains("would not start"),
                "the missing program was not what stopped {editor:?}: {notice:?}"
            );
        }
    }
}

gwt! {
    given "a billed round whose readings the report has not unfolded"
    when "the user asks to see every round's detail"
    then "each round's detail is laid under its line and folding it back removes those rows" {
        let mut cost = pearl_cost::Cost::round(1_000_000, 2_000, 500);
        cost.cached = 400_000;
        cost.reasoning = 700;
        cost.ttft_ms = Some(300);
        cost.gen_ms = Some(1_000);
        let mut bill = pearl_cost::Bill::reading(cost, 600_000, "read the manifest")
            .at(1_700_000_000_000)
            .house("deepseek")
            .model("deepseek-chat");
        bill.estimate = Some(pearl_cost::Estimate {
            up: 900_000,
            cached: 300_000,
            down: 500,
            ms: 1_200,
        });
        let (queue, id) = billed_run(bill);
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));
        let folded = report_rows(&app, 100);
        assert!(
            !folded.iter().any(|row| row.contains("thinking 700")),
            "the detail was open before it was asked for: {folded:#?}"
        );
        app.show_rounds = true;
        let open = report_rows(&app, 100);
        let line = open
            .iter()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{open:#?}"));
        let indent = " ".repeat("round 1  ".len());
        let detail = open[line + 1..]
            .iter()
            .take_while(|row| row.starts_with(&indent))
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !detail.is_empty(),
            "no detail was laid under the round line:\n{open:#?}"
        );
        for reading in [
            "fresh 600",
            "cached 400",
            "thinking 700",
            "first 0.3s",
            "decode 2000/s",
            "deepseek · deepseek-chat",
            "expected ↑900.0k cached 300.0k ↓500 1.2s",
        ] {
            assert!(
                detail.contains(reading),
                "the round's detail was missing {reading}: {detail:?}"
            );
        }
        app.show_rounds = false;
        let back = report_rows(&app, 100);
        assert!(
            !back.iter().any(|row| row.contains("thinking 700")),
            "folding the detail back left it on the page: {back:#?}"
        );
    }
}

gwt! {
    given "a tall queue whose cursor sits on a row in a short panel"
    when "PEARL places a new row right below the cursor"
    then "the new row is visible on the screen the first frame it exists" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc123");
        let mut ids = Vec::new();
        for at in 0..8 {
            let (id, _) = queue
                .place(
                    Request::task(format!("queued work {at}")).with_line(queue.default_line()),
                    Position::Last,
                )
                .unwrap();
            ids.push(id);
        }
        // The fifth row, so rows wait both above and below the cursor.
        let cursor = ids[4];
        queue.focus_on(cursor).unwrap();
        let mut app = App::new(queue);
        // Twelve rows tall leaves the panel a handful of list rows.
        let before = screen(&app, 100, 12);
        assert!(
            before.lines().any(|row| row.contains("❯") && row.contains("queued work 4")),
            "the cursor row is not drawn before the placement:\n{before}"
        );
        let (placed, _) = app
            .queue
            .place(
                Request::task("new row from pearl").with_line(app.queue.default_line()),
                Position::AfterRow(cursor),
            )
            .unwrap();
        let _ = placed;
        app.follow();
        let after = screen(&app, 100, 12);
        assert!(
            after.contains("new row from pearl"),
            "the row PEARL placed under the cursor landed off the glass:\n{after}"
        );
        assert!(
            after.lines().any(|row| row.contains("❯") && row.contains("queued work 4")),
            "the placement moved the cursor off its row:\n{after}"
        );
    }
}

gwt! {
    given "a launch whose endpoint has just answered slowly"
    when "the surface draws its status row"
    then "the row names the worst first-token wait and the minute's decode rate and marks the slow one" {
        let gauge = pearl_gauge::Gauge::new();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        gauge.charge_for_model(
            pearl_cost::Cost {
                up: 12_000,
                cached: 11_000,
                down: 500,
                ms: 8_200,
                ttft_ms: Some(5_200),
                gen_ms: Some(3_000),
                rounds: 1,
                ..pearl_cost::Cost::default()
            },
            at,
            "deepseek",
            "deepseek-flash",
        );
        let app = App::new(Queue::new()).with_gauge(gauge);
        let items = app.settings_items();
        assert!(
            items.iter().any(|item| item == "ttft 5.2s"),
            "the slow first token is missing from the status row: {items:?}"
        );
        assert!(
            items.iter().any(|item| item == "dec 166/s"),
            "the slow decode rate is missing from the status row: {items:?}"
        );
        assert!(app.item_is_loud("ttft 5.2s"));
        assert!(app.item_is_loud("dec 166/s"));
        let drawn = screen(&app, 160, 24);
        let head = drawn.lines().next().unwrap_or_default();
        assert!(
            head.contains("ttft 5.2s"),
            "the status row did not name the slow first token: {head:?}"
        );
        assert!(
            head.contains("dec 166/s"),
            "the status row did not name the slow decode rate: {head:?}"
        );
    }
}

gwt! {
    given "a launch whose minute held one two-millisecond answer beside a longer one"
    when "the surface draws its status row"
    then "the decode rate stays a plausible throughput instead of a huge number, and the slow round still reddens it" {
        let gauge = pearl_gauge::Gauge::new();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let reply = |decode_ms: u64, down: u32| pearl_cost::Cost {
            up: 12_000,
            cached: 11_000,
            down,
            ms: decode_ms + 800,
            ttft_ms: Some(800),
            gen_ms: Some(decode_ms),
            rounds: 1,
            ..pearl_cost::Cost::default()
        };
        gauge.charge_for_model(reply(2_000, 500), at, "deepseek", "deepseek-flash");
        gauge.charge_for_model(reply(2, 200), at + 1_000, "deepseek", "deepseek-flash");
        let app = App::new(Queue::new()).with_gauge(gauge.clone());
        let items = app.settings_items();
        assert!(
            items.iter().any(|item| item == "dec 350/s"),
            "the one short round skewed the minute's decode rate: {items:?}"
        );
        assert!(!app.item_is_loud("dec 350/s"));
        gauge.charge_for_model(reply(10_000, 750), at + 2_000, "deepseek", "deepseek-flash");
        let app = App::new(Queue::new()).with_gauge(gauge);
        let items = app.settings_items();
        assert!(
            items.iter().any(|item| item == "dec 121/s"),
            "the slow round did not pull the minute's decode rate down: {items:?}"
        );
        assert!(
            app.item_is_loud("dec 121/s"),
            "a slow minute's decode rate was not marked loud"
        );
    }
}

gwt! {
    given "a launch whose endpoint has just answered fast"
    when "the surface draws its status row"
    then "the endpoint readings stay quiet beside the other readings" {
        let gauge = pearl_gauge::Gauge::new();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        gauge.charge_for_model(
            pearl_cost::Cost {
                up: 12_000,
                cached: 11_000,
                down: 500,
                ms: 2_800,
                ttft_ms: Some(800),
                gen_ms: Some(2_000),
                rounds: 1,
                ..pearl_cost::Cost::default()
            },
            at,
            "deepseek",
            "deepseek-flash",
        );
        let app = App::new(Queue::new()).with_gauge(gauge);
        let items = app.settings_items();
        assert!(
            items.iter().any(|item| item == "ttft 0.8s"),
            "a fast wait was marked loud: {items:?}"
        );
        assert!(
            items.iter().any(|item| item == "dec 250/s"),
            "a healthy decode rate was marked loud: {items:?}"
        );
        assert!(!app.item_is_loud("ttft 0.8s"));
        assert!(!app.item_is_loud("dec 250/s"));
        let drawn = screen(&app, 160, 24);
        let head = drawn.lines().next().unwrap_or_default();
        assert!(head.contains("ttft 0.8s"), "the fast wait is missing: {head:?}");
        assert!(head.contains("dec 250/s"), "the healthy decode rate is missing: {head:?}");
    }
}

gwt! {
    given "a settled row has changed more files than the card lists"
    when "the user opens f on it"
    then "the card frames every row, dims the directory, and keeps the count and scroll range honest against the overflow note" {
        use ratatui::style::Modifier;

        let queue = Queue::new();
        let (id, _) = queue.append("halve the files screen");
        queue.start(id).unwrap();
        queue.complete(id, "done").unwrap();
        let paths: Vec<String> = (0..12)
            .map(|i| format!("crates/pearl-ui/src/app/file{i}.rs"))
            .collect();
        queue.changed_to(id, paths).unwrap();
        queue.commits_to(id, Some(2)).unwrap();
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue);
        app.handle_key(key(KeyCode::Char('f')));
        let drawn = screen(&app, 100, 16);
        assert!(
            drawn.contains("files  ✓ halve the files screen"),
            "the heading lost its state badge or title:\n{drawn}"
        );
        let first = drawn.lines().nth(1).expect("first body row");
        assert!(
            first.contains("│ · crates/pearl-ui/src/app/file0.rs"),
            "the first path is not bulleted and framed:\n{drawn}"
        );
        assert!(
            drawn.contains("… 4 more") && drawn.contains("git status in the worktree"),
            "the overflow note is missing:\n{drawn}"
        );
        assert!(
            drawn.contains("╰─ showing 8 of 12 files · 2 commits"),
            "the footer lost its rounded corner, counts or summary:\n{drawn}"
        );
        assert!(
            drawn.lines().filter(|line| line.contains("│")).count() == 14,
            "the card sides stop before the footer:\n{drawn}"
        );
        let dir_x = first.find("crates").unwrap() as u16;
        let base_x = first.find("file0.rs").unwrap() as u16;
        let (_, dir_mod) = pearl_ui::cell_style(&app, 100, 16, (dir_x, 1));
        let (_, base_mod) = pearl_ui::cell_style(&app, 100, 16, (base_x, 1));
        assert!(dir_mod.contains(Modifier::DIM), "the directory is not dimmed:\n{drawn}");
        assert!(!base_mod.contains(Modifier::DIM), "the file name is dimmed:\n{drawn}");

        let top = screen(&app, 100, 8);
        assert!(top.contains("files 1-6 of 12"), "the short window lost its range:\n{top}");
        app.handle_key(key(KeyCode::End));
        let bottom = screen(&app, 100, 8);
        assert!(
            bottom.contains("files 4-8 of 12") && bottom.contains("… 4 more"),
            "the scrolled range counted the overflow note as a file:\n{bottom}"
        );
    }
}

gwt! {
    given "a done row stands above a running row on another line"
    when "the user presses ] on the queue"
    then "the cursor lands on the running row crossing the line, and [ says no running row is above" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let other = queue.add_line(Line::new(
            "tokenizer",
            "/work/rust/vendored/tks",
            "/work/rust/vendored/tks",
            "pearl/tokenizer",
            "abc",
            true,
        ));
        let (done, _) = queue
            .place(Request::task("first done").with_line(queue.default_line()), Position::Last)
            .unwrap();
        queue.start(done).unwrap();
        queue.complete(done, "ok").unwrap();
        let (idle, _) = queue
            .place(Request::task("second idle").with_line(queue.default_line()), Position::Last)
            .unwrap();
        let (run, _) = queue
            .place(Request::task("tokenizer running").with_line(other), Position::Last)
            .unwrap();
        queue.start(run).unwrap();
        queue.focus_on(done).unwrap();
        let mut app = App::new(queue);
        app.handle_key(key(KeyCode::Char(']')));
        assert_eq!(
            app.queue.focus(),
            Some(run),
            "] did not land on the running row across the line"
        );
        assert_ne!(app.queue.focus(), Some(idle));
        app.handle_key(key(KeyCode::Char('[')));
        assert_eq!(
            app.queue.focus(),
            Some(run),
            "[ moved off the only running row instead of staying put"
        );
        let said = app.notice.clone().unwrap_or_default();
        assert!(
            said.contains("no running row above"),
            "[ did not say there is no running row above: {said}"
        );
        app.handle_key(key(KeyCode::Char(']')));
        assert_eq!(app.queue.focus(), Some(run), "] wrapped around the list");
        let said = app.notice.clone().unwrap_or_default();
        assert!(
            said.contains("no running row below"),
            "] did not say there is no running row below: {said}"
        );
    }
}

gwt! {
    given "two running rows have finished rows between them"
    when "the user steps through them with ] and ["
    then "each press lands on the next running row and ] past the last one stays put" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let line = queue.default_line();
        let mut running = Vec::new();
        for name in ["first run", "middle run"] {
            if let Some(last) = running.last() {
                let (done, _) = queue
                    .place(Request::task("done between").with_line(line), Position::Last)
                    .unwrap();
                queue.start(done).unwrap();
                queue.complete(done, "ok").unwrap();
                let _ = last;
            }
            let (row, _) = queue
                .place(Request::task(name).with_line(line), Position::Last)
                .unwrap();
            queue.start(row).unwrap();
            running.push(row);
        }
        let (tail, _) = queue
            .place(Request::task("last done").with_line(line), Position::Last)
            .unwrap();
        queue.start(tail).unwrap();
        queue.complete(tail, "ok").unwrap();
        queue.focus_on(running[0]).unwrap();
        let mut app = App::new(queue);
        app.handle_key(key(KeyCode::Char(']')));
        assert_eq!(app.queue.focus(), Some(running[1]), "] skipped over the done row");
        app.handle_key(key(KeyCode::Char('[')));
        assert_eq!(app.queue.focus(), Some(running[0]), "[ did not step back");
    }
}

gwt! {
    given "the cursor rests on a line header above its running row"
    when "the user presses ]"
    then "the cursor enters the line at the running row, past the finished row before it" {
        let queue = Queue::new();
        queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let line = queue.default_line();
        let (done, _) = queue
            .place(Request::task("finished row").with_line(line), Position::Last)
            .unwrap();
        queue.start(done).unwrap();
        queue.complete(done, "ok").unwrap();
        let (run, _) = queue
            .place(Request::task("running row").with_line(line), Position::Last)
            .unwrap();
        queue.start(run).unwrap();
        queue.focus_line_on(line).unwrap();
        let mut app = App::new(queue);
        app.handle_key(key(KeyCode::Char(']')));
        assert_eq!(
            app.queue.focus(),
            Some(run),
            "] from the line header did not land on the running row"
        );
    }
}

/// Two running rows with a finished row between them, the cursor on the
/// finished row: a jump in either direction has to cross it.
fn styled_app(keys: pearl_settings::Keys) -> App {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    while settings.keys() != keys {
        settings.cycle_keys();
    }
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let line = queue.default_line();
    let (first, _) = queue
        .place(
            Request::task("first running row").with_line(line),
            Position::Last,
        )
        .unwrap();
    queue.start(first).unwrap();
    let (done, _) = queue
        .place(
            Request::task("finished row").with_line(line),
            Position::Last,
        )
        .unwrap();
    queue.start(done).unwrap();
    queue.complete(done, "ok").unwrap();
    let (second, _) = queue
        .place(
            Request::task("second running row").with_line(line),
            Position::Last,
        )
        .unwrap();
    queue.start(second).unwrap();
    queue.focus_on(done).unwrap();
    App::new(queue).with_settings(settings)
}

gwt! {
    given "the keyboard is vim"
    when "the user presses ] and ["
    then "the cursor walks to the running row and back to the row it came from" {
        let mut app = styled_app(pearl_settings::Keys::Vim);
        let rows = app.queue.view_ids();
        app.handle_key(key(KeyCode::Char(']')));
        assert_eq!(app.queue.focus(), Some(rows[2]), "vim ] did not jump to the running row");
        app.handle_key(key(KeyCode::Char('[')));
        assert_eq!(app.queue.focus(), Some(rows[0]), "vim [ did not jump back to the running row");
    }
}

gwt! {
    given "the keyboard is emacs"
    when "the user presses M-} and M-{"
    then "the cursor walks to the running row and back to the row it came from" {
        let mut app = styled_app(pearl_settings::Keys::Emacs);
        let rows = app.queue.view_ids();
        app.handle_key(KeyEvent::new(KeyCode::Char('}'), KeyModifiers::ALT));
        assert_eq!(app.queue.focus(), Some(rows[2]), "emacs M-}} did not jump to the running row");
        app.handle_key(KeyEvent::new(KeyCode::Char('{'), KeyModifiers::ALT));
        assert_eq!(app.queue.focus(), Some(rows[0]), "emacs M-{{ did not jump back to the running row");
    }
}

gwt! {
    given "a row is waiting on a question the human has to answer"
    when "the user presses s and starts typing the answer"
    then "the question stays on the line above the words being typed" {
        let queue = Queue::new();
        let (asker, _) = queue.append("asker");
        queue.start(asker).unwrap();
        queue.ask(asker, "which file should I write the config into?").unwrap();
        queue.focus_on(asker).unwrap();
        let mut app = App::new(queue);
        app.offer_question();
        let asked = screen(&app, 100, 24);
        assert!(
            asked.contains("asker asks: which file should I write the config into?"),
            "the question was not on the line to begin with:\n{asked}"
        );

        app.handle_key(key(KeyCode::Char('s')));
        app.offer_question();
        let opened = screen(&app, 100, 24);
        assert!(
            opened.contains("asker asks: which file should I write the config into?"),
            "pressing s took the question off the line:\n{opened}"
        );
        assert!(
            opened.contains("answer:"),
            "s did not open an answer line:\n{opened}"
        );

        for c in "the config one".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.offer_question();
        let typing = screen(&app, 100, 24);
        assert!(
            typing.contains("asker asks: which file should I write the config into?"),
            "the question left the line while the answer was being typed:\n{typing}"
        );
        assert!(
            typing.contains("answer: the config one"),
            "the typed answer did not reach the line:\n{typing}"
        );
    }
}
