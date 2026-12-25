//! pearl-tools --- the agent's hands: read, edit, write, and a confined shell.
//!
//! Edits are anchored by text and undo is git's; the shell runs under a
//! policy that is native where the OS offers it. The queue decides what runs;
//! these are only the hands it moves.

pub mod footprint;
pub mod fs;
mod paths;
pub mod scope;
pub mod search;
pub mod tool;

pub use fs::{Window, Workspace};
pub use scope::Scope;
pub use tool::{Tool, ToolError, ToolOutput};

use serde_json::Value;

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
pub const READ_LINES: usize = 1000;
/// Characters one line shows before it is cut. A minified bundle is one line
/// of a hundred thousand characters, and a window of lines is no budget at all
/// against it.
const LINE_CHARS: usize = 2000;
/// Characters one answer may hold, whether it reads one file, several files,
/// or a log entry. Kept below the wire limit in `pearl-context` so the tool's
/// own paging cut lands before the runner's middle truncation does.
const READ_CHARS: usize = 7_500;

/// Room kept aside in a multi-file answer for the line that names the files
/// which did not fit, so the notice itself is not cut by the wire bound.
const NOTICE_RESERVE: usize = 256;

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
            let header = format!("== {path}\n");
            let used = out.chars().count() + header.chars().count();
            if used + NOTICE_RESERVE >= READ_CHARS {
                left = paths[n..].iter().collect();
                break;
            }
            let budget = READ_CHARS - used - NOTICE_RESERVE;
            let said = match self.show_within(path, offset, limit, budget) {
                Ok(said) => said,
                Err(why) => format!("{why}\n"),
            };
            out.push_str(&header);
            out.push_str(&said);
            left = paths[n + 1..].iter().collect();
        }
        if !left.is_empty() {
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
        self.show_within(path, offset, limit, READ_CHARS)
    }

    /// The same, using at most `budget` characters, so several files share one
    /// answer's allowance instead of each taking a full one.
    fn show_within(
        &self,
        path: &str,
        offset: usize,
        limit: usize,
        budget: usize,
    ) -> Result<String, ToolError> {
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
        let mut shown = 0usize;
        let mut budget_hit = false;
        for (n, line) in window.lines.iter().enumerate() {
            let rendered = format!("{:>6}\t{}\n", window.from + n, clip_line(line));
            if shown > 0 && out.chars().count() + rendered.chars().count() > budget {
                budget_hit = true;
                break;
            }
            out.push_str(&rendered);
            shown += 1;
        }
        let next = window.from + shown;
        if next <= window.total {
            let why = if budget_hit || window.bytes {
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

/// One line clipped to the per-line ceiling, with a mark when it was cut.
fn clip_line(line: &str) -> String {
    if line.chars().count() > LINE_CHARS {
        let cut: String = line.chars().take(LINE_CHARS).collect();
        format!("{cut}\u{2026}")
    } else {
        line.to_string()
    }
}

/// Render one log entry as numbered lines, paged by the same offset, limit
/// and output budget as a file read. A folded result points at its entry with
/// `[seq N]`; this is the other end of that pointer (ADR 79).
pub fn log_entry_lines(
    seq: u64,
    content: &str,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<String, ToolError> {
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    if total == 0 {
        return Ok(format!("entry {seq} is empty\n"));
    }
    let from = offset.unwrap_or(1).max(1);
    let limit = limit.unwrap_or(READ_LINES).clamp(1, READ_LINES);
    if from > total {
        return Err(ToolError::Rejected(format!(
            "entry {seq} has {total} lines; offset {from} is past the end"
        )));
    }
    let mut out = String::new();
    let mut shown = 0usize;
    let mut budget_hit = false;
    for (index, line) in lines.iter().enumerate().skip(from - 1).take(limit) {
        let rendered = format!("{:>6}\t{}\n", index + 1, clip_line(line));
        if shown > 0 && out.chars().count() + rendered.chars().count() > READ_CHARS {
            budget_hit = true;
            break;
        }
        out.push_str(&rendered);
        shown += 1;
    }
    let next = from + shown;
    if next <= total {
        let why = if budget_hit {
            "byte budget"
        } else {
            "line limit"
        };
        out.push_str(&format!(
            "\u{2026} {} more lines of {} ({why}); read again with offset {next}\n",
            total - next + 1,
            total
        ));
    }
    Ok(out)
}

/// The paths and line range a read asks for, with the same defaults and
/// clamps the read tool uses. A caller that keeps a map of what was already
/// read asks this rather than repeating the parsing and drifting from it.
pub fn read_window(args: &Value) -> Option<(Vec<String>, usize, usize)> {
    let paths = asked_paths(args).ok()?;
    let offset = arg_num(args, "offset").unwrap_or(1).max(1);
    let limit = arg_num(args, "limit")
        .unwrap_or(READ_LINES)
        .clamp(1, READ_LINES);
    Some((paths, offset, limit))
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
        "Replace one or more unique anchors in a file."
    }
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let path = arg_str(&args, "path")?;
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
        // `text` is the documented field; `pattern` is the name every other
        // search tool gives it, and a model that reaches for it meant the
        // same question. Accept both rather than costing a round to correct.
        let pattern = match arg_str(&args, "text") {
            Ok(text) => text,
            Err(missing) => args
                .get("pattern")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or(missing)?,
        };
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
            if found.within_hidden {
                let named = within.as_deref().unwrap_or_default();
                return Ok(ToolOutput::ok(format!(
                    "{named:?} is outside discovery: it is git-ignored or operational; \
                     press X at the surface to include a path, or name a file inside it"
                )));
            }
            let among = match &names {
                Some(glob) => format!(" in files matching {glob:?}"),
                None => String::new(),
            };
            let mut said = format!(
                "no lines contain {pattern:?}{among} ({} files searched)",
                found.files
            );
            if found.files == 0 && names.is_some() {
                said.push_str("; the glob matched no files");
            }
            if found.skipped > 0 {
                said.push_str(&format!(
                    "; {} hidden path{} skipped by the scope (name a file directly, or press X to include a path)",
                    found.skipped,
                    if found.skipped == 1 { "" } else { "s" }
                ));
            }
            return Ok(ToolOutput::ok(said));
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
        "Write a whole file inside the workspace root."
    }
    async fn call(&mut self, args: Value) -> Result<ToolOutput, ToolError> {
        let path = arg_str(&args, "path")?;
        let content = arg_str(&args, "content")?;
        self.workspace.write(&path, &content)?;
        Ok(ToolOutput::ok(format!("wrote {path}")))
    }
}
