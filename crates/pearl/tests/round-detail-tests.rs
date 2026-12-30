//! Story for the key that unfolds every round's readings in the report: a
//! human who presses `T` on a billed run sees each round's detail laid under
//! its line, and pressing `T` again folds it away.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_ui::{App, key};

/// The one bill a round of a million prompt tokens at the card's rate leaves.
fn billed_bill() -> pearl_cost::Bill {
    let mut cost = pearl_cost::Cost::round(1_000_000, 2_000, 500);
    cost.cached = 400_000;
    cost.reasoning = 700;
    cost.ttft_ms = Some(300);
    cost.gen_ms = Some(1_000);
    let mut bill = pearl_cost::Bill::reading(cost, 600_000, "read the manifest")
        .at(1_700_000_000_000)
        .house("deepseek")
        .model("deepseek-chat");
    bill.tool_output_chars = 12_345;
    bill
}

/// A run whose one round billed a million prompt tokens at the card's rate.
fn billed_run() -> (Queue, pearl_core::NodeId) {
    let queue = Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    queue.charge(id, billed_bill());
    queue.complete(id, "the answer").unwrap();
    (queue, id)
}

/// The report's rows as the pane reads them.
fn report_text(app: &App, width: usize) -> String {
    pearl_ui::report_lines(app, width)
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n")
}

gwt! {
    given "a billed run whose round detail is folded away"
    when "the human presses T and then presses T again"
    then "the first press lays round 1's readings under its line and the second folds them away" {
        let (queue, id) = billed_run();
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));

        let folded = report_text(&app, 100);
        assert!(
            folded.contains("round 1"),
            "the round line is not on the report:\n{folded}"
        );
        assert!(
            !folded.contains("thinking 700"),
            "the detail was open before it was asked for:\n{folded}"
        );

        app.handle_key(key(KeyCode::Char('T')));
        let open = report_text(&app, 100);
        let line = open
            .lines()
            .position(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line:\n{open}"));
        let indent = " ".repeat("round 1  ".len());
        let detail = open
            .lines()
            .skip(line + 1)
            .take_while(|row| row.starts_with(&indent))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !detail.is_empty(),
            "no detail was laid under the round line:\n{open}"
        );
        for reading in [
            "fresh 600",
            "cached 400",
            "thinking 700",
            "first 0.3s",
            "decode 2000/s",
            "deepseek · deepseek-chat",
        ] {
            assert!(
                detail.contains(reading),
                "the detail was missing {reading}: {detail:?}"
            );
        }

        app.handle_key(key(KeyCode::Char('T')));
        let back = report_text(&app, 100);
        assert!(
            !back.contains("thinking 700"),
            "pressing T again left the detail on the page:\n{back}"
        );
        assert!(
            back.contains("round 1"),
            "pressing T again took the round line away:\n{back}"
        );
    }
}

gwt! {
    given "a billed run that wrote no thinking, whose round detail is folded away"
    when "the human presses T and then presses T again"
    then "the report's rule names the rounds door, open while the detail is laid under its line and closed again" {
        let (queue, id) = billed_run();
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));

        let folded = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            folded.contains("report (+rounds)"),
            "the rule did not name the closed rounds door:\n{folded}"
        );
        assert!(
            !folded.contains("thinking"),
            "a run that wrote no thinking named a thinking door:\n{folded}"
        );

        app.handle_key(key(KeyCode::Char('T')));
        let open = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            open.contains("report (rounds open)"),
            "the rule did not name the open rounds door:\n{open}"
        );

        app.handle_key(key(KeyCode::Char('T')));
        let back = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            back.contains("report (+rounds)"),
            "the rule did not close the rounds door again:\n{back}"
        );
    }
}

gwt! {
    given "a billed run whose round thought, asked for a call and got an answer back"
    when "the human presses T"
    then "the report lays the round's thinking, its call and the tool's answer under the round line, and pressing T again folds them away" {
        let mut bill = billed_bill();
        bill.thought = Some("first read the manifest".into());
        bill.turns.push(pearl_cost::Turn {
            said: String::new(),
            call: "read_file(path=\"Cargo.toml\")".into(),
            result: "dependencies listed".into(),
        });
        let queue = Queue::new();
        let (id, _) = queue.append("summarize the project");
        queue.start(id).unwrap();
        queue.charge(id, bill);
        queue.complete(id, "the answer").unwrap();
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));

        let folded = report_text(&app, 100);
        assert!(
            !folded.contains("first read the manifest"),
            "the round's thinking was on the page before T:\n{folded}"
        );

        app.handle_key(key(KeyCode::Char('T')));
        let open = report_text(&app, 100);
        for reading in [
            "thinking",
            "first read the manifest",
            "call",
            "read_file(path=\"Cargo.toml\")",
            "result",
            "dependencies listed",
        ] {
            assert!(
                open.contains(reading),
                "the open report was missing {reading}: {open}"
            );
        }

        app.handle_key(key(KeyCode::Char('T')));
        let back = report_text(&app, 100);
        assert!(
            !back.contains("first read the manifest") && !back.contains("dependencies listed"),
            "pressing T again left the round's words on the page:\n{back}"
        );
    }
}

