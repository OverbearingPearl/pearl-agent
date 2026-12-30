//! ground --- the runtime statement a task starts with.
//!
//! The normal row speaks FreeHand's prompt with the runtime paragraph moved
//! last so the static base stays cacheable (ADR 216); that provenance is a
//! snapshot, not a contract, and can drift as Pearl's normal row evolves.
//! Project conventions and the names of skills on offer are appended only when
//! the tree carries them.

use pearl_provider::Dialect;
use pearl_sandbox::{Network, Policy};
use std::path::Path;

/// The normal row's system statement, with its two placeholders filled.
pub fn words_for(root: &Path, transcript: &Path, dialect: Dialect) -> String {
    let image_part = if dialect == Dialect::Anthropic {
        "an image block"
    } else {
        "an image_url part"
    };
    let transcript = transcript.display().to_string();
    crate::prompts::normal_ground(&instructions(root), &skills(root), &transcript, image_part)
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
