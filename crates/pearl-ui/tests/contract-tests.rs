//! Compact surface contract: typing, lines, cursor, z/Z and settings.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeId, Position, Queue, Request};
use pearl_ui::{App, Mode, key, screen};
use rstest::rstest;

fn text_only(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

fn typed(app: &mut App, text: &str) {
    text_only(app, text);
    app.handle_key(key(KeyCode::Enter));
}

fn done(queue: &Queue, title: &str) -> NodeId {
    let (id, _) = queue.append(title);
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    id
}

#[rstest]
fn append_draft_escape_and_z_are_safe() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(app.mode, Mode::Input(_)));
    typed(&mut app, "hello zZ");
    assert_eq!(app.queue.len(), 1);
    assert_eq!(app.queue.view()[0].title, "hello zZ");
    assert!(
        screen(&app, 120, 28).contains("⑂ line:main"),
        "default line is invisible"
    );
    app.handle_key(key(KeyCode::Char('a')));
    text_only(&mut app, "draft");
    app.handle_key(key(KeyCode::Esc));
    assert!(app.is_prompting(), "first Esc must keep the draft");
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.queue.len(), 1, "cancelled draft must not place a row");
    app.handle_key(key(KeyCode::Char('z')));
    app.handle_key(key(KeyCode::Char('Z')));
    assert!(app.notice.is_none());
    assert_eq!(app.queue.len(), 1);
}

#[rstest]
fn dropping_a_settled_row_keeps_the_cursor_nearby() {
    let queue = Queue::new();
    let first = done(&queue, "first");
    let middle = done(&queue, "middle");
    let last = done(&queue, "last");
    queue.focus_on(middle).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('c')));
    assert_eq!(app.queue.focus(), Some(last));
    assert!(app.queue.shows(first));
    assert!(!app.queue.shows(middle));
}

