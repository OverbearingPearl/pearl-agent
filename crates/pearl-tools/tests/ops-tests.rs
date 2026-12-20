//! Stories for the ledger behind undo: a row's writes are takeable back
//! together, an id is never shared between two writers, and a file touched
//! since the row wrote it is left alone.

use pearl_tools::{Baseline, Ops};
use rstest::rstest;
use tempfile::TempDir;

#[rstest]
fn given_a_written_file_when_its_op_is_taken_back_then_the_old_words_return() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "before").unwrap();
    let ops = Ops::new();
    let op = ops.next_op();
    std::fs::write(&path, "after").unwrap();
    ops.record_file(
        op,
        "task-a",
        "edit a.txt",
        path.clone(),
        Some(b"before".to_vec()),
        b"after".to_vec(),
    );

    let undone = ops.take_back("task-a").unwrap();
    assert_eq!(undone.paths, 1, "the row's write was not restored");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
}

#[rstest]
fn given_a_file_the_tool_created_when_its_op_is_taken_back_then_the_file_is_gone() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("new.txt");
    let ops = Ops::new();
    let op = ops.next_op();
    std::fs::write(&path, "made").unwrap();
    ops.record_file(
        op,
        "task-a",
        "write new.txt",
        path.clone(),
        None,
        b"made".to_vec(),
    );
    ops.take_back("task-a").unwrap();
    assert!(!path.exists(), "the created file survived its own undo");
}

#[rstest]
fn given_a_file_changed_after_the_write_when_it_is_taken_back_then_it_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    let ops = Ops::new();
    let op = ops.next_op();
    std::fs::write(&path, "op wrote this").unwrap();
    ops.record_file(
        op,
        "task-a",
        "write a.txt",
        path.clone(),
        Some(b"older".to_vec()),
        b"op wrote this".to_vec(),
    );
    std::fs::write(&path, "the human wrote this").unwrap();

    let refused = ops.take_back("task-a");
    assert!(refused.is_err(), "an undo overwrote a later write");
    let said = refused
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        said.contains("changed after this row wrote it"),
        "the refusal does not say why: {said}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "the human wrote this"
    );
}

#[rstest]
fn given_a_shell_row_and_a_later_file_when_the_shell_row_is_taken_back_then_the_later_file_stays() {
    let dir = TempDir::new().unwrap();
    let made = dir.path().join("made.txt");
    let later = dir.path().join("later.txt");
    let ops = Ops::new();

    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(&made, "shell wrote this").unwrap();
    let after = Baseline::capture(dir.path()).unwrap();
    assert_eq!(
        before.diff(&after).unwrap(),
        vec![(
            std::path::PathBuf::from("made.txt"),
            None,
            Some(b"shell wrote this".to_vec())
        )],
        "the two snapshots did not isolate the shell's write"
    );
    let shell = ops.next_op();
    ops.record_shell(shell, "shell-row", "made.txt", &before, &after)
        .unwrap();

    let later_op = ops.next_op();
    std::fs::write(&later, "a later row wrote this").unwrap();
    ops.record_file(
        later_op,
        "later-row",
        "write later.txt",
        later.clone(),
        None,
        b"a later row wrote this".to_vec(),
    );

    let undone = ops.take_back("shell-row").unwrap();
    assert_eq!(undone.paths, 1, "the shell row did not name its own write");
    assert!(!made.exists(), "the shell's file survived its undo");
    assert!(
        later.exists(),
        "undoing the shell row deleted a later row's file"
    );
}

#[rstest]
fn given_a_shell_path_written_after_the_command_when_the_row_is_taken_back_then_it_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    let ops = Ops::new();
    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(&path, "shell wrote this").unwrap();
    let after = Baseline::capture(dir.path()).unwrap();
    ops.record_shell(ops.next_op(), "shell-row", "write a.txt", &before, &after)
        .unwrap();

    std::fs::write(&path, "someone else wrote this").unwrap();

    let refused = ops.take_back("shell-row");
    assert!(refused.is_err(), "a later write on a shell path was undone");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "someone else wrote this"
    );
}

#[rstest]
fn given_a_refused_undo_when_the_path_is_put_back_then_the_row_can_still_be_taken_back() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "op wrote this").unwrap();
    let ops = Ops::new();
    let op = ops.next_op();
    ops.record_file(
        op,
        "task-a",
        "write a.txt",
        path.clone(),
        Some(b"older".to_vec()),
        b"op wrote this".to_vec(),
    );
    std::fs::write(&path, "the human wrote this").unwrap();
    assert!(
        ops.take_back("task-a").is_err(),
        "a later write did not refuse the undo"
    );

    // The human puts the row's bytes back, so the later write no longer blocks
    // it. The row is still on the ledger and has not been taken back yet.
    std::fs::write(&path, "op wrote this").unwrap();

    let undone = ops.take_back("task-a").unwrap();
    assert_eq!(undone.paths, 1, "the refused undo ate the row's entry");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "older");
}

