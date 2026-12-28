//! cost --- what a piece of work took, in tokens and in time.
//! One ledger read at three scopes: a round, a task, and the directory. The
//! numbers are the provider's own counts and the clock's own elapsed time, so
//! the three readings add up rather than being three opinions about the same
//! work.

use serde::{Deserialize, Serialize};

/// The one mark that separates fields on every line the surface draws.
const FIELD_SEP: &str = "\u{22ee} ";

fn pearls_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tokens up, tokens down, and how long the waiting was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    /// Prompt tokens billed, including the part the cache served.
    pub up: u32,
    /// Completion tokens billed.
    pub down: u32,
    /// The part of `down` (or the reasoning field the endpoint reported) that
    /// was thinking rather than answer or tool arguments. A reasoning model
    /// can spend most of its bill here, and it is invisible in an ordinary
    /// output count.
    #[serde(default, skip_serializing_if = "zero")]
    pub reasoning: u32,
    /// Pictures the request carried. Their tokens are in `up` as reported by
    /// the endpoint; this count only says why a bill cannot be priced from a
    /// text-only rate card.
    #[serde(default, skip_serializing_if = "zero")]
    pub images: u32,
    /// Wall time the round took, in milliseconds: the wait for the endpoint
    /// plus the tools it asked for. The human's clock, so a row's lines add up
    /// to the time they watched.
    pub ms: u64,
    /// The part of `ms` the round's own tools ran, in milliseconds. A round
    /// that waited two seconds and then ran a two-minute build reads `ms` as
    /// that whole wait; this is the number that says which half was the
    /// endpoint and which the tool, so a slow tool is never read as a slow
    /// model. Written when a round's tools settle, and zero for a bill whose
    /// tools have not reported yet or ran instantly.
    #[serde(default, skip_serializing_if = "zero_u64")]
    pub tool_ms: u64,
    /// Time from the request leaving to the first content delta arriving,
    /// summed over the rounds that streamed. `None` means no round here was
    /// measured: a log written before streaming, or a wire that answered whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
    /// Time from the first content delta to the last, summed over the rounds
    /// that streamed. Paired with `ttft_ms`; the decode rate is
    /// `down / gen_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gen_ms: Option<u64>,
    /// How many requests this covers.
    pub rounds: u32,
    /// How many of the prompt tokens the endpoint served from its cache.
    ///
    /// The part the cache served is billed at a fraction of the part it was
    /// not, so a prompt count without this one cannot be read as money. It
    /// belongs on the bill rather than only in memory: a window reopened on a
    /// directory reads the row's cost from the log, and a reading that was
    /// never written is a reading the next window does not have.
    #[serde(default, skip_serializing_if = "zero")]
    pub cached: u32,
    /// How many times this row's own history was folded: a page written, or a
    /// stretch of old outputs reduced to a line each.
    ///
    /// A fold is the one thing about a row that no round's bill can show. Two
    /// requests that read very different amounts of history bill the same way
    /// when the second one is the first one folded, and a design whose whole
    /// saving is that fold has to say how often it happened or nobody can
    /// tell whether it is paying for itself.
    #[serde(default, skip_serializing_if = "zero")]
    pub folded: u32,
    /// How many times the endpoint refused this row's request for length.
    ///
    /// A refusal is the endpoint stating the fold did not reach far enough,
    /// and it is the only reading of the window that is not a guess. It is also
    /// the alarm: the point was supposed to keep the request under the window,
    /// so a count above zero means the point was wrong for this model.
    #[serde(default, skip_serializing_if = "zero")]
    pub window_full: u32,
    /// How many rounds the refusal made the request leave out of its front.
    ///
    /// These are the words that really did go: they are in the log and nowhere
    /// in the conversation, so no tool in the request can reach them. Counting
    /// them is what turns "it seemed to lose track" into a number.
    #[serde(default, skip_serializing_if = "zero")]
    pub left_out: u32,
    /// Money the endpoint reported with the answer, in billionths of a USD.
    ///
    /// `None` means the vendor did not report money; an estimate is not
    /// written here. An amount the vendor reported is an invoice, not an
    /// arithmetic claim, and the status line says `actual` for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_usd_nano: Option<u64>,
}

