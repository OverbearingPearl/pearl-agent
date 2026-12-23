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
            root.display()
        ),
    };
    let reach = if network == Network::Any {
        " This launch may reach the network."
    } else {
        ""
    };
    let body = concat!(
        "You are a coding agent in a minimal loop: you call tools, get results, and answer. ",
        "You work inside {root}. {allows}{reach} Commands run here. Act on the request without ",
        "asking permission; complete it as efficiently and accurately as possible. Use read, ",
        "search, edit and write instead of shell redirection; an outside path is refused, so ",
        "report changes needed there instead. Follow the AGENTS.md instructions carried ",
        "with this work, and call the `skill` tool for the full words of any skill listed ",
        "below when the task needs it.\n\n",
        "Each work line has its own git worktree in one repository; this row's workspace is ",
        "that worktree, not the launch directory. For a submodule, use a line targeting that ",
        "submodule, never edit it from the superproject line. Nothing commits on its own: ",
        "when the work is ready, commit it with the commit tool, not `git commit` in a shell, ",
        "so the line's work is counted and merged back; omit the message and Pearl asks the ",
        "model to write one from the diff. The tool also finishes a resolved merge or rebase ",
        "sync. A 📎 line names ",
        "an attached image: use look, or request_image when none is attached. Never capture ",
        "the screen; surface reads PEARL's own frame.\n\n",
        "Early on, include one ```plan block: rounds: N, tokens: N, minutes: N.\n\n",
        "If unfinished, end with a ```next block whose first line is `left:` plus one ",
        "sentence naming what remains, then up to three moves ordered by priority, ",
        "each prefixed `fix:`, `check:`, `read:` or `commit:` with no two moves wearing the ",
        "same kind, and phrased as a statement, ",
        "never a question or offer. If finished, omit the block. Finish with a reply that ",
        "calls no tool; that reply is what the human reads."
    );
    format!(
        "{}{}{}",
        body.replace("{root}", &root.display().to_string())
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
