//! ground --- the runtime statement a task starts with.
//!
//! The normal row speaks FreeHand's prompt with the runtime paragraph moved
//! last so the static base stays cacheable (ADR 216); that provenance is a
//! snapshot, not a contract, and can drift as Pearl's normal row evolves.
//! Project conventions and the names of skills on offer are appended only when
//! the tree carries them.

use pearl_provider::{Dialect, ToolSpec};
use pearl_sandbox::{Network, Policy};
use std::path::Path;

/// The tools a normal row offers when no live surface is attached.
const NORMAL_TOOLS: &[&str] = &[
    "read",
    "look",
    "search",
    "edit",
    "write",
    "bash",
    "commit",
    "ask",
    "request_image",
    "skill",
];

/// The subset available under a read-only policy.
const READ_ONLY_TOOLS: &[&str] = &[
    "read",
    "look",
    "search",
    "bash",
    "ask",
    "request_image",
    "skill",
];

/// The normal row's system statement with the tools this row actually offers.
/// The runner passes its frozen request specs so the prompt and tool block
/// never disagree.
pub(crate) fn words_for_tools(
    root: &Path,
    transcript: &Path,
    dialect: Dialect,
    tools: &[ToolSpec],
    progress: bool,
) -> String {
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    words_for_names(root, transcript, dialect, &names, progress)
}

/// The normal row's system statement, with its two placeholders filled, for
/// callers that have no tool registry in hand.
pub fn words_for(root: &Path, transcript: &Path, dialect: Dialect) -> String {
    words_for_names(root, transcript, dialect, NORMAL_TOOLS, false)
}

/// The words a task is born with, on the normal harness. Kept as a small
/// three-argument wrapper for callers that have no settings handle yet.
pub fn words(root: &Path, policy: Policy, _network: Network) -> String {
    let tools = if policy == Policy::ReadOnly {
        READ_ONLY_TOOLS
    } else {
        NORMAL_TOOLS
    };
    words_for_names(
        root,
        &root.join("transcript.json"),
        Dialect::OpenAi,
        tools,
        false,
    )
}

fn words_for_names(
    root: &Path,
    transcript: &Path,
    dialect: Dialect,
    tools: &[&str],
    progress: bool,
) -> String {
    let image_part = if dialect == Dialect::Anthropic {
        "an image block"
    } else {
        "an image_url part"
    };
    // `canonicalize` adds the `\\?\` prefix on Windows; the prompt names the
    // path a person types, not the verbatim one.
    let transcript = pearl_core::paths::display_path(transcript);
    crate::prompts::normal_ground_with(
        &instructions(root),
        &skills(root),
        &transcript,
        image_part,
        tools,
        progress,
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
