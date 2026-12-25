//! Given-When-Then stories for the sandbox, executed for real on each OS.
//!
//! These are not cross-compile checks: each story spawns a confined process and
//! asserts what it could and could not touch. CI runs them on macOS, Linux and
//! Windows, so the confinement is proved where it actually runs.
//!
//! Every command names its target relative to the workspace, because the
//! sandbox sets the working directory to the workspace and a relative name
//! needs no quoting. A quoted absolute path would have to survive two parsers
//! (the command line and the shell), and a test that fights its own quoting
//! proves nothing about confinement.

use pearl_sandbox::{self as sandbox, Network, Policy, Sink, spawn};
use rstest::rstest;
use tempfile::TempDir;

/// Whether a denial seen from here would be this crate's boundary at all.
///
/// ADR 128: a spawn that finds `PEARL_CONFINED` applies no second boundary and
/// runs the program unconfined, because the outer boundary already covers it.
/// `make test` run inside a row's own sandbox is such a process, and there a
/// read-only write lands -- not because the profile allows it, but because
/// nothing confined it. A story that asserts a denial says so and skips; the
/// unconfined runner is where confinement is proved.
fn proving_confinement() -> bool {
    if sandbox::already_confined() {
        eprintln!(
            "skipped: this test process is already confined (PEARL_CONFINED), \
             so a spawn here applies no second boundary (ADR 128)"
        );
        return false;
    }
    true
}

/// A shell command that writes `text` into `target`, as (program, args) per OS.
fn write_cmd(target: &str, text: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        (
            String::from("cmd"),
            vec![String::from("/C"), format!("echo {text}> {target}")],
        )
    } else {
        (
            String::from("sh"),
            vec![
                String::from("-c"),
                format!("printf %s '{text}' > '{target}'"),
            ],
        )
    }
}

/// Run `command` in the platform's own shell, from `root`, and wait.
fn run_shell(command: &str, policy: Policy, network: Network, root: &str) -> Option<i32> {
    let (program, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let mut child = spawn(
        program,
        &[flag.into(), command.into()],
        policy,
        network,
        root,
        Sink::None,
    )
    .expect("spawn");
    child.wait_code().expect("wait")
}

/// Run `command` with its words kept, and wait: the refusal has to be read.
fn run_shell_saying(
    command: &str,
    policy: Policy,
    root: &str,
    said: &std::path::Path,
) -> Option<i32> {
    run_shell_saying_net(command, policy, Network::Loopback, root, said)
}

/// Run `command` under `network` with its words kept, and wait.
fn run_shell_saying_net(
    command: &str,
    policy: Policy,
    network: Network,
    root: &str,
    said: &std::path::Path,
) -> Option<i32> {
    let (program, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let mut child = spawn(
        program,
        &[flag.into(), command.into()],
        policy,
        network,
        root,
        Sink::File(said),
    )
    .expect("spawn");
    child.wait_code().expect("wait")
}

/// A scratch file's name relative to the workspace. The workspace sits
/// directly under the temp dir, so `..` names the scratch root without a path
/// that would have to survive two parsers.
fn scratch(relative: &str) -> String {
    if cfg!(windows) {
        format!("..\\{relative}")
    } else {
        format!("../{relative}")
    }
}

/// Spawn the command under `policy` with `root` as the workspace, and wait.
fn run(target: &str, text: &str, policy: Policy, root: &str) {
    let (program, args) = write_cmd(target, text);
    let mut child = sandbox::spawn(
        &program,
        &args,
        policy,
        Network::Loopback,
        root,
        sandbox::Sink::None,
    )
    .expect("spawn");
    child.wait_code().expect("wait");
}

#[test]
fn given_workspace_write_when_writing_inside_root_then_the_file_lands() {
    let root = TempDir::new().unwrap();
    let root_str = root.path().to_str().unwrap();
    run("inside.txt", "hello", Policy::WorkspaceWrite, root_str);
    let written = std::fs::read_to_string(root.path().join("inside.txt"))
        .expect("a write inside the workspace must succeed");
    assert_eq!(written.trim_end(), "hello");
}

#[test]
fn given_workspace_write_when_writing_outside_root_then_the_write_is_denied() {
    if !proving_confinement() {
        return;
    }
    let root = TempDir::new().unwrap();
    let root_str = root.path().to_str().unwrap();
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .expect("a home");
    let escape = format!(".pearl-escape-{}.txt", std::process::id());
    let outside = std::path::Path::new(&home).join(&escape);
    let target = outside.to_string_lossy().replace('\\', "/");
    run(&target, "nope", Policy::WorkspaceWrite, root_str);
    let landed = outside.exists();
    if landed {
        let _ = std::fs::remove_file(&outside);
    }
    assert!(
        !landed,
        "a write outside the workspace must be confined away"
    );
}

#[test]
fn given_read_only_when_writing_inside_root_then_the_write_is_denied() {
    if !proving_confinement() {
        return;
    }
    let root = TempDir::new().unwrap();
    let root_str = root.path().to_str().unwrap();
    run("readonly.txt", "nope", Policy::ReadOnly, root_str);
    assert!(
        !root.path().join("readonly.txt").exists(),
        "read-only must deny even a write inside the workspace"
    );
}

#[test]
fn given_full_policy_when_writing_inside_root_then_the_file_lands() {
    let root = TempDir::new().unwrap();
    let root_str = root.path().to_str().unwrap();
    run("full.txt", "free", Policy::Full, root_str);
    assert!(
        root.path().join("full.txt").exists(),
        "full policy runs as the user"
    );
}

/// Run a command and keep what it said, so a refusal is a sentence rather
/// than a number: the exit code alone cannot say which half of a two-part
/// command failed.
fn capture_shell(
    command: &str,
    policy: Policy,
    root: &str,
    capture: &std::path::Path,
) -> Option<i32> {
    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/C".to_string(), command.to_string()])
    } else {
        ("sh", vec!["-c".to_string(), command.to_string()])
    };
    let mut child = pearl_sandbox::spawn(
        program,
        &args,
        policy,
        Network::Loopback,
        root,
        pearl_sandbox::Sink::File(capture),
    )
    .unwrap();
    child.wait_code().unwrap()
}

#[rstest]
fn given_a_temp_script_when_the_agent_runs_it_then_it_runs() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let script = std::env::temp_dir().join(if cfg!(windows) {
        "pearl-scratch-probe.cmd"
    } else {
        "pearl-scratch-probe.sh"
    });
    let path = script.display();
    let command = if cfg!(windows) {
        format!("echo @echo off> {path} && echo echo scratch-ok>> {path} && call {path}")
    } else {
        format!("printf 'exit 0\\n' > {path} && sh {path}")
    };
    let capture = dir.path().join("scratch-report.txt");
    let code = capture_shell(&command, Policy::WorkspaceWrite, root, &capture);
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    let _ = std::fs::remove_file(&script);
    assert_eq!(
        code,
        Some(0),
        "the agent could not run a temp script: {command} said {said:?}"
    );
}

