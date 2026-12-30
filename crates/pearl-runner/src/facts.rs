//! facts --- the few statements the harness adds around the model's own work.
//!
//! The prompt and the loop are the model's; this module owns only the compact
//! status line the normal row currently appends after every turn, and the
//! handover a settled row leaves for the next one.

use pearl_core::Node;
use pearl_cost::tokens;

/// Python's `{n:,}` thousands separator.
pub(crate) fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The normal-row status line, currently in FreeHand's exact shape.
/// `cost_usd` is absent when the endpoint did not report money; FreeHand then
/// omits the cost field.
#[allow(clippy::too_many_arguments)]
pub fn status(
    turn: u32,
    context_tokens: u32,
    context_window: Option<u32>,
    input_tokens: u64,
    cached_tokens: u64,
    output_tokens: u64,
    cost_usd: Option<f64>,
    elapsed_secs: f64,
) -> String {
    let window = match context_window {
        Some(window) if window > 0 => format!(" / {}", commas(u64::from(window))),
        _ => String::new(),
    };
    let cost = match cost_usd {
        Some(cost) => format!(" | ${cost:.2}"),
        None => String::new(),
    };
    format!(
        "[harness] turn {turn} | context {}{window} tokens | total in {} (cached {}) out {}{cost} | {:.1} min elapsed",
        commas(u64::from(context_tokens)),
        commas(input_tokens),
        commas(cached_tokens),
        commas(output_tokens),
        elapsed_secs / 60.0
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

/// How many changed paths a handover names. The report names five; the
/// handover is one wire line, so it keeps the first three and counts the rest.
const HANDOVER_PATHS: usize = 3;

/// The longest a clipped part of a handover may be.
const HANDOVER_WORD: usize = 160;

/// What a settled row leaves for the row after it.
///
/// The line is rebuilt from the node alone: the count and names of the paths
/// it wrote, the commits it landed, the price it promised, the rounds and
/// tokens it spent, and -- for a row that answered -- the last line it
/// established. Nothing is written by a second model call and nothing is
/// random; an older node without paths or a result simply carries less.
pub fn handover(node: &Node, stopped: Option<&str>) -> String {
    let title = clip_one_line(&node.title, HANDOVER_WORD);
    let moved = changed(node);
    let commits = commits(node.commits);
    let where_it_stopped = match stopped.map(|said| clip_one_line(said, HANDOVER_WORD)) {
        Some(said) if !said.is_empty() => format!(", stopped: {said}"),
        _ => String::new(),
    };
    let promised = match node.plan {
        Some(plan) => format!(", promised {plan}"),
        None => String::from(", promised nothing"),
    };
    let established = established(node);
    format!(
        "handed on: {title} -- {moved}{commits}{promised}, spent {}r/{} up{established}{where_it_stopped}",
        node.cost.rounds,
        tokens(node.cost.up),
    )
}

fn changed(node: &Node) -> String {
    match node.changed {
        Some(0) => String::from("nothing in the tree changed"),
        Some(1) => match node.changed_paths.first() {
            Some(path) => format!("one path changed: {}", clip_one_line(path, 80)),
            None => String::from("one path changed"),
        },
        Some(paths) => {
            let mut said = format!("{paths} paths changed");
            if node.changed_paths.is_empty() {
                return said;
            }
            let listed = node.changed_paths.len().min(HANDOVER_PATHS);
            let names: Vec<String> = node.changed_paths[..listed]
                .iter()
                .map(|path| clip_one_line(path, 80))
                .collect();
            let rest = (paths as usize).saturating_sub(listed);
            said.push_str(": ");
            said.push_str(&names.join(", "));
            if rest > 0 {
                said.push_str(&format!(", and {rest} more"));
            }
            said
        }
        None => String::from("the tree was not measured"),
    }
}

fn commits(commits: Option<u32>) -> String {
    match commits {
        Some(0) => String::from(", no commits"),
        Some(1) => String::from(", 1 commit"),
        Some(n) => format!(", {n} commits"),
        None => String::new(),
    }
}

fn established(node: &Node) -> String {
    if node.state != pearl_core::NodeState::Done {
        return String::new();
    }
    let Some(result) = node.result.as_deref() else {
        return String::new();
    };
    let mut parts = Vec::new();
    let tail = last_line(result);
    if !tail.is_empty() {
        parts.push(format!("established: {}", clip_one_line(&tail, 140)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(", {}", parts.join("; "))
    }
}

fn last_line(said: &str) -> String {
    said.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("```"))
        .unwrap_or_default()
        .to_string()
}

fn clip_one_line(said: &str, limit: usize) -> String {
    let line = said.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_line_has_the_normal_rows_shape() {
        assert_eq!(
            status(
                7,
                12_345,
                Some(200_000),
                50_000,
                1_234,
                2_000,
                Some(0.1234),
                90.0
            ),
            "[harness] turn 7 | context 12,345 / 200,000 tokens | total in 50,000 (cached 1,234) out 2,000 | $0.12 | 1.5 min elapsed"
        );
        assert_eq!(
            status(1, 10, None, 10, 0, 2, None, 3.0),
            "[harness] turn 1 | context 10 tokens | total in 10 (cached 0) out 2 | 0.1 min elapsed"
        );
    }

    fn finished(title: &str, result: Option<&str>) -> Node {
        let mut node = Node::new(pearl_core::NodeId::new(), None, title);
        node.state = pearl_core::NodeState::Done;
        node.result = result.map(str::to_string);
        node.changed = Some(4);
        node.changed_paths = vec![
            String::from("a.rs"),
            String::from("b.rs"),
            String::from("c.rs"),
        ];
        node.commits = Some(2);
        node.cost = pearl_cost::Cost {
            rounds: 6,
            up: 1_234,
            down: 90,
            ..Default::default()
        };
        node.plan = Some(pearl_core::Plan {
            rounds: 8,
            tokens: 2_400,
            minutes: 2,
            estimated: false,
        });
        node
    }

    #[test]
    fn given_a_finished_row_then_the_handover_names_what_it_changed_and_established() {
        let node = finished(
            "fix the parser",
            Some("I traced the read path.\nConclusion: the piped sed range was missed."),
        );
        let line = handover(&node, None);
        assert!(
            line.starts_with(
                "handed on: fix the parser -- 4 paths changed: a.rs, b.rs, c.rs, and 1 more"
            ),
            "the handover did not name the changed paths: {line}"
        );
        assert!(line.contains(", 2 commits"), "{line}");
        assert!(line.contains(", promised ~8 rounds"), "{line}");
        assert!(line.contains(", spent 6r/1.2k up"), "{line}");
        assert!(
            line.contains("established: Conclusion: the piped sed range was missed."),
            "the handover did not carry what the row established: {line}"
        );
        assert!(!line.contains('\n'), "a handover is one line: {line}");
        assert_eq!(
            line,
            handover(&node, None),
            "the same node must hand on the same line"
        );
    }

    #[test]
    fn given_a_done_row_without_a_result_then_the_handover_still_states_the_known_facts() {
        let node = finished("an older row", None);
        let line = handover(&node, None);
        assert!(
            line.starts_with("handed on: an older row -- 4 paths changed"),
            "{line}"
        );
        assert!(line.contains(", 2 commits"), "{line}");
        assert!(!line.contains("established:"), "{line}");
        assert!(!line.contains("left:"), "{line}");
    }

    #[test]
    fn given_a_stopped_row_then_the_handover_names_why_and_does_not_claim_a_result() {
        let mut node = finished("a failed row", Some("a stale result"));
        node.state = pearl_core::NodeState::Failed;
        let line = handover(&node, Some("the endpoint refused the request"));
        assert!(
            line.contains("stopped: the endpoint refused the request"),
            "the reason it stopped was lost: {line}"
        );
        assert!(
            !line.contains("established:"),
            "a failed row must not pass on a result as established: {line}"
        );
    }

    #[test]
    fn given_a_long_multiline_title_and_result_then_the_handover_stays_one_clipped_line() {
        let mut node = finished(
            "first line\nsecond line",
            Some(&format!("{}\n{}", "x".repeat(200), "tail".repeat(100))),
        );
        node.title = format!("{}\nsecond line", "title".repeat(40));
        let line = handover(&node, None);
        assert!(!line.contains('\n'), "the handover kept a newline: {line}");
        assert!(line.contains('…'), "a long part was not clipped: {line}");
        assert!(
            line.len() < 900,
            "the handover was not bounded: {} bytes",
            line.len()
        );
    }
}
