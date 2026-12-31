//! oneshot --- the oneshot row's prompt and control-flow helpers, currently
//! copied verbatim from mini-swe-agent. Provenance, not a permanent contract.
//!
//! A oneshot row currently runs mini-swe-agent's shape: one system message,
//! one instance message, bash tool calls, JSON observations, and the
//! format-error retry ladder. Nothing here adds a status line; the upstream
//! shape is the starting point, not a permanent contract.

use pearl_provider::{Completion, ToolSpec};
use serde_json::Value;

/// The oneshot system template, currently copied from mini-swe-agent.
pub(crate) const SYSTEM_TEMPLATE: &str = crate::prompts::ONESHOT_SYSTEM;

/// The bash tool's name.
pub(crate) const BASH: &str = "bash";
/// The bash tool's description.
pub(crate) const BASH_DESCRIPTION: &str = crate::prompts::ONESHOT_BASH_DESCRIPTION;
/// The sentinel echo that submits a oneshot task.
pub(crate) const SENTINEL: &str = "COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT";
/// The oneshot consecutive-format-error ceiling, currently mini-swe-agent's
/// default.
pub(crate) const MAX_FORMAT_ERRORS: usize = 3;
/// The oneshot command timeout in seconds, currently mini-swe-agent's local
/// environment default.
pub(crate) const COMMAND_TIMEOUT_SECS: u64 = 30;
/// The five environment overrides, currently copied from mini-swe-agent's
/// `mini.yaml`.
pub(crate) const ENV: [(&str, &str); 5] = [
    ("PAGER", "cat"),
    ("MANPAGER", "cat"),
    ("LESS", "-R"),
    ("PIP_PROGRESS_BAR", "off"),
    ("TQDM_DISABLE", "1"),
];

/// The oneshot bash tool spec, currently copied from mini-swe-agent's
/// `BASH_TOOL`.
pub(crate) fn bash_spec() -> ToolSpec {
    ToolSpec::new(
        BASH,
        BASH_DESCRIPTION,
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The bash command to execute"
                }
            },
            "required": ["command"]
        }),
    )
}

/// The oneshot instance template, currently copied from mini-swe-agent's
/// `instance_template`, rendered for a task on this machine. `language` is the
/// person's own words when the row knows them, so a oneshot row answers in the
/// language it was asked in (ADR 240).
pub(crate) fn instance_prompt(task: &str, language: Option<&str>) -> String {
    let (system, release, version, machine) = uname();
    crate::prompts::oneshot_instance_prompt(
        task, SENTINEL, &system, &release, &version, &machine, language,
    )
}

/// The `system`, `release`, `version`, `machine` fields `platform.uname()`
/// gives mini-swe-agent's template.
///
/// Windows ships no `uname`, so there the standard library's own constants
/// name the machine. Four failed spawns would otherwise leave the template's
/// `<system_information>` line blank.
#[cfg(windows)]
fn uname() -> (String, String, String, String) {
    (
        std::env::consts::OS.to_string(),
        String::new(),
        String::new(),
        std::env::consts::ARCH.to_string(),
    )
}

#[cfg(not(windows))]
fn uname() -> (String, String, String, String) {
    let one = |flag: &str| {
        std::process::Command::new("uname")
            .arg(flag)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let system = one("-s");
    let release = one("-r");
    let version = one("-v");
    let machine = one("-m");
    (system, release, version, machine)
}

/// The oneshot generic `format_error_template`, currently copied from
/// mini-swe-agent. The pinned
/// provider has no `finish_reason`, so the generic branch is always the one.
pub(crate) fn format_error(error: &str) -> String {
    crate::prompts::oneshot_format_error(error)
}

/// One bash action parsed from a model tool call.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Action {
    /// The raw `command` JSON value; the oneshot harness currently passes it
    /// through to the
    /// shell unvalidated; keeping the value lets us mirror its type errors.
    pub command: Value,
    pub tool_call_id: String,
}

