//! User-flow stories: the lazy vibe coder sees the default line, creates a
//! submodule line without knowing git, and always knows where new work goes.

use crossterm::event::KeyCode;
use pearl_core::{Line, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::{App, Mode, key, screen};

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
        assert!(app.line_banner().unwrap().contains("line:rust"));
        assert!(drawn.contains("aggr (A)"), "flow mode missing from status bar:\n{drawn}");
        app.handle_key(key(KeyCode::Char('A')));
        assert_eq!(app.settings.flow(), pearl_settings::Flow::Cautious);
        assert!(app.flash.is_active("flow"));
        assert!(app.notice.as_deref().unwrap_or_default().contains("cautious"));
        app.handle_key(key(KeyCode::Char('m')));
        assert!(app.flash.is_active("model"));
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.flash.is_active("effort"));
    }
}

gwt! {
    given "a task touches a submodule before the user knew it needed its own line"
    when "the user creates `auth @ pearl-agent` and adds the follow-up"
    then "the line is pending, visible in the queue, and the report states the git merge hint" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "update pearl-agent submodule");
        let auth = app.queue.lines().into_iter().find(|l| l.name == "pearl-agent").expect("auto line");
        assert_eq!(auth.branch, "pearl/pearl-agent");
        assert!(auth.path.is_empty());
        let drawn = screen(&app, 150, 34);
        for needle in ["⑂ line:pearl-agent", "▣ pending", "branch ⎇ pearl/pearl-agent", "⎇ pearl/pearl-agent", "git merge pearl/pearl-agent"] {
            assert!(drawn.contains(needle), "missing {needle} for pending line:\n{drawn}");
        }
        assert!(app.line_banner().unwrap().contains("line:pearl-agent"));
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
        let after_l = screen(&app, 150, 34);
        assert!(after_l.contains("line:rust-2"), "the new line is nowhere on screen after L:\n{after_l}");
        assert!(app.notice.as_deref().unwrap_or_default().contains("⏎ adds it"), "empty target line has no hint: {:?}", app.notice);
        assert!(after_l.contains("view:all lines"), "the queue did not show every line:\n{after_l}");
        assert!(after_l.contains("❯ ▾ ⑂ line:rust-2"), "the target line is not marked as where new work goes:\n{after_l}");
        let Mode::Input(draft) = &app.mode else {
            panic!("L did not open a draft on the line it just forked");
        };
        assert_eq!(draft.kind, pearl_ui::InputKind::Append, "the draft after L is not an add");
        typed(&mut app, "second task on the fork");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "second task on the fork").expect("second row");
        assert_eq!(app.queue.line(second.line.unwrap()).expect("line").name, "rust-2");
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
    given "a lazy user never presses L: main is running and a task names a submodule"
    when "they add two tasks"
    then "the busy line forks automatically and the submodule task routes to its auto line" {
        let mut app = bound_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "first work");
        let first = app.queue.view_ids()[0];
        app.queue.start(first).unwrap();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "second parallel work");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "second parallel work").expect("second row");
        let forked = app.queue.line(second.line.unwrap()).expect("fork line");
        assert_eq!(forked.name, "rust-2");
        assert_eq!(forked.branch, "pearl/rust-2");
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "fix pearl-agent tests");
        let rows = app.queue.view();
        let sub = rows.iter().find(|n| n.title == "fix pearl-agent tests").expect("sub row");
        let sub_line = app.queue.line(sub.line.unwrap()).expect("sub line");
        assert_eq!(sub_line.name, "pearl-agent");
        assert_eq!(sub_line.branch, "pearl/pearl-agent");
        assert!(sub_line.path.is_empty(), "worktree must stay lazy");
        let notice = app.notice.clone().unwrap_or_default();
        assert!(notice.contains("auto line:pearl-agent"), "{notice}");
        let drawn = screen(&app, 150, 34);
        assert!(drawn.contains("lines ") && drawn.contains("◉1"), "no per-line concurrency overview:\n{drawn}");
        assert!(drawn.contains("line:rust-2") && drawn.contains("line:pearl-agent"), "lines missing from overview:\n{drawn}");
        assert!(drawn.contains("▾ ⑂ line:pearl-agent") && drawn.contains("serial queue"), "expanded serial queue missing:\n{drawn}");
        app.queue.complete(first, "done").unwrap();
        // The cursor is still on the auto-routed row, so the next `a` belongs
        // to that line unless the human jumps back with `l`. The target is the
        // cursor, not a hidden global "current line".
        app.handle_key(key(KeyCode::Char('l')));
        app.handle_key(key(KeyCode::Char('1')));
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "普通追问不点名子模块");
        let rows = app.queue.view();
        let plain = rows.iter().find(|n| n.title == "普通追问不点名子模块").expect("plain row");
        let line = app.queue.line(plain.line.unwrap()).expect("plain line");
        assert_eq!(line.name, "rust", "the task did not follow the cursor back to the default line");
        let all = screen(&app, 150, 40);
        for needle in ["view:all", "▾ ⑂ line:rust", "▾ ⑂ line:rust-2", "▾ ⑂ line:pearl-agent", "first work", "second parallel work", "fix pearl-agent tests"] {
            assert!(all.contains(needle), "all-lines view missing {needle}:\n{all}");
        }
    }
}

