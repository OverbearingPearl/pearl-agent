//! Stories for the log: one writer, appended, resumable.

use pearl_log::{Coverage, Entry, Role, Store, view};
use rstest::{fixture, rstest};
use std::fs::OpenOptions;
use std::io::Write;
use tempfile::TempDir;

/// Given a fresh temporary directory for a log file.
#[fixture]
fn dir() -> TempDir {
    TempDir::new().unwrap()
}

#[rstest]
fn given_new_store_when_append_then_read_back_in_order(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "hello").unwrap();
    store.append(Role::Assistant, "hi").unwrap();
    let entries = store.read().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].seq, 0);
    assert_eq!(entries[1].seq, 1);
    assert_eq!(entries[1].content, "hi");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for entry in &entries {
        let at = entry.at.expect("a written record carried no time");
        assert!(
            (now - at).abs() < 60_000,
            "the stamp {at} was not near now {now}"
        );
    }
    assert!(entries[0].at <= entries[1].at, "time ran backwards");
}

/// A record written before the stamp existed still reads back: the field is
/// absent, not an error, and the entry says it has no time.
#[rstest]
fn given_a_record_without_a_stamp_when_the_log_is_read_then_it_has_no_time(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let old = "{\"seq\":0,\"role\":\"user\",\"content\":\"an old line\"}\n";
    std::fs::write(&path, old).unwrap();
    let entries = Store::open(&path).unwrap().read().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].at, None);
    assert_eq!(entries[0].content, "an old line");
}

#[rstest]
fn given_an_entry_number_when_read_then_the_whole_entry_comes_back(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "the question").unwrap();
    let whole = "the whole output\nsecond line\nthird line";
    let seq = store.append(Role::Tool, whole).unwrap();

    let found = store.entry(seq).unwrap().expect("the entry was not found");
    assert_eq!(found.seq, seq);
    assert_eq!(found.content, whole);
    assert!(
        store.entry(seq + 100).unwrap().is_none(),
        "a guessed number returned an entry"
    );
}

#[rstest]
fn given_closed_store_when_reopened_then_history_resumes(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    {
        let mut store = Store::open(&path).unwrap();
        store.append(Role::User, "before the kill").unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.read().unwrap().len(), 1);
    let seq = store.append(Role::Assistant, "after reopen").unwrap();
    assert_eq!(seq, 1);
    assert_eq!(store.read().unwrap().len(), 2);
}

#[rstest]
fn given_a_log_with_an_earlier_run_when_the_view_is_read_then_it_begins_at_the_launch() {
    let log = vec![
        Entry::new(0, Role::User, "last week's task"),
        Entry::new(1, Role::Assistant, "last week's answer"),
        Entry::new(2, Role::Launch, ""),
        Entry::new(3, Role::User, "today's task"),
    ];
    let shown = view(&log);
    assert_eq!(
        shown.len(),
        1,
        "the view carried the earlier run: {shown:?}"
    );
    assert_eq!(shown[0].content, "today's task");
}

#[rstest]
fn given_a_log_written_before_the_mark_when_the_view_is_read_then_it_holds_every_message() {
    let log = vec![
        Entry::new(0, Role::User, "an older task"),
        Entry::new(1, Role::Assistant, "an older answer"),
    ];
    assert_eq!(view(&log).len(), 2);
}

/// The queue watcher and a run append to the same file from two threads. A
/// record whose newline is a second write lets the next record land inside it,
/// and the log then opens as `malformed log line ... trailing characters` --
/// one bad line and the product will not start.
#[rstest]
fn given_two_threads_appending_at_once_when_the_log_is_read_then_no_line_is_torn(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let mut first = Store::open(&path).unwrap();
    let mut second = first.clone();
    let filler = "the line a fold keeps ".repeat(100);
    let a = std::thread::spawn(move || {
        for i in 0..200 {
            first.append(Role::User, format!("{filler}{i}")).unwrap();
        }
    });
    let b = std::thread::spawn(move || {
        for i in 0..200 {
            second
                .append(Role::Queue, format!("{{\"i\":{i}}}"))
                .unwrap();
        }
    });
    a.join().unwrap();
    b.join().unwrap();
    let read = Store::peek(&path);
    assert!(
        read.is_ok(),
        "two writers tore a line: {:?}",
        read.err().map(|e| e.to_string())
    );
    assert_eq!(read.unwrap().len(), 400);
}

