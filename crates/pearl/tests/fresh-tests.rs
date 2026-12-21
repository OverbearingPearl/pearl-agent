//! Stories for the file a fresh start leaves behind.
//!
//! `--fresh` appends a launch mark rather than truncating the log, so the
//! bytes of the run before it survive. Every reader begins after the newest
//! mark (ADR 23), though, so on the same file that run is gone from the
//! product while still sitting on disk. The launch keeps the file aside and
//! names it before writing the mark; the way back is then `--log <that file>`.

use pearl_core::{NodeState, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_sandbox::Network;

/// Make the story's directory its own repository, the ground a launch accepts.
fn init_repo(root: &std::path::Path) {
    let out = std::process::Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .arg(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .expect("git init");
    assert!(
        out.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

gwt! {
    given "a log that holds one row"
    when "a fresh start keeps the file before writing its mark"
    then "the row is gone from the log and still on the list of the file kept beside it" {
        let path = story.file("pearl-log.jsonl");
        let queue = Queue::new();
        queue
            .place(Request::task("the row before the mark"), Position::Last)
            .unwrap();
        {
            let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
            store.append_queue(queue.snapshot()).unwrap();
        }

        let kept = pearl_agent::keep_before_fresh(&path)
            .unwrap()
            .expect("no file was kept beside the log");

        // The fresh mark is where every reader starts: the row is gone from
        // the log it was written to.
        let fresh = pearl_agent::log(&path, false, Network::Loopback).unwrap();
        let after = Queue::new();
        pearl_agent::restore_queue(&fresh, &after).unwrap();
        assert!(
            after.view().is_empty(),
            "the fresh launch still sees the row: {:?}",
            after.view().iter().map(|node| &node.title).collect::<Vec<_>>()
        );

        // The kept file is the run before the mark, and it reads back.
        let before = Store::open(&kept).unwrap();
        let list = Queue::new();
        pearl_agent::restore_queue(&before, &list).unwrap();
        let rows = list.view();
        assert_eq!(rows.len(), 1, "the kept file does not hold the row");
        assert_eq!(rows[0].title, "the row before the mark");
        assert_eq!(
            rows[0].state,
            NodeState::Queued,
            "the row came back in a state that would spend by itself"
        );
    }
}

gwt! {
    given "a log whose run was just kept before a fresh mark"
    when "another fresh start keeps the file"
    then "the second copy is a file of its own and the first is still whole" {
        let path = story.file("pearl-log.jsonl");
        let queue = Queue::new();
        queue
            .place(Request::task("the row before the mark"), Position::Last)
            .unwrap();
        {
            let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
            store.append_queue(queue.snapshot()).unwrap();
        }

        let first = pearl_agent::keep_before_fresh(&path)
            .unwrap()
            .expect("no file was kept beside the log");
        let first_bytes = std::fs::read(&first).unwrap();

        let second = pearl_agent::keep_before_fresh(&path)
            .unwrap()
            .expect("the second keep made no file");

        assert_ne!(
            first, second,
            "the second keep reused the first copy's name"
        );
        assert_eq!(
            std::fs::read(&first).unwrap(),
            first_bytes,
            "the second keep overwrote the first copy"
        );
        assert_eq!(
            std::fs::read(&second).unwrap(),
            first_bytes,
            "the second copy does not hold the same run"
        );
    }
}

gwt! {
    given "a log named through a path that steps back"
    when "a fresh start keeps the file"
    then "the kept name is absolute and needs no stepping, so it can be typed as it is" {
        let dir = story.dir().to_path_buf();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let path = dir.join("sub").join("..").join("pearl-log.jsonl");
        std::fs::write(&path, "{\"seq\":0,\"role\":\"launch\"}\n").unwrap();

        let kept = pearl_agent::keep_before_fresh(&path)
            .unwrap()
            .expect("no file was kept beside the log");

        assert!(
            kept.is_absolute(),
            "the kept name is not absolute: {}",
            kept.display()
        );
        assert!(
            !kept.to_string_lossy().contains(".."),
            "the kept name still steps back in the reader's head: {}",
            kept.display()
        );
        let real = std::fs::canonicalize(&dir).unwrap();
        assert!(
            kept.starts_with(&real),
            "the kept file is not beside the log: {}",
            kept.display()
        );
    }
}

gwt! {
    effects(env, process);

    given "a tree with no log in it yet"
    when "a one-shot names a log that is not there"
    then "it stops and says no log is at that path, and `--fresh` is the way to start one" {
        let dir = story.dir().to_path_buf();
        init_repo(&dir);
        let log = dir.join("named.jsonl");
        story.env("PEARL_CONFIG", dir.join("config"));
        // A refusal must not reach the network: if the launch goes on, it goes
        // to a closed loopback port and says so, not to a real endpoint.
        story.env("PEARL_BASE_URL", "http://127.0.0.1:9");

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("run")
            .arg("say hello")
            .arg("--root")
            .arg(&dir)
            .arg("--log")
            .arg(&log);
        let output = story.run(command);

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "the one-shot began a conversation at a log it was only told to carry on:\nstdout: {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            stderr.contains("no log at") && stderr.contains("named.jsonl"),
            "the shell did not name the log it could not find:\nstderr: {stderr}"
        );
        assert!(
            stderr.contains("--fresh"),
            "the shell did not say how to start a conversation there:\nstderr: {stderr}"
        );
        assert!(
            !log.exists(),
            "the refused launch created the log anyway: {}",
            log.display()
        );
    }
}
