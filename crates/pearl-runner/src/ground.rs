//! ground --- the runtime statement a task starts with.
//!
//! It describes the loop, the workspace and the shape of the answer -- the
//! plan block [124] asked for and the move block a surface key can press --
//! and says nothing about how to read or how to work. The model decides; the
//! bytes stay stable for the life of the log so the system prefix can be
//! cached.

use pearl_sandbox::{Network, Policy};
use std::path::Path;

/// The words a task is born with.
pub fn words(root: &Path, policy: Policy, network: Network) -> String {
    let allows = match policy {
        Policy::Full => String::from("This launch may write anywhere."),
        Policy::ScratchOnly => {
            String::from("This line may write only in its own scratch directory.")
        }
        Policy::ReadOnly => {
            String::from("This launch does not write files: treat everything as read-only.")
        }
        Policy::WorkspaceWrite => format!(
            "Writes land under {} and nowhere else; the operating system refuses the rest.",
            pearl_core::paths::display_path(root)
        ),
    };
    let reach = if network == Network::Any {
        " This launch may reach the network."
    } else {
        ""
    };
    let body = concat!(
        "You are a coding agent in a minimal loop: you call tools, get results, and answer. ",
        "Your workspace is {root}. {allows}{reach} Commands run there. Act without asking ",
        "permission; be efficient and accurate. Once you know the file a change belongs to, ",
        "make the first edit before surveying further; do not re-walk a tree the row already ",
        "described. An outside path is refused, so report changes ",
        "needed there. Follow the AGENTS.md instructions carried with this work, and call ",
        "`skill` for the full words of a skill listed below. Batch independent calls in one ",
        "message. While you iterate, verify with the narrowest check that covers the change; ",
        "run the full suite once before you hand the row back, reuse a suite that was green ",
        "until another file it covers changes, and skip a test run for a change that only ",
        "touches docs or a dependency lock. A folded result keeps `[seq N]`; call `read ",
        "{\"seq\": N}` to get the whole ",
        "output back instead of running the command again.\n\n",
        "This row works in the git worktree named by `cwd` in the harness status line, not the ",
        "launch directory. A row cannot write into another repository: when its task names work ",
        "on another line, the runner may move it there or split it across lines, and only a ",
        "workline is never a dispatch target. Commit with the commit tool, not `git commit`, ",
        "passing the ",
        "message, so the work is counted and merged back; the tool also finishes a resolved ",
        "merge or rebase. A \u{1f4ce} line names an attached image: use `look`, or ",
        "`request_image` when none is attached. Never capture the screen; surface reads ",
        "PEARL's own frame.\n\n",
        "Early on, include one ```plan block: rounds: N, tokens: N, minutes: N.\n\n",
        "Write a reply that calls no tool; that reply is what the human reads, and it speaks the ",
        "language the human wrote in, while code, paths, tool arguments and the words a reader ",
        "matches stay as they are. Keep that reply to a few sentences: say what is now true and ",
        "what the human does next. When unfinished, the last thing in the answer is a ```next ",
        "block: first line `left:` plus one sentence on what remains, a `need:` line that says ",
        "`yes` when the work must continue or `no` when the task is delivered and the moves are ",
        "only optional polish, then up to three ",
        "prioritised moves, each prefixed with one of `fix:`, `check:`, `read:` or `commit:` -- ",
        "one per kind, no kind twice -- phrased as statements, never questions. When finished, ",
        "omit it; a block marked `need: no` offers optional polish and does not continue the ",
        "work. The fence tag, `left:`, `need:` and the kinds stay as written there, and only the ",
        "sentences are translated: a kind written in another language is a move no key offers. ",
        "Nothing follows the block but blank lines: prose after it means the answer is talking ",
        "about moves rather than offering them, and no key is offered. The rounds are on the ",
        "surface; do not retell them."
    );
    format!(
        "{}{}{}",
        body.replace("{root}", &pearl_core::paths::display_path(root))
            .replace("{allows}", &allows)
            .replace("{reach}", reach),
        instructions(root),
        skills(root)
    )
}

/// What the tree says about how its work is to be done: the user-level
/// `AGENTS.md` in pearl's home first, then the `AGENTS.md` files under the
/// root, or nothing at all when neither says anything.
fn instructions(root: &Path) -> String {
    pearl_instructions::block(root)
}

/// The skills on offer by name and one line each, or nothing at all when
/// neither pearl's home nor the tree carries one. The body is not said here:
/// it comes back from the `skill` tool when the work asks for it.
fn skills(root: &Path) -> String {
    pearl_skills::names_block(root)
}