/// A kill in the middle of an append leaves the record's first bytes behind and
/// no newline. Those bytes were never a record, so the open drops them rather
/// than refusing the whole log for them.
#[rstest]
fn given_a_write_cut_short_when_the_log_is_opened_then_the_rest_is_readable(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "before the kill").unwrap();
    store.append(Role::Assistant, "also before").unwrap();
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(br#"{"seq":2,"role":"user","content":"the write tha"#)
        .unwrap();
    drop(file);
    let mut store = Store::open(&path).unwrap();
    let entries = store.read().unwrap();
    assert_eq!(
        entries.len(),
        2,
        "a torn record was kept or the log refused"
    );
    assert_eq!(store.append(Role::User, "after the kill").unwrap(), 2);
}

/// A record whose bytes all landed but whose newline did not is a whole record:
/// the open writes the newline it lost instead of dropping a message that is
/// there.
#[rstest]
fn given_a_record_whose_newline_was_lost_when_the_log_is_opened_then_it_is_kept(dir: TempDir) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "before the kill").unwrap();
    let last = r#"{"seq":1,"role":"assistant","content":"the answer that landed"}"#;
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(last.as_bytes()).unwrap();
    drop(file);
    let mut store = Store::open(&path).unwrap();
    let entries = store.read().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].content, "the answer that landed");
    store.append(Role::User, "after the kill").unwrap();
    assert_eq!(store.read().unwrap().len(), 3);
}

#[rstest]
fn given_a_log_whose_last_record_is_torn_when_it_is_opened_then_it_is_refused(dir: TempDir) {
    let path = dir.path().join("l.jsonl");
    {
        let mut store = Store::open(&path).unwrap();
        store.append(Role::User, "one").unwrap();
        store.append(Role::User, "two").unwrap();
    }
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("{\"seq\":9,\"role\":\n");
    std::fs::write(&path, text).unwrap();
    assert!(matches!(
        Store::open(&path),
        Err(pearl_log::StoreError::Malformed { .. })
    ));
}

#[rstest]
fn given_a_log_whose_middle_is_unreadable_when_it_is_opened_then_the_read_refuses_it(dir: TempDir) {
    let path = dir.path().join("l.jsonl");
    {
        let mut store = Store::open(&path).unwrap();
        store.append(Role::User, "one").unwrap();
        store.append(Role::User, "two").unwrap();
        store.append(Role::User, "three").unwrap();
    }
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    lines[1] = "{\"seq\":1,\"role\":".into();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();

    let store = Store::open(&path).expect("the tail is whole, so opening is fine");
    let owners = std::collections::HashMap::new();
    assert!(matches!(
        store.read_view(None, &owners),
        Err(pearl_log::StoreError::Malformed { line: 2, .. })
    ));
}

#[rstest]
fn given_a_log_of_any_length_when_it_is_reopened_then_the_next_append_continues_the_sequence(
    dir: TempDir,
) {
    let path = dir.path().join("l.jsonl");
    let long = "a very long record. ".repeat(2_000);
    let last = {
        let mut store = Store::open(&path).unwrap();
        for i in 0..10 {
            store.append(Role::User, format!("{i} {long}")).unwrap();
        }
        store.append(Role::User, "the last one").unwrap()
    };
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.append(Role::Assistant, "after").unwrap(), last + 1);
}

