//! gauge --- what the window is holding, where the human can see it.
//!
//! A fold that happens silently is indistinguishable from a model that forgot.
//! The runner reports what a request cost and when history folded; the surface
//! reads the same handle, so the fill of the window is on the screen while the
//! work runs rather than in a log afterwards.

use std::collections::HashMap;
use std::sync::MutexGuard;

const FIELD_SEP: &str = "\u{22ee} ";

use pearl_runtime::Shared;

use pearl_core::NodeId;
use pearl_cost::{Bill, Cost};

#[derive(Debug, Default)]
struct Reading {
    prompt_tokens: u32,
    /// How many of the latest request's prompt tokens the provider served
    /// from cache, or `None` until a request reported its cache share.
    last_cached: Option<u32>,
    /// Folds, counted against the line whose history was folded. One count
    /// for the whole directory said "something folded" about a row the human
    /// was looking at and never folded, and said nothing about which line
    /// gave its history up.
    folds: HashMap<NodeId, u32>,
    /// What the whole log has been billed, seeded bills included: the
    /// dashboard draws a lifetime curve, the status line names this launch.
    cost: Cost,
    /// What this launch alone has billed. A launch that has spent nothing
    /// says so, even when the log holds a night of bills: the same row
    /// shows the launch's token and cache readings, and a total that counted
    /// yesterday beside them read as this session's spend.
    launched: Cost,
    /// Cumulative, because a per-request rate jumps with every round and the
    /// figure worth watching is what the log has saved so far.
    prompt_total: u64,
    cache_hit: u64,
    /// The bills this launch has seen, stamped with when the endpoint
    /// answered and which house charged them. A spend that names an interval
    /// needs the time of the work, not the time someone looked at the screen;
    /// a price needs the house that billed, not the row selected at draw time.
    bills: Vec<Charge>,
    /// Whether a seeding read is still walking the log beside the surface.
    /// While true the meter is not yet the whole ledger, so the surface keeps
    /// one wake alive to paint the bills when they land instead of parking on
    /// an empty spend row.
    seed_pending: bool,
}

/// One bill as the meter sees it: when it landed, who billed it, under which
/// model, and what it cost. Kept whole so a rate can be read with the hour,
/// house and model that were in force when the request went out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charge {
    pub at: i64,
    pub house: Option<String>,
    pub model: Option<String>,
    pub cost: Cost,
}

/// The live cost of the conversation, shared by the runner and the surface.
#[derive(Debug, Clone, Default)]
pub struct Gauge {
    reading: Shared<Reading>,
}

impl Gauge {
    pub fn new() -> Self {
        Self::default()
    }