gwt! {
    given "a user forked one line by hand with L while main was running"
    when "they walk back onto the main row and add a task"
    then "the running line forks a numbered sibling again instead of swallowing the task" {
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
        assert_eq!(app.queue.line(hand).unwrap().name, "rust-2");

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

        // Walking onto the running line forks again: one hand-picked line must
        // not turn the busy-line rule off for every other line.
        for _ in 0..8 {
            if app.queue.focus() == Some(first) {
                break;
            }
            app.handle_key(key(KeyCode::Up));
        }
        assert_eq!(app.queue.focus(), Some(first), "the cursor never reached the main row");
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "parallel work on main");
        let parallel = app
            .queue
            .view()
            .into_iter()
            .find(|n| n.title == "parallel work on main")
            .expect("parallel row");
        let forked = app.queue.line(parallel.line.unwrap()).expect("parallel line");
        assert_eq!(
            forked.name, "rust-3",
            "the running line swallowed the task after another line was chosen by hand"
        );
        assert_eq!(forked.branch, "pearl/rust-3");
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
    when "the user adds that task"
    then "the row goes to that submodule's line and its worktree stays lazy" {
        let mut app = multi_repo_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "fix vendored/tks/src/lib.rs");
        let rows = app.queue.view();
        assert_eq!(rows.len(), 1, "the row was not placed: {rows:?}");
        let line = app.queue.line(rows[0].line.unwrap()).expect("row has no line");
        assert_eq!(line.name, "tokenizer");
        assert_eq!(line.branch, "pearl/tokenizer");
        assert_eq!(line.repo, "/work/rust/vendored/tks");
        assert!(line.path.is_empty(), "the worktree must wait for the runner");
        let notice = app.notice.clone().unwrap_or_default();
        assert!(notice.contains("auto line:tokenizer"), "{notice}");

        app.queue.focus_line_on(app.queue.default_line()).unwrap();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "support tokenizer streaming");
        let rows = app.queue.view();
        let second = rows.iter().find(|n| n.title == "support tokenizer streaming").expect("second row");
        let line = app.queue.line(second.line.unwrap()).expect("second row has no line");
        assert_eq!(line.name, "tokenizer", "an explicit superproject line still cannot swallow submodule work");
    }
}

gwt! {
    given "a task names two submodules at once"
    when "the user adds it on the superproject line"
    then "pending lines are readied, no row is placed, and the draft is kept to split" {
        let mut app = multi_repo_app();
        app.handle_key(key(KeyCode::Char('a')));
        typed(&mut app, "sync tokenizer with parser");
        assert!(app.queue.view().is_empty(), "a two-submodule task was placed on one line");
        let lines = app.queue.lines();
        for (name, branch) in [("tokenizer", "pearl/tokenizer"), ("parser", "pearl/parser")] {
            let line = lines.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("missing pending line {name}"));
            assert_eq!(line.branch, branch);
            assert!(line.path.is_empty(), "pending line {name} already has a worktree");
        }
        match &app.mode {
            Mode::Input(input) => {
                assert_eq!(input.draft.text(), "sync tokenizer with parser");
                assert!(input.focused, "the kept draft lost focus");
            }
            other => panic!("the draft was not kept: {other:?}"),
        }
        let notice = app.notice.clone().unwrap_or_default();
        assert!(notice.contains("split") && notice.contains("tokenizer") && notice.contains("parser"), "{notice}");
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
