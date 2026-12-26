//! Stories for whose rows are drawn dim and whose are drawn bright: a row
//! PEARL opened on its own is dim, a row a human made, moved, copied or took
//! over by hand is bright.

use crossterm::event::KeyCode;
use pearl_core::{Line, NodeId, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::{App, key, screen};

/// Whether the first cell of `needle` on the drawn surface wears the dim
/// weight. A missing row fails the story with the whole screen in hand.
fn dimmed(app: &App, needle: &str) -> bool {
    let (width, height) = (140u16, 40u16);
    let drawn = screen(app, width, height);
    let (y, row) = drawn
        .lines()
        .enumerate()
        .find(|(_, row)| row.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} is not on the drawn surface:\n{drawn}"));
    let at = row
        .find(needle)
        .expect("the needle sits inside its own row");
    let x = unicode_width::UnicodeWidthStr::width(&row[..at]) as u16;
    pearl_ui::cell_style(app, width, height, (x, y as u16))
        .1
        .contains(ratatui::style::Modifier::DIM)
}

fn superproject() -> (Queue, NodeId, NodeId) {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let (tokenizer, _) = q.ensure_baseline_line("tokenizer", "/repo/vendored/tks", "main", true);
    let default = q.default_line();
    (q, default, tokenizer)
}

gwt! {
    given "the human's own task waiting on the default line"
    when "PEARL queues a merge row on the line the merge lands in"
    then "the merge row is drawn dim and the human's row stays bright" {
        let (q, default, tokenizer) = superproject();
        let (mine, _) = q
            .place(
                Request::task("my own work").with_line(default),
                pearl_core::Position::Last,
            )
            .unwrap();
        q.focus_on(mine).unwrap();
        // A workline in the submodule's repository asks to merge; its merge row
        // lands on the submodule's baseline.
        let work = q.add_line(
            Line::new(
                "tks-2",
                "/repo/vendored/tks",
                "/repo/.pearl-line-tks-2",
                "pearl/tks-2",
                "abc",
                true,
            )
            .owned()
            .submodule(),
        );
        assert!(q.request_merge(work));
        let merge = q.merge_row_for(work).expect("no merge row was queued");
        assert_eq!(q.line_of(merge), Some(tokenizer));
        let title = q.get(merge).expect("no merge row").title.clone();
        let app = App::new(q);
        assert!(
            dimmed(&app, &title),
            "the merge row PEARL opened is drawn bright like the human's own:\n{}",
            screen(&app, 140, 40)
        );
        assert!(
            !dimmed(&app, "my own work"),
            "the human's own row was drawn dim:\n{}",
            screen(&app, 140, 40)
        );
    }
}

gwt! {
    given "the human's own task waiting on the default line"
    when "PEARL opens a conflict resolve row on that line"
    then "the resolve row is drawn dim and the human's row stays bright" {
        let (q, default, _tokenizer) = superproject();
        let (mine, _) = q
            .place(
                Request::task("my own work").with_line(default),
                pearl_core::Position::Last,
            )
            .unwrap();
        q.focus_on(mine).unwrap();
        let resolve = q
            .resolve_on_line(default, "Resolve merge conflicts")
            .expect("PEARL could not open a resolve row");
        assert!(q.get(resolve).is_some());
        let app = App::new(q);
        assert!(
            dimmed(&app, "Resolve merge conflicts"),
            "the resolve row PEARL opened is drawn bright:\n{}",
            screen(&app, 140, 40)
        );
        assert!(
            !dimmed(&app, "my own work"),
            "the human's own row was drawn dim:\n{}",
            screen(&app, 140, 40)
        );
    }
}

gwt! {
    given "the human's own task waiting on the default line"
    when "PEARL splits a fan-out onto a submodule line"
    then "the split child is drawn dim and the human's row stays bright" {
        let (q, _default, tokenizer) = superproject();
        let (parent, _) = q.append("sync parser with tokenizer");
        q.start(parent).unwrap();
        q.complete(parent, "split into 1 submodule line").unwrap();
        q.focus_on(parent).unwrap();
        let group = NodeId::new();
        let (child, _) = q
            .place_split(group, parent, tokenizer, "sync tokenizer with scanner")
            .unwrap();
        assert_eq!(q.line_of(child), Some(tokenizer));
        let app = App::new(q);
        assert!(
            dimmed(&app, "sync tokenizer with scanner"),
            "the split child PEARL opened is drawn bright:\n{}",
            screen(&app, 140, 40)
        );
        assert!(
            !dimmed(&app, "sync parser with tokenizer"),
            "the parent the human added was drawn dim:\n{}",
            screen(&app, 140, 40)
        );
    }
}

gwt! {
    given "a finished answer on the default line that offers to be carried"
    when "the human carries it onto another line by hand from the line picker"
    then "the carried row is drawn bright, not dim like PEARL's own" {
        let q = Queue::new();
        q.set_default_line("/work/rust", "/work/rust", "main", "abc");
        let (row, _) = q
            .place(
                Request::task("old work").with_line(q.default_line()),
                pearl_core::Position::Last,
            )
            .unwrap();
        q.focus_on(row).unwrap();
        let mut app = App::new(q);
        app.handle_key(key(KeyCode::Char('l')));
        app.handle_key(key(KeyCode::Char('L')));
        let forked = app
            .queue
            .lines()
            .into_iter()
            .find(|line| line.name == "rust-2")
            .expect("the picker did not fork a new line");
        app.handle_key(key(KeyCode::Char('c')));
        let carried = app
            .queue
            .view()
            .into_iter()
            .find(|node| node.carried_from == Some(row))
            .expect("c opened no carried row");
        assert_eq!(carried.line, Some(forked.id));
        let title = carried.title.clone();
        assert!(
            !dimmed(&app, &title),
            "a row the human carried by hand is drawn dim like PEARL's own:\n{}",
            screen(&app, 140, 40)
        );
    }
}

gwt! {
    given "a resolve row PEARL opened on the default line"
    when "the human moves it onto another line by hand"
    then "the moved row is drawn bright again" {
        let (q, default, tokenizer) = superproject();
        let (mine, _) = q
            .place(
                Request::task("my own work").with_line(tokenizer),
                pearl_core::Position::Last,
            )
            .unwrap();
        q.focus_on(mine).unwrap();
        let resolve = q
            .resolve_on_line(default, "Resolve merge conflicts")
            .unwrap();
        assert!(
            q.get(resolve).expect("no resolve row").pearl_opened(),
            "the resolve row was not PEARL's to begin with"
        );
        q.assign_line(resolve, tokenizer).unwrap();
        assert_eq!(q.line_of(resolve), Some(tokenizer));
        let app = App::new(q);
        assert!(
            !dimmed(&app, "Resolve merge conflicts"),
            "a row the human moved is still drawn dim:\n{}",
            screen(&app, 140, 40)
        );
    }
}
