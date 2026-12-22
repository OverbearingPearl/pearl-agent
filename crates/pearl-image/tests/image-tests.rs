//! Stories for the two shapes a picture takes in PEARL.

use std::path::Path;

use pearl_image::{ImageMime, ImagePart, base64, estimate_tokens};

/// A PNG's own header, not its compressed size, decides the pre-flight
/// estimate: a flat colour screenshot compresses to almost nothing yet still
/// fills a model's vision budget.
#[test]
fn given_a_flat_png_when_the_size_is_estimated_then_the_pixels_are_counted() {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&1000u32.to_be_bytes());
    bytes.extend_from_slice(&750u32.to_be_bytes());
    bytes.extend_from_slice(&[8, 2, 0, 0, 0]);

    assert!(bytes.len() < 64);
    assert_eq!(estimate_tokens(&bytes, Some(1000), Some(750)), 1000);
}

#[test]
fn given_an_unknown_extension_when_a_reference_is_taken_then_there_is_no_picture() {
    assert_eq!(ImageMime::from_path(Path::new("shot.txt")), None);
}

#[test]
fn given_a_jpeg_path_when_a_reference_is_taken_then_its_mime_names_the_file() {
    assert_eq!(
        ImageMime::from_path(Path::new("Shot.JPG")),
        Some(ImageMime::Jpeg)
    );
}

#[test]
fn given_three_bytes_when_the_part_is_encoded_then_the_url_carries_them_whole() {
    assert_eq!(base64(b"Man"), "TWFu");
    let part = ImagePart::new("1", ImageMime::Png, b"Man".to_vec());
    assert_eq!(part.data_url(), "data:image/png;base64,TWFu");
}