    fn reading(&self) -> MutexGuard<'_, Reading> {
        self.reading.lock()
    }

    /// What the last request was billed for, in the provider's own tokens.
    pub fn spent(&self, prompt_tokens: u32) {
        let mut r = self.reading();
        r.prompt_tokens = prompt_tokens;
        r.last_cached = None;
    }

    /// Record a request's billed prompt and how much of it the provider
    /// served from cache.
    pub fn spent_with_cache(&self, prompt_tokens: u32, cached: u32) {
        let mut r = self.reading();
        r.prompt_tokens = prompt_tokens;
        r.last_cached = Some(cached);
        r.prompt_total += u64::from(prompt_tokens);
        r.cache_hit += u64::from(cached);
    }

    /// A child's spend, counted in the log but not shown as the window.
    /// Children share their parent's gauge and would otherwise leave the
    /// screen at whichever child happened to answer last, while the human is
    /// still watching the parent's row.
    pub fn spent_in_child(&self, prompt_tokens: u32, cached: u32) {
        let mut r = self.reading();
        r.prompt_total += u64::from(prompt_tokens);
        r.cache_hit += u64::from(cached);
    }

    /// The share of this log's prompt tokens served from cache, or `None`
    /// before anything has been sent -- an unknown rate is not a zero rate.
    pub fn cache_rate(&self) -> Option<u32> {
        let r = self.reading();
        if r.prompt_total == 0 {
            return None;
        }
        Some((r.cache_hit * 100 / r.prompt_total) as u32)
    }

    /// The share of the latest billed request's prompt the provider served
    /// from cache, across every line this launch runs -- the same round the
    /// status row's window fill stands at -- or `None` before a request has
    /// reported its cache share.
    ///
    /// `cache_rate` sums the whole launch; this is the one round whose fill
    /// the window shows, so a prefix that just stopped being cached is seen
    /// on the next answer instead of being averaged into an old total.
    pub fn last_cache_rate(&self) -> Option<u32> {
        let r = self.reading();
        let cached = r.last_cached?.min(r.prompt_tokens);
        if r.prompt_tokens == 0 {
            return None;
        }
        Some((u64::from(cached) * 100 / u64::from(r.prompt_tokens)) as u32)
    }

    pub fn prompt_tokens(&self) -> u32 {
        self.reading().prompt_tokens
    }

    /// Add one round's cost to the running total.
    pub fn charge(&self, cost: Cost) {
        self.charge_at(cost, now_millis());
    }

    /// Add one round's cost at the moment the endpoint answered, without a
    /// house name. Kept for callers that have no house to give; such a bill
    /// can be counted in tokens but has no price of its own.
    pub fn charge_at(&self, cost: Cost, at: i64) {
        self.push(cost, at, None, None);
    }

    /// Add one round's cost for the house that billed it. Kept for callers
    /// that know the payer but not the model; such a bill falls back to the
    /// selected row's model at draw time.
    pub fn charge_for(&self, cost: Cost, at: i64, house: impl Into<String>) {
        self.push(cost, at, Some(house.into()), None);
    }

    /// Add one round's cost with the house and model that answered it. The
    /// model is captured when the request goes out, not read back here: by
    /// the time an answer lands the human may have changed rows. The log
    /// writes the same stamp, house and model, so a window read here and one
    /// read back from the log name the same work and the same price.
    pub fn charge_for_model(
        &self,
        cost: Cost,
        at: i64,
        house: impl Into<String>,
        model: impl Into<String>,
    ) {
        self.push(cost, at, Some(house.into()), Some(model.into()));
    }

    /// Bills written before this launch, read back from the log. Every
    /// stamped bill is kept, however old: the windows filter by time when
    /// they are read, while the ledger readings (the dashboard's rounds,
    /// means and by-model price) describe the whole log rather than the last
    /// day. Seeded bills never touch `launched`: the status line's total is
    /// this launch's work.
    pub fn seed_bills(&self, bills: &[Bill], _now: i64) {
        self.seed_bills_chunk(bills.iter().cloned());
        self.finish_seed();
    }

    /// Add a chunk of bills read off the log without holding the whole ledger
    /// in a vector first. The caller parses a bounded chunk, hands its owned
    /// bills here (so the house and model strings move instead of being cloned
    /// into a second copy), and calls `finish_seed` after the last chunk.
    pub fn seed_bills_chunk(&self, bills: impl IntoIterator<Item = Bill>) {
        // Seed under one lock: a night's log can hold thousands of bills, and
        // taking the lock and growing the ledger once per bill made the
        // seeding thread fight the surface for the same mutex.
        let bills = bills.into_iter();
        let (lower, _) = bills.size_hint();
        let mut r = self.reading();
        r.bills.reserve(lower);
        for bill in bills {
            if let Some(at) = bill.at {
                r.bills.push(Charge {
                    at,
                    house: bill.house,
                    model: bill.model,
                    cost: bill.cost,
                });
                r.cost.add(bill.cost);
            }
        }
    }

    /// End the seeding read: the surface may now paint the spend row.
    pub fn finish_seed(&self) {
        self.reading().seed_pending = false;
    }

    /// A seeding read is about to run beside the surface. The bills it lands
    /// are painted on the first frame after they arrive.
    pub fn begin_seed(&self) {
        self.reading().seed_pending = true;
    }

    /// Whether the seeding read is still outstanding.
    pub fn seed_pending(&self) -> bool {
        self.reading().seed_pending
    }

    fn push(&self, cost: Cost, at: i64, house: Option<String>, model: Option<String>) {
        let mut r = self.reading();
        r.bills.push(Charge {
            at,
            house,
            model,
            cost,
        });
        r.cost.add(cost);
        r.launched.add(cost);
    }

    /// The last five minutes, hour and day, each a cost of its own. A window
    /// half-open at the near end: a bill from the future is not a bill spent
    /// yet. Older bills stay in the ledger for the session readings and are
    /// simply outside every window.
    pub fn windows(&self, now: i64) -> [Cost; 3] {
        let r = self.reading();
        let mut out = [Cost::default(); 3];
        // One pass over the ledger fills all three windows: scanning it once
        // per window tripled the work on every status-line redraw.
        for charge in &r.bills {
            if charge.at > now {
                continue;
            }
            let age = now - charge.at;
            for (window, span) in WINDOWS.into_iter().enumerate() {
                if age < span {
                    out[window].add(charge.cost);
                }
            }
        }
        out
    }

    /// The same three windows as whole charges, so a price can be read with
    /// each bill's own hour and house rather than the drawing clock and the
    /// selected row.
    pub fn window_charges(&self, now: i64) -> [Vec<Charge>; 3] {
        let r = self.reading();
        let mut out: [Vec<Charge>; 3] = Default::default();
        for charge in &r.bills {
            if charge.at > now {
                continue;
            }
            let age = now - charge.at;
            for (window, span) in WINDOWS.into_iter().enumerate() {
                if age < span {
                    out[window].push(charge.clone());
                }
            }
        }
        out
    }

    /// Walk every bill that falls inside at least one spend window once, with a
    /// bitmask of the windows it belongs to (`1 << index` in `WINDOWS` order).
    /// A surface prices each bill once and adds it to every window in the
    /// mask, so reading all three windows costs one pass and no clones.
    ///
    /// A bill from the future is not spent yet and is skipped, the same
    /// half-open rule `window_charges` uses.
    pub fn for_each_windowed(&self, now: i64, mut visit: impl FnMut(&Charge, u8)) {
        let r = self.reading();
        for charge in &r.bills {
            if charge.at > now {
                continue;
            }
            let age = now - charge.at;
            let mut mask = 0u8;
            for (window, span) in WINDOWS.into_iter().enumerate() {
                if age < span {
                    mask |= 1 << window;
                }
            }
            if mask != 0 {
                visit(charge, mask);
            }
        }
    }

    /// What the whole directory has cost so far, seeded bills included.
    pub fn cost(&self) -> Cost {
        self.reading().cost
    }

    /// What this launch has cost so far: only the rounds charged since the
    /// process started. `empty` until the launch's first bill lands.
    pub fn launched(&self) -> Cost {
        self.reading().launched
    }

    /// Every bill the meter is still holding, oldest to newest as they were
    /// pushed. The dashboard draws its curves and its ledger from these; the
    /// status row keeps using the window sums.
    pub fn charges(&self) -> Vec<Charge> {
        self.reading().bills.clone()
    }

    /// How many bills the meter is holding, seeded ones included. A balance
    /// moves when a key spends, so a count that grew since the last look is
    /// the one honest reason to ask a house before its refresh interval ran
    /// out.
    pub fn bill_count(&self) -> usize {
        self.reading().bills.len()
    }

    /// Prompt tokens billed since launch, children included.
    pub fn prompt_total(&self) -> u64 {
        self.reading().prompt_total
    }

    /// Prompt tokens the provider served from its cache since launch.
    pub fn cache_hit(&self) -> u64 {
        self.reading().cache_hit
    }

    /// `id`'s own history folded once more.
    pub fn folded(&self, id: NodeId) {
        *self.reading().folds.entry(id).or_insert(0) += 1;
    }

    /// How often `id`'s own history has folded.
    pub fn folds(&self, id: NodeId) -> u32 {
        self.reading().folds.get(&id).copied().unwrap_or(0)
    }

    /// Forget a row's fold count when the row leaves the list, so the map does
    /// not keep one entry for every row the launch ever showed.
    pub fn forget(&self, id: NodeId) {
        self.reading().folds.remove(&id);
    }

    /// How full the window is, on its own. Thousands, because a token count to
    /// the unit is noise at this scale. This is the one reading `w` and `W`
    /// change, so a surface can put the keys beside it and nowhere else.
    pub fn fill(&self, window: u32) -> String {
        let r = self.reading();
        format!("{}k/{}k", r.prompt_tokens / 1000, window / 1000)
    }

    /// The same climb, told with what the page is measured against: `22k/128k
    /// ⅞` says how near the history is to context work, which is what a person
    /// watching a night of work acts on, and it names both numbers behind it --
    /// the window `w` and `W` change, and the fixed three-eighths share of it
    /// the work point sits at.
    ///
    /// The share is spelled against the window rather than as a token count so
    /// that the reading names a knob the human can see. A space between the two
    /// figures keeps the share inside one reading; `⋮ ` is reserved for
    /// another field. The share brings its own spaces, so it reads the same
    /// whether a key hint follows it or not.
    pub fn fill_and_fold(&self, window: u32, fold: u32) -> String {
        let r = self.reading();
        format!(
            "{}k/{}k{}",
            r.prompt_tokens / 1000,
            window / 1000,
            share(fold, window)
        )
    }

    /// The work point as the fraction of the window it sits at (`¼`), so two
    /// cards showing the same number cannot disagree about how to say it.
    pub fn fold_share(&self, window: u32, fold: u32) -> String {
        share(fold, window)
    }

    /// What follows the window: how often history has folded.
    ///
    /// The cache is not here. It used to be, as `cache 86%`, and it was the
    /// same fact as the split on the money at the end of the same row --
    /// `↑1.2k+7.4k` says what was new and what came back, in the two numbers
    /// the bill was made of, where a rate was a third number the human had to
    /// divide before it meant anything. One row, one spelling.
    pub fn beside(&self, id: Option<NodeId>) -> Vec<String> {
        let Some(id) = id else {
            return Vec::new();
        };
        match self.folds(id) {
            0 => Vec::new(),
            n => vec![format!("folded {n}x")],
        }
    }

    /// The whole reading as one line, for the surfaces that have one line.
    /// Fields are separated by `⋮ `, the same mark the surface uses on its
    /// status and action rows.
    pub fn describe(&self, window: u32, id: Option<NodeId>) -> String {
        let mut line = self.fill(window);
        for part in self.beside(id) {
            line = format!("{line}{}{part}", FIELD_SEP);
        }
        line
    }
}