#[rstest]
fn given_two_writers_on_one_ledger_when_each_takes_an_id_then_the_ids_differ() {
    let ops = Ops::new();
    let one = ops.clone();
    let first = ops.next_op();
    let second = one.next_op();
    assert_ne!(first, second, "two writers shared an op id");
}

#[rstest]
fn given_two_tasks_on_one_ledger_when_one_is_asked_what_it_touched_then_it_names_only_its_own() {
    let dir = TempDir::new().unwrap();
    let ours = dir.path().join("ours.txt");
    let theirs = dir.path().join("theirs.txt");
    std::fs::write(&ours, "before").unwrap();
    std::fs::write(&theirs, "before").unwrap();
    let ops = Ops::new();
    let first = ops.next_op();
    std::fs::write(&ours, "after").unwrap();
    ops.record_file(
        first,
        "task-a",
        "write ours.txt",
        ours.clone(),
        Some(b"before".to_vec()),
        b"after".to_vec(),
    );
    let second = ops.next_op();
    std::fs::write(&theirs, "after").unwrap();
    ops.record_file(
        second,
        "task-b",
        "write theirs.txt",
        theirs.clone(),
        Some(b"before".to_vec()),
        b"after".to_vec(),
    );

    let said = ops.report(&[String::from("task-a")]).unwrap();

    assert!(said.contains("ours.txt"), "{said}");
    assert!(!said.contains("theirs.txt"), "{said}");
    assert!(said.contains("1 file(s)"), "{said}");
    assert_eq!(ops.report(&[String::from("task-c")]), None);
}

/// A row's parts write their files under their own task ids, so a row that
/// fanned out and never wrote itself had nothing to show for `f`.
#[rstest]
fn given_a_row_whose_child_wrote_a_file_when_the_line_reads_what_it_touched_then_the_childs_path_is_named()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("child.txt");
    std::fs::write(&path, "before").unwrap();
    let ops = Ops::new();
    let op = ops.next_op();
    std::fs::write(&path, "after").unwrap();
    ops.record_file(
        op,
        "3",
        "edit child.txt",
        path.clone(),
        Some(b"before".to_vec()),
        b"after".to_vec(),
    );

    assert_eq!(
        ops.report(&[String::from("1")]),
        None,
        "the parent row alone still sees nothing, which is why f was silent"
    );
    let said = ops
        .report(&[String::from("1"), String::from("3")])
        .expect("the line with its child said nothing");

    assert!(said.contains("child.txt"), "{said}");
}

/// A report that named only the file tools' paths sent a person looking for
/// a shell's writes on another screen. Now every name in the report is a path
/// the undo can check and put back.
#[rstest]
fn given_a_row_that_wrote_a_file_and_ran_a_command_when_it_read_what_it_touched_then_it_names_every_path_it_can_take_back()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    let shell_path = dir.path().join("shell.txt");
    std::fs::write(&path, "before").unwrap();
    let ops = Ops::new();
    let first = ops.next_op();
    std::fs::write(&path, "after").unwrap();
    ops.record_file(
        first,
        "task-a",
        "edit a.txt",
        path,
        Some(b"before".to_vec()),
        b"after".to_vec(),
    );
    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(&shell_path, "the command wrote this").unwrap();
    let after = Baseline::capture(dir.path()).unwrap();
    ops.record_shell(ops.next_op(), "task-a", "make a change", &before, &after)
        .unwrap();

    let said = ops.report(&[String::from("task-a")]).unwrap();

    assert!(
        said.contains("a.txt"),
        "the named write is missing:\n{said}"
    );
    assert!(
        said.contains("shell.txt"),
        "the shell's path is missing:\n{said}"
    );
    assert!(
        said.contains("2 file(s) touched, 1 command(s)"),
        "the count did not say what it measures:\n{said}"
    );
    assert!(
        !said.contains("may have written anywhere"),
        "the old whole-tree hedge is still on the screen:\n{said}"
    );
}

