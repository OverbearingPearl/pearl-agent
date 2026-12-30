//! ground --- the runtime statement a task starts with.
//!
//! The normal row currently speaks FreeHand's words verbatim; that provenance
//! is a snapshot, not a contract, and can drift as Pearl's normal row evolves.
//! Project conventions and the names of skills on offer are appended only when
//! the tree carries them.

use pearl_provider::Dialect;
use pearl_sandbox::{Network, Policy};
use std::path::Path;

/// The normal-row prompt, currently copied verbatim from FreeHand's
/// `prompt.md`. `{transcript_path}` and `{image_part}` are the two placeholders
/// filled for the session and the endpoint's image spelling.
const NORMAL_PROMPT: &str = "You are a coding agent. You run inside a minimal framework: one loop that sends this conversation to you, executes the tools you call, and appends their results. Nothing else is decided for you. How you approach the task, how you use your context, and so on are all yours to manage. We do not restrict how you complete the task; your goal is to complete it as efficiently and accurately as possible, giving it your best effort.\n\nTool: bash.\n\nYour editable context is stored in {transcript_path}. The framework writes it after every turn. You can edit it to remove, shorten or reorganize anything; if the file changes, your version is what gets sent next. Good context management should reduce overhead and remove irrelevant information from the context so you can stay more focused and do better work. To view an image, add it as {image_part} to {transcript_path}; you will see it on the next turn.\n\nAfter each turn the framework appends one line with the turn number, the current context size, tokens and cost so far, and elapsed time. When the task is done, reply without calling a tool: that reply ends the task, so say what was produced and where.\n";

/// The normal row's system statement, with its two placeholders filled.
pub fn words_for(root: &Path, transcript: &Path, dialect: Dialect) -> String {
    let image_part = if dialect == Dialect::Anthropic {
        "an image block"
    } else {
        "an image_url part"
    };
    let transcript = transcript.display().to_string();
    let prompt = NORMAL_PROMPT
        .replace("{transcript_path}", &transcript)
        .replace("{image_part}", image_part);
    format!("{prompt}{}{}", instructions(root), skills(root))
}

/// The words a task is born with, on the normal harness. Kept as a small
/// three-argument wrapper for callers that have no settings handle yet.
pub fn words(root: &Path, _policy: Policy, _network: Network) -> String {
    words_for(root, &root.join("transcript.json"), Dialect::OpenAi)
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