#[rstest]
fn given_a_fold_that_covers_the_round_a_human_answered_in_when_the_view_is_read_then_their_words_come_back_apart(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store
        .append(Role::User, "which glyph reads as a cursor?")
        .unwrap();
    store
        .append_asked(
            "[{\"id\":\"c1\",\"function\":{\"name\":\"ask\"}}]",
            "[calling 1 tool(s)]",
        )
        .unwrap();
    store
        .append_answered(
            "c1",
            "the human has answered; their answer is the next message",
        )
        .unwrap();
    store.append(Role::User, "换一批").unwrap();
    store.append(Role::Assistant, "round two").unwrap();
    store.append(Role::Tool, "[op 0] exit 0").unwrap();
    store.append(Role::User, "cursor用I，topic换一批").unwrap();
    store.append(Role::Assistant, "round three").unwrap();
    store
        .append_fold(
            "folded: the row asked which glyph reads as a cursor and was told twice to try another batch",
            Coverage { first: 1, last: 7 },
        )
        .unwrap();
    store.append(Role::User, "17").unwrap();
    store.append(Role::Assistant, "round five").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    let spared: Vec<&str> = said.iter().map(|e| e.content.as_str()).collect();
    assert!(
        shown.iter().any(|s| s.starts_with("folded:")),
        "the summary left the view with the rounds it stands for: {shown:?}"
    );
    assert!(
        !shown.iter().any(|s| s.contains("换一批")),
        "the view kept what the summary stands for: {shown:?}"
    );
    assert_eq!(
        spared,
        vec!["换一批", "cursor用I，topic换一批"],
        "the human's turns came back out of order or not at all"
    );
}

#[rstest]
fn given_a_harness_note_a_fold_covers_when_the_view_is_read_then_it_does_not_come_back(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "do the work").unwrap();
    store
        .append(
            Role::Note,
            "elsewhere in this workspace, other work changed a.txt",
        )
        .unwrap();
    store.append(Role::Assistant, "first answer").unwrap();
    store
        .append_fold(
            "folded: the other line changed a.txt",
            Coverage { first: 1, last: 2 },
        )
        .unwrap();
    store.append(Role::Assistant, "second answer").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    let spared: Vec<&str> = said.iter().map(|e| e.content.as_str()).collect();
    assert!(
        spared.is_empty(),
        "a harness note came back as the human's words: {spared:?}"
    );
    assert!(
        !shown.iter().any(|s| s.contains("elsewhere")),
        "the folded note is still in the view: {shown:?}"
    );
    assert!(shown.iter().any(|s| s.starts_with("folded:")));
}

#[rstest]
fn given_an_old_harness_note_stored_as_user_when_a_fold_covers_it_then_it_is_not_spared(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "do the work").unwrap();
    store
        .append(
            Role::User,
            "elsewhere in this workspace, other work changed .cargo-check-target/debug/a",
        )
        .unwrap();
    store.append(Role::Assistant, "first answer").unwrap();
    store
        .append_fold(
            "folded: the other line changed a build file",
            Coverage { first: 1, last: 2 },
        )
        .unwrap();
    store.append(Role::Assistant, "second answer").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        said.is_empty(),
        "a harness note written as User was spared as human words: {said:?}"
    );
    assert!(!view.iter().any(|e| e.content.contains("elsewhere")));
}

#[rstest]
fn given_an_uncovered_old_harness_note_stored_as_user_when_the_view_is_read_then_it_is_dropped(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "do the work").unwrap();
    store
        .append(
            Role::User,
            "elsewhere in this workspace, other work changed a.txt",
        )
        .unwrap();
    store
        .append(Role::Note, "a normal note for the model")
        .unwrap();
    store.append(Role::Assistant, "answer").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        !view.iter().any(|e| e.content.contains("elsewhere")),
        "an uncovered legacy harness note rode the wire: {view:?}"
    );
    assert!(
        view.iter()
            .any(|e| e.content == "a normal note for the model"),
        "a real note was dropped with it: {view:?}"
    );
    assert!(
        said.is_empty(),
        "nothing was covered, so nothing is spared: {said:?}"
    );
}

#[rstest]
fn given_a_large_log_with_an_uncovered_old_harness_note_then_the_indexed_read_drops_it(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    let filler = "x".repeat(9 * 1024 * 1024);
    store
        .append(Role::User, format!("first task {filler}"))
        .unwrap();
    store
        .append(
            Role::User,
            "elsewhere in this workspace, other work changed a.txt",
        )
        .unwrap();
    store.append(Role::Assistant, "answer").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        !view.iter().any(|e| e.content.contains("elsewhere")),
        "the indexed read kept an uncovered legacy harness note: {} entries",
        view.len()
    );
    assert!(
        said.is_empty(),
        "nothing was covered, so nothing is spared: {said:?}"
    );
}