/// The spans a spend line names, oldest enough to include a bill just inside
/// the boundary. Five minutes answers "did the last task cost anything"; an
/// hour answers "what has this session cost"; a day answers "what have I spent
/// here". No window is a promise about a bill that has not arrived.
const WINDOWS: [i64; 3] = [300_000, 3_600_000, 86_400_000];

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The share of a window the history folds at, spelled as the fraction a
/// person types when there is one -- `⅜` for the fixed three eighths -- and as
/// a percentage when there is not. A reading that said `38%` would name a
/// number nobody set, and the fractions a night is run at are short enough
/// to say whole.
///
/// A share wears its own space on either side: pressed against a window or a
/// key hint, a fraction reads as part of that word, and every surface that
/// shows a share wants it set off the same way.
fn share(fold: u32, window: u32) -> String {
    const GLYPHS: [(u32, u32, &str); 16] = [
        (1, 2, "½"),
        (1, 3, "⅓"),
        (2, 3, "⅔"),
        (1, 4, "¼"),
        (3, 4, "¾"),
        (1, 5, "⅕"),
        (2, 5, "⅖"),
        (3, 5, "⅗"),
        (4, 5, "⅘"),
        (1, 6, "⅙"),
        (5, 6, "⅚"),
        (1, 8, "⅛"),
        (3, 8, "⅜"),
        (5, 8, "⅝"),
        (7, 8, "⅞"),
        (1, 10, "⅒"),
    ];
    let window = window.max(1);
    for (n, d, glyph) in GLYPHS {
        if u64::from(fold) * u64::from(d) == u64::from(window) * u64::from(n) {
            return format!(" {glyph} ");
        }
    }
    let percent = f64::from(fold) * 100.0 / f64::from(window);
    if (percent - percent.round()).abs() < 0.05 {
        format!(" {}% ", percent.round() as u32)
    } else {
        format!(" {percent:.1}% ")
    }
}
