//! picture --- the surface's name for the shared clipboard's picture flavour.
//!
//! The platform reads now live in `pearl-clipboard`. This module stays as the
//! surface's stable name for the picture type and its human size guard, so a
//! story says `pearl_tui::ClipboardPicture` without importing another crate
//! (ADR 108, ADR 110).

pub use pearl_clipboard::{ClipboardPicture, MAX_CLIPBOARD_BYTES};