/// An op number is the ledger's own id, shared across tasks and skipped when
/// another task wrote in between. Nothing on the surface takes an op, so a
/// screen that printed the number offered a handle nobody could pull.
#[rstest]
fn given_a_row_that_wrote_twice_when_it_read_what_it_touched_then_it_sees_paths_not_ledger_ids() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("first.txt");
    let second = dir.path().join("second.txt");
    std::fs::write(&first, "before").unwrap();
    std::fs::write(&second, "before").unwrap();
    let ops = Ops::new();
    for path in [&first, &second] {
        std::fs::write(path, "after").unwrap();
        ops.record_file(
            ops.next_op(),
            "task-a",
            format!("edit {}", path.display()),
            path.clone(),
            Some(b"before".to_vec()),
            b"after".to_vec(),
        );
    }

    let said = ops.report(&[String::from("task-a")]).unwrap();

    assert!(said.contains("first.txt"), "{said}");
    assert!(said.contains("second.txt"), "{said}");
    assert!(
        !said.contains("op "),
        "the ledger's private ids are on the screen:\n{said}"
    );
}

#[rstest]
fn given_two_lines_of_work_when_one_asks_what_moved_then_it_hears_about_the_other() {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();
    std::fs::write(dir.path().join("mine.txt"), b"mine").unwrap();
    std::fs::write(dir.path().join("theirs.txt"), b"theirs").unwrap();
    ops.record_file(
        0,
        "mine",
        "write mine.txt",
        dir.path().join("mine.txt"),
        None,
        b"mine".to_vec(),
    );
    ops.record_file(
        1,
        "theirs",
        "write theirs.txt",
        dir.path().join("theirs.txt"),
        None,
        b"theirs".to_vec(),
    );

    let said = ops
        .elsewhere(&[String::from("mine")])
        .expect("nothing said");

    assert!(said.contains("theirs.txt"), "{said}");
    assert!(
        !said.contains("mine.txt"),
        "it reported its own work: {said}"
    );
    assert!(
        ops.elsewhere(&[String::from("mine"), String::from("theirs")])
            .is_none()
    );
}

#[rstest]
fn given_a_shell_row_when_another_row_asks_what_moved_then_the_shell_path_is_named() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("theirs.txt");
    let ops = Ops::new();
    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(&path, "a command wrote this").unwrap();
    let after = Baseline::capture(dir.path()).unwrap();
    let earlier = ops.next_op();
    let shell = ops.next_op();
    assert_ne!(earlier, shell);
    ops.record_shell(shell, "theirs", "write theirs.txt", &before, &after)
        .unwrap();

    let said = ops
        .elsewhere(&[String::from("mine")])
        .expect("a shell's write was invisible to another row");

    assert!(
        said.contains("theirs.txt"),
        "the other row heard only that a command ran: {said}"
    );
}

/// A linked worktree's git directory holds `HEAD` and a `commondir` pointer;
/// the refs and `packed-refs` stay in the repository it names. Reading only the
/// worktree's own directory found no head at all, so a commit made there was
/// counted as no commit and the row's badge said only that the tree moved.
#[rstest]
fn given_a_linked_worktree_when_a_command_commits_there_then_the_row_counts_one_commit() {
    let trunk = TempDir::new().unwrap();
    let branch = TempDir::new().unwrap();
    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "pearl")
            .env("GIT_AUTHOR_EMAIL", "pearl@example.com")
            .env("GIT_COMMITTER_NAME", "pearl")
            .env("GIT_COMMITTER_EMAIL", "pearl@example.com")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(trunk.path(), &["init", "-q", "--initial-branch=main"]);
    std::fs::write(trunk.path().join("a.txt"), "first").unwrap();
    git(trunk.path(), &["add", "a.txt"]);
    git(trunk.path(), &["commit", "-q", "-m", "first"]);

    let link = branch.path().join("worktree");
    let said = std::process::Command::new("git")
        .arg("-C")
        .arg(trunk.path())
        .args(["worktree", "add", "-q", "-b", "side"])
        .arg(&link)
        .output()
        .expect("git worktree add");
    assert!(
        said.status.success(),
        "git worktree add failed: {}",
        String::from_utf8_lossy(&said.stderr)
    );

    let ops = Ops::new();
    let before = Baseline::capture(&link).unwrap();
    std::fs::write(link.join("a.txt"), "second").unwrap();
    git(&link, &["add", "a.txt"]);
    git(&link, &["commit", "-q", "-m", "second"]);
    let after = Baseline::capture(&link).unwrap();
    ops.record_shell(ops.next_op(), "task-a", "commit a.txt", &before, &after)
        .unwrap();

    assert_eq!(
        ops.commits_of("task-a"),
        Some(1),
        "a commit made in a linked worktree was not counted"
    );
}