#[rstest]
fn given_a_temp_log_when_the_agent_appends_to_it_then_it_is_written() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let log = std::env::temp_dir().join("pearl-scratch-probe.log");
    let _ = std::fs::remove_file(&log);
    let probe = scratch("pearl-scratch-probe.log");
    let command = format!("echo one >> {probe} && echo two >> {probe}");
    let capture = dir.path().join("scratch-report.txt");
    let code = run_shell_saying(&command, Policy::WorkspaceWrite, root, &capture);
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    assert_eq!(
        code,
        Some(0),
        "a temp log could not be appended to: {command} said {said:?}"
    );
    assert_eq!(
        text.lines().count(),
        2,
        "a temp log could not be appended to: {command} said {said:?}"
    );
}

#[rstest]
fn given_a_read_only_policy_when_a_temp_write_is_tried_then_it_is_still_refused() {
    if !proving_confinement() {
        return;
    }
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let target = std::env::temp_dir().join("pearl-scratch-readonly.txt");
    let _ = std::fs::remove_file(&target);
    let command = format!("echo x > {}", scratch("pearl-scratch-readonly.txt"));
    let _ = run_shell(&command, Policy::ReadOnly, Network::Loopback, root);
    assert!(!target.exists(), "read-only allowed a scratch write");
}

#[rstest]
fn given_the_scratch_roots_when_they_are_listed_then_the_temp_dir_is_among_them() {
    let roots = pearl_sandbox::scratch_dirs();
    let tmp = std::env::temp_dir();
    let canonical = std::fs::canonicalize(&tmp).unwrap_or(tmp);
    assert!(
        roots.iter().any(|r| std::fs::canonicalize(r)
            .map(|c| c == canonical)
            .unwrap_or(false)),
        "the system temp dir was not a scratch root: {roots:?}"
    );
}

#[rstest]
#[case::workspace_write(Policy::WorkspaceWrite)]
#[cfg_attr(not(windows), case::read_only(Policy::ReadOnly))]
fn given_a_command_that_throws_its_errors_away_when_it_runs_then_it_still_runs(
    #[case] policy: Policy,
) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let command = if cfg!(windows) {
        String::from("echo kept 2>NUL && echo also")
    } else {
        String::from("echo kept 2>/dev/null && echo also >/dev/null && echo after")
    };
    let said = dir.path().join("said.txt");
    let code = run_shell_saying(&command, policy, root, &said);
    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert_eq!(
        code,
        Some(0),
        "a command writing to the null device was refused: {command:?} said {words:?}"
    );
}

#[test]
fn given_a_capture_when_the_shell_cannot_read_the_command_then_it_says_so_in_the_capture() {
    let root = TempDir::new().unwrap();
    let capture = root.path().join("said.txt");
    let args = vec!["-c".to_string(), "echo )".to_string()];
    let mut child = sandbox::spawn(
        "sh",
        &args,
        Policy::Full,
        Network::Loopback,
        root.path().to_str().unwrap(),
        Sink::File(&capture),
    )
    .expect("spawn");
    child.wait_code().expect("wait");
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    assert!(
        said.to_lowercase().contains("syntax error"),
        "the capture held {said:?}"
    );
}

