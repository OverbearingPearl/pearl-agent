//! Stories for a launch that was given the network.
//!
//! The promise is about a launch rather than about a crate: a person starts
//! pearl, and the shell it runs either reaches past this machine or does not.
//! So these stories start the binary, hand it a model that asks for one shell
//! command, and read what came back -- the refusal in one, the answer in the
//! other.
//!
//! The address the command reaches for is past this machine, and that is not
//! a preference. macOS's default already reaches this machine's own
//! addresses: Seatbelt's network filter takes `*` or `localhost` and nothing
//! else, and `localhost` covers every address the host answers on, so there
//! the other side has to be public (ADR 87). Landlock shuts every TCP
//! connection, loopback included, so there a local server is both past the
//! launch and independent of the runner's egress.
//!
//! The words that say the other side answered are returned by that side and
//! nowhere else. A phrase from the task would make the model report an answer
//! even when the command was refused, which is how these stories used to lie.
//! On Linux the local request also bypasses any proxy the runner inherited:
//! a proxy is one more thing the launch did not reach, and would turn the
//! open-launch story into a needless timeout.

#![cfg(unix)]

use pearl_gwt::gwt;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

/// The words only the local server can put into a command's output.
#[cfg(target_os = "linux")]
const LOCAL_MARKER: &str = "PEARL-OUTSIDE-OK";
/// The words only the public server can put into a command's output.
#[cfg(not(target_os = "linux"))]
const PUBLIC_MARKER: &str = "Example Domain";

/// An address past this machine, the words a command that reached it prints,
/// and the server that answers on Linux, where loopback is enough.
struct Beyond {
    site: String,
    marker: &'static str,
    served: Option<std::thread::JoinHandle<bool>>,
}

impl Beyond {
    /// The command that asks the other side for the marker.
    fn command(&self) -> String {
        #[cfg(target_os = "linux")]
        {
            // A runner-wide proxy must not swallow a loopback request. An
            // opener with no proxy map says that directly; curl's no-proxy
            // flag failed on the runner with an oversized-value error.
            format!(
                "python3 -c \"import urllib.request as u; \
                 print(u.build_opener(u.ProxyHandler({{}}))\
                 .open('{}', timeout=5).read().decode())\"",
                self.site
            )
        }
        #[cfg(not(target_os = "linux"))]
        {
            format!("curl -s -S -m 20 {}", self.site)
        }
    }
}

fn beyond() -> Beyond {
    #[cfg(target_os = "linux")]
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the other side");
        let site = format!(
            "http://{}",
            listener
                .local_addr()
                .expect("the other side has an address")
        );
        let served = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("non-blocking");
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if Instant::now() > deadline {
                    return false;
                }
                let mut socket = match listener.accept() {
                    Ok((socket, _)) => socket,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => return false,
                };
                socket.set_nonblocking(false).expect("blocking");
                socket
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .expect("a read timeout");
                let _ = read_request(&mut socket);
                let body = LOCAL_MARKER;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                return socket.write_all(response.as_bytes()).is_ok();
            }
        });
        Beyond {
            site,
            marker: LOCAL_MARKER,
            served: Some(served),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        Beyond {
            site: "https://example.com".to_string(),
            marker: PUBLIC_MARKER,
            served: None,
        }
    }
}

/// Read one request whole: a server that answers while the client is still
/// writing turns a passing story into a reset.
fn read_request(socket: &mut std::net::TcpStream) -> Vec<u8> {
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
                        let head = String::from_utf8_lossy(&request[..at]).to_lowercase();
                        for line in head.lines() {
                            if let Some(value) = line.strip_prefix("content-length:") {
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
            Err(_) => break,
        }
    }
    request
}

