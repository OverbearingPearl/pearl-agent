//! pearl-tools --- the agent's hands: read, edit, write, and a confined shell.
//!
//! Edits are anchored by text, revertible by snapshot; the shell runs under a
//! policy that is native where the OS offers it. The queue decides what runs;
//! these are only the hands it moves.

pub mod baseline;
pub mod footprint;
pub mod fs;
pub mod ops;
pub mod place;
pub mod sandbox;
pub mod scope;
pub mod search;
pub mod snapshots;
pub mod tool;
pub mod worktree;

pub use baseline::{
    Baseline, Own, Seen, copy_workspace, copy_workspace_except, copy_workspace_hashed,
};
pub use fs::{Window, Workspace};
pub use ops::Ops;
pub use sandbox::Policy;
pub use scope::Scope;
pub use snapshots::{FileSnapshot, SnapshotStore};
pub use tool::{Tool, ToolError, ToolOutput};

use serde_json::Value;

/// A git call aimed at the directory pearl was given.
///
/// An inherited `GIT_DIR` or worktree override would name the repository of
/// whoever launched pearl rather than the tree pearl is working in. Every
/// call here passes its own `-C` or directory, so those overrides are dropped.
pub(crate) fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars() {
        if key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_") {
            command.env_remove(key);
        }
    }
    command
}

fn arg_str(args: &Value, key: &str) -> Result<String, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ToolError::Rejected(format!("missing argument `{key}`")))
}

/// Read a run of lines from a file inside the workspace.
pub struct ReadTool<'a> {
    pub workspace: &'a Workspace,
}

/// Lines one read shows before it stops, whatever the byte budget says.
const READ_LINES: usize = 2000;
/// Characters one line shows before it is cut. A minified bundle is one line
/// of a hundred thousand characters, and a window of lines is no budget at all
/// against it.
const LINE_CHARS: usize = 2000;
/// Characters one answer may hold when it reads several files at once. The
/// window is the reason for a number at all: ten files of a hundred thousand
/// characters are a conversation that cannot fit, and the cut names the ones
/// that did not fit so the next round asks for them.
const READ_CHARS: usize = 60_000;

impl Tool for ReadTool<'_> {
    fn name(&self) -> &str {
        "read"
    }
    fn description(&self) -> &str {
        "Read a run of lines from a text file inside the workspace root, numbered."
    }

    /// Read one file, or several in the same answer.
    ///
    /// One path keeps the shape it always had, because a round that reads one
    /// file is the common one and its answer is read by the model, not by a
    /// parser. `paths` reads them together, each headed by its own name: ten
    /// files that a change touches are ten rounds when the door only takes
    /// one path at a time, and a round costs the whole conversation again.
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let paths = asked_paths(&args)?;
        let offset = arg_num(&args, "offset").unwrap_or(1).max(1);
        let limit = arg_num(&args, "limit")
            .unwrap_or(READ_LINES)
            .clamp(1, READ_LINES);
        if paths.len() == 1 {
            let path = paths.into_iter().next().expect("one path");
            return Ok(ToolOutput::ok(self.show(&path, offset, limit)?));
        }
        let mut out = String::new();
        let mut left: Vec<&String> = paths.iter().collect();
        for (n, path) in paths.iter().enumerate() {
            if out.chars().count() >= READ_CHARS {
                left = paths[n..].iter().collect();
                break;
            }
            // One file that could not be read does not fail the round: the
            // others were asked for in the same breath, and a round costs the
            // conversation again. The answer says which file, and why.
            let said = match self.show(path, offset, limit) {
                Ok(said) => said,
                Err(why) => format!("{why}\n"),
            };
            out.push_str(&format!("== {path}\n{said}"));
            left = paths[n + 1..].iter().collect();
        }
        if !left.is_empty() {
            // The budget is the answer's, not the file's: what did not fit is
            // named so the next round can ask for exactly it.
            let names: Vec<&str> = left.iter().map(|p| p.as_str()).collect();
            out.push_str(&format!(
                "\u{2026} {} more file(s) did not fit this answer: {}; read them with `paths`\n",
                names.len(),
                names.join(", ")
            ));
        }
        Ok(ToolOutput::ok(out))
    }
}

impl ReadTool<'_> {
    /// One file's numbered lines, with the cut that says where to go on.
    fn show(&self, path: &str, offset: usize, limit: usize) -> Result<String, ToolError> {
        let window = self.workspace.read_window(path, offset, limit)?;
        if window.total == 0 {
            return Ok(format!("{path} is empty\n"));
        }
        if window.from > window.total {
            return Err(ToolError::Rejected(format!(
                "{path} has {} lines; offset {} is past the end",
                window.total, window.from
            )));
        }
        let mut out = String::new();
        for (n, line) in window.lines.iter().enumerate() {
            let number = window.from + n;
            let shown: String = if line.chars().count() > LINE_CHARS {
                let cut: String = line.chars().take(LINE_CHARS).collect();
                format!("{cut}\u{2026}")
            } else {
                line.clone()
            };
            out.push_str(&format!("{number:>6}\t{shown}\n"));
        }
        let next = window.from + window.lines.len();
        if next <= window.total {
            // The cut says what is left and how to get it. A truncation that
            // only says "truncated" leaves the reader to guess an offset, and
            // guessing is what a shell one-liner was doing by hand.
            let why = if window.bytes {
                "byte budget"
            } else {
                "line limit"
            };
            out.push_str(&format!(
                "\u{2026} {} more lines of {} ({why}); read again with offset {next}\n",
                window.total - next + 1,
                window.total
            ));
        }
        Ok(out)
    }
}

