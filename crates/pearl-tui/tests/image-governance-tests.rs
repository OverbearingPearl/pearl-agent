//! Stories for the life of a picture after it reaches a draft.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_money::{Card, Rate};
use pearl_tui::{App, Input, InputKind, Mode};

fn vision_app() -> (App, pearl_core::NodeId) {
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("look at this");
    let card = Card {
        house: String::from("any"),
        key: String::from("any"),
        currency: String::from("USD"),
        rate: Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: String::from("story"),
        checked_at: None,
        vision: true,
    };
    (App::new(queue).with_rate(card), id)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut checked = kind.to_vec();
    checked.extend_from_slice(data);
    out.extend_from_slice(&crc32(&checked).to_be_bytes());
    out
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks = raw.len().div_ceil(65535);
    for (index, part) in raw.chunks(65535).enumerate() {
        out.push(u8::from(index + 1 == blocks));
        let len = part.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

/// A real, decodable PNG whose stored zlib stream makes it larger than the
/// ten-megabyte guard, so a fit has something to work on.
fn oversized_png() -> Vec<u8> {
    const SIDE: usize = 2000;
    let mut raw = Vec::with_capacity(SIDE * (1 + SIDE * 3));
    for y in 0..SIDE {
        raw.push(0);
        for x in 0..SIDE {
            raw.push((x % 251) as u8);
            raw.push((y % 239) as u8);
            raw.push(((x + y) % 241) as u8);
        }
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(SIDE as u32).to_be_bytes());
    ihdr.extend_from_slice(&(SIDE as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&chunk(b"IDAT", &zlib_stored(&raw)));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    png
}

#[test]
fn given_an_oversized_png_when_it_is_pasted_then_a_fitted_copy_is_staged() {
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.png");
    let source = oversized_png();
    assert!(source.len() > pearl_image::MAX_BYTES_PER_ROW);
    std::fs::write(&path, &source).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "look"));

    app.paste(path.to_str().unwrap());

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(
        input.pictures.len(),
        1,
        "an oversized picture should be fitted, not refused"
    );
    assert!(
        input.pictures[0].bytes.len() <= pearl_image::MAX_BYTES_PER_ROW,
        "the staged bytes must fit the row's guard"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("fit") || n.contains("scal")),
        "the human should be told the picture was resized: {:?}",
        app.notice
    );
}

#[test]
fn given_a_picture_already_on_the_draft_when_it_is_pasted_again_then_it_is_not_duplicated() {
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, b"picture bytes").unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "look"));

    app.paste(path.to_str().unwrap());
    app.paste(path.to_str().unwrap());

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(
        input.pictures.len(),
        1,
        "the same bytes pasted twice are one picture, not two billable ones"
    );
    assert!(
        app.notice.as_deref().is_some_and(|n| n.contains("already")),
        "the second paste should say why nothing was added: {:?}",
        app.notice
    );
}

#[test]
fn given_a_picture_attached_to_an_earlier_row_when_it_lands_on_another_then_the_notice_says_so() {
    let (mut app, first) = vision_app();
    let second = app.queue.append("another row").0;
    app.queue.start(first).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same.png");
    std::fs::write(&path, b"picture bytes").unwrap();

    app.mode = Mode::Input(Input::new(InputKind::Steer(first), "look"));
    app.paste(path.to_str().unwrap());
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    app.mode = Mode::Input(Input::new(InputKind::Steer(second), "look"));
    app.paste(path.to_str().unwrap());
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("earlier row")),
        "a repeated picture should be named as a repeat: {:?}",
        app.notice
    );
}

#[test]
fn given_three_staged_pictures_when_a_middle_label_is_chosen_then_that_one_goes() {
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let names = ["first", "second", "third"];
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "look"));
    for name in names {
        let path = dir.path().join(format!("{name}.png"));
        std::fs::write(&path, format!("{name} bytes").as_bytes()).unwrap();
        app.paste(path.to_str().unwrap());
    }

    app.handle_key(KeyEvent::new(
        KeyCode::Char('k'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    app.handle_key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    let labels = input
        .pictures
        .iter()
        .map(|p| p.reference.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["1", "2"],
        "the remaining labels should close the gap"
    );
    assert_eq!(input.pictures[0].bytes, b"first bytes");
    assert_eq!(
        input.pictures[1].bytes, b"third bytes",
        "choosing 2 must drop the middle picture, not the last one"
    );
    assert!(
        !input.draft.text().contains('2'),
        "the number chooses a picture and must not land in the draft"
    );
}
