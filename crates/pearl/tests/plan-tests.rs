//! Stories for the command line: what a set of arguments asks for.
//!
//! The plan is the whole of the decision the binary makes before it enters a
//! surface or a run, so it is a value a story can read.

use std::path::PathBuf;

use pearl_agent::Plan;
use pearl_sandbox::Network;
use rstest::rstest;

fn plan(args: &[&str]) -> Result<Plan, clap::Error> {
    pearl_agent::plan(args.iter().map(|a| a.to_string()))
}

#[rstest]
fn given_no_subcommand_when_planned_then_the_surface_opens() {
    assert_eq!(
        plan(&["pearl"]).unwrap(),
        Plan::Surface {
            log: "pearl-log.jsonl".into(),
            root: ".".into(),
            resumed: true,
            named: false,
            network: Network::Loopback
        }
    );
}

// The surface writes the log it carries, and a run that is not the
// human's own -- a check, a driven terminal, a second window -- must be able to
// put it somewhere else. The default file sits in the working directory, which
// in this repository is the repository: a test that forgot the flag would
// append its tasks to a tracked file, and a human's next question would be
// answered against them.
#[rstest]
fn given_a_named_log_when_the_surface_is_planned_then_it_is_the_file_it_writes() {
    assert_eq!(
        plan(&["pearl", "queue", "--log", "/tmp/other.jsonl"]).unwrap(),
        Plan::Surface {
            log: "/tmp/other.jsonl".into(),
            root: ".".into(),
            resumed: true,
            named: true,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_the_queue_subcommand_when_planned_then_it_opens_the_default_log() {
    assert_eq!(
        plan(&["pearl", "queue"]).unwrap(),
        Plan::Surface {
            log: "pearl-log.jsonl".into(),
            root: ".".into(),
            resumed: true,
            named: false,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_the_run_subcommand_when_planned_then_the_task_is_taken_with_the_defaults() {
    let drawn = plan(&["pearl", "run", "fix the tests"]).unwrap();
    let Plan::Run {
        task,
        model,
        log,
        resumed,
        ..
    } = drawn
    else {
        panic!("a run was not planned: {drawn:?}");
    };
    assert_eq!(task, "fix the tests");
    assert_eq!(model, "deepseek-chat");
    assert_eq!(log, PathBuf::from("pearl-log.jsonl"));
    assert!(resumed, "the default is to carry on: {resumed}");
}

#[rstest]
fn given_the_run_subcommand_with_flags_when_planned_then_the_flags_win() {
    let drawn = plan(&["pearl", "run", "fix", "--model", "qwen", "--log", "s.jsonl"]).unwrap();
    assert_eq!(
        drawn,
        Plan::Run {
            task: "fix".into(),
            model: "qwen".into(),
            log: "s.jsonl".into(),
            root: ".".into(),
            resumed: true,
            named: true,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_an_unknown_subcommand_when_planned_then_it_is_an_error() {
    assert!(plan(&["pearl", "sing"]).is_err());
}

// The surface is the program, so the file it writes has to be nameable without
// asking for a subcommand that only means "the default". Without this the only
// way to start a fresh conversation was to know that `queue` takes the flag:
// the natural `pearl --log /tmp/fresh.jsonl` was a usage error, and the
// launch in this directory went on appending to the log every earlier run had
// written -- test chatter included, because a log is every run in a
// directory and every request is the whole log.
#[rstest]
fn given_the_surface_and_a_named_log_when_planned_then_it_writes_that_file() {
    assert_eq!(
        plan(&["pearl", "--log", "/tmp/new.jsonl"]).unwrap(),
        Plan::Surface {
            log: "/tmp/new.jsonl".into(),
            root: ".".into(),
            resumed: true,
            named: true,
            network: Network::Loopback
        }
    );
}

// Coming back to a directory carries on with it. Starting over is the thing
// the human asks for, and the flag is global for the same reason `--log`
// is: both entry points carry a conversation, and only one of them meaning it
// would put the wish in the wrong program.
#[rstest]
fn given_a_fresh_flag_when_the_surface_is_planned_then_the_launch_begins_again() {
    assert_eq!(
        plan(&["pearl", "--fresh"]).unwrap(),
        Plan::Surface {
            log: "pearl-log.jsonl".into(),
            root: ".".into(),
            resumed: false,
            named: false,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_a_fresh_flag_when_a_run_is_planned_then_the_launch_begins_again() {
    let drawn = plan(&["pearl", "run", "fix", "--fresh"]).unwrap();
    let Plan::Run { resumed, .. } = drawn else {
        panic!("a run was not planned: {drawn:?}");
    };
    assert!(!resumed);
}

// The tools' tree and the log were the shell's directory and nothing else, so
// running pearl over another repository meant standing in it -- which a check,
// a second window and a script driving one directory each cannot do at once.
// The root is the tree the tools read and write in, and a relative log lands
// in it: a person naming the tree they mean is not naming a file in the
// directory they happen to be standing in.
#[rstest]
fn given_a_root_when_the_surface_is_planned_then_the_log_lands_in_that_tree() {
    assert_eq!(
        plan(&["pearl", "-C", "/work/other"]).unwrap(),
        Plan::Surface {
            log: PathBuf::from("/work/other/pearl-log.jsonl"),
            root: "/work/other".into(),
            resumed: true,
            named: false,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_a_root_and_an_absolute_log_when_a_run_is_planned_then_the_log_is_the_one_named() {
    let drawn = plan(&[
        "pearl",
        "--root",
        "/work/other",
        "run",
        "fix",
        "--log",
        "/tmp/x.jsonl",
    ])
    .unwrap();
    assert_eq!(
        drawn,
        Plan::Run {
            task: "fix".into(),
            model: "deepseek-chat".into(),
            log: "/tmp/x.jsonl".into(),
            root: "/work/other".into(),
            resumed: true,
            named: true,
            network: Network::Loopback
        }
    );
}

#[rstest]
fn given_no_root_when_a_run_is_planned_then_the_tree_is_the_one_the_shell_is_standing_in() {
    let drawn = plan(&["pearl", "run", "fix"]).unwrap();
    let Plan::Run { root, log, .. } = drawn else {
        panic!("a run was not planned: {drawn:?}");
    };
    assert_eq!(root, PathBuf::from("."));
    assert_eq!(log, PathBuf::from("pearl-log.jsonl"));
}

// The report is a mode, so it is a subcommand: `--usage` was a flag that also
// won over a subcommand written after it, which made two spellings for one
// act and let `pearl --usage run fix` read a log instead of running anything.
#[rstest]
fn given_the_usage_subcommand_when_planned_then_it_reads_the_default_log() {
    assert_eq!(
        plan(&["pearl", "usage"]).unwrap(),
        Plan::Usage {
            log: "pearl-log.jsonl".into()
        }
    );
}

#[rstest]
fn given_the_usage_subcommand_and_a_named_log_when_planned_then_it_reads_that_file() {
    assert_eq!(
        plan(&["pearl", "usage", "--log", "/tmp/x.jsonl"]).unwrap(),
        Plan::Usage {
            log: "/tmp/x.jsonl".into()
        }
    );
}

#[rstest]
fn given_the_old_usage_flag_when_planned_then_it_is_an_error() {
    assert!(plan(&["pearl", "--usage"]).is_err());
}

// The default already carries on, so `--resume` never changed a launch. A
// hidden flag that promises a difference it does not make is a word the help
// cannot explain.
#[rstest]
fn given_the_retired_resume_flag_when_planned_then_it_is_an_error() {
    assert!(plan(&["pearl", "--resume"]).is_err());
}

#[rstest]
fn given_a_fresh_flag_after_the_queue_subcommand_when_planned_then_the_launch_begins_again() {
    assert_eq!(
        plan(&["pearl", "queue", "--fresh"]).unwrap(),
        Plan::Surface {
            log: "pearl-log.jsonl".into(),
            root: ".".into(),
            resumed: false,
            named: false,
            network: Network::Loopback
        }
    );
}

// A report opens nothing, so a flag that starts a conversation is not one of
// its modifiers: accepting it would be a word that promises a difference the
// mode cannot make.
#[rstest]
fn given_a_fresh_flag_on_the_report_when_planned_then_it_is_an_error() {
    assert!(plan(&["pearl", "usage", "--fresh"]).is_err());
}

#[rstest]
fn given_a_fresh_flag_before_the_report_when_planned_then_it_is_an_error() {
    assert!(plan(&["pearl", "--fresh", "usage"]).is_err());
}

// The network is a fact about a launch, not about a tree and not about a
// setting: a shell that can reach the world can send what it read, push a
// branch and spend money, so the human says so on the command line and the
// launch forgets it when it ends.
#[rstest]
fn given_no_flag_when_a_run_is_planned_then_the_network_stays_on_the_loopback() {
    let drawn = plan(&["pearl", "run", "fix the tests"]).unwrap();
    let Plan::Run { network, .. } = drawn else {
        panic!("a run was not planned");
    };
    assert_eq!(
        network,
        Network::Loopback,
        "a launch nobody told otherwise reached the world"
    );
}

#[rstest]
fn given_the_flag_when_a_run_is_planned_then_the_network_is_open() {
    let drawn = plan(&["pearl", "--allow-network", "run", "fetch the changelog"]).unwrap();
    let Plan::Run { network, .. } = drawn else {
        panic!("a run was not planned");
    };
    assert_eq!(
        network,
        Network::Any,
        "the flag did not open the network for this launch"
    );
}

#[rstest]
fn given_the_flag_when_the_surface_is_planned_then_the_network_is_open() {
    let drawn = plan(&["pearl", "--allow-network"]).unwrap();
    let Plan::Surface { network, .. } = drawn else {
        panic!("a surface was not planned");
    };
    assert_eq!(
        network,
        Network::Any,
        "the flag did not open the network for this launch"
    );
}

// A report opens no process, so a flag that opens one is not one of its
// modifiers: accepting it would be a word that promises a difference the mode
// cannot make. The flag is global, so it parses on either side of the
// subcommand, and both spellings are refused here rather than by the parser
// happening to stop at one of them.
#[rstest]
fn given_the_flag_before_the_report_when_planned_then_it_is_refused() {
    let said = plan(&["pearl", "--allow-network", "usage"])
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        said.contains("--allow-network"),
        "the refusal does not name the flag it refused: {said}"
    );
}

#[rstest]
fn given_the_flag_on_the_report_when_planned_then_it_is_refused() {
    let said = plan(&["pearl", "usage", "--allow-network"])
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        said.contains("--allow-network"),
        "the refusal does not name the flag it refused: {said}"
    );
}

// The render command is how a new build sees the surface against a real log
// without a terminal or the log's lease. Its size and part are values the
// command line names, with defaults a person can type without reading help.
#[rstest]
fn given_the_render_subcommand_when_planned_then_it_draws_the_default_size_from_the_default_log() {
    assert_eq!(
        plan(&["pearl", "render"]).unwrap(),
        Plan::Render {
            log: "pearl-log.jsonl".into(),
            root: ".".into(),
            width: 100,
            height: 30,
            part: "all".into(),
        }
    );
}

#[rstest]
fn given_the_render_subcommand_with_a_size_and_part_when_planned_then_the_flags_win() {
    assert_eq!(
        plan(&[
            "pearl",
            "render",
            "--log",
            "/tmp/x.jsonl",
            "--width",
            "80",
            "--height",
            "24",
            "--part",
            "screen",
        ])
        .unwrap(),
        Plan::Render {
            log: "/tmp/x.jsonl".into(),
            root: ".".into(),
            width: 80,
            height: 24,
            part: "screen".into(),
        }
    );
}

// A render opens no process and starts no conversation, so the two flags
// that say otherwise are refused on it the way they are on the reports.
#[rstest]
fn given_render_with_fresh_or_allow_network_when_planned_then_each_flag_is_refused() {
    assert!(plan(&["pearl", "render", "--fresh"]).is_err());
    assert!(plan(&["pearl", "--allow-network", "render"]).is_err());
}