#[rstest]
fn given_a_view_read_when_more_records_and_a_fold_are_appended_then_the_next_read_sees_them(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "first task").unwrap();
    store.append(Role::Assistant, "first answer").unwrap();
    let owners = std::collections::HashMap::new();
    let (view, _) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert_eq!(view.len(), 2);

    store.append(Role::User, "second task").unwrap();
    let (view, _) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        view.iter().any(|e| e.content == "second task"),
        "an appended record was invisible after a cached read: {view:?}"
    );

    store
        .append_fold("folded: the first task", Coverage { first: 0, last: 1 })
        .unwrap();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(view.iter().any(|e| e.content.starts_with("folded:")));
    assert!(!view.iter().any(|e| e.content == "first task"));
    assert!(
        said.iter().any(|e| e.content == "first task"),
        "a covered human turn was lost after a cached read"
    );
}

#[rstest]
fn given_a_small_log_with_a_launch_and_a_fold_when_the_view_is_read_then_only_the_run_and_the_human_turn_come_back(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "before launch").unwrap();
    store.append(Role::Assistant, "before answer").unwrap();
    store.append_launch("net:on").unwrap();
    store.append(Role::User, "after launch").unwrap();
    store.append(Role::Assistant, "after answer").unwrap();
    store
        .append_fold(
            "folded: the run since launch",
            Coverage { first: 3, last: 4 },
        )
        .unwrap();
    store.append(Role::Assistant, "last answer").unwrap();

    let owners = std::collections::HashMap::new();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    assert!(
        !shown.iter().any(|s| s.starts_with("before")),
        "the view kept a run before the last launch: {shown:?}"
    );
    assert!(
        shown.iter().any(|s| s.starts_with("folded:")),
        "the view lost the fold summary: {shown:?}"
    );
    assert!(shown.iter().any(|s| *s == "last answer"));
    let spared: Vec<&str> = said.iter().map(|e| e.content.as_str()).collect();
    assert_eq!(
        spared,
        vec!["after launch"],
        "the covered human turn was not spared exactly once"
    );
}

#[rstest]
fn given_a_large_log_when_it_grows_then_the_indexed_view_sees_the_new_records_and_folds(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    let filler = "x".repeat(9 * 1024 * 1024);
    store
        .append(Role::User, format!("first task {filler}"))
        .unwrap();
    store.append(Role::Assistant, "first answer").unwrap();
    let owners = std::collections::HashMap::new();
    let (view, _) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert_eq!(view.len(), 2);

    store
        .append(
            Role::Note,
            "elsewhere in this workspace, other work changed a.txt",
        )
        .unwrap();
    store.append(Role::Assistant, "second answer").unwrap();
    let (view, _) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        view.iter().any(|e| e.role == Role::Note),
        "an appended note was invisible to the indexed read: {view:?}"
    );

    store
        .append_fold("folded: everything", Coverage { first: 0, last: 3 })
        .unwrap();
    store.append(Role::Assistant, "last").unwrap();
    let (view, said) = store.read_view_scoped_spared(None, &owners, None).unwrap();
    assert!(
        view.iter().any(|e| e.content.starts_with("folded:")),
        "a fold appended after the index was built was not seen: {view:?}"
    );
    assert!(!view.iter().any(|e| e.role == Role::Note));
    assert_eq!(
        said.len(),
        1,
        "the human's turn was not spared exactly once: {said:?}"
    );
}

