//! settings --- the knobs the human may set while the work runs.
//!
//! A knob that only works before launch is not a knob: the model is wrong and
//! the thinking is too shallow, and the human notices mid-task. The context
//! window is not a knob at all: it is a fact about the chosen model. Settings
//! is a handle like the queue -- the surface and the runner hold the same one,
//! so an edit is felt by the next request rather than by the next process.

use std::collections::BTreeMap;
use std::sync::MutexGuard;

use pearl_runtime::Shared;

use crate::catalog::{Candidate, complete_endpoint, protocol_complaint};
use pearl_context::{ContextBudget, context_window};

pub use pearl_provider::Effort;

/// How many work lines one launch drives at once. Two keeps the shared
/// endpoint's prefix cache warm; more lines multiply the context each round
/// sends and lengthen every answer's queue behind the others.
pub const DEFAULT_LANES: usize = 2;

/// The most work lines one launch may drive. The worker fleet is started at
/// this size and the live limit gates how many may claim a row, so lowering
/// or raising the lane count in the status bar takes effect without a restart.
pub const MAX_LANES: usize = 8;

/// How a ceiling that is not there is written: the top rung of the round and
/// spend ladders, and the default on both. A symbol rather than a huge number,
/// because a number that means "never" is a number someone raises.
pub const INFINITY: &str = "∞";

/// A oneshot row's own readings. `None` on `model` or `effort` follows the
/// status bar rather than keeping a second copy that can drift from it; `None`
/// on `rounds`, `tokens` and `spend` is `INFINITY`: no ceiling, which is what
/// the row starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Oneshot {
    /// A model id from the candidate list; `None` follows the chosen one.
    pub model: Option<String>,
    /// The endpoint that model belongs to. `None` follows the chosen
    /// candidate, `Some("")` is the launch endpoint, and `Some(url)` is the
    /// candidate's own address. The model and endpoint travel as a pair so a
    /// model chosen from one candidate is never sent to another candidate's
    /// server.
    pub endpoint: Option<String>,
    /// The row's own rung; `None` is `auto` -- send nothing and let the
    /// endpoint decide. A oneshot row's effort is its own reading, so a
    /// status bar rung never rides it and cycling here never moves the bar.
    pub effort: Option<Effort>,
    /// The round ceiling; `None` is `INFINITY`.
    pub rounds: Option<usize>,
    /// The uplink fresh-token ceiling (cache reads excluded); `None` is
    /// `INFINITY`.
    pub tokens: Option<u64>,
    /// The spend ceiling in nano-units of `spend_unit`; `None` is `INFINITY`.
    pub spend: Option<u64>,
    /// The unit `spend` is denominated in: a currency code or `credits`.
    pub spend_unit: Option<String>,
}

/// The words that mean "follow the status bar" on a oneshot line.
fn follows(word: &str) -> bool {
    matches!(word, "follow" | "auto" | "status" | "-")
}

/// The words that mean "no ceiling at all".
fn unlimited(word: &str) -> bool {
    matches!(
        word.trim().to_ascii_lowercase().as_str(),
        "∞" | "inf" | "infinity" | "unlimited" | "none" | "-"
    )
}

/// Split an optional sign from a typed number. `None` when no digits follow.
fn sign_and_digits(word: &str) -> Option<(bool, &str)> {
    match word.as_bytes().first() {
        Some(b'-') => Some((true, &word[1..])),
        Some(b'+') => Some((false, &word[1..])),
        _ => Some((false, word)),
    }
}

/// A round or token ceiling. A positive whole number is kept; `0`, a negative
/// number and the infinity words all mean no ceiling. Anything else is an
/// error rather than a silent infinity.
fn parse_ceiling_count(word: &str, what: &str) -> Result<Option<u64>, String> {
    if unlimited(word) {
        return Ok(None);
    }
    let (negative, digits) = sign_and_digits(word)
        .ok_or_else(|| format!("{what} is a whole number, 0, or {INFINITY}"))?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("{what} is a whole number, 0, or {INFINITY}"));
    }
    let n: u64 = digits
        .parse()
        .map_err(|_| format!("{what} is too large to count"))?;
    if negative || n == 0 {
        Ok(None)
    } else {
        Ok(Some(n))
    }
}

/// A spend ceiling in nano-units, the scale a card's estimate and a vendor's
/// invoice already use. Positive decimals up to nine places are kept; `0`, a
/// negative number and the infinity words mean no ceiling.
fn parse_ceiling_spend(word: &str) -> Result<Option<u64>, String> {
    if unlimited(word) {
        return Ok(None);
    }
    let (negative, digits) =
        sign_and_digits(word).ok_or_else(|| format!("spend is an amount, 0, or {INFINITY}"))?;
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if (whole.is_empty() && frac.is_empty())
        || frac.len() > 9
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
    {
        return Err(format!("spend is an amount, 0, or {INFINITY}"));
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole
            .parse()
            .map_err(|_| String::from("spend is too large"))?
    };
    let mut rest = String::from(frac);
    while rest.len() < 9 {
        rest.push('0');
    }
    let frac: u64 = rest
        .parse()
        .map_err(|_| String::from("spend is too large"))?;
    let nano = whole
        .checked_mul(1_000_000_000)
        .and_then(|w| w.checked_add(frac))
        .ok_or_else(|| String::from("spend is too large"))?;
    if negative || nano == 0 {
        Ok(None)
    } else {
        Ok(Some(nano))
    }
}

/// The same amount as a human writes it, trailing zeros trimmed.
fn format_nano(nano: u64) -> String {
    let whole = nano / 1_000_000_000;
    let frac = nano % 1_000_000_000;
    if frac == 0 {
        return whole.to_string();
    }
    let mut frac = format!("{frac:09}");
    while frac.ends_with('0') {
        frac.pop();
    }
    format!("{whole}.{frac}")
}

