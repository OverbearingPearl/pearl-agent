//! Product-level stories for the wheel: a pointer over the live surface, a
//! wheel event, and a change in what the person can read. The per-pane routing
//! is proved in `pearl-tui`; these stories prove the surface as a product
//! answers a wheel at all, without a click and without a flag.

use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
use pearl_gwt::gwt;
use pearl_tui::{App, screen};

fn wheel(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