/// The reason a response was not a valid action list. The runner appends the
/// rendered format-error message and counts consecutive failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormatFailure {
    pub error: String,
}

/// Parse the oneshot tool-call action list; validation currently follows
/// mini-swe-agent's `actions_toolcall.py` exactly.
pub(crate) fn parse_actions(completion: &Completion) -> Result<Vec<Action>, FormatFailure> {
    if completion.tool_calls.is_empty() {
        return Err(FormatFailure {
            error: String::from(
                "No tool calls found in the response. Every response MUST include at least one tool call.",
            ),
        });
    }
    let mut actions = Vec::new();
    for call in &completion.tool_calls {
        let mut error_msg = String::new();
        let mut args = Value::Object(serde_json::Map::new());
        match serde_json::from_str::<Value>(&call.function.arguments) {
            Ok(parsed) => args = parsed,
            Err(exc) => {
                error_msg.push_str(&format!(
                    "Error parsing tool call arguments: {}.",
                    python_json_error(&call.function.arguments, &exc)
                ));
            }
        }
        if call.function.name != BASH {
            error_msg.push_str(&format!("Unknown tool '{}'.", call.function.name));
        }
        match &args {
            Value::Object(map) if map.contains_key("command") => {}
            _ => error_msg.push_str("Missing 'command' argument in bash tool call."),
        }
        if !error_msg.is_empty() {
            return Err(FormatFailure {
                error: error_msg.trim().to_string(),
            });
        }
        actions.push(Action {
            command: args.get("command").cloned().unwrap_or(Value::Null),
            tool_call_id: call.id.clone(),
        });
    }
    Ok(actions)
}

/// What a oneshot bash call did, when it was not what was asked: the same
/// reading a normal row writes onto its round's bill, so a round that failed
/// carries the mark on its own line on either kind of row. A call the harness
/// could not run at all (a timeout, a refused spawn) has no exit code to name,
/// so its reason is the refusal's own words.
pub(crate) fn outcome(output: &crate::tools::OneshotBash) -> Option<pearl_cost::RoundOutcome> {
    if !output.exception_info.is_empty() {
        return Some(pearl_cost::RoundOutcome::Refused(
            output.exception_info.clone(),
        ));
    }
    (output.returncode != 0).then_some(pearl_cost::RoundOutcome::Exit(output.returncode))
}

/// Translate a serde_json parse error to Python `json.JSONDecodeError`
/// wording. Python includes a line/column and a character offset; serde's
/// line/column are the same for the errors we can classify.
pub(crate) fn python_json_error(raw: &str, exc: &serde_json::Error) -> String {
    let line = exc.line();
    let column = exc.column();
    let offset = raw
        .char_indices()
        .take_while(|(i, _)| {
            raw[..*i].lines().count() < line
                || (raw[..*i].lines().count() == line
                    && raw[..*i].chars().rev().take_while(|c| *c != '\n').count() + 1 < column)
        })
        .last()
        .map(|(i, _)| i)
        .unwrap_or(0);
    let message = exc.to_string();
    if raw.trim().is_empty() {
        return String::from("Expecting value: line 1 column 1 (char 0)");
    }
    if message.starts_with("expected value") {
        return format!("Expecting value: line {line} column {column} (char {offset})");
    }
    if message.starts_with("key must be a string")
        || message.starts_with("EOF while parsing an object")
    {
        return format!(
            "Expecting property name enclosed in double quotes: line {line} column {column} (char {offset})"
        );
    }
    if message.starts_with("expected `:`") {
        return format!("Expecting ':' delimiter: line {line} column {column} (char {offset})");
    }
    if message.starts_with("expected `,`") || message.starts_with("EOF while parsing a list") {
        return format!("Expecting ',' delimiter: line {line} column {column} (char {offset})");
    }
    if message.starts_with("EOF while parsing a string") {
        return format!("Unterminated string starting at: line 1 column 1 (char 0)");
    }
    if message.starts_with("trailing characters") {
        return format!("Extra data: line {line} column {column} (char {offset})");
    }
    message
}

