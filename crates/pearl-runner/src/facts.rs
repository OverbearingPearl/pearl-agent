//! facts --- the small statements the loop adds around the model's own work.
//!
//! The prompt is the model's; this module owns only the few facts the harness
//! must add: a page it wrote, an overflow note, a row's handover, and the
//! compact status line appended to each request. Everything is rebuilt from
//! the row and kept short, so it never turns into a second prompt.

use pearl_core::{Node, tokens};

/// The page a round wrote to stand in for the rounds before it.
pub fn carry(said: &str) -> Option<String> {
    let mut inside = false;
    let mut page = String::new();
    for line in said.lines() {
        if inside {
            if line.trim_start().starts_with("```") {
                let page = page.trim();
                return (!page.is_empty()).then(|| page.to_string());
            }
            page.push_str(line);
            page.push('\n');
        } else if opens_a_page(line) {
            inside = true;
        }
    }
    None
}

fn opens_a_page(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("```")
        .is_some_and(|tag| tag.trim() == "carry")
}

/// The round's words with the page taken out.
pub fn without_page(said: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in said.lines() {
        if inside {
            if line.trim_start().starts_with("```") {
                inside = false;
            }
            continue;
        }
        if opens_a_page(line) {
            inside = true;
            continue;
        }
        out.push(line);
    }
    out.join("\n").trim().to_string()
}

/// The compact status line appended at the tail of each request.
///
/// It is not stored in the log: because it sits last, the next request shares
/// the whole prior prefix and only pays for this small line again.
pub fn status(
    round: usize,
    soft: usize,
    hard: usize,
    carried: u32,
    budget: u32,
    point: u32,
    spent: pearl_core::Cost,
) -> String {
    let mut line = format!(
        "[harness] turn {round}/{hard} | context {} / {} budget | spent {} up ({}% cached) {} down, {:.1}s",
        tokens(carried),
        tokens(budget),
        tokens(spent.up),
        spent.cache_rate().unwrap_or(0),
        tokens(spent.down),
        spent.ms as f64 / 1000.0,
    );
    if round >= hard {
        line.push_str(" | hard turn limit reached: answer now without tools");
    } else if round >= soft {
        line.push_str(
            " | start concluding: verify only what is needed, then answer or name the blocker",
        );
    } else if carried >= point {
        line.push_str(
            " | context is nearly full: write a ```carry page with what matters and what is left, then continue",
        );
    }
    line
}

/// The line a request carries when the window refused it and rounds were left
/// out to make it fit.
pub fn left_out(rounds: usize) -> String {
    format!(
        "[harness] {rounds} older turns were left out of this request to fit the window; the log keeps them"
    )
}

/// What a settled row leaves for the row after it.
pub fn handover(node: &Node, stopped: Option<&str>) -> String {
    let moved = match node.changed {
        Some(0) => String::from("nothing in the tree changed"),
        Some(1) => String::from("one path changed"),
        Some(paths) => format!("{paths} paths changed"),
        None => String::from("the tree was not measured"),
    };
    let where_it_stopped = match stopped.map(one_line) {
        Some(said) if !said.is_empty() => format!(", stopped: {said}"),
        _ => String::new(),
    };
    format!(
        "handed on: {} -- {moved}, spent {}r/{} up{where_it_stopped}",
        node.title,
        node.cost.rounds,
        tokens(node.cost.up),
    )
}

fn one_line(said: &str) -> String {
    let line = said.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(160) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}