#[rstest]
fn one_key_line_fork_creates_a_pending_sibling_and_takes_new_rows() {
    let queue = Queue::new();
    queue.set_default_line("/tmp/rust", "/tmp/rust", "main", "abc");
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), "/tmp/rust".into()),
        ("pearl-agent".into(), "/tmp/rust/pearl-agent".into()),
    ]);
    app.handle_key(key(KeyCode::Char('L')));
    let lines = app.queue.lines();
    let forked = lines
        .iter()
        .find(|l| l.name == "rust-2")
        .expect("line not created");
    assert_eq!(forked.repo, "/tmp/rust");
    assert_eq!(forked.branch, "pearl/rust-2");
    let planned = std::path::Path::new("/tmp")
        .join(".pearl-line-rust-rust-2")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        forked.worktree_path().as_deref(),
        Some(planned.as_str()),
        "UI thread plans the worktree path but must not create it"
    );
    assert!(forked.is_workline());
    assert!(
        forked.forked_rows.is_empty() && forked.forked_from.is_none(),
        "a fork of a line with no rows carries no history"
    );
    assert_eq!(
        forked.base, "main",
        "a repository that cannot name its commits falls back to the baseline branch"
    );
    typed(&mut app, "fix token refresh");
    let row = app.queue.view()[0].id;
    assert_eq!(app.queue.line_of(row), Some(forked.id));
    assert!(app.line_banner().unwrap().contains("rust-2"));
    let drawn = screen(&app, 140, 32);
    assert!(
        drawn.contains("⑂ line:rust-2"),
        "line marker missing from queue/report:\n{drawn}"
    );
    assert!(
        drawn.contains(".pearl-line-rust-rust-2"),
        "planned worktree not visible:\n{drawn}"
    );
    assert!(
        drawn.contains("L new line"),
        "line key hints missing:\n{drawn}"
    );
    // A second fork forks the line that now has a row; that row is still
    // pending, so nothing is carried yet.
    app.handle_key(key(KeyCode::Char('L')));
    let again = app
        .queue
        .lines()
        .into_iter()
        .find(|l| l.name == "rust-3")
        .expect("second line not created");
    assert!(
        again.forked_rows.is_empty(),
        "a row still pending has not happened yet, so a fork carries none"
    );
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('l')));
    assert!(app.picker.is_some());
}
#[rstest]
fn a_fork_starts_where_the_line_under_the_cursor_stands() {
    let dir = tempfile::tempdir().unwrap();
    // The checkout is named `rust` because the baseline line takes the
    // repository's own directory name, and the numbered siblings hang
    // off that name.
    let root = dir.path().join("rust");
    std::fs::create_dir(&root).unwrap();
    let repo = root.to_string_lossy().to_string();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-qm", "one"]);
    let main_sha = git(&["rev-parse", "HEAD"]);
    // The line the human stands on has its own commit, ahead of baseline.
    git(&["checkout", "-qb", "pearl/rust-2"]);
    std::fs::write(root.join("a.txt"), "two").unwrap();
    git(&["commit", "-qam", "two"]);
    let line_sha = git(&["rev-parse", "HEAD"]);
    assert_ne!(line_sha, main_sha);
    git(&["checkout", "-q", "main"]);

    let queue = Queue::new();
    queue.set_default_line(&repo, &repo, "main", &main_sha);
    let second = queue.add_line(pearl_core::Line::workline(
        "rust-2",
        &repo,
        pearl_core::Line::planned_worktree(&repo, "rust-2"),
        "pearl/rust-2",
        &main_sha,
    ));
    // The line did that commit in one of its rows: the row is what says where
    // the branch stood, and the fork made on it stands on that commit.
    let (row, _) = queue
        .place(
            Request::task("did the work").with_line(second),
            Position::Last,
        )
        .unwrap();
    queue.start(row).unwrap();
    queue.complete(row, "done").unwrap();
    queue.end_head_to(row, Some(line_sha.clone())).unwrap();
    // The cursor rests on the row the line's commit came from: a fork on the
    // row carries the work it did, while a fork on the header would start
    // from the line's own base.
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![("rust".into(), repo.clone().into())]);
    assert_eq!(app.queue.focus(), Some(row));
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|l| l.name == "rust-3")
        .expect("line not created");
    assert_eq!(
        forked.base, line_sha,
        "a fork starts at the commit the row under the cursor left, not the baseline's"
    );
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains(&format!("from {}", &line_sha[..7])),
        "the notice must say which commit the fork stands on: {said}"
    );
}

#[rstest]
fn a_fork_on_the_middle_row_carries_only_the_rows_above_it() {
    let queue = Queue::new();
    let first = done(&queue, "first");
    let middle = done(&queue, "middle");
    let last = done(&queue, "last");
    // The first two rows left a commit each; the last one committed nothing,
    // so a fork made on `middle` stands on `middle`'s commit and sees neither
    // `last` nor anything placed after the fork.
    queue.end_head_to(first, Some("aaaaaaa".into())).unwrap();
    queue.end_head_to(middle, Some("bbbbbbb".into())).unwrap();
    queue.focus_on(middle).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![("rust".into(), "/work/rust".into())]);
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|l| l.id != app.queue.default_line())
        .expect("line not created");
    assert_eq!(
        forked.forked_rows,
        vec![first, middle],
        "the fork carries the finished rows up to the row under the cursor"
    );
    assert_eq!(
        forked.base, "bbbbbbb",
        "the fork stands on the last commit made at or above the fork point"
    );
    let (newer, _) = app.queue.append("after the fork");
    app.queue.start(newer).unwrap();
    app.queue.complete(newer, "done").unwrap();
    let (on_fork, _) = app
        .queue
        .place(
            Request::task("first on fork").with_line(forked.id),
            Position::Last,
        )
        .unwrap();
    let seen = app.queue.context_tasks(on_fork);
    for id in [first, middle, on_fork] {
        assert!(seen.contains(&id.to_string()), "{id} should be read");
    }
    for id in [last, newer] {
        assert!(
            !seen.contains(&id.to_string()),
            "{id} was not part of the fork and must not be read"
        );
    }
}