/// Whether a count is worth writing down. A log written before the cache was
/// measured has no such field, and a bill that hit nothing has nothing to say.
fn zero(n: &u32) -> bool {
    *n == 0
}

fn zero_u64(n: &u64) -> bool {
    *n == 0
}

/// Sum of two readings that may each be absent: either present is a reading,
/// and neither is still none.
fn add_optional(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

impl Cost {
    /// A single request's cost.
    pub fn round(up: u32, down: u32, ms: u64) -> Self {
        Self::round_with_images(up, down, 0, ms)
    }

    /// A request that carried pictures. The count is not money; it is the
    /// reason an estimate may have to stay unknown.
    pub fn round_with_images(up: u32, down: u32, images: u32, ms: u64) -> Self {
        Self {
            up,
            down,
            images,
            ms,
            rounds: 1,
            cached: 0,
            ..Self::default()
        }
    }

    /// Add another request's cost to this one.
    pub fn add(&mut self, other: Cost) {
        let empty = self.rounds == 0;
        self.up = self.up.saturating_add(other.up);
        self.down = self.down.saturating_add(other.down);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.images = self.images.saturating_add(other.images);
        self.ms = self.ms.saturating_add(other.ms);
        self.tool_ms = self.tool_ms.saturating_add(other.tool_ms);
        self.ttft_ms = add_optional(self.ttft_ms, other.ttft_ms);
        self.gen_ms = add_optional(self.gen_ms, other.gen_ms);
        self.rounds = self.rounds.saturating_add(other.rounds);
        self.cached = self.cached.saturating_add(other.cached);
        self.folded = self.folded.saturating_add(other.folded);
        self.window_full = self.window_full.saturating_add(other.window_full);
        self.left_out = self.left_out.saturating_add(other.left_out);
        self.actual_usd_nano = match (self.actual_usd_nano, other.actual_usd_nano) {
            (Some(a), Some(b)) => Some(a.saturating_add(b)),
            (None, Some(b)) if empty => Some(b),
            _ => None,
        };
    }

    /// What the fold did to this row, in one line, or `None` when it did
    /// nothing: `91% cached⋮ folded twice⋮ the window was full once, 7
    /// rounds left out`.
    ///
    /// The cache share is here rather than on every bill because it is a
    /// total: a round's own rate jumps with what the round happened to add,
    /// and the figure worth acting on is what the row has saved so far. The
    /// two fold readings follow it, and each one says nothing until it has
    /// something to say -- a row that never folded and never overflowed has no
    /// ledger, because a zero on a row is a claim about a thing that did not
    /// happen.
    pub fn ledger(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if let Some(rate) = self.cache_rate() {
            parts.push(format!("{rate}% cached"));
        }
        if self.images > 0 {
            parts.push(match self.images {
                1 => String::from("1 image"),
                n => format!("{n} images"),
            });
        }
        if self.folded > 0 {
            parts.push(match self.folded {
                1 => String::from("folded once"),
                n => format!("folded {n} times"),
            });
        }
        if self.window_full > 0 {
            let mut said = match self.window_full {
                1 => String::from("the window was full once"),
                n => format!("the window was full {n} times"),
            };
            if self.left_out > 0 {
                said.push_str(&match self.left_out {
                    1 => String::from(", 1 round left out"),
                    n => format!(", {n} rounds left out"),
                });
            }
            parts.push(said);
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(FIELD_SEP))
        }
    }

    /// The share of the prompt the cache served, or `None` when nothing was
    /// billed: an unknown rate is not a zero rate.
    pub fn cache_rate(&self) -> Option<u32> {
        if self.up == 0 {
            return None;
        }
        Some(self.cached * 100 / self.up)
    }

    /// Whether anything has been measured yet. An empty cost is not shown:
    /// `↑0 ↓0 0.0s` on a task that has not run is a claim, not a reading.
    pub fn is_empty(&self) -> bool {
        self.rounds == 0
    }

    /// The time alone, for a round's detail line: the wait with a tenth below a
    /// minute, matching the round line above it, where `describe_time_seconds`
    /// is the whole-second reading a live list row is redrawn with.
    pub fn describe_time(&self) -> String {
        elapsed(self.ms)
    }

    pub fn describe(&self) -> String {
        format!(
            "↑{} ↓{} {}",
            self.prompt(),
            tokens(self.down),
            elapsed(self.ms)
        )
    }

    /// A live row's reading, counted in whole seconds: a list row redrawn ten
    /// times a second for a tenth nobody reads would re-lay the list with it.
    pub fn describe_time_seconds(&self) -> String {
        duration_seconds(self.ms)
    }

    /// The live-row twin of `describe`, with the wait in whole seconds.
    pub fn describe_seconds(&self) -> String {
        format!(
            "↑{} ↓{} {}",
            self.prompt(),
            tokens(self.down),
            duration_seconds(self.ms)
        )
    }

    /// The prompt, told as the two things it was: `6.8k+77.8k` is what this
    /// request sent new and what the cache handed back without being sent.
    ///
    /// The total on its own hides the only number that decides the bill: the
    /// tenth round of a task is cheap or dear depending on how much of it the
    /// cache already had, and `↑84.6k` says the same thing whether it was six
    /// thousand new tokens or eighty. Both halves are spelled in one unit
    /// because they are one reading -- `800+84.0k` would be two units in one
    /// number and no eye compares them.
    ///
    /// Both halves are always said, a cold request's second one as `0`: a
    /// reading that drops the zero is a reading whose shape has to be known
    /// before it can be compared, and the header, a row and a bill are read
    /// side by side.
    fn prompt(&self) -> String {
        let cached = self.cached.min(self.up);
        let (fresh, cached) = in_one_unit(self.up - cached, cached);
        format!("{fresh}+{cached}")
    }

    /// The same reading with a different figure in the `↑` place.
    ///
    /// A round does not add the tokens it reads: it re-reads the conversation
    /// and bills for all of it. A bill that knows the split puts its fresh
    /// figure and the provider's cached figure in the `↑` place, so the line
    /// says both things and leaves the whole charge in the ledger the row sums.
    pub fn describe_as(&self, up: &str) -> String {
        format!("↑{up} ↓{} {}", tokens(self.down), elapsed(self.ms))
    }
}