#[derive(Debug)]
struct Knobs {
    /// What the human may choose between, and which one is chosen. The list
    /// is never empty: a choice with nothing to choose is not a knob.
    candidates: Vec<Candidate>,
    chosen: usize,
    effort: Option<Effort>,
    /// How many work lines may be in flight at once.
    lanes: usize,
    keys: Keys,
    /// A dialect the human stated, overriding the house's. None means read it
    /// off the endpoint, which is right until the endpoint proves otherwise.
    dialect: Option<crate::dialect::Dialect>,
    /// The house `-` stands for. Core cannot read it off an empty endpoint,
    /// and the process that knows it says so once at startup.
    launch_house: String,
    /// Rungs an endpoint answered with a 4xx that named the thinking field.
    /// Keyed by the address that answered -- `-` for the launch endpoint, the
    /// same spelling a candidate line uses -- because a refusal is a fact
    /// about one server, and two gateways for one house disagree about which
    /// words they take. The next model may accept the word happily.
    refused: BTreeMap<String, Vec<Effort>>,
    /// The oneshot page's readings: what a row that must settle inside one row
    /// is bounded by, kept apart from the knobs the status bar shows so an
    /// edit there does not silently rewrite a oneshot.
    oneshot: Oneshot,
}

impl Knobs {
    /// The model a oneshot page shows: the candidate label when the row's
    /// model and endpoint name one, else its bare model id, else the chosen
    /// candidate. A label names the house and the model together, which is
    /// what the human needs to tell two servers with one model id apart.
    fn oneshot_model_label(&self) -> String {
        let at = self.chosen.min(self.candidates.len().saturating_sub(1));
        let chosen = &self.candidates[at];
        match (&self.oneshot.model, &self.oneshot.endpoint) {
            (None, _) => chosen.label(),
            (Some(model), Some(endpoint)) => {
                Candidate::new(endpoint.clone(), model.clone()).label()
            }
            (Some(model), None) => self
                .candidates
                .iter()
                .find(|c| &c.model == model && c.endpoint == chosen.endpoint)
                .or_else(|| self.candidates.iter().find(|c| &c.model == model))
                .map(Candidate::label)
                .unwrap_or_else(|| model.clone()),
        }
    }
}

/// Read a model a human typed on the oneshot page. A candidate label wins
/// first (`house/model`), then a model id that names exactly one candidate,
/// then the chosen candidate's endpoint for an id the list has never heard
/// of. A model id on several endpoints is refused rather than sent to the
/// wrong one.
fn resolve_oneshot_model(k: &Knobs, value: &str) -> Result<Candidate, String> {
    for matches in [
        k.candidates
            .iter()
            .filter(|c| c.label() == value)
            .collect::<Vec<_>>(),
        k.candidates
            .iter()
            .filter(|c| c.label().eq_ignore_ascii_case(value))
            .collect::<Vec<_>>(),
    ] {
        if let [one] = matches.as_slice() {
            return Ok((*one).clone());
        }
        if matches.len() > 1 {
            let chosen = &k.candidates[k.chosen.min(k.candidates.len().saturating_sub(1))];
            if let Some(c) = matches.iter().find(|c| c.endpoint == chosen.endpoint) {
                return Ok((*c).clone());
            }
            let labels: Vec<String> = matches.iter().map(|c| c.label()).collect();
            return Err(format!(
                "`{value}` names more than one candidate; edit one: {}",
                labels.join(", ")
            ));
        }
    }
    let matches: Vec<&Candidate> = k.candidates.iter().filter(|c| c.model == value).collect();
    match matches.as_slice() {
        [] => {
            let chosen = &k.candidates[k.chosen.min(k.candidates.len().saturating_sub(1))];
            Ok(Candidate::new(chosen.endpoint.clone(), value.to_string()))
        }
        [one] => Ok((*one).clone()),
        many => {
            let chosen = &k.candidates[k.chosen.min(k.candidates.len().saturating_sub(1))];
            if let Some(c) = many.iter().find(|c| c.endpoint == chosen.endpoint) {
                Ok((*c).clone())
            } else {
                let labels: Vec<String> = many.iter().map(|c| c.label()).collect();
                Err(format!(
                    "`{value}` is on more than one endpoint; name one: {}",
                    labels.join(", ")
                ))
            }
        }
    }
}

/// How the human moves. A style owns motion; the product's actions keep their
/// letters, so learning a second style is learning four keys, not a new tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keys {
    /// Arrows and Tab: nothing that needs a key a laptop does not have.
    #[default]
    Plain,
    Vim,
    Emacs,
}

impl Keys {
    pub fn as_str(self) -> &'static str {
        match self {
            Keys::Plain => "plain",
            Keys::Vim => "vim",
            Keys::Emacs => "emacs",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "plain" => Some(Keys::Plain),
            "vim" => Some(Keys::Vim),
            "emacs" => Some(Keys::Emacs),
            _ => None,
        }
    }
}

/// `-` in a typed line means the endpoint the process was launched against.
fn unset(word: &str) -> &str {
    if word == "-" { "" } else { word }
}

/// The live configuration, shared by the surface and the runner.
#[derive(Debug, Clone)]
pub struct Settings {
    knobs: Shared<Knobs>,
}