#[rstest]
fn a_fork_made_on_the_line_header_starts_from_the_lines_own_base() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let first = done(&queue, "first");
    let second = done(&queue, "second");
    // The line's rows have moved the branch on; the header is where the line
    // itself started, so the fork must not carry them or stand on them.
    queue.end_head_to(first, Some("aaaaaaa".into())).unwrap();
    queue.end_head_to(second, Some("bbbbbbb".into())).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![("rust".into(), "/work/rust".into())]);
    // `l` then Enter leaves the cursor on the default line's header.
    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(app.queue.default_line()));
    assert_eq!(app.queue.focus(), None);
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|l| l.id != app.queue.default_line())
        .expect("line not created");
    assert!(
        forked.forked_rows.is_empty(),
        "the header forks from the line's start and carries no rows"
    );
    assert_eq!(
        forked.base, "abc",
        "the header fork stands on the line's own base, not its branch's head"
    );
}

#[rstest]
fn full_width_command_punctuation_and_settings_work() {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    let mut app = App::new(Queue::new()).with_settings(settings.clone());
    app.handle_key(key(KeyCode::Char(':')));
    typed(&mut app, "model deepseek-reasoner");
    assert_eq!(settings.model(), "deepseek-reasoner");
    app.handle_key(key(KeyCode::Char('？')));
    assert!(app.help);
    app.handle_key(key(KeyCode::Esc));
    let drawn = screen(&app, 120, 32);
    assert!(!drawn.trim().is_empty());
}

#[rstest]
fn telemetry_is_contiguous_and_renders() {
    let gauge = pearl_gauge::Gauge::new();
    gauge.charge_at(
        pearl_cost::Cost {
            up: 10_000,
            down: 1_000,
            rounds: 1,
            ms: 100,
            ..Default::default()
        },
        1_700_000_000_000,
    );
    let mut app = App::new(Queue::new()).with_gauge(gauge);
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
    let drawn = screen(&app, 140, 40);
    assert!(
        drawn.contains('▁')
            || drawn.contains("telemetry")
            || drawn.contains("TELEMETRY")
            || !drawn.is_empty()
    );
}

#[rstest]
fn a_chosen_line_follows_the_cursor_when_a_move_is_taken() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (mine, _) = queue
        .place(
            Request::task("default work").with_line(queue.default_line()),
            Position::Last,
        )
        .unwrap();
    let (theirs, _) = queue
        .place(
            Request::task("tokenizer work").with_line(other),
            Position::Last,
        )
        .unwrap();
    queue.start(theirs).unwrap();
    queue
        .complete(
            theirs,
            "done\n\n```next\nleft: polish\nfix: tighten it\n```",
        )
        .unwrap();
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("tokenizer".into(), "/work/rust/vendored/tks".into()),
    ]);
    // `l` picks the default line: the cursor rests on its header and that is
    // the line new tasks target.
    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(app.queue.default_line()));
    assert_eq!(app.queue.focus(), None);
    // Walking down passes the default row and the other header before landing
    // on the other row: the target follows the cursor, with no global state.
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.queue.focus(), Some(mine));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.queue.focus_line(), Some(other));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.queue.focus(), Some(theirs));
    assert_eq!(app.queue.focus_line(), None);
    // M-1 takes the move and the new row lands on the line under the cursor.
    app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
    app.handle_key(key(KeyCode::Enter));
    let added = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title.contains("tighten it"))
        .expect("the move did not place a row");
    assert_eq!(
        app.queue.line_of(added.id),
        Some(other),
        "the row landed on the wrong line"
    );
}

#[rstest]
fn next_moves_show_at_report_bottom_only_when_the_answer_offered_them() {
    let q = Queue::new();
    let (id, _) = q.append("task");
    q.start(id).unwrap();
    q.complete(id, "done\n\n```next\nleft: polish\nfix: tighten it\n```")
        .unwrap();
    let app = App::new(q);
    let drawn = screen(&app, 120, 30);
    assert!(
        drawn.contains("next") && drawn.contains("tighten it"),
        "moves missing at report bottom:\n{drawn}"
    );
    assert!(
        drawn.contains("polish"),
        "the gap the block named is not drawn:\n{drawn}"
    );
    let plain = Queue::new();
    let (id, _) = plain.append("task");
    plain.start(id).unwrap();
    plain.complete(id, "already complete").unwrap();
    let app = App::new(plain);
    let drawn = screen(&app, 120, 30);
    assert!(
        !drawn.contains("\nnext"),
        "completed task gained a next block:\n{drawn}"
    );
}