/// The paths a read was asked for: a list, or the one path of a single read.
fn asked_paths(args: &Value) -> Result<Vec<String>, ToolError> {
    match args.get("paths") {
        Some(Value::Array(items)) => {
            let mut paths = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(path) => paths.push(path.to_string()),
                    None => {
                        return Err(ToolError::Rejected(String::from(
                            "`paths` is a list of paths",
                        )));
                    }
                }
            }
            if paths.is_empty() {
                return Err(ToolError::Rejected(String::from("`paths` named no file")));
            }
            Ok(paths)
        }
        Some(_) => Err(ToolError::Rejected(String::from(
            "`paths` is a list of paths",
        ))),
        None => Ok(vec![arg_str(args, "path")?]),
    }
}

/// A number a tool was asked for, absent or unusable being the same thing.
fn arg_num(args: &Value, key: &str) -> Option<usize> {
    args.get(key).and_then(Value::as_u64).map(|n| n as usize)
}

/// Edit a file by replacing a unique anchor text.
pub struct EditTool<'a> {
    pub workspace: &'a mut Workspace,
}

impl Tool for EditTool<'_> {
    fn name(&self) -> &str {
        "edit"
    }
    fn description(&self) -> &str {
        "Replace one or more unique anchors in a file; revertible."
    }
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let path = arg_str(&args, "path")?;
        // Several changes to one file are one call: each is an anchor and a
        // replacement, applied in order, all or nothing. A round per change
        // re-sends the whole conversation to learn what one read of the file
        // already knew.
        if let Some(batch) = args.get("edits").and_then(Value::as_array) {
            let mut pairs = Vec::new();
            for edit in batch {
                let anchor = edit
                    .get("anchor")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::Rejected("each edit needs an `anchor`".into()))?;
                let replacement = edit
                    .get("replacement")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::Rejected("each edit needs a `replacement`".into()))?;
                pairs.push((anchor.to_string(), replacement.to_string()));
            }
            let said = pairs.len();
            self.workspace.edit_many(&path, &pairs)?;
            return Ok(ToolOutput::ok(format!(
                "edited {path}: {said} anchors replaced"
            )));
        }
        let anchor = arg_str(&args, "anchor")?;
        let replacement = arg_str(&args, "replacement")?;
        self.workspace.edit(&path, &anchor, &replacement)?;
        Ok(ToolOutput::ok(format!("edited {path}")))
    }
}

/// Find the lines naming a thing, without running a shell.
pub struct SearchTool<'a> {
    pub workspace: &'a Workspace,
    /// The discovery rule the surface can edit with a key.
    pub scope: Scope,
}

impl<'a> SearchTool<'a> {
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }
}

impl Tool for SearchTool<'_> {
    fn name(&self) -> &str {
        "search"
    }
    fn description(&self) -> &str {
        "Find lines containing text, across the workspace."
    }
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let pattern = arg_str(&args, "text")?;
        let within = args.get("path").and_then(Value::as_str).map(str::to_string);
        let ignore_case = args
            .get("ignore_case")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let names = args.get("glob").and_then(Value::as_str).map(str::to_string);
        let found = search::lines_with_scope(
            self.workspace.root(),
            within.as_deref(),
            &pattern,
            ignore_case,
            names.as_deref(),
            &self.scope,
        )?;
        if found.total == 0 {
            let among = match &names {
                Some(glob) => format!(" in files named {glob:?}"),
                None => String::new(),
            };
            return Ok(ToolOutput::ok(format!(
                "no lines contain {pattern:?}{among} ({} files searched)",
                found.files
            )));
        }
        let mut out = found.hits.join("\n");
        out.push('\n');
        if found.total > found.hits.len() {
            out.push_str(&format!(
                "\u{2026} {} more matches; narrow the text or search one path\n",
                found.total - found.hits.len()
            ));
        }
        Ok(ToolOutput::ok(out))
    }
}

/// Write a whole file inside the workspace.
pub struct WriteTool<'a> {
    pub workspace: &'a mut Workspace,
}

impl Tool for WriteTool<'_> {
    fn name(&self) -> &str {
        "write"
    }
    fn description(&self) -> &str {
        "Write a whole file inside the workspace root; revertible."
    }
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let path = arg_str(&args, "path")?;
        let content = arg_str(&args, "content")?;
        self.workspace.write(&path, &content)?;
        Ok(ToolOutput::ok(format!("wrote {path}")))
    }
}