/// What the loop expected the next request to cost, before it was sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Estimate {
    pub up: u32,
    pub cached: u32,
    pub down: u32,
    pub ms: u64,
}

/// What the round's tools did, when it was not what was asked.
///
/// A round's bill says what it was for and what it cost. Whether the command
/// it ran worked is the one fact a reader wants next, and until this was kept
/// the only place it survived was the model's own answer: the loop told the
/// model `exit 101`, the bill did not, and `cargo test` that came apart on
/// round 3 of a row that ended `✓` was a failure nobody could read back.
///
/// It rides on the round, not on the shell: a read that found nothing and an
/// edit the sandbox refused are the same kind of news. Only a round that did
/// not work carries one; a round that worked says nothing, and a log written
/// before this was kept reads as a round with no outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundOutcome {
    /// The command ended with this code.
    Exit(i32),
    /// The round's tool did not do what was asked, in its own words.
    Refused(String),
}

impl RoundOutcome {
    /// The mark a line carries beside the round's work: `✗ 101`, `✗ timed out`.
    /// Short, because it stands inside the note's own column.
    pub fn mark(&self) -> String {
        match self {
            Self::Exit(code) => format!("✗ {code}"),
            Self::Refused(why) => format!("✗ {}", pearls_one_line(why)),
        }
    }
}