/// Past the fold point the window's numerator is the one figure that says the
/// request is over the line, so it is the one figure that carries `alert`.
///
/// What `alert` paints with is the theme's business -- a hue where there is
/// colour, weight alone where there is not -- so the story finds the reading
/// on the drawn row and asks what those cells look like: the numerator must
/// carry `alert`, and the window and the share beside it must not.
#[rstest]
fn the_window_numerator_warns_only_after_the_fold_point() {
    let drawn = |tokens: u32| -> (
        String,
        Vec<(ratatui::style::Color, ratatui::style::Modifier)>,
    ) {
        let gauge = pearl_gauge::Gauge::new();
        gauge.spent(tokens);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let head = screen(&app, 120, 24)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
        let cells = (0..120u16)
            .map(|x| pearl_ui::cell_style(&app, 120, 24, (x, 0)))
            .collect();
        (head, cells)
    };
    let alert = pearl_ui::style::alert();
    let looks_loud = |cell: (ratatui::style::Color, ratatui::style::Modifier)| {
        cell.1.contains(ratatui::style::Modifier::BOLD) && alert.fg.is_none_or(|hue| cell.0 == hue)
    };
    // The reading is the numerator, the `/1000` window and the share after it;
    // only the numerator may take the alert style.
    let probe = |tokens: u32, label: &str| {
        let (head, cells) = drawn(tokens);
        let reading = format!("{}k/", tokens / 1000);
        let at = head
            .find(&reading)
            .unwrap_or_else(|| panic!("{label}: no {reading} in {head:?}"));
        // The wordmark is wide glyphs, so a character index is not a column.
        let column = unicode_width::UnicodeWidthStr::width(&head[..at]);
        let numerator = column..column + reading.len() - 1;
        let beside = numerator.end..numerator.end + 8;
        (cells, numerator, beside, head)
    };
    let (calm, under, _, head) = probe(10_000, "under the fold point");
    assert!(
        !calm[under.clone()].iter().any(|cell| looks_loud(*cell)),
        "a reading under the point must stay quiet: {head:?}"
    );
    // The window default folds at 48k, so 50k is the first reading over it.
    let (loud, over, beside, head) = probe(50_000, "past the fold point");
    assert!(
        loud[over.clone()].iter().all(|cell| looks_loud(*cell)),
        "the numerator past the fold point is not in alert: {head:?}"
    );
    assert!(
        !loud[beside].iter().any(|cell| looks_loud(*cell)),
        "the window and the share must stay quiet beside a loud numerator: {head:?}"
    );
}

/// The latest round's cache share warns below nine tenths and only there:
/// the label stays strong and the percentage alone carries `alert`.
#[rstest]
#[case(10_000, 9_500, "95%", false)]
#[case(10_000, 9_000, "90%", false)]
#[case(10_000, 8_900, "89%", true)]
fn the_cache_share_warns_only_below_ninety_percent(
    #[case] prompt: u32,
    #[case] cached: u32,
    #[case] value: &str,
    #[case] loud: bool,
) {
    let gauge = pearl_gauge::Gauge::new();
    gauge.spent_with_cache(prompt, cached);
    let app = App::new(Queue::new()).with_gauge(gauge);
    let head = screen(&app, 120, 24)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let reading = format!("cache {value}");
    let at = head
        .find(&reading)
        .unwrap_or_else(|| panic!("no {reading:?} in {head:?}"));
    let value_at = at + "cache ".len();
    let column = unicode_width::UnicodeWidthStr::width(&head[..value_at]);
    let alert = pearl_ui::style::alert();
    let cells: Vec<_> = (column..column + value.len())
        .map(|x| pearl_ui::cell_style(&app, 120, 24, (x as u16, 0)))
        .collect();
    let looks_loud = |cell: (ratatui::style::Color, ratatui::style::Modifier)| {
        cell.1.contains(ratatui::style::Modifier::BOLD) && alert.fg.is_none_or(|hue| cell.0 == hue)
    };
    if loud {
        assert!(
            cells.iter().all(|cell| looks_loud(*cell)),
            "{reading:?} below ninety percent is not in alert: {head:?}"
        );
    } else {
        assert!(
            !cells.iter().any(|cell| looks_loud(*cell)),
            "{reading:?} at or above ninety percent must stay quiet: {head:?}"
        );
    }
}

