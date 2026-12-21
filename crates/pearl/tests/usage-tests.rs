//! Stories for `pearl usage`: what a log of presses says back.
//!
//! The report is for a human asking whether the screen names the keys a hand
//! reaches for. So it owes the other half too: the keys the screen offers that
//! nobody pressed, the presses that land on nothing it names, and the lines
//! this reader could not read -- a key called unpressed because its
//! line was torn is the same lie as a key called absent.

use std::path::Path;

use rstest::{fixture, rstest};
use tempfile::TempDir;

/// Given a fresh directory for a log file.
#[fixture]
fn dir() -> TempDir {
    TempDir::new().unwrap()
}

/// A usage entry as a launch that counted those presses wrote it.
fn usage_entry(path: &Path, presses: &[(&str, u64)]) {
    let counted: std::collections::BTreeMap<&str, u64> = presses.iter().copied().collect();
    let entry = serde_json::json!({
        "seq": 0,
        "role": "usage",
        "content": serde_json::to_string(&counted).unwrap(),
    });
    std::fs::write(path, format!("{entry}\n")).unwrap();
}

/// What `pearl usage` prints for a log, as the human sees it.
fn report(path: &Path) -> String {
    // The row the report measures against is the one the config names, so the
    // story keeps a config of its own: a machine set to vim would otherwise
    // decide what this story is about.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pearl"))
        .arg("usage")
        .arg("--log")
        .arg(path)
        .env("PEARL_CONFIG", path.with_file_name("config"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "usage left with {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// What `pearl usage` prints for a log when a human runs it in a terminal.
///
/// Not `report`: a pipe is not a terminal, and the difference is the whole
/// point. A terminal is a program that answers what is written to it, and
/// the terminal a shell in a script has is the one that answers nothing -- a
/// real pty with nobody behind it. `script(1)` is the only way to be handed
/// one without reaching for `unsafe`.
///
/// The wait is the story's other half: a report that asks the terminal a
/// question and waits for the reply does not come back at all, so the child
/// is watched rather than waited on, and a report that outlives the budget is
/// killed and named.
#[cfg(unix)]
fn report_in_a_terminal(path: &Path, budget: std::time::Duration) -> String {
    let mut command = std::process::Command::new("script");
    // The two families spell it differently: the BSD one runs the words after
    // the typescript file, the GNU one only a shell command string.
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", env!("CARGO_BIN_EXE_pearl"), "usage"]);
        command.arg("--log").arg(path);
    } else {
        command.args(["-q", "-e", "-c"]);
        command.arg(format!(
            "{} usage --log {}",
            env!("CARGO_BIN_EXE_pearl"),
            path.display()
        ));
        command.arg("/dev/null");
    }
    command
        .env("PEARL_CONFIG", path.with_file_name("config"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let deadline = std::time::Instant::now() + budget;
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().ok();
            let killed = child.wait_with_output().unwrap();
            panic!(
                "the report did not come back within {budget:?}; what the terminal saw: {:?}",
                String::from_utf8_lossy(&killed.stdout)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "usage left with {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    // The pty ends every line the way a terminal used to: a carriage return
    // as well as a newline. A report the human reads is the same either way.
    String::from_utf8(out.stdout).unwrap().replace('\r', "")
}

#[rstest]
fn given_a_log_where_a_key_was_pressed_when_usage_reports_then_the_keys_it_never_saw_are_named(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    usage_entry(&path, &[("a", 3)]);

    let printed = report(&path);

    assert!(
        printed.contains("never pressed, among the keys the screen names"),
        "the report named no unpressed key:\n{printed}"
    );
    // `a` was pressed and `T` was not: the report groups the unpressed keys
    // by what they do, and `T` stands in the group that reads the reasoning.
    assert!(
        printed
            .lines()
            .any(|line| line.starts_with("  ask     ") && line.contains('T')),
        "`T` was not the key the report called unpressed:\n{printed}"
    );
}

#[rstest]
fn given_a_log_where_no_window_key_was_pressed_when_usage_reports_then_the_windows_keys_are_named_too(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    usage_entry(&path, &[("a", 1)]);

    let printed = report(&path);

    // The queue's page keys and the report's shifted arrows are on the screen's
    // own rules, and the report owes them the same sentence as the row's keys.
    for name in ["PgUp", "M-⇧"] {
        assert!(
            printed.lines().any(|line| line.contains(name)),
            "`{name}` was offered on a window and the report never named it:\n{printed}"
        );
    }
}

#[rstest]
fn given_a_press_no_row_key_names_when_usage_reports_then_it_is_named_apart(dir: TempDir) {
    let path = dir.path().join("pearl-log.jsonl");
    usage_entry(&path, &[("a", 1), ("'", 2)]);

    let printed = report(&path);

    assert!(
        printed.contains("pressed, not a key the screen names"),
        "a press that answers nothing was not named apart:\n{printed}"
    );
    assert!(
        printed.lines().any(|line| line.ends_with("'")),
        "`'` was not the press the report put outside the row:\n{printed}"
    );
}

#[rstest]
fn given_a_line_that_cannot_be_read_when_usage_reports_then_the_count_is_said(dir: TempDir) {
    let path = dir.path().join("pearl-log.jsonl");
    usage_entry(&path, &[("a", 1)]);
    let mut torn = std::fs::read_to_string(&path).unwrap();
    torn.push_str("this line is half a record\n");
    std::fs::write(&path, torn).unwrap();

    let printed = report(&path);

    assert!(
        printed.contains("1 line(s) could not be read"),
        "a line nobody read went unsaid:\n{printed}"
    );
}

#[cfg(unix)]
#[rstest]
fn given_a_terminal_that_answers_nothing_when_the_report_is_asked_for_then_it_asks_it_nothing(
    dir: TempDir,
) {
    let path = dir.path().join("pearl-log.jsonl");
    usage_entry(&path, &[("a", 3)]);

    let printed = report_in_a_terminal(&path, std::time::Duration::from_secs(20));

    // `ESC [ ? u` asks which enhanced keys the terminal can send and `ESC [ c`
    // asks what the terminal is; both are questions with an answer read back
    // off the terminal, and a report that asks one stops dead where the shell
    // it was started from does not own the terminal. The screen may ask; a
    // report of what the screen named may not.
    for query in ["\u{1b}[?u", "\u{1b}[c"] {
        assert!(
            !printed.contains(query),
            "the report asked the terminal `{query}` and read for the answer:\n{printed:?}"
        );
    }
    // And it is still the report: the same rows, arrived at without a question.
    assert!(
        printed
            .lines()
            .any(|line| line.starts_with("  ask     ") && line.contains('T')),
        "the report came back without the keys nobody pressed:\n{printed}"
    );
}
