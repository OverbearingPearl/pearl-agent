//! The editors fold to the glass the host last reported, not to a fixed
//! eighty. A draw reports it and so does a resize; neither may be lost.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_ui::{App, Mode, key};
use rstest::rstest;

#[rstest]
fn given_a_draw_when_a_key_is_pressed_then_both_editors_learn_the_pane_width() {
    let mut surface = App::new(Queue::new());
    surface.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(surface.mode, Mode::Input(_)));
    // The draw reports the pane width; one column of it is margin.
    surface.set_draft_width(41);
    surface.handle_key(key(KeyCode::Char('x')));
    assert_eq!(surface.vim.width(), 40, "vim folds to the drawn pane");
    assert_eq!(surface.emacs.width(), 40, "emacs folds to the drawn pane");
}

#[rstest]
fn given_a_resize_when_the_next_key_arrives_then_the_new_width_reaches_both() {
    let mut surface = App::new(Queue::new());
    surface.handle_key(key(KeyCode::Char('a')));
    surface.set_draft_width(121);
    surface.handle_key(key(KeyCode::Char('x')));
    assert_eq!(surface.vim.width(), 120);
    assert_eq!(surface.emacs.width(), 120);
    // The host changed the glass. No draw ran in between, yet the next key
    // must not fold to the width that just went away.
    surface.set_draft_width(31);
    surface.handle_key(key(KeyCode::Char('y')));
    assert_eq!(surface.vim.width(), 30, "a resize reaches vim");
    assert_eq!(surface.emacs.width(), 30, "a resize reaches emacs");
}