/// A workspace of submodules keeps one history per module: a commit inside
/// `pearl-agent` leaves the superproject's `HEAD` exactly where it was. Reading
/// only the root's head counted every such commit as none, so no row ever
/// wore the committed badge.
#[rstest]
fn given_a_nested_checkout_when_a_command_commits_there_then_the_row_counts_one_commit() {
    let dir = TempDir::new().unwrap();
    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "pearl")
            .env("GIT_AUTHOR_EMAIL", "pearl@example.com")
            .env("GIT_COMMITTER_NAME", "pearl")
            .env("GIT_COMMITTER_EMAIL", "pearl@example.com")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(dir.path(), &["init", "-q", "--initial-branch=main"]);
    std::fs::write(dir.path().join("root.txt"), "root").unwrap();
    git(dir.path(), &["add", "root.txt"]);
    git(dir.path(), &["commit", "-q", "-m", "root"]);

    let sub = dir.path().join("pearl-agent");
    std::fs::create_dir_all(&sub).unwrap();
    git(&sub, &["init", "-q", "--initial-branch=main"]);
    std::fs::write(sub.join("a.txt"), "first").unwrap();
    git(&sub, &["add", "a.txt"]);
    git(&sub, &["commit", "-q", "-m", "first"]);

    let ops = Ops::new();
    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(sub.join("a.txt"), "second").unwrap();
    git(&sub, &["add", "a.txt"]);
    git(&sub, &["commit", "-q", "-m", "second"]);
    let after = Baseline::capture(dir.path()).unwrap();
    ops.record_shell(ops.next_op(), "task-a", "git commit", &before, &after)
        .unwrap();

    assert_eq!(
        ops.commits_of("task-a"),
        Some(1),
        "a commit made in a nested repository was not counted"
    );
    let undone = ops.take_back("task-a").unwrap();
    assert!(
        undone.note().contains("1 commit landed since"),
        "the undo said nothing about the commit it does not reach: {:?}",
        undone.note()
    );
}

#[rstest]
fn given_a_root_checkout_when_a_command_commits_there_then_the_row_still_counts_one_commit() {
    let dir = TempDir::new().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .env("GIT_AUTHOR_NAME", "pearl")
            .env("GIT_AUTHOR_EMAIL", "pearl@example.com")
            .env("GIT_COMMITTER_NAME", "pearl")
            .env("GIT_COMMITTER_EMAIL", "pearl@example.com")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "--initial-branch=main"]);
    std::fs::write(dir.path().join("a.txt"), "first").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-q", "-m", "first"]);

    let ops = Ops::new();
    let before = Baseline::capture(dir.path()).unwrap();
    std::fs::write(dir.path().join("a.txt"), "second").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-q", "-m", "second"]);
    let after = Baseline::capture(dir.path()).unwrap();
    ops.record_shell(ops.next_op(), "task-a", "git commit", &before, &after)
        .unwrap();

    assert_eq!(ops.commits_of("task-a"), Some(1));
}

#[rstest]
fn given_only_build_output_when_another_row_asks_then_the_note_stays_silent() {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();
    for (i, rel) in [
        ".cargo-check-target/debug/build/a/fingerprint",
        ".cargo-check-target/debug/incremental/b/query-cache.bin",
    ]
    .iter()
    .enumerate()
    {
        let path = dir.path().join(rel);
        ops.record_file(
            i as u64,
            "theirs",
            "cargo check",
            path,
            None,
            b"build".to_vec(),
        );
    }

    assert!(
        ops.elsewhere(&[String::from("mine")]).is_none(),
        "a build directory was reported as another line's work"
    );
}

#[rstest]
fn given_many_changed_source_files_when_another_row_asks_then_the_note_is_bounded_and_grouped() {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();
    let mut op = 0u64;
    for i in 0..40 {
        ops.record_file(
            op,
            "theirs",
            "edit source",
            dir.path().join(format!("crates/f{i:03}.rs")),
            None,
            b"source".to_vec(),
        );
        op += 1;
    }
    for i in 0..3 {
        ops.record_file(
            op,
            "theirs",
            "edit docs",
            dir.path().join(format!("docs/d{i}.md")),
            None,
            b"docs".to_vec(),
        );
        op += 1;
    }

    let said = ops
        .elsewhere(&[String::from("mine")])
        .expect("nothing said about a whole tree of writes");

    assert!(
        said.starts_with("elsewhere in this workspace, other work changed "),
        "{said}"
    );
    assert!(
        said.contains("more under") && said.contains("crates") && said.contains("docs"),
        "the note did not summarise the rest by directory: {said}"
    );
    assert!(
        said.len() < 1_600,
        "a many-file change produced an unbounded note of {} chars",
        said.len()
    );
    assert!(
        !said.contains("f039.rs"),
        "the note still names every file instead of grouping them: {said}"
    );
}
