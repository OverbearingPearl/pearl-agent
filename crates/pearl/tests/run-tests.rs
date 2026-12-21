//! Stories for the one-shot run as the shell runs it.
//!
//! `pearl run` is the path a person takes when there is one thing to do and
//! no screen to say it on. Its pieces were covered -- the arguments by
//! `plan-tests`, the answer by `oneshot-tests`, what it leaves behind by
//! `keep-tests` -- but nothing started the binary and read what it printed.
//! A mode that stops at the first unanswered call, or that prints the bill
//! where the answer should be, passed every one of those stories.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;
use pearl_log::Store;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

/// A server that answers one request with `content`, and no tool calls.
///
/// The address is handed back before the request arrives, because the process
/// under test needs it in its environment. The handle says whether a request
/// ever reached the socket: a run that failed before asking has a different
/// explanation from one that asked and was refused.
fn answer_twice(content: &'static str) -> (String, std::thread::JoinHandle<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        for reply in [content] {
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if Instant::now() > deadline {
                            return false;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return false,
                }
            };
            // The listener is non-blocking so that a process that never asks
            // cannot hang the story; the socket it accepts must not inherit it.
            // On Windows an accepted socket keeps the listener's mode, so the
            // first read returns WouldBlock before the request has arrived; the
            // server answers an empty request and the client reports a bad
            // error: the story failed on the platform, not in the product.
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();

            // Read the request before answering it: a server that closes while
            // the client is still writing turns a passing story into a reset.
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            let mut headers_end = None;
            let mut length = 0;
            loop {
                match socket.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        request.extend_from_slice(&buffer[..n]);
                        if headers_end.is_none() {
                            if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                                headers_end = Some(at + 4);
                                let head = String::from_utf8_lossy(&request[..at]);
                                for line in head.lines() {
                                    let lower = line.to_ascii_lowercase();
                                    if let Some(value) = lower.strip_prefix("content-length:") {
                                        length = value.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                        if let Some(at) = headers_end {
                            if request.len() >= at + length {
                                break;
                            }
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        if Instant::now() > deadline {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            let body = serde_json::json!({
                "model": "deepseek-chat",
                "choices": [{"message": {"content": reply}}]
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
        }
        true
    });
    (format!("http://127.0.0.1:{port}"), answer)
}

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
    effects(home, env, process);

    given "a repository, and a model that answers in one line"
    when "the human runs one task from the shell"
    then "the shell prints that line, not the bill, and the log keeps the finished row" {
        let (endpoint, served) = answer_twice("hello from the local endpoint");

        let root = story.dir().to_path_buf();
        init_repo(&root);
        let log = story.file("pearl-log.jsonl");
        story.env("PEARL_CONFIG", root.join("config"));
        story.env("PEARL_BASE_URL", &endpoint);

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("run")
            .arg("say hello")
            .arg("--root")
            .arg(&root)
            .arg("--log")
            .arg(&log)
            // The log is named and not there yet: this launch is the one that
            // begins the conversation, so it says so.
            .arg("--fresh");
        let output = story.run(command);

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "the one-shot run failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            served.join().unwrap(),
            "no request reached the endpoint; the shell said:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_eq!(
            stdout.trim(),
            "hello from the local endpoint",
            "the shell printed something other than the answer:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            !stdout.contains('$'),
            "the shell printed a bill where the answer should be:\nstdout: {stdout}"
        );

        // The launch that ran and the launch that reads are two processes:
        // the one that held the log has to let go before the next opens it.
        let reopened = Store::open(&log).unwrap();
        let list = Queue::new();
        pearl_agent::restore_queue(&reopened, &list).unwrap();

        let rows = list.view();
        let row = rows
            .iter()
            .find(|node| node.title == "say hello")
            .expect("the row the run worked through is not on the list");
        assert_eq!(
            row.state,
            NodeState::Done,
            "the row did not settle where the shell could find it"
        );
        assert_eq!(
            pearl_agent::spoken(&list, row.id).as_deref(),
            Some("hello from the local endpoint"),
            "the list carries the row without carrying its answer"
        );
    }
}
