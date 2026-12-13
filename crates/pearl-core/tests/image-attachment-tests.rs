//! Stories for pictures that belong to a row and not to its draft text.

use pearl_core::{Queue, QueueError};
use pearl_image::{ImageRef, MAX_PER_ROW};

fn shot(label: &str) -> ImageRef {
    ImageRef::new(label, format!("{label}.png"), b"picture bytes").unwrap()
}

#[test]
fn given_a_row_when_pictures_are_attached_then_the_row_can_read_them_back() {
    let queue = Queue::new();
    let (id, _) = queue.append("look at this");

    queue.attach_images(id, vec![shot("1"), shot("2")]).unwrap();

    let labels: Vec<_> = queue.images(id).iter().map(|i| i.label.clone()).collect();
    assert_eq!(labels, ["1", "2"]);
}

#[test]
fn given_a_row_with_four_pictures_when_a_fifth_is_attached_then_all_four_stay() {
    let queue = Queue::new();
    let (id, _) = queue.append("look at this");
    let four: Vec<_> = (1..=MAX_PER_ROW).map(|n| shot(&n.to_string())).collect();
    queue.attach_images(id, four).unwrap();

    assert_eq!(
        queue.attach_images(id, vec![shot("5")]),
        Err(QueueError::TooManyImages)
    );
    assert_eq!(queue.images(id).len(), MAX_PER_ROW);
}

#[test]
fn given_a_wrong_picture_on_a_row_when_it_is_detached_then_the_row_keeps_the_other() {
    let queue = Queue::new();
    let (id, _) = queue.append("look at this");
    queue.attach_images(id, vec![shot("1"), shot("2")]).unwrap();

    queue.detach_image(id, "2").unwrap();

    let labels: Vec<_> = queue.images(id).iter().map(|i| i.label.clone()).collect();
    assert_eq!(labels, ["1"]);
}
