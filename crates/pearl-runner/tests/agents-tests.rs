//! Stories for project conventions: the runtime statement points at the root's
//! AGENTS.md without carrying the repository's text into the system prefix.

use pearl_gwt::gwt;
use pearl_runner::{Network, Policy, ground};
use tempfile::TempDir;

gwt! {
    given "a root whose AGENTS.md carries project instructions"
    when "the runtime statement is written"
    then "the model is pointed at the file and its text stays out of the system prompt" {
        let dir = TempDir::new().unwrap();
        let instructions = "Always answer in French.";
        std::fs::write(dir.path().join("AGENTS.md"), instructions).unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(
            words.contains("AGENTS.md"),
            "the model is not pointed at the project's own conventions: {words}"
        );
        assert!(
            words.contains("read it"),
            "the model is not told to read the file when the task depends on it: {words}"
        );
        assert!(
            !words.contains(instructions),
            "project instructions were injected into the system prompt: {words}"
        );
    }
}