#[rstest]
fn given_a_log_with_a_launch_when_it_is_restored_or_asked_who_said_then_only_the_new_run_answers(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    let filler = "x".repeat(9 * 1024 * 1024);
    store.append(Role::System, "ground before").unwrap();
    store.append(Role::User, format!("task {filler}")).unwrap();
    store.append_queue("{\"nodes\":{\"old\":1}}").unwrap();
    store.append(Role::Launch, "net:on").unwrap();
    store.append(Role::System, "ground after").unwrap();
    store.append(Role::User, "after launch").unwrap();
    store.append(Role::Bill, "bill-1").unwrap();
    store.append(Role::Assistant, "answer").unwrap();
    store.append_queue("{\"nodes\":{\"new\":1}}").unwrap();

    let restored = Store::read_restore_at(&path).unwrap();
    let roles: Vec<Role> = restored.iter().map(|e| e.role).collect();
    assert_eq!(
        roles,
        vec![
            Role::System,
            Role::User,
            Role::Bill,
            Role::Assistant,
            Role::Queue
        ],
        "the restore carried the wrong records: {roles:?}"
    );
    assert_eq!(restored.last().unwrap().content, "{\"nodes\":{\"new\":1}}");
    assert_eq!(
        store.contents_of(Role::Bill).unwrap(),
        vec!["bill-1".to_string()]
    );
    let mut streamed = Vec::new();
    store
        .for_each_content(Role::Bill, &mut |content| streamed.push(content))
        .unwrap();
    assert_eq!(
        streamed,
        vec!["bill-1".to_string()],
        "the streaming read did not match the collected one"
    );
    assert!(
        !store.said(Role::System, "ground before").unwrap(),
        "a system statement before the last launch was counted"
    );
    assert!(store.said(Role::System, "ground after").unwrap());
}

#[rstest]
fn given_records_written_in_another_field_order_when_bills_are_read_then_roles_still_match(
    dir: TempDir,
) {
    let path = dir.path().join("log.jsonl");
    let lines = [
        r#"{"seq":0,"role":"launch","content":"net:on"}"#,
        r#"{"seq":1,"content":"first","role":"bill"}"#,
        r#"{"content":"second","seq":2,"role":"bill"}"#,
        r#"{"seq":3,"content":"a {\"role\":\"bill\"} inside text","role":"user"}"#,
    ];
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let store = Store::open(&path).unwrap();
    let mut bills = Vec::new();
    store
        .for_each_content(Role::Bill, &mut |content| bills.push(content))
        .unwrap();
    assert_eq!(bills, vec!["first", "second"]);
}

#[rstest]
fn given_large_content_when_appended_then_it_is_packed_on_disk_and_reads_back_whole() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("log.jsonl");
    let big = "repeatable line of work\n".repeat(400);
    {
        let mut store = Store::open(&path).unwrap();
        store.append(Role::Tool, big.clone()).unwrap();
    }
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(
        raw.len() < big.len() / 2,
        "large content stayed uncompressed: {}",
        raw.len()
    );
    assert!(raw.contains("z1:"), "packed marker missing");
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read().unwrap()[0].content, big);
}

#[rstest]
fn given_short_but_repetitive_content_when_appended_then_it_is_packed_on_disk_and_reads_back_whole()
{
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("log.jsonl");
    let body = "{\"cost\":{\"up\":1234,\"down\":56,\"ms\":789,\"rounds\":1,\"cached\":987},\"note\":\"no plan\"}".repeat(8);
    assert!(body.len() >= 256 && body.len() < 1024);
    {
        let mut store = Store::open(&path).unwrap();
        store.append(Role::Bill, body.clone()).unwrap();
    }
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(
        raw.len() < body.len() / 2,
        "a few hundred bytes of bill stayed uncompressed: {}",
        raw.len()
    );
    assert!(
        raw.contains("z1:"),
        "packed marker missing under the 256-byte threshold"
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read().unwrap()[0].content, body);
}

#[rstest]
fn given_legacy_snapshots_when_compacted_then_they_are_dropped_and_later_appends_continue() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::Queue, "{\"old\":true}").unwrap();
    store.append(Role::User, "keep me").unwrap();
    let (before, after) = store.compact().unwrap();
    assert!(after < before);
    let entries = store.read().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].content, "keep me");
    let seq = store.append(Role::Assistant, "after").unwrap();
    assert_eq!(seq, entries[0].seq + 1);
    drop(store);
    assert_eq!(Store::open(&path).unwrap().read().unwrap().len(), 2);
}