#[test]
fn given_a_capture_when_a_command_speaks_then_the_words_land_in_it() {
    let root = TempDir::new().unwrap();
    let capture = root.path().join("said.txt");
    let args = vec!["-c".to_string(), "echo hello; echo oops >&2".to_string()];
    let mut child = sandbox::spawn(
        "sh",
        &args,
        Policy::Full,
        Network::Loopback,
        root.path().to_str().unwrap(),
        Sink::File(&capture),
    )
    .expect("spawn");
    child.wait_code().expect("wait");
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    assert!(said.contains("hello"), "stdout was not captured: {said:?}");
    assert!(said.contains("oops"), "stderr was not captured: {said:?}");
}

#[rstest]
fn given_a_command_that_says_something_when_it_runs_then_the_capture_holds_it() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let said = dir.path().join("said.txt");
    let code = run_shell_saying("echo said-and-done", Policy::ReadOnly, root, &said);
    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert_eq!(code, Some(0), "the command did not run: {words:?}");
    assert!(
        words.contains("said-and-done"),
        "the capture did not keep the words: {words:?}"
    );
}

#[test]
fn given_read_only_when_a_write_is_refused_then_the_words_are_read_as_the_sandbox() {
    if !proving_confinement() {
        return;
    }
    let root = TempDir::new().unwrap();
    let capture = root.path().join("said.txt");
    let (program, args) = write_cmd("inside.txt", "x");
    let mut child = sandbox::spawn(
        &program,
        &args,
        Policy::ReadOnly,
        Network::Loopback,
        root.path().to_str().unwrap(),
        Sink::File(&capture),
    )
    .expect("spawn");
    let code = child.wait_code().expect("wait");
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    assert_ne!(
        code,
        Some(0),
        "a read-only policy let a write land: {said:?}"
    );
    assert!(
        sandbox::refusal(Policy::ReadOnly, &said).is_some(),
        "the refusal was not recognised, so nobody can be told about it: {said:?}"
    );
}

#[test]
fn given_a_reading_of_the_words_when_no_path_precedes_them_then_no_refusal_is_named() {
    for prose in [
        "the message says: Operation not permitted\n",
        "- refusals arrive as `Permission denied` on some systems\n",
        "note: Read-only file system\n",
    ] {
        assert!(
            sandbox::refusal(Policy::WorkspaceWrite, prose).is_none(),
            "prose was read as a refusal: {prose:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn given_a_localized_windows_refusal_when_it_is_read_then_it_is_named() {
    assert_eq!(
        sandbox::refusal(Policy::ReadOnly, "拒绝访问。\n"),
        Some("拒绝访问")
    );
    assert_eq!(
        sandbox::refused(Policy::ReadOnly, "io: 拒绝访问。 (os error 5)"),
        Some("拒绝访问")
    );
    assert_eq!(
        sandbox::refusal(Policy::ReadOnly, "アクセスが拒否されました。\n"),
        Some("アクセスが拒否されました")
    );
}

#[cfg(windows)]
#[test]
fn given_a_windows_backslash_path_before_a_refusal_when_it_is_read_then_it_is_named() {
    let said = sandbox::refusal(
        Policy::WorkspaceWrite,
        "cmd: C:\\work\\out: Access is denied\n",
    );
    assert_eq!(said, Some("Access is denied"));
}

#[test]
fn given_a_line_in_the_shells_shape_when_it_is_read_then_the_refusal_is_named() {
    let said = sandbox::refusal(
        Policy::WorkspaceWrite,
        "sh: /etc/hosts: Operation not permitted\n",
    );
    assert_eq!(said, Some("Operation not permitted"));
}

#[test]
fn given_workspace_write_when_the_write_lands_then_nothing_is_read_as_a_refusal() {
    let root = TempDir::new().unwrap();
    let capture = root.path().join("said.txt");
    let (program, args) = write_cmd("inside.txt", "x");
    let mut child = sandbox::spawn(
        &program,
        &args,
        Policy::WorkspaceWrite,
        Network::Loopback,
        root.path().to_str().unwrap(),
        Sink::File(&capture),
    )
    .expect("spawn");
    let code = child.wait_code().expect("wait");
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    assert_eq!(code, Some(0), "a write inside the root failed: {said:?}");
    assert!(
        sandbox::refusal(Policy::WorkspaceWrite, &said).is_none(),
        "a write that landed was called a refusal: {said:?}"
    );
}

#[rstest]
fn given_a_confined_command_when_it_is_run_twice_then_both_start_and_exit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let (program, flag, command) = if cfg!(windows) {
        ("cmd", "/C", "rem")
    } else {
        ("sh", "-c", "true")
    };
    let mut took = Vec::new();
    for _ in 0..2 {
        let start = std::time::Instant::now();
        let mut child = spawn(
            program,
            &[flag.into(), command.into()],
            Policy::WorkspaceWrite,
            Network::Loopback,
            root,
            Sink::None,
        )
        .expect("spawn");
        let code = child.wait_code().expect("wait");
        assert_eq!(code, Some(0), "a confined command did not run");
        took.push(start.elapsed());
    }
    eprintln!("confined start: first {:?}, second {:?}", took[0], took[1]);
}

/// The agent's shell runs the programs a Unix-shaped command line names:
/// `cat`, `grep`, `sed`. On Unix each is a native program and reads the file.
#[rstest]
#[cfg(not(windows))]
fn given_a_confined_command_when_it_runs_cat_then_it_reads_the_file() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    std::fs::write(dir.path().join("work.txt"), "the words of the file\n").expect("write");
    let said = dir.path().join("cat-report.txt");
    let code = run_shell_saying("cat work.txt", Policy::WorkspaceWrite, root, &said);
    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert_eq!(
        code,
        Some(0),
        "a confined command could not run cat: {words:?}"
    );
    assert!(words.contains("the words of the file"), "{words:?}");
}

