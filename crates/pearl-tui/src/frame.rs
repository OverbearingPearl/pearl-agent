//! Geometry of the surface: four edges, four rings, one shift.
//!
//! The vocabulary is Textual's, reduced to what a terminal can do. A `margin`
//! is outside a widget and spends layout space; a `border` is the ring the
//! widget draws; `padding` is air between that ring and the content; an
//! `offset` moves a box after layout without changing its size or touching
//! its neighbours. Ratatui gives a [`Rect`] and nothing else, so each ring is
//! a subtraction here and a story can pin the number a line starts at.
//!
//! The surface uses these rings instead of prefixing text with spaces. A
//! string that starts with a space is a string with a space in it: it cannot
//! be measured as an edge, changed in one place, or asserted against as a
//! box. A [`Region`] can.

use ratatui::layout::Rect;

/// Four edges, in Textual's clockwise order: top, right, bottom, left.
///
/// The same value serves margin, border and padding: all three are a count
/// of cells on each edge. What differs is which box they are taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Insets {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

impl Insets {
    /// No space on any edge.
    pub const NONE: Self = Self {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };

    /// One count for all four edges, Textual's one-value form.
    pub const fn all(n: u16) -> Self {
        Self {
            top: n,
            right: n,
            bottom: n,
            left: n,
        }
    }

    /// A count for top/bottom and one for left/right, Textual's two-value form.
    pub const fn tb_lr(tb: u16, lr: u16) -> Self {
        Self {
            top: tb,
            right: lr,
            bottom: tb,
            left: lr,
        }
    }

    /// The four-value form, clockwise from the top.
    pub const fn new(top: u16, right: u16, bottom: u16, left: u16) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Columns an inset takes out of a row.
    pub const fn horizontal(self) -> u16 {
        self.left.saturating_add(self.right)
    }

    /// Rows an inset takes out of a column.
    pub const fn vertical(self) -> u16 {
        self.top.saturating_add(self.bottom)
    }

    /// The box left after these edges are taken in. Saturating: a ring wider
    /// than the box collapses to an empty box at the far corner rather than
    /// wrapping around the terminal.
    pub fn shrink(self, at: Rect) -> Rect {
        let left = self.left.min(at.width);
        let top = self.top.min(at.height);
        let right = self.right.min(at.width.saturating_sub(left));
        let bottom = self.bottom.min(at.height.saturating_sub(top));
        Rect {
            x: at.x.saturating_add(left),
            y: at.y.saturating_add(top),
            width: at.width.saturating_sub(left).saturating_sub(right),
            height: at.height.saturating_sub(top).saturating_sub(bottom),
        }
    }
}

/// A displacement applied after layout. Textual's `offset` moves a widget
/// without resizing it and without giving its siblings back the space it
/// leaves: unlike a margin, it is paint, not layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Offset {
    pub x: i16,
    pub y: i16,
}

impl Offset {
    pub const NONE: Self = Self { x: 0, y: 0 };

    pub const fn new(x: i16, y: i16) -> Self {
        Self { x, y }
    }

    fn move_x(at: u16, by: i16) -> u16 {
        if by < 0 {
            at.saturating_sub(by.unsigned_abs())
        } else {
            at.saturating_add(by as u16)
        }
    }

    /// The same box, somewhere else.
    pub fn apply(self, at: Rect) -> Rect {
        Rect {
            x: Self::move_x(at.x, self.x),
            y: Self::move_x(at.y, self.y),
            ..at
        }
    }

    /// A point inside a layout, moved the same way. Caret positions are
    /// points, not boxes: the terminal is left at the shifted cell.
    pub fn point(self, at: (u16, u16)) -> (u16, u16) {
        (Self::move_x(at.0, self.x), Self::move_x(at.1, self.y))
    }
}

/// A box with Textual's four rings around its content.
///
/// `outer` is the margin box: the space the parent allotted. The widget's own
/// box is inside its margin; the border is inside that; padding is inside
/// the border; and only then comes the content. This is `box-sizing:
/// border-box` by default, as Textual is: adding padding shrinks what is
/// left for words without growing the box the layout gave away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    outer: Rect,
    margin: Insets,
    border: Insets,
    padding: Insets,
}

impl Region {
    /// A box with no rings yet.
    pub const fn new(outer: Rect) -> Self {
        Self {
            outer,
            margin: Insets::NONE,
            border: Insets::NONE,
            padding: Insets::NONE,
        }
    }

    /// Space outside the widget. This is the ring that spends layout space.
    pub fn margin(mut self, edges: Insets) -> Self {
        self.margin = edges;
        self
    }

    /// The ring the widget draws, between its margin and its padding.
    pub fn border(mut self, edges: Insets) -> Self {
        self.border = edges;
        self
    }

    /// Air inside the border, between it and the words.
    pub fn padding(mut self, edges: Insets) -> Self {
        self.padding = edges;
        self
    }

    /// The space the parent allotted, margin included.
    pub fn margin_box(&self) -> Rect {
        self.outer
    }

    /// The widget's own box: margin taken out of the allotted space.
    pub fn border_box(&self) -> Rect {
        self.margin.shrink(self.outer)
    }

    /// Inside the border, padding still included.
    pub fn padding_box(&self) -> Rect {
        self.border.shrink(self.border_box())
    }

    /// Where words may go.
    pub fn content(&self) -> Rect {
        self.padding.shrink(self.padding_box())
    }

    /// Content width in cells, for fitting text before it is drawn.
    pub fn width(&self) -> usize {
        self.content().width as usize
    }
}

/// The whole glass, with one column of air at each side.
///
/// The left column is the frame's edge: words do not start on it. The right
/// column stays empty because writing into the last column arms the
/// terminal's pending wrap, and the next thing written -- often an input
/// method's composition -- takes that wrap and scrolls the screen.
///
/// Top and bottom stay with the furniture rows that own them: the header
/// docks to the top and the prompt or keys to the bottom. They are edges
/// too, but they are rows of work, not air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    outer: Rect,
    inset: Insets,
}

impl Surface {
    /// One column of margin on each side, none above or below.
    pub const EDGE: Insets = Insets::tb_lr(0, 1);

    pub const fn new(outer: Rect) -> Self {
        Self {
            outer,
            inset: Self::EDGE,
        }
    }

    /// The rectangle every line of the surface lives in.
    pub fn content(&self) -> Rect {
        self.inset.shrink(self.outer)
    }

    /// A laid-out row, inset to the surface's own left edge.
    pub fn row(&self, at: Rect) -> Rect {
        self.inset.shrink(at)
    }

    /// One line `n` rows into a laid-out rectangle.
    pub fn line(&self, at: Rect, n: u16) -> Rect {
        let row = self.row(at);
        Offset::new(0, n as i16).apply(Rect { height: 1, ..row })
    }

    /// A point in a laid-out row: `x` and `y` are cells from that row's
    /// origin, and the left inset is added to the column.
    pub fn point(&self, at: Rect, x: u16, y: u16) -> (u16, u16) {
        Offset::new(self.inset.left as i16, 0)
            .point((at.x.saturating_add(x), at.y.saturating_add(y)))
    }

    /// Columns available for fitted text.
    pub fn width(&self) -> usize {
        self.content().width as usize
    }
}