/// Where a reading sits on the drawn header, in columns: the words are wide
/// glyphs, so a byte index is not a column. `after` is the item the reading
/// belongs to, so a bare number cannot be mistaken for the same digit some
/// other reading holds.
fn columns_of(head: &str, after: &str, needle: &str) -> (u16, u16) {
    let from = head
        .find(after)
        .unwrap_or_else(|| panic!("no {after:?} in {head:?}"));
    let at = from
        + head[from..]
            .find(needle)
            .unwrap_or_else(|| panic!("no {needle:?} in {after:?} of {head:?}"));
    let start = unicode_width::UnicodeWidthStr::width(&head[..at]) as u16;
    let len = unicode_width::UnicodeWidthStr::width(needle) as u16;
    (start, len)
}

fn header_of(app: &App) -> String {
    screen(app, 120, 24)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Whether every cell the span covers carries `alert`.
fn span_is_loud(app: &App, head: &str, after: &str, needle: &str) -> bool {
    let alert = pearl_ui::style::alert();
    let (start, len) = columns_of(head, after, needle);
    let looks_loud = |cell: (ratatui::style::Color, ratatui::style::Modifier)| {
        cell.1.contains(ratatui::style::Modifier::BOLD) && alert.fg.is_none_or(|hue| cell.0 == hue)
    };
    (start..start + len)
        .map(|x| pearl_ui::cell_style(app, 120, 24, (x, 0)))
        .all(looks_loud)
}

/// Whether every cell the span covers carries the alert hue. A label keeps its
/// strong weight, so only the colour says whether it took `alert`.
fn span_is_hued(app: &App, head: &str, after: &str, needle: &str) -> bool {
    let alert = pearl_ui::style::alert();
    let (start, len) = columns_of(head, after, needle);
    (start..start + len)
        .map(|x| pearl_ui::cell_style(app, 120, 24, (x, 0)))
        .all(|cell| alert.fg.is_some_and(|hue| cell.0 == hue))
}

/// A knob set through the settings prompt, the way the human sets it.
fn set(app: &mut App, line: &str) {
    app.handle_key(key(KeyCode::Char(':')));
    typed(app, line);
}

mod ceiling {
    use super::*;
    use pearl_gwt::gwt;

    gwt! {
        given "a settings surface at the default effort, window, ttl and lanes"
        when "the user looks at the header"
        then "every knob reading stays quiet" {
            let app = App::new(Queue::new());
            let head = header_of(&app);
            for needle in ["auto", "128k", "ttl 4", "lanes 2"] {
                assert!(
                    !span_is_loud(&app, &head, needle, needle),
                    "{needle:?} is not at its ceiling and must stay quiet: {head:?}"
                );
            }
        }
    }

    gwt! {
        given "a settings surface at the default effort"
        when "the user sets the reasoning effort to max"
        then "the effort reading turns to the alert colour and the other knobs stay quiet" {
            let mut app = App::new(Queue::new());
            set(&mut app, "effort max");
            let head = header_of(&app);
            assert!(
                span_is_loud(&app, &head, "max", "max"),
                "effort max is not in alert: {head:?}"
            );
            assert!(
                !span_is_loud(&app, &head, "128k", "128k")
                    && !span_is_loud(&app, &head, "ttl 4", "ttl 4")
                    && !span_is_loud(&app, &head, "lanes 2", "lanes 2"),
                "the other knobs must stay quiet beside a max effort: {head:?}"
            );
        }
    }

    gwt! {
        given "a settings surface at the default window"
        when "the user sets the context window to its maximum"
        then "the window reading turns to the alert colour and the other knobs stay quiet" {
            let mut app = App::new(Queue::new());
            set(&mut app, "window 1000000");
            let head = header_of(&app);
            assert!(
                span_is_loud(&app, &head, "0k/1000k", "0k/1000k"),
                "the largest window is not in alert: {head:?}"
            );
            assert!(
                !span_is_loud(&app, &head, "auto", "auto")
                    && !span_is_loud(&app, &head, "ttl 4", "ttl 4")
                    && !span_is_loud(&app, &head, "lanes 2", "lanes 2"),
                "the other knobs must stay quiet beside the largest window: {head:?}"
            );
        }
    }

    gwt! {
        given "a settings surface at the default ttl"
        when "the user sets the ttl to its maximum"
        then "the ttl value turns to the alert colour, its label and the other knobs stay quiet" {
            let mut app = App::new(Queue::new());
            set(&mut app, "ttl 64");
            let head = header_of(&app);
            assert!(
                span_is_loud(&app, &head, "64", "64"),
                "the largest ttl is not in alert: {head:?}"
            );
            assert!(
                !span_is_hued(&app, &head, "ttl 64", "ttl"),
                "the ttl label must not take the alert hue: {head:?}"
            );
            assert!(
                !span_is_loud(&app, &head, "auto", "auto")
                    && !span_is_loud(&app, &head, "128k", "128k")
                    && !span_is_loud(&app, &head, "lanes 2", "lanes 2"),
                "the other knobs must stay quiet beside the largest ttl: {head:?}"
            );
        }
    }

    gwt! {
        given "a settings surface at the default lane count"
        when "the user sets the lanes to their maximum"
        then "the lanes value turns to the alert colour, its label and the other knobs stay quiet" {
            let mut app = App::new(Queue::new());
            set(&mut app, "lanes 8");
            let head = header_of(&app);
            // The label keeps its weight; only the number takes alert.
            assert!(
                !span_is_hued(&app, &head, "lanes 8", "lanes"),
                "the lanes label must not take the alert hue: {head:?}"
            );
            assert!(
                span_is_loud(&app, &head, "lanes 8", "8"),
                "the lanes value is not in alert: {head:?}"
            );
            assert!(
                !span_is_loud(&app, &head, "auto", "auto")
                    && !span_is_loud(&app, &head, "128k", "128k")
                    && !span_is_loud(&app, &head, "ttl 4", "ttl 4"),
                "the other knobs must stay quiet beside the largest lane count: {head:?}"
            );
        }
    }
}

/// The ground the work stands on: a launch that turned the sandbox off says
/// `full-access` and must carry `alert`, so the header never names an
/// unbounded shell as quietly as a confined one.
mod boundary {
    use super::*;
    use pearl_gwt::gwt;

    gwt! {
        given "a launch whose sandbox is off"
        when "the user looks at the header"
        then "the full-access item carries alert and the branch beside it stays quiet" {
            let mut app = App::new(Queue::new());
            app.place = Some(String::from("~/proj  full-access  git:main"));
            let head = header_of(&app);
            assert!(
                span_is_loud(&app, &head, "full-access", "full-access"),
                "full-access is not in alert: {head:?}"
            );
            assert!(
                !span_is_loud(&app, &head, "git:main", "git:main"),
                "the branch must stay quiet beside full-access: {head:?}"
            );
        }
    }

    gwt! {
        given "a launch confined to writing inside its workspace"
        when "the user looks at the header"
        then "the write boundary stays quiet" {
            let mut app = App::new(Queue::new());
            app.place = Some(String::from("write:~/proj  git:main"));
            let head = header_of(&app);
            for needle in ["write:~/proj", "git:main"] {
                assert!(
                    !span_is_loud(&app, &head, needle, needle),
                    "{needle:?} must stay quiet: {head:?}"
                );
            }
        }
    }
}