/// On Windows those same programs are built against MSYS, whose runtime wants
/// named kernel objects an AppContainer does not grant: the program dies in
/// the loader, before its first byte, with an exit code and no words. The
/// sandbox's promise is that such a death is recognisable, so the report can
/// name it instead of printing a number nobody can read (ADR 19).
#[rstest]
#[cfg(windows)]
fn given_a_program_the_container_cannot_start_when_it_dies_then_the_code_is_one_the_words_name() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    std::fs::write(dir.path().join("work.txt"), "the words of the file\n").expect("write");
    let said = dir.path().join("cat-report.txt");
    let code = run_shell_saying("cat work.txt", Policy::WorkspaceWrite, root, &said);
    let words = std::fs::read_to_string(&said).unwrap_or_default();
    if code == Some(0) {
        assert!(words.contains("the words of the file"), "{words:?}");
        return;
    }
    assert!(
        sandbox::startup_refusal(code.unwrap_or(0)).is_some(),
        "cat died with {code:?} and no words, and nothing names that death: {words:?}"
    );
}

/// A program the Windows loader ends leaves an empty capture and a number.
/// The human reads the report, not the number, so the report has to say that
/// the program never started and what to run instead.
#[rstest]
fn given_a_loader_exit_code_when_the_refusal_is_read_then_the_program_that_never_started_is_named()
{
    let said = sandbox::startup_refusal(-1073741502).expect("a loader code is a refusal");
    assert!(said.contains("never started"), "{said}");
    assert!(said.contains("0xC0000142"), "{said}");
    assert!(
        said.contains("type"),
        "the words name what to run instead: {said}"
    );
    assert_eq!(
        sandbox::startup_refusal(1),
        None,
        "an ordinary failure is the command's own"
    );
    assert_eq!(sandbox::startup_refusal(0), None);
}

/// The agent's shell runs programs that live outside the workspace: `git`,
/// `cargo`, a compiler. An AppContainer touches nothing it was not granted,
/// so a command naming one of those is a question about the read grants and
/// not about the command.
#[rstest]
fn given_a_command_that_runs_a_program_outside_the_root_when_it_runs_then_it_starts() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let command = "git --version";
    let capture = dir.path().join("outside-report.txt");
    let code = run_shell_saying(command, Policy::WorkspaceWrite, root, &capture);
    let said = std::fs::read_to_string(&capture).unwrap_or_default();
    if code != Some(0) {
        let bare = dir.path().join("outside-bare.txt");
        let loose = run_shell_saying(command, Policy::Full, root, &bare);
        let loose_said = std::fs::read_to_string(&bare).unwrap_or_default();
        panic!(
            "a program outside the root did not start: {command} exited {code:?} saying {said:?}; \
             unconfined it exited {loose:?} saying {loose_said:?}"
        );
    }
    assert!(
        said.contains("git version"),
        "the program ran but its words were not read: {said:?}"
    );
}

/// A grant is a descriptor on the disk, and something else can take it away:
/// a cleanup tool, a reset of the folder's permissions, a restore of an older
/// copy. Reading the descriptor before writing it means the machine's answer
/// is asked for again, instead of a cache in this process believing a grant
/// the machine no longer has.
#[cfg(windows)]
#[rstest]
fn given_a_grant_the_machine_lost_when_a_command_runs_then_the_file_is_written_again() {
    let root = TempDir::new().unwrap();
    let root_str = root.path().to_str().unwrap();
    let kept = root.path().join("kept.txt");
    std::fs::write(&kept, "").unwrap();

    run_shell(
        "echo one>> kept.txt",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root_str,
    );
    let first = std::fs::read_to_string(&kept).unwrap();
    assert!(
        first.contains("one"),
        "the first write did not land: {first}"
    );

    let reset = std::process::Command::new("icacls")
        .arg(root_str)
        .arg("/reset")
        .arg("/T")
        .output()
        .expect("icacls");
    assert!(
        reset.status.success(),
        "the story could not take the grant away: {}",
        String::from_utf8_lossy(&reset.stderr)
    );

    run_shell(
        "echo two>> kept.txt",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root_str,
    );
    let second = std::fs::read_to_string(&kept).unwrap();
    assert!(
        second.contains("two"),
        "the grant was not written again after the machine lost it: {second}"
    );
}

