//! facts --- the small statements the loop adds around the model's own work.
//!
//! The prompt is the model's; this module owns only the few facts the harness
//! must add: a page it wrote, an overflow note, a row's handover, and the
//! compact status line appended to each request. Everything is rebuilt from
//! the row and kept short, so it never turns into a second prompt.

use pearl_core::Node;
use pearl_cost::tokens;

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
    point: u32,
    spent: pearl_cost::Cost,
    root: Option<&std::path::Path>,
    anchor: Option<&str>,
    asking_price: bool,
    folded: bool,
) -> String {
    let mut line = format!(
        "[harness] turn {round}/{hard} | context {} / {} fold | spent {} up ({}% cached) {} down, {:.1}s",
        tokens(carried),
        tokens(point),
        tokens(spent.up),
        spent.cache_rate().unwrap_or(0),
        tokens(spent.down),
        spent.ms as f64 / 1000.0,
    );
    if let Some(root) = root {
        line.push_str(&format!(" | cwd {}", crate::paths::display(root)));
    }
    if round == 1
        && let Some(anchor) = anchor
        && !anchor.is_empty()
    {
        line.push_str(" | ");
        line.push_str(anchor);
    }
    if asking_price {
        line.push_str(" | this row has no price yet: include one ```plan block (rounds: N, tokens: N, minutes: N) in this answer");
    }
    if round >= hard {
        line.push_str(" | hard turn limit reached: answer now without tools");
    } else if round >= soft {
        line.push_str(
            " | start concluding: verify only what is needed, then answer or name the blocker",
        );
    } else if carried >= point {
        line.push_str(" | context is nearly full: write a ```carry page with what matters and what is left, then continue");
    }
    if folded {
        line.push_str(" | folded results keep [seq N]: call read {\"seq\": N} to get one back");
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

/// A short, calibrated anchor from the last settled rows. A model pricing a
/// new row reads what comparable rows actually ran, not a guess fabricated
/// from nothing. Priced rows also show how far their promise was from what
/// they spent, so an estimate can be corrected without blocking the work.
pub fn price_anchor(
    rows: &[(
        String,
        Option<&'static str>,
        Option<pearl_core::Plan>,
        pearl_cost::Cost,
    )],
) -> Option<String> {
    let rows: Vec<_> = rows.iter().filter(|r| r.3.rounds > 0).collect();
    if rows.is_empty() {
        return None;
    }
    let rounds = median_u32(rows.iter().map(|r| r.3.rounds).collect());
    let up = median_u32(rows.iter().map(|r| r.3.up).collect());
    let minutes = median_u32(
        rows.iter()
            .map(|r| ((r.3.ms as f64) / 60_000.0).round() as u32)
            .collect(),
    );
    let priced: Vec<_> = rows
        .iter()
        .filter_map(|r| r.2.map(|plan| (plan, r.3)))
        .collect();
    let calibration = if priced.is_empty() {
        String::new()
    } else {
        let promised_rounds = median_u32(priced.iter().map(|(p, _)| p.rounds).collect());
        let promised_tokens = median_u32(priced.iter().map(|(p, _)| p.tokens).collect());
        let actual_rounds = median_u32(priced.iter().map(|(_, c)| c.rounds).collect());
        let actual_tokens = median_u32(priced.iter().map(|(_, c)| c.up).collect());
        format!(
            "; priced rows promised ~{}r/~{} and ran ~{}r/~{}",
            promised_rounds,
            tokens(promised_tokens),
            actual_rounds,
            tokens(actual_tokens)
        )
    };
    Some(format!(
        "price anchor from {} settled rows: ~{} rounds, ~{} up, ~{} min{}",
        rows.len(),
        rounds,
        tokens(up),
        minutes,
        calibration
    ))
}

/// The price the harness puts on a row the model left unpriced: the median of
/// the rows settled before it, marked as the estimate it is.
///
/// A row that never says what it will cost still has to face the human with
/// some number, or the promised line flickers in and out with the model's
/// mood. A guess read as a guess is honest; a missing line is not.
pub fn estimated_plan(
    rows: &[(
        String,
        Option<&'static str>,
        Option<pearl_core::Plan>,
        pearl_cost::Cost,
    )],
) -> Option<pearl_core::Plan> {
    let rows: Vec<_> = rows.iter().filter(|r| r.3.rounds > 0).collect();
    if rows.is_empty() {
        return None;
    }
    let rounds = median_u32(rows.iter().map(|r| r.3.rounds).collect());
    let up = median_u32(rows.iter().map(|r| r.3.up).collect());
    let minutes = median_u32(
        rows.iter()
            .map(|r| ((r.3.ms as f64) / 60_000.0).round() as u32)
            .collect(),
    );
    Some(pearl_core::Plan::estimate(rounds, up, minutes))
}

fn median_u32(mut values: Vec<u32>) -> u32 {
    values.sort_unstable();
    values[values.len() / 2]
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
    let promised = match node.plan {
        Some(plan) => format!(", promised {plan}"),
        None => String::from(", promised nothing"),
    };
    format!(
        "handed on: {} -- {moved}{promised}, spent {}r/{} up{where_it_stopped}",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_a_folded_history_the_status_names_the_seq_door() {
        let line = status(
            3,
            8,
            16,
            12_000,
            48_000,
            pearl_cost::Cost::default(),
            None,
            None,
            false,
            true,
        );
        assert!(
            line.contains("read {\"seq\": N}"),
            "the status did not say how a folded result comes back: {line}"
        );
    }

    #[test]
    fn given_no_fold_the_status_does_not_mention_seq() {
        let line = status(
            2,
            8,
            16,
            500,
            48_000,
            pearl_cost::Cost::default(),
            None,
            None,
            false,
            false,
        );
        assert!(!line.contains("[seq N]"), "status: {line}");
    }
}