gwt! {
    given "a billed run that thought in a dozen lines, read in a forty-column window"
    when "the report's rule is drawn"
    then "the rule elides its name with an ellipsis instead of cutting the name mid-word" {
        let queue = Queue::new();
        let (id, _) = queue.append("summarize the project");
        queue.start(id).unwrap();
        queue
            .thought(id, (1..=12).map(|n| format!("thought {n}")).collect::<Vec<_>>().join("\n"))
            .unwrap();
        queue.charge(id, billed_bill());
        queue.complete(id, "the answer").unwrap();
        queue.focus_on(id).unwrap();
        let app = App::new(queue).with_settings(pearl_settings::Settings::new("deepseek-chat"));

        let frame = pearl_ui::snapshot(&app, 40, 30).frame;
        let rule = frame
            .lines()
            .find(|row| row.contains("── report"))
            .unwrap_or_else(|| panic!("no report rule in the frame:\n{frame}"));
        assert!(
            rule.ends_with('…'),
            "the report's rule did not end in an ellipsis: {rule:?}"
        );
        assert!(
            pearl_ui::fit::width_of(&rule) <= 40,
            "the report's rule ran past the window: {rule:?}"
        );
    }
}

gwt! {
    given "a billed run with a cached prefix and tool output"
    when "the report is read without opening the round details"
    then "the volume line names absolute up, average context, fresh per round, output and tool chars" {
        let (queue, id) = billed_run();
        queue.focus_on(id).unwrap();
        let app = App::new(queue)
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));
        let text = report_text(&app, 100);
        assert!(text.contains("volume"), "no volume line:\n{text}");
        for needle in [
            "up 1.0m",
            "avg ctx 1.0m",
            "fresh 600.0k/rd",
            "out 2.0k",
            "tools 12.3k chars",
        ] {
            assert!(text.contains(needle), "missing {needle:?}:\n{text}");
        }
    }
}

gwt! {
    given "a running task whose bash command takes four lines"
    when "it is swapped for a one-line command and the human presses T"
    then "the folded act keeps one row across both calls and T lays the command out" {
        let queue = Queue::new();
        let (id, _) = queue.append("build the tree");
        queue.start(id).unwrap();
        let long = "bash cat <<EOF\nline two\nline three\nline four\nEOF";
        queue.note(id, long).unwrap();
        queue.focus_on(id).unwrap();
        let mut app = App::new(queue.clone())
            .with_settings(pearl_settings::Settings::new("deepseek-chat"));

        let multi = pearl_ui::report_lines(&app, 100).len();
        let folded = report_text(&app, 100);
        assert!(
            folded.contains("cat <<EOF (+4 lines)"),
            "the folded act did not name the rows behind the door:\n{folded}"
        );
        assert!(
            !folded.contains("line three"),
            "the folded act laid out the whole command:\n{folded}"
        );
        let frame = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            frame.contains("+command, 5 lines"),
            "the rule did not name the folded command door:\n{frame}"
        );

        queue.note(id, "bash cargo build").unwrap();
        let single = pearl_ui::report_lines(&app, 100).len();
        assert_eq!(
            multi, single,
            "a multi-line command and a one-line one laid out different row counts"
        );

        queue.note(id, long).unwrap();
        app.handle_key(key(KeyCode::Char('T')));
        let frame = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            frame.contains("command open"),
            "the rule did not name the open command door:\n{frame}"
        );
        let open = report_text(&app, 100);
        assert!(
            open.contains("line three") && open.contains("EOF"),
            "T did not lay the whole command out:\n{open}"
        );
        assert!(
            pearl_ui::report_lines(&app, 100).len() > multi,
            "the open command did not take more rows than the folded one"
        );

        app.handle_key(key(KeyCode::Char('T')));
        let back = report_text(&app, 100);
        assert!(
            !back.contains("line three"),
            "pressing T again left the command open:\n{back}"
        );
        let frame = pearl_ui::snapshot(&app, 100, 30).frame;
        assert!(
            frame.contains("+command, 5 lines"),
            "the rule did not close the command door again:\n{frame}"
        );
    }
}