/// A workspace is a tree a person actually has, and granting it write means
/// a descriptor for every object already in it. Ten thousand files is a
/// small repository; a first command that takes ten seconds on one is a
/// command the human has already given up on, and a second that takes two is
/// a session that is running the walk again.
#[cfg(windows)]
#[rstest]
fn given_a_workspace_of_ten_thousand_files_when_a_command_runs_then_it_answers_in_seconds() {
    let root = TempDir::new().unwrap();
    for i in 0..10_000 {
        std::fs::write(root.path().join(format!("f{i}.txt")), "x").unwrap();
    }
    let root_str = root.path().to_str().unwrap();
    let first = std::time::Instant::now();
    run_shell(
        "echo one",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root_str,
    );
    assert!(
        first.elapsed() < std::time::Duration::from_secs(60),
        "the first command in a ten thousand file workspace took {:?}",
        first.elapsed()
    );
    let second = std::time::Instant::now();
    run_shell(
        "echo two",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root_str,
    );
    assert!(
        second.elapsed() < std::time::Duration::from_secs(5),
        "the second command took {:?}, so the tree was walked again",
        second.elapsed()
    );
}

/// A command that binds a loopback port, in the one language every CI runner
/// has and no project has to install.
#[cfg(unix)]
fn binds_a_port() -> String {
    String::from(
        "python3 -c \"import socket;s=socket.socket();s.bind(('127.0.0.1',0));print('bound')\"",
    )
}

/// The network a story that binds a port runs under.
///
/// Landlock cannot name an address, only a port or nothing at all (ADR 87),
/// so on Linux a launch nobody opened refuses even the loopback and this
/// story runs under the flag there. macOS says what ADR 55 promised, so the
/// default is enough.
#[cfg(unix)]
fn port_network() -> Network {
    if cfg!(target_os = "linux") {
        Network::Any
    } else {
        Network::Loopback
    }
}

/// A run is often asked to make the project's own tests pass, and a test that
/// brings a server up binds a port. The refusal this story used to meet was
/// `PermissionError: [Errno 1] Operation not permitted`, which names nothing
/// a person could act on. On Linux it takes `--allow-network`, which is the
/// price of a kernel that cannot say "this machine only".
#[rstest]
#[cfg(unix)]
fn given_a_confined_command_when_it_binds_a_loopback_port_then_it_is_answered() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();

    let code = run_shell(
        &binds_a_port(),
        Policy::WorkspaceWrite,
        port_network(),
        root,
    );

    assert_eq!(
        code,
        Some(0),
        "a confined run cannot bind 127.0.0.1, so a project's own tests cannot run inside one"
    );
}

/// A directory outside both the write root and the scratch roots. `TempDir`
/// gives neither: `$TMPDIR` is granted to every confined command as scratch, so
/// a repository built there would be writable before the rule that names
/// repositories and the story would prove nothing. `CARGO_TARGET_TMPDIR` is
/// inside the project and outside the temporary directory.
#[cfg(unix)]
fn loose(name: &str) -> std::path::PathBuf {
    let base = std::env::var_os("CARGO_TARGET_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp")
        });
    let dir = base.join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