/// What a round said and did inside the one request it is billed for: the
/// words the model spoke beside its calls, the calls it asked for, and what
/// the tools answered.
///
/// The bill says what the round cost; this says what the round was. A row
/// restored from the log can then be read the way it ran: what was thought,
/// what was asked of the machine, what came back. A round that answered
/// without calling anything has no turns, and an old bill has none either:
/// `#[serde(default)]` leaves it empty rather than refusing the record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// What the model said beside its calls, when it said anything.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
    /// The calls this round asked for, as the wire wrote them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call: String,
    /// What the tools answered, the rounds' results in the order they came.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub result: String,
}

/// One request: the bill it took and, in a few words, what it was doing.
///
/// A bill on its own is a number that no round owns -- `round 3  ↑12.4k` says a
/// round was expensive without saying what it spent the money on. The note is
/// the work: the tool call it made, or `answer` when it was the last round.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bill {
    /// The provider's bill for this one request.
    pub cost: Cost,
    /// The part of that prompt the cache did not serve, in the provider's
    /// prompt-token count.
    ///
    /// The bill above is the whole conversation the request read, because that
    /// is what a provider charges for. Fresh is the half the bill line names
    /// in front of the cached half; the two sum to the prompt the round cost,
    /// so a row of bills says what each round sent fresh and what the cache
    /// handed back. `None` when the record was written before this split was
    /// kept: the bill then falls back to the charge's own split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    /// What the request asked for, in the width of a line.
    pub note: String,
    /// When the endpoint answered, in milliseconds since the Unix epoch.
    ///
    /// A bill without a time is a number with no interval: a spend window
    /// cannot say what fell inside it, and a discount that depends on the
    /// hour of the request would be evaluated against the hour of the report.
    /// Old logs have no such field; they are still bills, with no window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// The house that was billed for this round, as the selected row named it
    /// when the request went out. A price belongs to the house that charges;
    /// without this the surface would price an old round with whichever row
    /// happens to be selected now, and a yuan bill could be read in dollars.
    /// Old logs have no such field; a bill without a house has no price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub house: Option<String>,
    /// The model the request went out with, captured when it was sent rather
    /// than read back after the answer. Two models of one house can have
    /// different rates; without this an old round would be priced by whichever
    /// model the row holds now. Old logs have no such field; a bill without a
    /// model falls back to the selected row's model, as one without a house
    /// falls back to its house.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What the loop expected before the request went out. Kept beside the
    /// actual bill so the human sees a miss as a miss, and the next estimate
    /// has a record to learn from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Estimate>,
    /// What this round's tools did, when it was not what was asked.
    ///
    /// A round is billed when the model answers and its tools run after that,
    /// so this is written onto the bill the round already has: the money and
    /// the outcome are one round's, and a reader asking which round of a row
    /// went wrong reads both off the same line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<RoundOutcome>,
    /// What the model worked out in this round, read back from the log's own
    /// thinking entries. A round's thinking is the round's, not the row's: an
    /// old bill, or one read before the thinking was joined, keeps `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought: Option<String>,
    /// What this round said and did: the calls it asked for and what came
    /// back. Empty for a round that answered without calling a tool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<Turn>,
}

impl Bill {
    /// A bill for a round that knows what it did.
    pub fn doing(cost: Cost, note: impl Into<String>) -> Self {
        Self {
            cost,
            added: None,
            note: note.into(),
            at: None,
            house: None,
            model: None,
            estimate: None,
            outcome: None,
            thought: None,
            turns: Vec::new(),
        }
    }

    /// The same bill, stamped with the moment the endpoint answered.
    pub fn at(mut self, millis: i64) -> Self {
        self.at = Some(millis);
        self
    }

    /// The same bill, named for the house that charged it. An unpriced house
    /// is not guessed: a bill without one keeps no card and stays tokens.
    pub fn house(mut self, name: impl Into<String>) -> Self {
        self.house = Some(name.into());
        self
    }

    /// The same bill, named for the model that was actually asked for. A card
    /// is chosen with this name, not the row's current one, so switching model
    /// inside a house cannot reprice work that was already billed.
    pub fn model(mut self, name: impl Into<String>) -> Self {
        self.model = Some(name.into());
        self
    }