/// A model that asks for one shell command and then answers, over two
/// requests: the first asks for the tool, the second is the round after it
/// ran. The answer is read out of what the tool said, the way a model's is --
/// `answered` when the command came back with `marker` in it, `refused`
/// otherwise -- so what the shell prints is what the command actually did.
fn ask_then_answer(command: &str, marker: &'static str) -> (String, std::thread::JoinHandle<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the endpoint");
    let port = listener
        .local_addr()
        .expect("the endpoint has an address")
        .port();
    let call = serde_json::json!({
        "model": "deepseek-chat",
        "choices": [{"message": {
            "content": "look past this machine.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
            "tool_calls": [{
                "id": "1",
                "type": "function",
                "function": {
                    "name": "bash",
                    "arguments": serde_json::json!({ "command": command }).to_string()
                }
            }]
        }}]
    });
    let served = std::thread::spawn(move || {
        // Non-blocking with a deadline: a run that never asks twice must fail
        // the story rather than hold it open until the harness gives up.
        listener.set_nonblocking(true).expect("non-blocking");
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut asked = 0;
        loop {
            if Instant::now() > deadline {
                return false;
            }
            let mut socket = match listener.accept() {
                Ok((socket, _)) => socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(_) => return false,
            };
            socket.set_nonblocking(false).expect("blocking");
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("a read timeout");
            let request = read_request(&mut socket);
            let body = if asked == 0 {
                call.to_string()
            } else {
                let read = String::from_utf8_lossy(&request);
                let said = if read.contains(marker) {
                    "the other side answered"
                } else {
                    eprintln!("command output without the marker:\n{read}");
                    "the command was refused"
                };
                serde_json::json!({
                    "model": "deepseek-chat",
                    "choices": [{"message": {"content": said}}]
                })
                .to_string()
            };
            asked += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            if asked == 2 {
                return true;
            }
        }
    });
    (format!("http://127.0.0.1:{port}"), served)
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

#[cfg(unix)]
gwt! {
    effects(home, env, process);

    given "a task whose command has to reach past this machine"
    when "the human starts a run without the flag"
    then "the command is refused, and what the shell prints says so" {
        let beyond = beyond();
        let (endpoint, served) = ask_then_answer(&beyond.command(), beyond.marker);

        let root = story.dir().to_path_buf();
        init_repo(&root);
        let log = story.file("pearl-log.jsonl");
        story.env("PEARL_CONFIG", root.join("config"));
        story.env("PEARL_BASE_URL", &endpoint);

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("run")
            .arg("reach past this machine")
            .arg("--root")
            .arg(&root)
            .arg("--log")
            .arg(&log)
            .arg("--fresh");
        let output = story.run(command);

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "the run did not finish:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            served.join().unwrap(),
            "the model was never asked the round after the command ran:\n\
             stdout: {stdout}\nstderr: {stderr}"
        );
        assert_eq!(
            stdout.trim(),
            "the command was refused",
            "a launch nobody opened reached past this machine:\n\
             stdout: {stdout}\nstderr: {stderr}"
        );
    }
}

#[cfg(unix)]
gwt! {
    effects(home, env, process);

    given "a task whose command has to reach past this machine"
    when "the human starts a run with the flag"
    then "the command comes back with what the other side said" {
        let beyond = beyond();
        let (endpoint, served) = ask_then_answer(&beyond.command(), beyond.marker);

        let root = story.dir().to_path_buf();
        init_repo(&root);
        let log = story.file("pearl-log.jsonl");
        story.env("PEARL_CONFIG", root.join("config"));
        story.env("PEARL_BASE_URL", &endpoint);

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("--allow-network")
            .arg("run")
            .arg("reach past this machine")
            .arg("--root")
            .arg(&root)
            .arg("--log")
            .arg(&log)
            .arg("--fresh");
        let output = story.run(command);

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "the run did not finish:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            served.join().unwrap(),
            "the model was never asked the round after the command ran:\n\
             stdout: {stdout}\nstderr: {stderr}"
        );
        if let Some(other) = beyond.served {
            assert!(
                other.join().unwrap_or(false),
                "the other side was never reached:\nstdout: {stdout}\nstderr: {stderr}"
            );
        }
        assert_eq!(
            stdout.trim(),
            "the other side answered",
            "a launch the human opened could not reach past this machine:\n\
             stdout: {stdout}\nstderr: {stderr}"
        );
    }
}