#[cfg(unix)]
fn git(dir: &std::path::Path, args: &[&str]) {
    let out = pearl_sandbox::git_command()
        .current_dir(dir)
        .args([
            "-c",
            "user.email=a@b",
            "-c",
            "user.name=a",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .expect("git is needed for this story");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `git init --separate-git-dir` gives a checkout the shape a submodule has:
/// the tree is here, the repository is somewhere else, and `.git` is a one-line
/// pointer. It needs no submodule plumbing and no second repository.
///
/// A commit writes the index, the message, the objects, the refs and the
/// reflog in that directory. Until the write root named it too, a row could
/// read the repository and not commit to it, which is the one thing a
/// repository is for.
#[rstest]
#[cfg(unix)]
fn given_a_tree_whose_repository_lives_outside_it_when_a_command_commits_then_the_commit_lands() {
    let tree = TempDir::new().unwrap();
    let outside = loose("repository-outside");
    let repo = outside.join("the.git");
    let init = format!(
        "git init -q -b main --separate-git-dir '{}' .",
        repo.display()
    );
    assert!(
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&init)
            .current_dir(tree.path())
            .status()
            .expect("git init")
            .success(),
        "the shape could not be built"
    );
    assert!(
        tree.path().join(".git").is_file(),
        "the repository is meant to be a pointer, not a directory"
    );

    let root = tree.path().to_str().unwrap();
    let code = run_shell(
        "printf one > a.txt && git -c user.email=a@b -c user.name=a add a.txt \
         && git -c user.email=a@b -c user.name=a commit -qm first",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root,
    );

    assert_eq!(
        code,
        Some(0),
        "a confined command cannot commit in the tree's own repository when that \
         repository lives outside the tree"
    );
    let log = pearl_sandbox::git_command()
        .args(["-C", root, "log", "--format=%s"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("first"),
        "the commit is not in the history"
    );
}

/// The case the row actually hit: pearl launched in a superproject, the work
/// inside a submodule, and the submodule's objects in the superproject's
/// `.git/modules/...`. The write root names the superproject, so the submodule
/// repository has to be found from the gitlinks the superproject records.
#[rstest]
#[cfg(unix)]
fn given_a_submodule_whose_repository_lives_outside_the_tree_when_a_command_commits_in_it_then_the_commit_lands()
 {
    let tree = TempDir::new().unwrap();
    let outside = loose("submodule-outside");
    let child = tree.path().join("child");
    std::fs::create_dir(&child).unwrap();
    let init = format!(
        "git init -q -b main --separate-git-dir '{}' .",
        outside.join("child.git").display()
    );
    assert!(
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&init)
            .current_dir(&child)
            .status()
            .expect("git init")
            .success()
    );
    std::fs::write(child.join("c.txt"), "one").unwrap();
    git(&child, &["add", "c.txt"]);
    git(&child, &["commit", "-qm", "first"]);
    git(tree.path(), &["init", "-q", "-b", "main"]);
    git(tree.path(), &["add", "child"]);
    git(tree.path(), &["commit", "-qm", "the child"]);

    let root = tree.path().to_str().unwrap();
    let code = run_shell(
        "cd child && printf two >> c.txt && git -c user.email=a@b -c user.name=a add c.txt \
         && git -c user.email=a@b -c user.name=a commit -qm second",
        Policy::WorkspaceWrite,
        Network::Loopback,
        root,
    );

    assert_eq!(
        code,
        Some(0),
        "a confined command cannot commit inside a submodule: its repository is \
         outside the tree pearl was launched in"
    );
    let log = pearl_sandbox::git_command()
        .args(["-C", child.to_str().unwrap(), "log", "--format=%s"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("second"),
        "the commit is not in the submodule's history"
    );
}

/// The list is the repositories this tree is part of, not every repository
/// nearby: a sibling checkout of the same machine must not become writable
/// because this one has a submodule.
#[rstest]
#[cfg(unix)]
fn given_a_tree_with_a_submodule_when_its_repositories_are_listed_then_only_its_own_are() {
    let tree = TempDir::new().unwrap();
    let outside = loose("listed-outside");
    let elsewhere = TempDir::new().unwrap();
    std::fs::create_dir(elsewhere.path().join("sibling")).unwrap();
    git(&elsewhere.path().join("sibling"), &["init", "-q"]);

    let child = tree.path().join("child");
    std::fs::create_dir(&child).unwrap();
    let init = format!(
        "git init -q -b main --separate-git-dir '{}' .",
        outside.join("child.git").display()
    );
    assert!(
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&init)
            .current_dir(&child)
            .status()
            .expect("git init")
            .success()
    );
    std::fs::write(child.join("c.txt"), "one").unwrap();
    git(&child, &["add", "c.txt"]);
    git(&child, &["commit", "-qm", "first"]);
    git(tree.path(), &["init", "-q", "-b", "main"]);
    git(tree.path(), &["add", "child"]);
    git(tree.path(), &["commit", "-qm", "the child"]);

    let listed = sandbox::repository_dirs(tree.path());

    assert!(
        listed.contains(&std::fs::canonicalize(outside.join("child.git")).unwrap()),
        "the submodule's repository is not in the write root: {listed:?}"
    );
    assert!(
        !listed.iter().any(|dir| dir.starts_with(elsewhere.path())),
        "a sibling checkout was granted: {listed:?}"
    );
}

/// A line runs in its own linked worktree and its end is a merge back into the
/// branch the human has checked out, which lives in the repository's main
/// working tree. The write root names that tree too, so the merge lands
/// without the human running a command by hand.
#[rstest]
#[cfg(unix)]
fn given_a_linked_worktree_when_a_command_commits_in_its_main_working_tree_then_the_commit_lands() {
    let main = loose("worktree-main");
    git(&main, &["init", "-q", "-b", "main"]);
    std::fs::write(main.join("a.txt"), "one").unwrap();
    git(&main, &["add", "a.txt"]);
    git(&main, &["commit", "-qm", "first"]);

    let line = TempDir::new().unwrap();
    let linked = line.path().join("topic");
    let real_main = std::fs::canonicalize(&main).unwrap();
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    let linked = std::fs::canonicalize(&linked).unwrap();

    let listed = sandbox::repository_dirs(&linked);
    assert!(
        listed.contains(&real_main),
        "the main working tree a line merges back into is not in the write root: {listed:?}"
    );

    let command = format!(
        "printf two >> '{}/a.txt' && git -c user.email=a@b -c user.name=a -C '{}' commit -qam second",
        real_main.display(),
        real_main.display()
    );
    let code = run_shell(
        &command,
        Policy::WorkspaceWrite,
        Network::Loopback,
        linked.to_str().unwrap(),
    );

    assert_eq!(
        code,
        Some(0),
        "a confined command cannot merge back into the branch the human has checked out"
    );
    let log = pearl_sandbox::git_command()
        .args([
            "-C",
            real_main.to_str().unwrap(),
            "log",
            "-1",
            "--format=%s",
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("second"),
        "the merge is not in the main working tree's history"
    );
}

/// The same story one level in, the shape a superproject with submodules has: a
/// line's worktree is a linked worktree of a submodule, whose repository lives
/// in the superproject's `.git/modules/...`. `git worktree list` prints that
/// repository for the main working tree, so a grant copied from it names no
/// checkout and the merge is refused again.
#[rstest]
#[cfg(unix)]
fn given_a_linked_worktree_of_a_submodule_when_a_command_commits_in_its_main_working_tree_then_the_commit_lands()
 {
    let superproject = loose("submodule-super");
    git(&superproject, &["init", "-q", "-b", "main"]);
    let origin = loose("submodule-origin");
    git(&origin, &["init", "-q", "-b", "main"]);
    std::fs::write(origin.join("a.txt"), "one").unwrap();
    git(&origin, &["add", "a.txt"]);
    git(&origin, &["commit", "-qm", "first"]);
    git(
        &superproject,
        &["submodule", "add", "-q", origin.to_str().unwrap(), "child"],
    );
    git(&superproject, &["commit", "-qm", "the child"]);
    let checkout = superproject.join("child");

    let line = TempDir::new().unwrap();
    let linked = line.path().join("topic");
    git(
        &checkout,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    let real_checkout = std::fs::canonicalize(&checkout).unwrap();
    let linked = std::fs::canonicalize(&linked).unwrap();

    let listed = sandbox::repository_dirs(&linked);
    assert!(
        listed.contains(&real_checkout),
        "the submodule checkout a line merges back into is not in the write root: {listed:?}"
    );

    let command = format!(
        "printf two >> '{}/a.txt' && git -c user.email=a@b -c user.name=a -C '{}' commit -qam second",
        real_checkout.display(),
        real_checkout.display()
    );
    let code = run_shell(
        &command,
        Policy::WorkspaceWrite,
        Network::Loopback,
        linked.to_str().unwrap(),
    );

    assert_eq!(
        code,
        Some(0),
        "a confined command cannot merge back into a submodule's checkout"
    );
    let log = pearl_sandbox::git_command()
        .args([
            "-C",
            real_checkout.to_str().unwrap(),
            "log",
            "-1",
            "--format=%s",
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("second"),
        "the merge is not in the submodule checkout's history"
    );
}

#[cfg(target_os = "macos")]
#[rstest]
fn given_the_network_is_open_when_the_profile_is_written_then_it_names_any_address() {
    let root = TempDir::new().unwrap();

    let profile = sandbox::seatbelt_profile(Policy::WorkspaceWrite, Network::Any, root.path());

    assert!(
        profile.contains("(allow network-outbound)"),
        "an open launch still cannot send: {profile}"
    );
    assert!(
        !profile.contains("localhost"),
        "an open launch is still held to this machine: {profile}"
    );
    assert!(
        profile.contains("(deny default)"),
        "the profile stopped denying by default: {profile}"
    );
}

#[cfg(target_os = "macos")]
#[rstest]
fn given_the_network_is_shut_when_the_profile_is_written_then_it_names_only_this_machine() {
    let root = TempDir::new().unwrap();

    let profile = sandbox::seatbelt_profile(Policy::WorkspaceWrite, Network::Loopback, root.path());

    assert!(
        profile.contains("localhost:*"),
        "a launch nobody opened lost the loopback it always had: {profile}"
    );
    assert!(
        !profile.contains("(allow network-outbound)"),
        "a launch nobody opened may send anywhere: {profile}"
    );
}

#[cfg(target_os = "linux")]
#[rstest]
fn given_the_network_is_shut_when_the_ruleset_is_built_then_it_handles_the_network() {
    use landlock::{ABI, Access, AccessNet};

    assert_eq!(
        sandbox::net_access(Network::Loopback),
        AccessNet::from_all(ABI::V4),
        "a launch nobody opened left the network to the kernel"
    );
}

#[cfg(target_os = "linux")]
#[rstest]
fn given_the_network_is_open_when_the_ruleset_is_built_then_it_does_not_handle_the_network() {
    assert!(
        sandbox::net_access(Network::Any).is_empty(),
        "an open launch is still confined to whatever the kernel allows"
    );
}

/// The price of a kernel that cannot name an address (ADR 87): a launch nobody
/// opened cannot bind even a port on this machine, so a project's own tests
/// need the flag here in a way they do not on macOS.
#[cfg(target_os = "linux")]
#[rstest]
fn given_the_network_is_shut_when_a_confined_command_binds_a_loopback_port_then_it_is_refused() {
    if !proving_confinement() {
        return;
    }
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();

    let code = run_shell(
        &binds_a_port(),
        Policy::WorkspaceWrite,
        Network::Loopback,
        root,
    );

    assert_ne!(
        code,
        Some(0),
        "a launch nobody opened bound a port, so nothing is confining the network"
    );
}

#[cfg(target_os = "windows")]
#[rstest]
fn given_the_network_is_open_when_the_capabilities_are_chosen_then_the_internet_client_is_named() {
    assert_eq!(
        sandbox::capabilities(Network::Any),
        ["S-1-15-3-1"].as_slice(),
        "an open launch carries no capability that reaches past this machine"
    );
}

#[cfg(target_os = "windows")]
#[rstest]
fn given_the_network_is_shut_when_the_capabilities_are_chosen_then_none_is_named() {
    assert!(
        sandbox::capabilities(Network::Loopback).is_empty(),
        "a launch nobody opened was handed a capability that opens the network"
    );
}

/// An address past this machine.
///
/// An AppContainer cannot reach this machine's own addresses -- the loopback
/// exemption is an administrator's to grant and this work cannot take it
/// (ADR 87) -- so the two launches are told apart by what a command may do
/// past this machine, and that is the internet. A runner without it cannot
/// tell them apart, and the story says so in its failure rather than
/// passing.
#[cfg(target_os = "windows")]
const BEYOND: &str = "https://example.com";

/// A person opens the network for a launch, and the command the agent runs
/// reaches a service on another machine. What the human reads is the answer.
#[cfg(target_os = "windows")]
#[rstest]
fn given_the_network_is_open_when_a_confined_command_reaches_past_this_machine_then_it_is_answered()
{
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let said = dir.path().join("reach-report.txt");

    let code = run_shell_saying_net(
        &format!("curl.exe -s -S -m 20 {BEYOND}"),
        Policy::WorkspaceWrite,
        Network::Any,
        root,
        &said,
    );

    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert_eq!(
        code,
        Some(0),
        "a launch the human opened could not reach past this machine: \
         exited {code:?} saying {words:?}"
    );
    assert!(
        !words.trim().is_empty(),
        "the command reached the other side and the human cannot read what \
         it said: exited {code:?}"
    );
}

/// The same command in a launch nobody opened: nothing leaves the machine,
/// and the report does not carry an answer it never received.
#[cfg(target_os = "windows")]
#[rstest]
fn given_the_network_is_shut_when_a_confined_command_reaches_past_this_machine_then_it_is_refused()
{
    if !proving_confinement() {
        return;
    }
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_str().unwrap();
    let said = dir.path().join("reach-report.txt");

    let code = run_shell_saying_net(
        &format!("curl.exe -s -S -m 20 {BEYOND}"),
        Policy::WorkspaceWrite,
        Network::Loopback,
        root,
        &said,
    );

    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert_ne!(
        code,
        Some(0),
        "a launch nobody opened reached past this machine: exited {code:?} \
         saying {words:?}"
    );
}

#[cfg(target_os = "macos")]
#[rstest]
fn given_a_scratch_only_policy_when_the_profile_is_written_then_it_grants_only_the_private_scratch()
{
    let root = TempDir::new().unwrap();
    let scratch = TempDir::new().unwrap();
    let scratch = std::fs::canonicalize(scratch.path()).unwrap();

    let profile = sandbox::seatbelt_profile_with_scratch(
        Policy::ScratchOnly,
        Network::Loopback,
        root.path(),
        Some(&scratch),
    );

    assert!(
        profile.contains(&format!(
            "(allow file-write* (subpath \"{}\"))",
            scratch.display()
        )),
        "a scratch-only line cannot write its own scratch: {profile}"
    );
    assert!(
        !profile.contains(&format!(
            "(allow file-write* (subpath \"{}\"))",
            root.path().display()
        )),
        "a scratch-only line can write the trunk: {profile}"
    );
}

/// The tool caches a commit hook writes are named, so a hook that runs
/// pre-commit and cargo inside the sandbox is not refused its own stash file
/// or package lock (ADR 128).
#[test]
fn given_the_tool_caches_when_they_are_listed_then_pre_commit_and_cargo_are_among_them() {
    let roots = pearl_sandbox::cache_dirs();
    let named = |word: &str| roots.iter().any(|r| r.to_string_lossy().contains(word));
    assert!(
        named("pre-commit"),
        "the pre-commit cache was not a writable cache dir: {roots:?}"
    );
    assert!(
        named(".package-cache") || named(".cargo"),
        "the cargo cache was not a writable cache dir: {roots:?}"
    );
}

/// The profile a WorkspaceWrite line is run under names the tool caches, so a
/// hook's pre-commit stash and cargo's package lock are writable (ADR 128).
#[cfg(target_os = "macos")]
#[test]
fn given_a_workspace_write_profile_when_it_is_written_then_the_tool_caches_are_in_it() {
    let dir = TempDir::new().unwrap();
    let profile =
        pearl_sandbox::seatbelt_profile(Policy::WorkspaceWrite, Network::Loopback, dir.path());
    assert!(
        profile.contains("pre-commit"),
        "the pre-commit cache is not writable under WorkspaceWrite: {profile}"
    );
    assert!(
        profile.contains("cargo"),
        "the cargo cache is not writable under WorkspaceWrite: {profile}"
    );
}