/// A log with two lines interleaved on one file: the default line has folded
/// its older rounds, a submodule row ran between them, and a continuation on
/// the default line is now asking for the submodule rows.
fn cross_line_store(dir: &TempDir, indexed: bool) -> Store {
    let path = dir.path().join("log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.in_topic(Some("default".into()));
    store.in_task(Some("d1".into()));
    store.append(Role::User, "default task d1").unwrap();
    store.append(Role::Assistant, "default answer d1").unwrap();
    store.in_topic(Some("sub".into()));
    store.in_task(Some("s1".into()));
    store.append(Role::User, "sub task s1").unwrap();
    store.append(Role::Assistant, "sub answer s1").unwrap();
    store.in_task(Some("s2".into()));
    store.append(Role::User, "uninvited sub task s2").unwrap();
    store
        .append(Role::Assistant, "uninvited sub answer s2")
        .unwrap();
    store.in_topic(Some("default".into()));
    store.in_task(Some("d2".into()));
    store
        .append_fold("folded: default rounds", Coverage { first: 0, last: 5 })
        .unwrap();
    store
        .append(Role::User, "continue after submodules")
        .unwrap();
    store.append(Role::Assistant, "continued answer").unwrap();
    if indexed {
        store.in_topic(Some("other".into()));
        store.in_task(Some("other".into()));
        store
            .append(Role::Note, "x".repeat(9 * 1024 * 1024))
            .unwrap();
    }
    store
}

fn cross_line_owners() -> std::collections::HashMap<String, String> {
    [
        ("d1", "default"),
        ("d2", "default"),
        ("s1", "sub"),
        ("s2", "sub"),
        ("other", "other"),
    ]
    .into_iter()
    .map(|(task, topic)| (task.to_string(), topic.to_string()))
    .collect()
}

#[rstest]
#[case(false)]
#[case(true)]
fn given_a_cross_line_task_in_the_allowed_set_when_a_fold_covers_it_then_it_comes_back_whole(
    #[case] indexed: bool,
    dir: TempDir,
) {
    let store = cross_line_store(&dir, indexed);
    let owners = cross_line_owners();
    let allowed: std::collections::HashSet<String> =
        ["d1", "d2", "s1"].into_iter().map(str::to_string).collect();
    let (view, said) = store
        .read_view_scoped_spared(Some("default"), &owners, Some(&allowed))
        .unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    assert!(
        shown.contains(&"sub task s1"),
        "the allowed submodule row was dropped: {shown:?}"
    );
    assert!(
        shown.contains(&"sub answer s1"),
        "a fold on the default line swallowed the submodule answer: {shown:?}"
    );
    assert!(
        shown.contains(&"folded: default rounds"),
        "the default line's own fold went missing: {shown:?}"
    );
    assert!(
        shown.contains(&"continue after submodules"),
        "the continuation's own words went missing: {shown:?}"
    );
    assert!(
        !shown.iter().any(|s| s.contains("uninvited")),
        "a task outside the allowed set reached the view: {shown:?}"
    );
    assert!(
        !shown.iter().any(|s| s.contains("default answer d1")),
        "the default line's covered answer was not folded: {shown:?}"
    );
    assert!(
        said.iter().any(|e| e.content == "default task d1"),
        "the folded human turn was not spared: {said:?}"
    );
}

#[rstest]
fn given_an_allowed_set_without_a_cross_line_task_when_the_view_is_read_then_it_is_dropped(
    dir: TempDir,
) {
    let store = cross_line_store(&dir, false);
    let owners = cross_line_owners();
    let allowed: std::collections::HashSet<String> =
        ["d1", "d2"].into_iter().map(str::to_string).collect();
    let (view, _) = store
        .read_view_scoped_spared(Some("default"), &owners, Some(&allowed))
        .unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    assert!(
        !shown.iter().any(|s| s.contains("sub ")),
        "a task outside the allowed set reached the view: {shown:?}"
    );
}

#[rstest]
fn given_no_allowed_set_when_a_cross_line_task_exists_then_topic_isolation_still_drops_it(
    dir: TempDir,
) {
    let store = cross_line_store(&dir, false);
    let owners = cross_line_owners();
    let (view, _) = store
        .read_view_scoped_spared(Some("default"), &owners, None)
        .unwrap();
    let shown: Vec<&str> = view.iter().map(|e| e.content.as_str()).collect();
    assert!(
        !shown.iter().any(|s| s.contains("sub answer s1")),
        "an unscoped read carried another line's conversation: {shown:?}"
    );
    assert!(
        shown
            .iter()
            .any(|s| s.contains("continue after submodules")),
        "the default line's own words were dropped: {shown:?}"
    );
}