/// Render one oneshot observation JSON string, currently matching
/// mini-swe-agent's Jinja `observation_template` and `tojson` escaping.
pub(crate) fn render_observation(returncode: i32, output: &str, exception_info: &str) -> String {
    let chars: Vec<char> = output.chars().collect();
    if chars.len() < 10_000 {
        let mut text = format!(
            "{{\n  \"returncode\": {returncode},\n  \"output\": {}",
            tojson(output)
        );
        if !exception_info.is_empty() {
            text.push_str(&format!(", \"exception_info\": {}", tojson(exception_info)));
        }
        text.push_str("\n}");
        text
    } else {
        let head: String = chars[..5000].iter().collect();
        let tail: String = chars[chars.len() - 5000..].iter().collect();
        let mut text = format!(
            "{{\n  \"returncode\": {returncode},\n  \"output_head\": {},\n  \"output_tail\": {},\n  \"elided_chars\": {},\n  \"warning\": \"Output too long.\"",
            tojson(&head),
            tojson(&tail),
            chars.len() - 10_000
        );
        if !exception_info.is_empty() {
            text.push_str(&format!(", \"exception_info\": {}", tojson(exception_info)));
        }
        text.push_str("\n}");
        text
    }
}

/// Jinja's HTML-safe JSON string encoding: ASCII-only, lowercase `\uXXXX`,
/// surrogate pairs for non-BMP code points, and HTML-significant characters
/// escaped.
fn tojson(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\'' => out.push_str("\\u0027"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) <= 0x7f => out.push(c),
            c if (c as u32) <= 0xffff => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let n = c as u32 - 0x1_0000;
                let hi = 0xD800 + (n >> 10);
                let lo = 0xDC00 + (n & 0x3ff);
                out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
            }
        }
    }
    out.push('"');
    out
}

/// Local environment's sentinel check. Returns the submission text when the
/// first non-blank line is the sentinel and the command exited cleanly.
pub(crate) fn check_finished(output: &str, returncode: i32) -> Option<String> {
    if returncode != 0 {
        return None;
    }
    let trimmed = output.trim_start_matches(|c: char| c.is_whitespace());
    let mut lines = trimmed.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim() != SENTINEL {
        return None;
    }
    Some(lines.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observation_matches_oneshot_harness() {
        assert_eq!(
            render_observation(0, "hello", ""),
            "{\n  \"returncode\": 0,\n  \"output\": \"hello\"\n}"
        );
        assert_eq!(
            render_observation(1, "hello", "err"),
            "{\n  \"returncode\": 1,\n  \"output\": \"hello\", \"exception_info\": \"err\"\n}"
        );
        assert_eq!(
            render_observation(0, "a<>&'é😀\n\t\"\\", ""),
            "{\n  \"returncode\": 0,\n  \"output\": \"a\\u003c\\u003e\\u0026\\u0027\\u00e9\\ud83d\\ude00\\n\\t\\\"\\\\\"\n}"
        );
    }

    #[test]
    fn instance_prompt_matches_oneshot_template() {
        let prompt = instance_prompt("do the thing", None);
        assert!(prompt.starts_with(
            "Please solve this issue: do the thing\n\nYou can execute bash commands and edit files to implement the necessary changes."
        ));
        assert!(prompt.contains("## Recommended Workflow"));
        assert!(prompt.contains("## Command Execution Rules"));
        assert!(prompt.contains("COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT"));
        assert!(prompt.contains("<system_information>"));
        assert!(prompt.contains("## Useful command examples"));
        #[cfg(target_os = "macos")]
        assert!(prompt.contains("sed -i ''"));
    }

    #[test]
    fn sentinel_returns_submission() {
        assert_eq!(
            check_finished("  COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\nresult\nmore\n", 0),
            Some(String::from("result\nmore\n"))
        );
        assert_eq!(
            check_finished("COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\n", 1),
            None
        );
    }
}