impl Settings {
    /// Defaults for a DeepSeek-shaped endpoint: its chat model and no effort
    /// preference. The context window is a fact about the chosen model, never
    /// a knob the human sets.
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            knobs: Shared::new(Knobs {
                candidates: vec![Candidate::new("", model.into())],
                chosen: 0,
                effort: None,
                lanes: DEFAULT_LANES,
                keys: Keys::Plain,
                dialect: None,
                launch_house: String::from("deepseek"),
                refused: BTreeMap::new(),
                oneshot: Oneshot::default(),
            }),
        }
    }

    fn knobs(&self) -> MutexGuard<'_, Knobs> {
        self.knobs.lock()
    }

    pub fn model(&self) -> String {
        let k = self.knobs();
        k.candidates[k.chosen].model.clone()
    }

    /// The endpoint the chosen candidate speaks to. Empty means the one the
    /// process was launched against.
    pub fn endpoint(&self) -> String {
        let k = self.knobs();
        k.candidates[k.chosen].endpoint.clone()
    }

    /// The list the human chooses from, in the order it is shown.
    /// The row in force. The list is never empty, so there is always one.
    pub fn chosen(&self) -> Candidate {
        let k = self.knobs();
        k.candidates[k.chosen.min(k.candidates.len() - 1)].clone()
    }

    pub fn candidates(&self) -> Vec<Candidate> {
        self.knobs().candidates.clone()
    }

    /// Choose by the number the list shows, counting from one.
    pub fn choose(&self, nth: usize) -> Result<String, String> {
        let mut k = self.knobs();
        if nth == 0 || nth > k.candidates.len() {
            return Err(format!("there is no candidate {nth}"));
        }
        k.chosen = nth - 1;
        Ok(format!("model {}", k.candidates[k.chosen].label()))
    }

    /// Take a model id typed by hand. An id already on the list is chosen;
    /// one that is not joins it on the endpoint in force, so typing a name
    /// the house table never heard of still works.
    pub fn set_model(&self, model: impl Into<String>) {
        let mut k = self.knobs();
        let model = model.into();
        match k.candidates.iter().position(|c| c.model == model) {
            Some(i) => k.chosen = i,
            None => {
                let endpoint = k.candidates[k.chosen].endpoint.clone();
                k.candidates.push(Candidate::new(endpoint, model));
                k.chosen = k.candidates.len() - 1;
            }
        }
    }

    pub fn effort(&self) -> Option<Effort> {
        self.knobs().effort
    }

    /// The context window of the model in force, resolved from the model id.
    /// There is no setter: the window is a fact about the model, not a knob.
    pub fn context_window(&self) -> u32 {
        let k = self.knobs();
        let model = &k.candidates[k.chosen].model;
        context_window(&Self::house_locked(&k), model)
    }

    /// The same fact for one model id, including a oneshot row's own model.
    pub fn context_window_for(&self, model: &str) -> u32 {
        context_window(&self.house(), model)
    }

    /// The same fact for a model on one endpoint, when a oneshot row names
    /// both and must not borrow the chosen candidate's house.
    pub fn context_window_for_endpoint(&self, model: &str, endpoint: &str) -> u32 {
        context_window(&self.house_for_endpoint(endpoint), model)
    }

    /// The fixed compression policy for the model in force: ninety percent,
    /// with a twenty-thousand-token safety floor.
    pub fn context_budget(&self) -> ContextBudget {
        ContextBudget::for_window(self.context_window())
    }

    /// The same policy for one model id.
    pub fn context_budget_for(&self, model: &str) -> ContextBudget {
        ContextBudget::for_window(self.context_window_for(model))
    }

    /// How many work lines may run at once. The worker fleet is always
    /// started at `MAX_LANES`; this number gates how many may take a row, so
    /// the status bar can change it while the work is already running.
    pub fn lanes(&self) -> usize {
        self.knobs().lanes
    }

    pub fn set_lanes(&self, n: usize) {
        self.knobs().lanes = n.clamp(1, MAX_LANES);
    }

    /// Apply one line the human typed. Nothing changes unless the whole line
    /// parses, so a typo cannot leave half a configuration in force.
    pub fn apply(&self, line: &str) -> Result<String, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let key = *words
            .first()
            .ok_or("nothing to set: models, model, effort, lanes, keys, dialect")?;
        match key {
            "models" => {
                return Ok(self
                    .candidates()
                    .iter()
                    .enumerate()
                    .map(|(i, c)| format!("{} {}", i + 1, c.label()))
                    .collect::<Vec<_>>()
                    .join("  "));
            }
            "add" | "edit" | "candidate" => return self.edit_candidate(&words),
            "oneshot" => match self.apply_oneshot(&words)? {
                Some(said) => return Ok(said),
                None => return Ok(self.describe_oneshot()),
            },
            "refused" => {
                if words.len() == 2 && words[1] == "clear" {
                    let n = self.forget_refusals();
                    return Ok(format!("refused: {n} forgotten"));
                }
                if words.len() != 3 {
                    return Err(String::from(
                        "refused is `refused clear` or `refused <house> <rung>`",
                    ));
                }
                let rung = Effort::parse(words[2])
                    .ok_or("effort is auto, off, minimal, low, medium, high, xhigh or max")?;
                let mut k = self.knobs();
                let listed = k.refused.entry(String::from(words[1])).or_default();
                if !listed.contains(&rung) {
                    listed.push(rung);
                }
                return Ok(format!("{} refused {}", words[1], rung.as_str()));
            }
            "remove" | "choose" => {
                let nth = Self::one_value(&words)?;
                let n: usize = nth
                    .parse()
                    .map_err(|_| format!("{key} takes a row number"))?;
                return match key {
                    "choose" => self.choose(n),
                    _ => self.remove(n),
                };
            }
            _ => {}
        }
        let value = Self::one_value(&words)?;
        let mut k = self.knobs();
        match key {
            "model" => {
                drop(k);
                self.set_model(value);
                Ok(format!("model {value}"))
            }
            "effort" => {
                if value == "auto" {
                    k.effort = None;
                    return Ok(String::from("effort auto: the endpoint decides"));
                }
                let want = Effort::parse(value)
                    .ok_or("effort is auto, off, minimal, low, medium, high, xhigh or max")?;
                let dialect = self.dialect_locked(&k);
                if !dialect.rungs().contains(&want) {
                    return Err(format!(
                        "ask this endpoint for {value} and it has nothing to hear: {}",
                        dialect.describe()
                    ));
                }
                let at = Self::address_locked(&k);
                if k.refused.get(&at).is_some_and(|r| r.contains(&want)) {
                    return Err(format!(
                        "{} refused {value}: it stays on the list with its reason, not in force",
                        Self::label_of(&at)
                    ));
                }
                k.effort = Some(want);
                Ok(format!("effort {value}"))
            }
            "dialect" => {
                k.dialect = Some(
                    crate::dialect::Dialect::parse(value)
                        .ok_or("dialect is openai, deepseek, qwen, glm or anthropic")?,
                );
                k.effort = None;
                Ok(format!("dialect {value}: effort back to auto"))
            }
            "keys" => {
                k.keys = Keys::parse(value).ok_or("keys is plain, vim or emacs")?;
                Ok(format!("keys {value}"))
            }
            "window" => Err(String::from(
                "window is a fact about the model, not a setting; choose a model instead",
            )),
            "lanes" => {
                let n: usize = value
                    .parse()
                    .map_err(|_| "lanes is a number of work lines")?;
                if !(1..=MAX_LANES).contains(&n) {
                    return Err(format!("lanes runs 1 to {MAX_LANES} work lines at once"));
                }
                k.lanes = n;
                Ok(format!("lanes {n}"))
            }
            "trigger" | "budget" | "ttl" | "mode" | "flow" => Err(String::from(
                "there is no compression, window, budget, TTL or flow knob: normal rows and oneshot rows use their own fixed loops",
            )),
            other => Err(format!(
                "no setting called {other}: models, add, remove, edit, choose, model, effort, refused, lanes, keys, dialect"
            )),
        }
    }

    /// The single value a one-field knob takes, or the reason it was refused.
    fn one_value<'a>(words: &[&'a str]) -> Result<&'a str, String> {
        let key = words[0];
        match words.len() {
            1 => Err(format!("{key} needs a value")),
            2 => Ok(words[1]),
            _ => Err(format!("{key} takes one value")),
        }
    }

    /// Add a row, or rewrite one. Both take an endpoint and a model id; the
    /// house is derived, so there is nothing here to keep in agreement.
    fn edit_candidate(&self, words: &[&str]) -> Result<String, String> {
        let key = words[0];
        let mut k = self.knobs();
        if key == "add" || key == "candidate" {
            let c = match words.len() {
                2 if words[1] != "-" && !words[1].contains("://") => {
                    Candidate::new(String::new(), words[1])
                }
                3 => {
                    let base = Self::read_endpoint(words[1])?;
                    Candidate::new(base, words[2])
                }
                _ => {
                    return Err(String::from(
                        "add takes a model id, or an endpoint and a model id",
                    ));
                }
            };
            let said = format!("added {}", c.label());
            k.candidates.push(c);
            return Ok(said);
        }
        if words.len() != 4 {
            return Err(String::from(
                "edit takes a row number, an endpoint and a model id",
            ));
        }
        let n: usize = words[1].parse().map_err(|_| "edit takes a row number")?;
        if n == 0 || n > k.candidates.len() {
            return Err(format!("there is no candidate {n}"));
        }
        let base = Self::read_endpoint(words[2])?;
        k.candidates[n - 1] = Candidate::new(base, words[3]);
        Ok(format!("row {n} is now {}", k.candidates[n - 1].label()))
    }

    /// The base a typed address names, after the same reading the surface
    /// gives it; `-` still means the launch endpoint, which has no address of
    /// its own here.
    fn read_endpoint(word: &str) -> Result<String, String> {
        let typed = unset(word);
        if typed.is_empty() {
            return Ok(String::new());
        }
        let done = complete_endpoint(typed)?;
        if let Some(why) = protocol_complaint(&done.endpoint) {
            return Err(why);
        }
        Ok(done.endpoint)
    }

    /// Drop a row. The last one stays: a list with nothing in it is not a
    /// choice, and the runner would have nowhere to send the next request.
    fn remove(&self, nth: usize) -> Result<String, String> {
        let mut k = self.knobs();
        if nth == 0 || nth > k.candidates.len() {
            return Err(format!("there is no candidate {nth}"));
        }
        if k.candidates.len() == 1 {
            return Err(String::from(
                "that is the last candidate; add another before removing it",
            ));
        }
        let gone = k.candidates.remove(nth - 1);
        if k.chosen >= k.candidates.len() {
            k.chosen = k.candidates.len() - 1;
        }
        Ok(format!("removed {}", gone.label()))
    }

    /// What is in force, in one line the surface can show.
    /// The next model on the ladder. A model set by hand that is not on the
    /// ladder joins it at the front, so cycling never strands the choice.
    pub fn cycle_model(&self) {
        let mut k = self.knobs();
        k.chosen = (k.chosen + 1) % k.candidates.len();
    }

    /// Say which models the endpoint has. A model from another house is
    /// replaced by the first of these; an unknown endpoint offers nothing and
    /// the chosen model is left alone.
    pub fn set_models(&self, models: impl IntoIterator<Item = impl Into<String>>) {
        let mut k = self.knobs();
        let endpoint = k.candidates[k.chosen].endpoint.clone();
        let rows: Vec<Candidate> = models
            .into_iter()
            .map(|m| Candidate::new(endpoint.clone(), m))
            .collect();
        if rows.is_empty() {
            return;
        }
        let chosen = k.candidates[k.chosen].model.clone();
        k.chosen = rows.iter().position(|c| c.model == chosen).unwrap_or(0);
        k.candidates = rows;
    }

    /// Say which house the launch endpoint belongs to, so a candidate that
    /// names no endpoint of its own still speaks the right dialect.
    pub fn set_launch_house(&self, house: impl Into<String>) {
        self.knobs().launch_house = house.into();
    }

    /// The dialect in force: what the human stated, else the chosen house's.
    pub fn dialect(&self) -> crate::dialect::Dialect {
        self.dialect_locked(&self.knobs())
    }

    /// The house's dialect, with one correction to the house table's guess:
    /// a house believed to be `Silent` is asked as the compatibility layer's
    /// dialect instead. `Silent` is a fact a server states -- a 400 that named
    /// the thinking field, remembered as `refused` -- and a name read off a
    /// host is not that fact. Guessing silence has no way back: nothing is put
    /// on the wire, so no answer can ever say otherwise, and the picker has no
    /// rung to step to for a capability the endpoint really has.
    fn dialect_locked(&self, k: &Knobs) -> crate::dialect::Dialect {
        k.dialect.unwrap_or_else(|| {
            match crate::dialect::Dialect::for_house(&Self::house_locked(k)) {
                crate::dialect::Dialect::Silent => crate::dialect::Dialect::OpenAi,
                other => other,
            }
        })
    }

    /// The house `-` resolves to, and the one a refusal is filed under.
    fn house_locked(k: &Knobs) -> String {
        let at = k.chosen.min(k.candidates.len() - 1);
        let c = &k.candidates[at];
        if c.endpoint.is_empty() {
            k.launch_house.clone()
        } else {
            c.provider()
        }
    }

    /// The house whose server the next request is sent to.
    pub fn house(&self) -> String {
        Self::house_locked(&self.knobs())
    }

    /// The address a refusal is filed under: the candidate's endpoint, or `-`
    /// for the one the process was launched against.
    pub fn address(&self) -> String {
        Self::address_locked(&self.knobs())
    }

    /// The same, for callers already holding the knobs.
    fn label_of(at: &str) -> String {
        if at == "-" {
            String::from("the launch endpoint")
        } else {
            at.to_string()
        }
    }

    fn address_locked(k: &Knobs) -> String {
        let at = k.chosen.min(k.candidates.len() - 1);
        let at = &k.candidates[at].endpoint;
        if at.is_empty() {
            String::from("-")
        } else {
            at.clone()
        }
    }

    /// The rungs this endpoint has already said no to, weakest first.
    pub fn refused(&self) -> Vec<Effort> {
        let at = self.address();
        self.knobs().refused.get(&at).cloned().unwrap_or_default()
    }

    /// Remember that the endpoint refused this rung, and say so in the words
    /// the surface will show. The rung stays on the list: a row deleted is a
    /// fact hidden, a row marked is the fact told.
    pub fn refuse(&self, rung: Effort) -> String {
        let at = self.address();
        let mut k = self.knobs();
        let listed = k.refused.entry(at.clone()).or_default();
        if !listed.contains(&rung) {
            listed.push(rung);
        }
        format!(
            "{} refused {}: sending auto instead",
            Self::label_of(&at),
            rung.as_str()
        )
    }

    /// Forget every refusal: the human may be about to point at a server that
    /// takes the words the last one did not.
    /// File every rung this ladder has against the address in force, for an
    /// endpoint that does not take the thinking field at all. One refusal
    /// about the field is a refusal of all five rungs, and remembering only
    /// the one in force would let the human walk into the other four.
    pub fn refuse_the_field(&self) -> String {
        let k = self.knobs();
        let dialect = self.dialect_locked(&k);
        let at = Self::address_locked(&k);
        drop(k);
        self.refuse_the_field_at(dialect, at)
    }

    /// The same refusal, filed against one address instead of the bar's: a
    /// oneshot row is refused by the server its own model names, and a fact
    /// about that server must not be written under another one's name.
    pub fn refuse_the_field_for_oneshot(&self) -> String {
        let k = self.knobs();
        let dialect = self.oneshot_dialect_locked(&k);
        let at = Self::oneshot_address_locked(&k);
        drop(k);
        self.refuse_the_field_at(dialect, at)
    }

    fn refuse_the_field_at(&self, dialect: crate::dialect::Dialect, at: String) -> String {
        let rungs: Vec<Effort> = dialect.rungs().to_vec();
        let said = format!(
            "{} does not take the thinking field: the whole ladder is off until `refused clear`",
            Self::label_of(&at)
        );
        let mut k = self.knobs();
        let listed = k.refused.entry(at).or_default();
        for rung in rungs {
            if !listed.contains(&rung) {
                listed.push(rung);
            }
        }
        said
    }

    pub fn forget_refusals(&self) -> usize {
        let mut k = self.knobs();
        let n: usize = k.refused.values().map(Vec::len).sum();
        k.refused.clear();
        n
    }

    /// The next thinking effort the endpoint can actually express. A house
    /// with no such knob stays on auto rather than being handed a word it
    /// would ignore, and a rung this house refused is stepped over rather
    /// than offered back.
    pub fn cycle_effort(&self) {
        let mut k = self.knobs();
        let at = Self::address_locked(&k);
        let refused = k.refused.get(&at).cloned().unwrap_or_default();
        let rungs = self.dialect_locked(&k).rungs();
        let mut ladder: Vec<Option<Effort>> = vec![None];
        ladder.extend(
            rungs
                .iter()
                .copied()
                .filter(|e| !refused.contains(e))
                .map(Some),
        );
        let at = ladder.iter().position(|e| *e == k.effort).unwrap_or(0);
        k.effort = ladder[(at + 1) % ladder.len()];
    }

    /// The next live lane limit on the ladder.
    pub fn cycle_lanes(&self) {
        let ladder = Self::lane_counts();
        let mut k = self.knobs();
        k.lanes = match ladder.iter().position(|n| *n == k.lanes) {
            Some(i) => ladder[(i + 1) % ladder.len()],
            None => ladder[0],
        };
    }

    /// The lane counts the key walks, from one line to the fleet's ceiling.
    pub fn lane_counts() -> Vec<usize> {
        vec![1, 2, 3, 4, 6, MAX_LANES]
    }

    /// The keyboard the human moves with. Actions keep their letters in every
    /// style; motion is what a style is.
    pub fn keys(&self) -> Keys {
        self.knobs().keys
    }

    /// The oneshot page's readings, as they stand.
    pub fn oneshot(&self) -> Oneshot {
        self.knobs().oneshot.clone()
    }

    /// Replace the whole set: the form is edited as one reading and applied
    /// once, so a half-filled form never narrows a row already placed.
    pub fn set_oneshot(&self, oneshot: Oneshot) {
        let mut k = self.knobs();
        k.oneshot = oneshot;
        self.normalize_oneshot_effort(&mut k);
    }

    /// The model and its ladder travel together: a rung the row's own endpoint
    /// has no word for is dropped back to `auto` rather than sent to a server
    /// that would not hear it. Returns the rung that was dropped, when one was.
    fn normalize_oneshot_effort(&self, k: &mut Knobs) -> Option<Effort> {
        let rung = k.oneshot.effort?;
        if self.oneshot_dialect_locked(k).says(rung) {
            return None;
        }
        k.oneshot.effort = None;
        Some(rung)
    }

    /// The oneshot page's model id, when one was named rather than followed.
    pub fn oneshot_model(&self) -> Option<String> {
        self.knobs().oneshot.model.clone()
    }

    /// The endpoint paired with `oneshot_model`; `Some("")` is the launch
    /// endpoint and `None` follows the chosen candidate.
    pub fn oneshot_endpoint(&self) -> Option<String> {
        self.knobs().oneshot.endpoint.clone()
    }

    /// The oneshot model as the surface shows it: a candidate label when the
    /// model and endpoint name one, else the chosen candidate's label.
    pub fn oneshot_model_label(&self) -> String {
        self.knobs().oneshot_model_label()
    }

    /// The house the launch endpoint belongs to.
    pub fn launch_house(&self) -> String {
        self.knobs().launch_house.clone()
    }

    /// The house an endpoint names, read off its host. An empty endpoint is
    /// the launch endpoint, whose house the process stated at start.
    pub fn house_for_endpoint(&self, endpoint: &str) -> String {
        if endpoint.is_empty() {
            self.launch_house()
        } else {
            Candidate::new(endpoint, "").provider()
        }
    }

    /// The dialect for a house, with the same Silent correction the chosen
    /// endpoint gets: silence is a fact a refusal taught, not a guess from a
    /// host name.
    pub fn dialect_for_house(&self, house: &str) -> crate::dialect::Dialect {
        self.dialect_for_house_locked(&self.knobs(), house)
    }

    fn dialect_for_house_locked(&self, k: &Knobs, house: &str) -> crate::dialect::Dialect {
        k.dialect
            .unwrap_or_else(|| match crate::dialect::Dialect::for_house(house) {
                crate::dialect::Dialect::Silent => crate::dialect::Dialect::OpenAi,
                other => other,
            })
    }

    /// The endpoint a oneshot row names, when it names one of its own. A
    /// model id that belongs to exactly one candidate carries that
    /// candidate's endpoint with it; an ambiguous id stays on the bar.
    fn oneshot_endpoint_locked(k: &Knobs) -> Option<String> {
        let o = &k.oneshot;
        if let Some(endpoint) = &o.endpoint {
            return Some(endpoint.clone());
        }
        let model = o.model.as_deref()?;
        let mut matches = k.candidates.iter().filter(|c| c.model == model);
        let first = matches.next()?;
        if matches.next().is_none() {
            Some(first.endpoint.clone())
        } else {
            None
        }
    }

    /// The address a oneshot row's refusals are filed under: its own
    /// endpoint when it names one, else the bar's.
    fn oneshot_address_locked(k: &Knobs) -> String {
        match Self::oneshot_endpoint_locked(k) {
            Some(endpoint) if endpoint.is_empty() => String::from("-"),
            Some(endpoint) => endpoint,
            None => Self::address_locked(k),
        }
    }

    /// The dialect the oneshot page's readings are judged by: the house of
    /// the row's own endpoint when it names one, else the bar's. A model
    /// picked from another candidate is asked at that candidate's house, and
    /// its ladder has to be that house's ladder.
    fn oneshot_dialect_locked(&self, k: &Knobs) -> crate::dialect::Dialect {
        match Self::oneshot_endpoint_locked(k) {
            Some(endpoint) => {
                let house = if endpoint.is_empty() {
                    k.launch_house.clone()
                } else {
                    Candidate::new(endpoint, "").provider()
                };
                self.dialect_for_house_locked(k, &house)
            }
            None => self.dialect_locked(k),
        }
    }

    /// The thinking ladder the oneshot page steps through: `auto` first, then
    /// every rung the row's own endpoint can say, weakest first. A rung this
    /// endpoint refused is stepped over rather than offered back; `auto` --
    /// nothing on the wire -- is always there.
    pub fn oneshot_effort_ladder(&self) -> Vec<Option<Effort>> {
        let k = self.knobs();
        let at = Self::oneshot_address_locked(&k);
        let refused = k.refused.get(&at).cloned().unwrap_or_default();
        let mut ladder: Vec<Option<Effort>> = vec![None];
        ladder.extend(
            self.oneshot_dialect_locked(&k)
                .rungs()
                .iter()
                .copied()
                .filter(|e| !refused.contains(e))
                .map(Some),
        );
        ladder
    }

    /// Step the oneshot page's effort to the next rung on its own ladder.
    /// The ladder is the row's own: a status bar rung neither sets the start
    /// nor is written by the step.
    pub fn cycle_oneshot_effort(&self, forward: bool) {
        let ladder = self.oneshot_effort_ladder();
        if ladder.len() < 2 {
            return;
        }
        let mut k = self.knobs();
        let at = ladder
            .iter()
            .position(|e| *e == k.oneshot.effort)
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % ladder.len()
        } else {
            (at + ladder.len() - 1) % ladder.len()
        };
        k.oneshot.effort = ladder[next];
    }

    /// The round ceiling in force for a oneshot row, or `None` for `∞`.
    pub fn oneshot_rounds(&self) -> Option<usize> {
        self.knobs().oneshot.rounds
    }

    /// The uplink fresh-token ceiling, or `None` for `∞`.
    pub fn oneshot_tokens(&self) -> Option<u64> {
        self.knobs().oneshot.tokens
    }

    /// The spend ceiling in nano-units, or `None` for `∞`.
    pub fn oneshot_spend(&self) -> Option<u64> {
        self.knobs().oneshot.spend
    }

    /// The unit the spend ceiling is denominated in, when one is known.
    pub fn oneshot_spend_unit(&self) -> Option<String> {
        self.knobs().oneshot.spend_unit.clone()
    }

    /// A oneshot's readings in one line, with `∞` spelled where a ceiling is
    /// not there.
    pub fn describe_oneshot(&self) -> String {
        let k = self.knobs();
        let o = &k.oneshot;
        let model = k.oneshot_model_label();
        let effort = o.effort.map(Effort::as_str).unwrap_or("auto");
        let rounds = o
            .rounds
            .map(|n| n.to_string())
            .unwrap_or_else(|| String::from(INFINITY));
        let tokens = o
            .tokens
            .map(|n| n.to_string())
            .unwrap_or_else(|| String::from(INFINITY));
        let spend = match o.spend {
            Some(n) => match &o.spend_unit {
                Some(unit) => format!("{} {unit}", format_nano(n)),
                None => format_nano(n),
            },
            None => String::from(INFINITY),
        };
        format!("{model} | effort {effort} | rounds {rounds} | tokens {tokens} | spend {spend}")
    }

    /// The oneshot readings a typed line sets, or the reason it refused.
    /// `None` returns `Ok(None)` for `oneshot` alone, which only asks.
    fn apply_oneshot(&self, words: &[&str]) -> Result<Option<String>, String> {
        let field = match words.get(1) {
            Some(f) => *f,
            None => return Ok(None),
        };
        let value = words
            .get(2)
            .copied()
            .ok_or_else(|| format!("oneshot {field} needs a value"))?;
        let unit = if field == "spend" {
            words.get(3).copied()
        } else {
            None
        };
        let max_words = if field == "spend" { 4 } else { 3 };
        if words.len() > max_words {
            return Err(format!("oneshot {field} takes one value"));
        }
        let mut k = self.knobs();
        let mut o = k.oneshot.clone();
        let said = match field {
            "model" => {
                let label = if follows(value) {
                    o.model = None;
                    o.endpoint = None;
                    k.candidates[k.chosen].label()
                } else {
                    let candidate = resolve_oneshot_model(&k, value)?;
                    o.model = Some(candidate.model.clone());
                    o.endpoint = Some(candidate.endpoint.clone());
                    candidate.label()
                };
                format!("oneshot model {label}")
            }
            "endpoint" => {
                let said = if value == "-" {
                    o.endpoint = Some(String::new());
                    String::from("-")
                } else if follows(value) {
                    o.endpoint = None;
                    String::from("follow")
                } else {
                    let endpoint = Self::read_endpoint(value)?;
                    o.endpoint = Some(endpoint.clone());
                    endpoint
                };
                format!("oneshot endpoint {said}")
            }
            "effort" => {
                if follows(value) || value == "auto" {
                    o.effort = None;
                    String::from("oneshot effort auto")
                } else {
                    let rung = Effort::parse(value)
                        .ok_or("effort is auto, off, minimal, low, medium, high, xhigh or max")?;
                    let dialect = self.oneshot_dialect_locked(&k);
                    if !dialect.rungs().contains(&rung) {
                        return Err(format!(
                            "ask this endpoint for {value} and it has nothing to hear: {}",
                            dialect.describe()
                        ));
                    }
                    o.effort = Some(rung);
                    format!("oneshot effort {value}")
                }
            }
            "window" => {
                return Err(String::from(
                    "window is a fact about the model, not a setting; choose a model instead",
                ));
            }
            "rounds" => {
                let n = parse_ceiling_count(value, "rounds")?
                    .map(|n| usize::try_from(n).map_err(|_| String::from("rounds is too large")))
                    .transpose()?;
                o.rounds = n;
                format!(
                    "oneshot rounds {}",
                    o.rounds
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| String::from(INFINITY))
                )
            }
            "tokens" => {
                o.tokens = parse_ceiling_count(value, "tokens")?;
                format!(
                    "oneshot tokens {}",
                    o.tokens
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| String::from(INFINITY))
                )
            }
            "spend" => {
                let nano = parse_ceiling_spend(value)?;
                o.spend = nano;
                if nano.is_some() {
                    if let Some(unit) = unit {
                        if unit.is_empty() || unit.len() > 32 {
                            return Err(String::from(
                                "spend unit is a short word like USD or credits",
                            ));
                        }
                        o.spend_unit = Some(unit.to_string());
                    }
                } else {
                    o.spend_unit = None;
                }
                let said = match (o.spend, &o.spend_unit) {
                    (Some(n), Some(unit)) => format!("{} {unit}", format_nano(n)),
                    (Some(n), None) => format_nano(n),
                    (None, _) => String::from(INFINITY),
                };
                format!("oneshot spend {said}")
            }
            other => {
                return Err(format!(
                    "no oneshot setting called {other}: model, endpoint, effort, rounds, tokens, spend"
                ));
            }
        };
        k.oneshot = o;
        // A model picked on another house cannot carry a rung that house has
        // no word for: the reading goes back to `auto` with the model.
        let dropped = self.normalize_oneshot_effort(&mut k);
        let said = match dropped {
            Some(rung) if field != "effort" => format!("{said}, effort auto ({})", rung.as_str()),
            _ => said,
        };
        Ok(Some(said))
    }

    /// The next navigation style: plain, vim, emacs.
    pub fn cycle_keys(&self) {
        let mut k = self.knobs();
        k.keys = match k.keys {
            Keys::Plain => Keys::Vim,
            Keys::Vim => Keys::Emacs,
            Keys::Emacs => Keys::Plain,
        };
    }

    /// Write the knobs as the same lines the `:` prompt takes, so the file is
    /// editable by hand in the language the surface already speaks. A second
    /// grammar for the same knobs is how a file and a prompt disagree.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let k = self.knobs();
        let mut lines: Vec<String> = k
            .candidates
            .iter()
            .map(|c| {
                let at = if c.endpoint.is_empty() {
                    "-"
                } else {
                    c.endpoint.as_str()
                };
                format!("candidate {at} {}", c.model)
            })
            .collect();
        lines.push(format!("choose {}", k.chosen + 1));
        if let Some(e) = k.effort {
            lines.push(format!("effort {}", e.as_str()));
        }
        for (at, rungs) in &k.refused {
            for rung in rungs {
                lines.push(format!("refused {at} {}", rung.as_str()));
            }
        }
        lines.push(format!("lanes {}", k.lanes));
        lines.push(format!("keys {}", k.keys.as_str()));
        if let Some(m) = &k.oneshot.model {
            let exact = k.oneshot.endpoint.as_ref().and_then(|endpoint| {
                k.candidates
                    .iter()
                    .find(|c| &c.model == m && &c.endpoint == endpoint)
            });
            let unique = exact.is_some_and(|c| {
                let label = c.label();
                k.candidates
                    .iter()
                    .filter(|other| other.label() == label)
                    .count()
                    == 1
            });
            if unique {
                lines.push(format!("oneshot model {}", k.oneshot_model_label()));
            } else {
                lines.push(format!("oneshot model {m}"));
                if let Some(endpoint) = &k.oneshot.endpoint {
                    let at = if endpoint.is_empty() {
                        "-"
                    } else {
                        endpoint.as_str()
                    };
                    lines.push(format!("oneshot endpoint {at}"));
                }
            }
        }
        if let Some(e) = k.oneshot.effort {
            lines.push(format!("oneshot effort {}", e.as_str()));
        }
        if let Some(r) = k.oneshot.rounds {
            lines.push(format!("oneshot rounds {r}"));
        }
        if let Some(t) = k.oneshot.tokens {
            lines.push(format!("oneshot tokens {t}"));
        }
        if let Some(s) = k.oneshot.spend {
            match &k.oneshot.spend_unit {
                Some(unit) => lines.push(format!("oneshot spend {} {unit}", format_nano(s))),
                None => lines.push(format!("oneshot spend {}", format_nano(s))),
            }
        }
        if let Some(d) = k.dialect {
            lines.insert(0, format!("dialect {}", d.as_str()));
        }
        drop(k);
        if let Some(dir) = path.as_ref().parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, format!("{}\n", lines.join("\n")))
    }

    /// Apply a saved config. A missing file is not an error: the defaults
    /// stand. Returns how many lines were taken.
    pub fn load(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<usize> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut taken = 0;
        let mut listed = false;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            // Older configs carried removed knobs. Skip their lines instead
            // of making the file fail.
            if line.starts_with("trigger ")
                || line.starts_with("budget ")
                || line.starts_with("mode ")
                || line.starts_with("ttl ")
                || line.starts_with("oneshot ttl ")
                || line.starts_with("window ")
                || line.starts_with("oneshot window ")
            {
                continue;
            }
            if line.starts_with("candidate ") && !listed {
                self.knobs().candidates.clear();
                self.knobs().chosen = 0;
                listed = true;
            }
            self.apply(line)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            taken += 1;
        }
        Ok(taken)
    }

    /// The dialect when it was stated or learned, and nothing when it is
    /// simply the house's own. A derived default is not news; a correction is.
    pub fn stated_dialect(&self) -> Option<crate::dialect::Dialect> {
        self.knobs().dialect
    }

    pub fn describe(&self) -> String {
        let k = self.knobs();
        let effort = k.effort.map(Effort::as_str).unwrap_or("auto");
        let model = &k.candidates[k.chosen].model;
        format!(
            "{} | effort {effort} | window {} | lanes {}",
            k.candidates[k.chosen].label(),
            context_window(&Self::house_locked(&k), model),
            k.lanes
        )
    }
}
