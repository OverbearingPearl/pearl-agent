//! The styles PEARL owns, and the reason they are all attributes.
//!
//! The surface runs in the human's terminal, whose palette PEARL cannot see and
//! must not assume. A colour of our own is a guess about that palette: `Cyan`
//! on a theme that uses cyan for its background is a title the same shade as
//! the page, and a red that reads as a warning on one theme reads as a link on
//! the next. An attribute is not a guess -- the terminal derives dim, bold,
//! underline and reverse from whatever foreground and background it was
//! configured with, so they are legible in a palette we have never seen,
//! including a monochrome one.
//!
//! So: weight for what matters, dimness for furniture, an underline for the
//! part of an example the human must type, reverse for the words a mark has
//! chosen. Nothing else. A meaning that cannot be carried by one of these is
//! carried by a glyph or by words, which is where the badges and the notice
//! line already live -- a topic is a row of the list with a cross in front of
//! it and no style of its own.

use std::io::IsTerminal;
use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

/// The palette this run draws with.
///
/// The attribute-only screen is not abandoned: it is the default everywhere
/// the terminal has not named colour support, in pipes, in tests, and when
/// `NO_COLOR` is set. On a 256-colour terminal the same meanings also get a
/// calm mid-tone hue, so state, focus and notice read at a glance; every hue
/// sits beside an attribute and a glyph, so a monochrome terminal loses
/// nothing but the hue. `PEARL_THEME=mono|color` overrides the guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Mono,
    Color,
}

/// The theme chosen for this process, resolved once on first use.
pub fn theme() -> Theme {
    static CHOSEN: OnceLock<Theme> = OnceLock::new();
    *CHOSEN.get_or_init(|| match std::env::var("PEARL_THEME").ok().as_deref() {
        Some("mono") | Some("plain") => Theme::Mono,
        Some("color") | Some("colour") => Theme::Color,
        _ => detect_theme(),
    })
}

fn detect_theme() -> Theme {
    if !std::io::stdout().is_terminal() {
        return Theme::Mono;
    }
    if std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) {
        return Theme::Mono;
    }
    let truecolor = std::env::var("COLORTERM")
        .map(|value| !value.is_empty())
        .unwrap_or(false);
    let term = std::env::var("TERM").unwrap_or_default();
    if truecolor || term.contains("256color") || term.contains("kitty") || term.contains("ghostty")
    {
        Theme::Color
    } else {
        Theme::Mono
    }
}

/// Mid-tone 256-colour slots chosen to stay legible on both dark and light
/// grounds: never the terminal's own default, never a saturated extreme.
const ACCENT: Color = Color::Indexed(75);
const OK: Color = Color::Indexed(78);
const WARN: Color = Color::Indexed(179);
const FAIL: Color = Color::Indexed(203);
const RULE: Color = Color::Indexed(240);

/// Paint `style` with `slot` only when the colour theme is active.
fn hued(style: Style, slot: Color) -> Style {
    if theme() == Theme::Color {
        style.fg(slot)
    } else {
        style
    }
}

/// Furniture: rules, hints, what the eye may skip and the hand may not.
pub fn dim() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

/// A run of text with one moving highlight sweeping across it, left to
/// right. `rest` is how the quiet cells are painted; the crest is always
/// bold and accented, so a mono terminal sees the weight travel and a colour
/// terminal sees a light move. `phase` is the event loop's frame counter:
/// zero is the still reading a story draws, so tests never race the sweep.
pub fn shimmer_spans(text: &str, rest: Style, phase: u64) -> Vec<Span<'static>> {
    if phase == 0 || text.is_empty() {
        return vec![Span::styled(text.to_string(), rest)];
    }
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let crest = len.clamp(1, 3) as isize;
    let cycle = (len as u64).saturating_add(crest as u64).saturating_add(4);
    let head = ((phase / 2) % cycle.max(1)) as isize - 2;
    let active = |at: usize| {
        let at = at as isize;
        at <= head && at > head - crest
    };
    let crest_style = hued(Style::default().add_modifier(Modifier::BOLD), ACCENT);
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut at = 0usize;
    while at < len {
        let on = active(at);
        let mut end = at + 1;
        while end < len && active(end) == on {
            end += 1;
        }
        let words: String = chars[at..end].iter().collect();
        spans.push(Span::styled(words, if on { crest_style } else { rest }));
        at = end;
    }
    spans
}