    /// A bill for a round that knows what it did and how much of what it read
    /// the cache did not serve.
    pub fn reading(cost: Cost, added: u32, note: impl Into<String>) -> Self {
        Self {
            cost,
            added: Some(added),
            note: note.into(),
            at: None,
            house: None,
            model: None,
            estimate: None,
            outcome: None,
            thought: None,
            turns: Vec::new(),
        }
    }

    /// The same bill, marked with what the round's tools did.
    pub fn outcome(mut self, outcome: RoundOutcome) -> Self {
        self.outcome = Some(outcome);
        self
    }

    /// The bill the way a line prints it.
    ///
    /// `↑6.8k+77.8k` is the fresh part of the prompt and what the cache served
    /// it: the second figure is the provider's own cached count, capped at the
    /// charge, so a round the cache served nothing prints a zero and means it.
    /// When both halves are known they sum to the prompt the round cost:
    /// `↑0.5k+1.0k` is a round that re-read a conversation it already knew, and
    /// `↑1.0k+0` is a first round whose prompt was all fresh.
    ///
    /// A bill read back from an older log has no fresh count to name and falls
    /// back to the charge's own split.
    pub fn bill(&self) -> String {
        match self.added {
            Some(added) if added < self.cost.up => {
                let cached = self.cost.cached.min(self.cost.up);
                let (added, cached) = in_one_unit(added, cached);
                self.cost.describe_as(&format!("{added}+{cached}"))
            }
            _ => self.cost.describe(),
        }
    }

    /// A short reading for a line: `read crates/x.rs  ↑1.2k ↓340 0.4s`.
    pub fn describe(&self) -> String {
        if self.note.is_empty() {
            self.bill()
        } else {
            format!("{}  {}", self.note, self.bill())
        }
    }
}

/// A cost with no work attached still has to be a bill: a caller that knows
/// only the bill (a story) should not have to invent a note.
impl From<Cost> for Bill {
    fn from(cost: Cost) -> Self {
        Self {
            cost,
            added: None,
            note: String::new(),
            at: None,
            house: None,
            model: None,
            estimate: None,
            outcome: None,
            thought: None,
            turns: Vec::new(),
        }
    }
}

/// Tokens with a `k` once they are worth one, so a five-figure count does not
/// push the title off the screen.
pub fn tokens(n: u32) -> String {
    if n >= ROUNDS_TO_A_MILLION {
        million(n)
    } else if n >= 1000 {
        format!("{:.1}k", f64::from(n) / 1000.0)
    } else {
        n.to_string()
    }
}

/// Where `k` stops being the largest unit: past this, one decimal of a
/// thousand rounds up to `1000.0k`, which is a million spelled the long way.
const ROUNDS_TO_A_MILLION: u32 = 999_950;

fn million(n: u32) -> String {
    format!("{:.1}m", f64::from(n) / 1_000_000.0)
}

/// Two counts that make up one reading, in the unit of the larger so that the
/// pair reads as arithmetic rather than as two measurements.
fn in_one_unit(a: u32, b: u32) -> (String, String) {
    let top = a.max(b);
    let (scale, suffix) = if top >= ROUNDS_TO_A_MILLION {
        (1_000_000.0, "m")
    } else if top >= 1000 {
        (1000.0, "k")
    } else {
        (1.0, "")
    };
    let one = |n: u32| {
        if n == 0 || suffix.is_empty() {
            n.to_string()
        } else {
            format!("{:.1}{suffix}", f64::from(n) / scale)
        }
    };
    (one(a), one(b))
}

/// Elapsed milliseconds in whole seconds: `42s`, `3m07s`, `1h30m`. Hours
/// are the largest unit, so a task that runs a night reads `26h05m`.
pub fn duration_seconds(ms: u64) -> String {
    let secs = ms / 1_000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// Elapsed time with one decimal below a minute, then whole seconds.
fn elapsed(ms: u64) -> String {
    let secs = ms as f64 / 1000.0;
    if secs < 60.0 {
        format!("{secs:.1}s")
    } else {
        duration_seconds(ms)
    }
}
