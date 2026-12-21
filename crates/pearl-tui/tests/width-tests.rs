//! The editors fold to the glass the host last reported, not to a fixed
//! eighty. A draw reports it and so does a resize; neither may be lost.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_tui::{App, Mode, key};
use rstest::rstest;