/// The key end of a legend item: furniture weight, with the key itself
/// heavier than the sentence beside it. No colour of its own: a key is a
/// letter the hand reaches for, not a state the terminal has to paint.
pub fn key() -> Style {
    hued(
        Style::default().add_modifier(Modifier::DIM | Modifier::BOLD),
        ACCENT,
    )
}

/// Emphasis: a notice, the thing the eye should land on first.
pub fn strong() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// The part of an example the human actually types: weight and an underline,
/// both drawn by the terminal, so an address split into "what you write" and
/// "what PEARL appends" stays one line and still reads as two.
pub fn typed() -> Style {
    hued(
        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ACCENT,
    )
}

/// The cursor's own row: weight, and nothing else. A reversed row is a solid
/// strap of the human's background through a list they read line by line, and
/// a rule under the row turned a list they read line by line into a ruled
/// form; the glyph the row opens with says where the hand is, and the weight
/// says the row is the one being read.
pub fn cursor() -> Style {
    hued(Style::default().add_modifier(Modifier::BOLD), ACCENT)
}

/// The words a mark has chosen, in the terminal's own two colours swapped: a
/// run of them reads as one thing, and the caret inside it is still the caret.
///
/// This is one of the two reverses the surface owns; the other is `marked()`,
/// the row a picker's hand is on. Both sit where the human's own press put
/// them. A reverse on a mark they did not reach for is a block of the
/// terminal's other colour on a page they are reading, and the glyph already
/// says what it means, so there is no third.
pub fn chosen() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

/// The row a picker's hand is on, in the terminal's own two colours swapped:
/// the block sits where the arrows have walked to, which is where the press
/// that put it there left the human's attention.
///
/// A task that ended badly used to be drawn with this too. It is not any more:
/// the block was a strap of the terminal's other colour inside a list read line
/// by line, on a row the human never walked to, and the `✗` says the state on
/// its own in a monochrome terminal. `strong()` says `Failed`.
pub fn marked() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

/// The caret the surface draws itself, in the terminal's own two colours
/// swapped: one cell of the human's background, stood where the next letter
/// will land. It is the surface's and not the terminal's, so nothing redraws
/// it on every frame: a screen with work moving on it redraws thirty times a
/// second, and a terminal cursor told its place on each of those frames
/// restarts its blink each time and flickers under the human's hands.
pub fn caret() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

/// Furniture that holds a box together: the panes' rules, quieter than the
/// words they surround, and a cool grey when hue is available.
pub fn border() -> Style {
    hued(Style::default().add_modifier(Modifier::DIM), RULE)
}

/// The runner is lifting this row: weight, and the accent hue.
pub fn running() -> Style {
    hued(Style::default().add_modifier(Modifier::BOLD), ACCENT)
}

/// The model asked the human something: weight, an underline, and amber.
pub fn asking() -> Style {
    hued(
        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        WARN,
    )
}

/// A row that finished: quiet, and green when hue is available.
pub fn ok() -> Style {
    hued(Style::default().add_modifier(Modifier::DIM), OK)
}

/// A row that ended badly: weight and a soft red, beside its `✗`.
pub fn failed() -> Style {
    hued(Style::default().add_modifier(Modifier::BOLD), FAIL)
}

/// A notice or a refused key: the one line the eye should land on.
pub fn notice() -> Style {
    hued(Style::default().add_modifier(Modifier::BOLD), WARN)
}
