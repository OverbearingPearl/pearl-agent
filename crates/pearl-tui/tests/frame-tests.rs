//! Stories for the surface's geometry: the four edges, the rings of a box,
//! and the shift applied after layout.
//!
//! A margin is outside a widget and spends layout space. A border is the ring
//! the widget draws. Padding is air inside the border. Offset moves a placed
//! box without resizing it or touching its siblings. Those are four different
//! questions, so each has a story that fails when one is mistaken for another.

use pearl_tui::frame::{Insets, Offset, Region, Surface};
use ratatui::layout::Rect;

#[test]
fn given_four_edges_when_insets_are_read_then_they_follow_the_clockwise_order() {
    let edges = Insets::new(1, 2, 3, 4);
    assert_eq!(
        (edges.top, edges.right, edges.bottom, edges.left),
        (1, 2, 3, 4)
    );
    assert_eq!(edges.horizontal(), 6);
    assert_eq!(edges.vertical(), 4);
}

#[test]
fn given_one_and_two_values_when_insets_are_built_then_each_edge_gets_its_textual_spelling() {
    let one = Insets::all(2);
    assert_eq!((one.top, one.right, one.bottom, one.left), (2, 2, 2, 2));
    let two = Insets::tb_lr(1, 3);
    assert_eq!((two.top, two.right, two.bottom, two.left), (1, 3, 1, 3));
    assert_eq!(Insets::NONE.horizontal(), 0);
}

#[test]
fn given_a_region_with_every_ring_when_each_box_is_read_then_they_nest_inside_one_another() {
    let region = Region::new(Rect::new(0, 0, 80, 24))
        .margin(Insets::new(1, 2, 3, 4))
        .border(Insets::all(1))
        .padding(Insets::new(0, 0, 1, 2));

    assert_eq!(region.margin_box(), Rect::new(0, 0, 80, 24));
    assert_eq!(region.border_box(), Rect::new(4, 1, 74, 20));
    assert_eq!(region.padding_box(), Rect::new(5, 2, 72, 18));
    assert_eq!(region.content(), Rect::new(7, 2, 70, 17));
}

#[test]
fn given_a_box_smaller_than_its_rings_when_insets_are_subtracted_then_no_edge_underflows() {
    let region = Region::new(Rect::new(2, 2, 4, 4)).padding(Insets::all(9));
    let content = region.content();
    assert_eq!(content.width, 0);
    assert_eq!(content.height, 0);
    assert!(content.right() <= region.padding_box().right());
    assert!(content.bottom() <= region.padding_box().bottom());
}

#[test]
fn given_a_placed_box_when_an_offset_is_applied_then_it_moves_without_resizing() {
    let at = Rect::new(4, 2, 20, 3);
    assert_eq!(Offset::new(3, -1).apply(at), Rect::new(7, 1, 20, 3));
    assert_eq!(Offset::new(-9, -9).apply(at), Rect::new(0, 0, 20, 3));
    assert_eq!(Offset::NONE.apply(at), at);
}

#[test]
fn given_a_point_when_an_offset_is_applied_then_both_axes_saturate_at_the_edge() {
    assert_eq!(Offset::new(3, -1).point((4, 2)), (7, 1));
    assert_eq!(Offset::new(-9, -9).point((4, 2)), (0, 0));
}

#[test]
fn given_the_glass_when_the_surface_is_read_then_it_keeps_both_vertical_edges() {
    // One column on each side: the left is air before the words, the right
    // stays empty so a character written there cannot arm the terminal's
    // pending wrap. Top and bottom belong to the rows docked there -- the
    // header and the prompt -- not to air the surface would have to own.
    let surface = Surface::new(Rect::new(0, 0, 80, 24));
    assert_eq!(surface.content(), Rect::new(1, 0, 78, 24));
    assert_eq!(surface.width(), 78);
    assert_eq!(Surface::EDGE.top, 0);
    assert_eq!(Surface::EDGE.bottom, 0);

    let row = Rect::new(0, 7, 80, 1);
    assert_eq!(surface.row(row), Rect::new(1, 7, 78, 1));
    assert_eq!(surface.line(row, 2), Rect::new(1, 9, 78, 1));
    assert_eq!(surface.point(row, 5, 0), (6, 7));
}
