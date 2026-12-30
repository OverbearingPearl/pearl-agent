//! Queue-panel interaction contracts: chords, modifiers, line views, pickers
//! and drafts. These drive the pure key handler the way a person does.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use pearl_core::Queue;
use pearl_settings::Keys;
use pearl_tools::Scope;
use pearl_ui::{App, ClipboardPicture, Input, InputKind, Mode, Panes, key, screen};
use rstest::rstest;

fn app_with_keys(keys: Keys, queue: Queue) -> App {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    while settings.keys() != keys {
        settings.cycle_keys();
    }
    App::new(queue).with_settings(settings)
}

fn rows(names: &[&str]) -> (Queue, Vec<pearl_core::NodeId>) {
    let queue = Queue::new();
    let ids = names.iter().map(|name| queue.append(*name).0).collect();
    (queue, ids)
}

#[rstest]
fn a_vim_half_chord_is_cancelled_by_an_unrelated_key() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('z')));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "stale g chord jumped after an unrelated key"
    );

    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        None,
        "completed gg did not land on the line header at the top"
    );
    assert_eq!(
        app.queue.focus_line(),
        Some(app.queue.default_line()),
        "completed gg did not jump to the top of the list"
    );
}

#[rstest]
fn an_early_key_cancels_a_half_typed_chord() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help, "? did not open the key screen");
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.help, "Esc did not close the key screen");
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "a half-typed g survived the key screen"
    );
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        None,
        "a fresh gg did not land on the line header at the top"
    );
    assert_eq!(
        app.queue.focus_line(),
        Some(app.queue.default_line()),
        "a fresh gg did not jump to the top of the list"
    );

    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('d')));
    assert!(app.telemetry, "d did not open telemetry");
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.telemetry, "Esc did not close telemetry");
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "a half-typed g survived telemetry"
    );

    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(ctrl_alt('i'));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "a half-typed g survived the paste-picture action"
    );
}

#[rstest]
fn a_wheel_cancels_a_half_typed_vim_g_chord() {
    let (queue, ids) = rows(&["first", "second", "third"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.set_panes(Panes::Queue);

    app.handle_key(key(KeyCode::Char('g')));
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    });
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "a wheel left the g chord armed, so the next g jumped the queue"
    );
}

#[rstest]
fn a_vim_control_g_does_not_arm_the_g_chord() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(app.queue.focus(), Some(ids[1]), "Ctrl-g armed gg");
}

#[rstest]
fn ctrl_modified_digits_and_arrows_do_not_leak_into_plain_motions() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Split);

    app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL));
    assert_eq!(app.panes, Panes::Split, "Ctrl-1 changed the pane layout");
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL));
    assert_eq!(
        app.queue.focus(),
        Some(ids[0]),
        "Ctrl-Down moved the queue cursor"
    );
    app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_eq!(
        app.queue.focus(),
        Some(ids[0]),
        "Ctrl-Up moved the queue cursor"
    );
}

#[rstest]
fn vim_g_does_not_fall_through_control_to_the_queue_end() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::CONTROL));
    assert_eq!(
        app.queue.focus(),
        Some(ids[0]),
        "Ctrl-G fell through to the queue end"
    );
}

#[rstest]
fn emacs_alt_n_is_report_motion_not_queue_motion() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);

    app.handle_key(KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(
        app.queue.focus(),
        Some(ids[0]),
        "C-M-n moved the queue instead of the report"
    );
}

#[rstest]
fn an_unbound_emacs_c_x_completion_is_swallowed() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);
    app.set_panes(Panes::Split);

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('q')));
    assert!(
        !app.quit,
        "C-x q quit instead of swallowing the unbound chord"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('a')));
    assert!(
        !matches!(app.mode, Mode::Input(_)),
        "C-x a opened a draft instead of swallowing the unbound chord"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('l')));
    assert!(
        app.picker.is_none(),
        "C-x l opened the line picker instead of swallowing the unbound chord"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.queue.focus(),
        Some(ids[1]),
        "C-x Down fell through to the queue motion"
    );

    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(
        app.panes,
        Panes::Report,
        "the chord did not end after its unbound completion"
    );
}

#[rstest]
fn emacs_c_x_pane_chord_answers_and_plain_digits_still_work() {
    let mut app = app_with_keys(Keys::Emacs, Queue::new());
    app.set_panes(Panes::Split);

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('1')));
    assert_eq!(
        app.panes,
        Panes::Queue,
        "C-x 1 did not choose the queue pane"
    );

    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(
        app.panes,
        Panes::Report,
        "plain 2 stopped choosing the report pane"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('z')));
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.panes, Panes::Report, "an unrelated key left C-x armed");
}

fn ctrl(letter: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL)
}

#[rstest]
fn ctrl_c_on_a_focused_draft_puts_it_down_then_leaves() {
    let mut app = app_with_keys(Keys::Emacs, Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "draft");
    app.handle_key(ctrl('c'));
    assert!(
        matches!(&app.mode, Mode::Input(input) if !input.focused),
        "C-c on a focused draft must put it down"
    );
    assert!(!app.quit, "putting a draft down must not quit");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("draft is kept"))
    );

    app.handle_key(ctrl('c'));
    assert!(
        app.quit,
        "C-c with only a put-down draft must leave instead of putting it down again"
    );
}

#[rstest]
fn ctrl_c_with_a_put_down_draft_closes_overlays_before_leaving() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "draft");
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));

    app.help = true;
    app.handle_key(ctrl('c'));
    assert!(!app.help, "C-c must close help over a put-down draft");
    assert!(!app.quit, "closing help must not quit");
    assert!(
        matches!(&app.mode, Mode::Input(_)),
        "closing help must keep the draft"
    );

    app.read = true;
    app.handle_key(ctrl('c'));
    assert!(
        !app.read,
        "C-c must close the read screen over a put-down draft"
    );
    assert!(!app.quit);

    app.telemetry = true;
    app.handle_key(ctrl('c'));
    assert!(
        !app.telemetry,
        "C-c must close telemetry over a put-down draft"
    );
    assert!(!app.quit);

    app.handle_key(ctrl('c'));
    assert!(app.quit, "C-c with nothing left open must leave");
}

#[rstest]
fn a_question_notice_does_not_promise_s_from_another_row() {
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    let (asker, _) = queue.append("asker");
    queue.start(asker).unwrap();
    queue.ask(asker, "which file?").unwrap();
    queue.focus_on(first).unwrap();
    let mut app = App::new(queue);

    app.offer_question();
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("asker asks: which file?"),
        "question notice did not name the asking row: {notice}"
    );
    assert!(
        !notice.contains("(s answers)"),
        "question notice promised s while another row was focused: {notice}"
    );
    assert_eq!(
        app.queue.focus(),
        Some(first),
        "a question moved the cursor"
    );
    assert!(
        matches!(app.mode, Mode::Normal),
        "a question opened a prompt"
    );

    app.queue.focus_on(asker).unwrap();
    app.notice = None;
    app.offer_question();
    assert_eq!(
        app.notice.as_deref(),
        Some("asker asks: which file? (s answers)"),
        "a focused asking row did not name s"
    );
}

#[rstest]
fn a_question_declined_once_is_offered_again_when_it_asks_anew() {
    let queue = Queue::new();
    let (asker, _) = queue.append("asker");
    queue.start(asker).unwrap();
    queue.ask(asker, "first?").unwrap();
    queue.focus_on(asker).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);

    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.kind == pearl_ui::InputKind::Answer(asker))
    );
    app.handle_key(ctrl('c'));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));

    app.notice = None;
    app.offer_question();
    assert!(
        app.notice.is_none(),
        "a declined question was announced again"
    );

    app.queue.answer(asker, "done").unwrap();
    app.offer_question();
    assert!(app.notice.is_none());

    app.queue.ask(asker, "second?").unwrap();
    app.notice = None;
    app.offer_question();
    assert_eq!(
        app.notice.as_deref(),
        Some("asker asks: second? (s answers)"),
        "a stale declined id hid the task's next question"
    );
}

fn ctrl_alt(letter: char) -> KeyEvent {
    KeyEvent::new(
        KeyCode::Char(letter),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    )
}

fn vision_card() -> pearl_price::Card {
    pearl_price::Card {
        house: String::from("deepseek"),
        key: String::from("deepseek-chat"),
        currency: String::from("USD"),
        rate: pearl_price::Rate::default(),
        overrides: Vec::new(),
        source: String::from("test"),
        checked_at: None,
        vision: true,
    }
}

/// A valid, uncompressed RGB PNG, for stories that need bytes the image
/// decoder can actually shrink rather than a synthetic placeholder.
fn solid_png(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    0xedb8_8320 ^ (crc >> 1)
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
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        (b << 16) | a
    }
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + data.len());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_input = kind.to_vec();
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        out
    }

    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for _ in 0..height {
        raw.push(0);
        raw.extend(std::iter::repeat_n([12u8, 34, 56], width as usize).flatten());
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&chunk(b"IDAT", &zlib));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    png
}

/// A focused draft aimed at the first row, carrying three staged pictures.
fn aimed_app_with_pictures(names: &[&str]) -> App {
    let (queue, ids) = rows(names);
    let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(move || {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(ClipboardPicture::png(format!("picture-{n}").into_bytes()))
        });
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "draft"));
    for _ in 0..3 {
        app.paste_picture();
    }
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.pictures.len() == 3),
        "test setup could not stage three pictures: {:?}",
        app.notice
    );
    app
}

fn parked_draft(app: &mut App) {
    app.handle_key(key(KeyCode::Char('a')));
    type_text(app, "draft");
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));
}

#[rstest]
fn paste_does_not_fill_a_put_down_draft() {
    let mut app = App::new(Queue::new());
    parked_draft(&mut app);
    app.paste("more words");
    let Mode::Input(input) = &app.mode else {
        panic!("the parked draft vanished");
    };
    assert_eq!(input.draft.text(), "draft", "paste changed a parked draft");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("put down")),
        "paste into a parked draft did not say why it was refused: {:?}",
        app.notice
    );
}

#[rstest]
fn pasting_a_picture_file_still_stages_it_in_an_aimed_vision_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let picture = tmp.path().join("shot.png");
    std::fs::write(&picture, solid_png(2, 2)).unwrap();
    let (queue, ids) = rows(&["first"]);
    let mut app = App::new(queue).with_rate(vision_card());
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "see "));

    app.paste(&picture.to_string_lossy());

    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        1,
        "a real picture path was not staged: {:?}",
        app.notice
    );
    assert_eq!(input.draft.text(), "see ");
}

#[rstest]
fn pasting_an_existing_non_picture_file_inserts_its_path() {
    let tmp = tempfile::tempdir().unwrap();
    let note = tmp.path().join("notes.txt");
    std::fs::write(&note, "hello").unwrap();
    let path = note.to_string_lossy().into_owned();
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));

    app.paste(&path);

    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.draft.text(),
        path,
        "an existing non-picture path became a picture refusal"
    );
    assert!(input.pictures.is_empty());
    assert!(
        app.notice.is_none(),
        "pasting a text file path left a refusal: {:?}",
        app.notice
    );
}

#[rstest]
fn pasting_a_picture_path_into_a_new_task_still_asks_for_a_row() {
    let tmp = tempfile::tempdir().unwrap();
    let picture = tmp.path().join("shot.png");
    std::fs::write(&picture, solid_png(2, 2)).unwrap();
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));

    app.paste(&picture.to_string_lossy());

    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert!(
        input.draft.text().is_empty(),
        "a picture path was inserted as words into a new-task draft"
    );
    assert!(input.pictures.is_empty());
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("pictures need a row")),
        "a picture path in a new-task draft did not explain the aim: {:?}",
        app.notice
    );
}

#[rstest]
fn picture_keys_do_not_mutate_a_put_down_draft() {
    let (queue, ids) = rows(&["first"]);
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(|| Some(ClipboardPicture::png(b"clipboard-picture".to_vec())));
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "draft"));
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));

    app.handle_key(ctrl_alt('i'));
    let Mode::Input(input) = &app.mode else {
        panic!("the parked draft vanished");
    };
    assert!(
        input.pictures.is_empty(),
        "C-M-i attached a clipboard picture to a parked draft"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("put down")),
        "C-M-i on a parked draft did not say why it was refused: {:?}",
        app.notice
    );

    let mut app = aimed_app_with_pictures(&["first"]);
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));
    app.handle_key(ctrl_alt('k'));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("put down")),
        "C-M-k on a parked draft did not say why it was refused: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('1')));
    let Mode::Input(input) = &app.mode else {
        panic!("the parked draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        3,
        "C-M-k removed a picture from a parked draft"
    );
}

#[rstest]
fn an_empty_clipboard_notice_mentions_both_no_picture_and_no_tool() {
    let (queue, ids) = rows(&["first"]);
    let mut app = App::new(queue).with_rate(vision_card());
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "draft"));
    app.paste_picture();
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("no picture on the clipboard"),
        "the notice did not say the clipboard held no picture: {notice}"
    );
    assert!(
        notice.contains("no clipboard tool"),
        "the notice hid a missing clipboard tool: {notice}"
    );

    let (queue, ids) = rows(&["first"]);
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(|| None);
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "draft"));
    app.paste_picture();
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("no clipboard tool"),
        "a clipboard probe returning None hid the missing-tool case: {notice}"
    );
}

#[rstest]
fn the_picture_picker_closes_when_another_action_is_taken() {
    let mut app = aimed_app_with_pictures(&["first", "second"]);

    app.handle_key(ctrl_alt('k'));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("which picture")),
        "C-M-k with three pictures did not open the picker"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
    app.handle_key(key(KeyCode::Char('1')));
    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        3,
        "a move chord left the picture picker armed"
    );
}

#[rstest]
fn a_bad_picture_label_keeps_the_picker_armed_and_says_the_range() {
    let mut app = aimed_app_with_pictures(&["first"]);

    app.handle_key(ctrl_alt('k'));
    app.handle_key(key(KeyCode::Char('0')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("choose 1..3")),
        "a zero label did not name the valid range: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('9')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("choose 1..3")),
        "an out-of-range label did not name the valid range: {:?}",
        app.notice
    );

    app.handle_key(key(KeyCode::Char('1')));
    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        2,
        "a bad label disarmed the picker and ate the next valid digit"
    );
    assert_eq!(
        input.draft.text(),
        "draft",
        "a picture label leaked into the draft"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("removed picture 1")),
        "a valid label after a typo did not remove a picture: {:?}",
        app.notice
    );
}

#[rstest]
fn typing_after_the_picture_picker_takes_its_prompt_down() {
    let mut app = aimed_app_with_pictures(&["first", "second"]);

    app.handle_key(ctrl_alt('k'));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("which picture")),
        "C-M-k with three pictures did not open the picker"
    );

    app.handle_key(key(KeyCode::Char('x')));
    assert!(
        !app.notice
            .as_deref()
            .is_some_and(|n| n.contains("which picture")),
        "the choose-one prompt stayed on screen while typing: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('1')));

    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(input.draft.text(), "draftx1");
    assert_eq!(
        input.pictures.len(),
        3,
        "a stale picture picker ate a digit meant for the draft"
    );
}

#[rstest]
fn typing_after_a_bad_picture_label_clears_the_retry_prompt() {
    let mut app = aimed_app_with_pictures(&["first"]);

    app.handle_key(ctrl_alt('k'));
    app.handle_key(key(KeyCode::Char('9')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("choose 1..3")),
        "an out-of-range label did not ask for a valid choice: {:?}",
        app.notice
    );

    app.handle_key(key(KeyCode::Char('x')));
    assert!(
        !app.notice
            .as_deref()
            .is_some_and(|n| n.contains("choose 1..")),
        "the retry prompt stayed on screen while typing: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('1')));

    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(input.draft.text(), "draftx1");
    assert_eq!(
        input.pictures.len(),
        3,
        "a stale picture picker ate a digit meant for the draft"
    );
}

#[rstest]
fn a_new_line_flash_uses_the_line_marker_glyph() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('L')));
    let drawn = screen(&app, 100, 30);
    let flash_line = drawn
        .lines()
        .find(|line| line.contains('\u{256d}'))
        .expect("the queue's top rule is not on screen");
    assert!(
        flash_line
            .trim_start()
            .starts_with("\u{256d} \u{2442} line:rust-2 "),
        "the new-line flash is not the badge at the queue's top-left: {flash_line:?}"
    );
    assert!(
        !drawn.contains('\u{26a1}'),
        "a lightning bolt came back to the line badge:\n{drawn}"
    );
}

#[rstest]
fn a_wide_flash_glyph_clears_the_cell_it_covers() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('L')));
    let drawn = screen(&app, 100, 30);
    let flash_line = drawn
        .lines()
        .find(|line| line.contains('\u{256d}'))
        .expect("the queue's top rule is not on screen");
    // The badge sits over the rule's own title stub. Whatever the rule had
    // painted under it is gone, so the badge reads as one clean piece:
    // `╭ ⑂ line:rust-2 ` and no leftover `─` from the stub it covered.
    let shown = flash_line.trim_start();
    let badge: String = shown
        .chars()
        .take("\u{256d} \u{2442} line:rust-2 ".chars().count())
        .collect();
    assert_eq!(
        badge, "\u{256d} \u{2442} line:rust-2 ",
        "the flash badge left a stale character underneath it: {flash_line:?}"
    );
    assert!(
        !shown.starts_with("\u{256d}\u{2500}"),
        "the rule's stub showed through the flash badge: {flash_line:?}"
    );
}

#[rstest]
fn an_unbound_default_line_does_not_show_an_empty_branch_or_pending_worktree() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "work");
    app.handle_key(key(KeyCode::Enter));

    let banner = app.line_banner().expect("the default line has a banner");
    assert!(banner.contains("⑂ line:main"), "missing line: {banner}");
    assert!(
        banner.contains("▣ launch root"),
        "unbound default line did not say launch root: {banner}"
    );
    assert!(
        !banner.contains("⎇"),
        "unbound default line printed a dangling branch token: {banner}"
    );

    let drawn = screen(&app, 140, 32);
    assert!(drawn.contains("⑂ line:main"), "line missing:\n{drawn}");
    assert!(
        drawn.contains("worktree ▣ launch root"),
        "report did not place the unbound default at the launch root:\n{drawn}"
    );
    assert!(
        !drawn.contains("worktree pending"),
        "unbound default line claimed a pending worktree:\n{drawn}"
    );
    assert!(
        !drawn.contains("⎇"),
        "unbound default line left an empty branch glyph:\n{drawn}"
    );
}

#[rstest]
fn a_branchless_line_does_not_show_a_dangling_branch_token() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let custom = queue.add_line(pearl_core::Line::new(
        "custom",
        "/work/rust",
        "/work/rust",
        "",
        "abc",
        false,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("row on custom").with_line(custom),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let app = App::new(queue);

    let banner = app.line_banner().unwrap();
    assert!(banner.contains("⑂ line:custom"), "missing line: {banner}");
    assert!(
        banner.contains("▣ /work/rust"),
        "missing worktree: {banner}"
    );
    assert!(
        !banner.contains("⎇"),
        "branchless line printed an empty branch token: {banner}"
    );

    let drawn = screen(&app, 140, 32);
    let custom_header = drawn
        .lines()
        .find(|line| line.contains("⑂ line:custom"))
        .expect("custom line header on screen");
    assert!(
        !custom_header.contains("⎇"),
        "branchless line header printed an empty branch glyph: {custom_header:?}"
    );
    assert!(
        !drawn.contains("branch ⎇ "),
        "report printed an empty branch section:\n{drawn}"
    );
}

#[rstest]
fn a_refused_config_line_keeps_its_words_for_a_retry() {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    let mut app = App::new(Queue::new()).with_settings(settings.clone());

    app.handle_key(key(KeyCode::Char(':')));
    type_text(&mut app, "model");
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the refused config line was dropped");
    };
    assert_eq!(input.draft.text(), "model", "the refused words were lost");
    assert!(!input.focused, "a refused draft must be kept behind Enter");
    let notice = app.notice.as_deref().unwrap_or_default();
    assert!(
        notice.contains("model needs a value"),
        "the settings refusal vanished: {notice}"
    );
    assert!(
        notice.contains("words are kept") && notice.contains("⏎ back"),
        "the notice did not say how to retry: {notice}"
    );

    app.handle_key(key(KeyCode::Enter));
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.focused && input.draft.text() == "model"),
        "Enter did not return to the kept config line"
    );
    type_text(&mut app, " deepseek-reasoner");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(settings.model(), "deepseek-reasoner");
}

#[rstest]
fn a_refused_scope_path_keeps_its_words_for_a_retry() {
    let mut app = App::new(Queue::new());

    app.handle_key(key(KeyCode::Char('X')));
    type_text(&mut app, "../outside");
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the refused scope path was dropped");
    };
    assert_eq!(input.draft.text(), "../outside");
    assert!(!input.focused);
    let notice = app.notice.as_deref().unwrap_or_default();
    assert!(
        notice.contains("inside the workspace"),
        "the scope refusal vanished: {notice}"
    );
    assert!(
        notice.contains("words are kept") && notice.contains("⏎ back"),
        "the notice did not say how to retry: {notice}"
    );
}

#[rstest]
fn a_refused_model_id_keeps_its_words_for_a_retry() {
    let mut app = App::new(Queue::new());
    app.mode = Mode::Input(Input::new(
        InputKind::ModelOf {
            row: None,
            endpoint: String::new(),
        },
        "",
    ));

    type_text(&mut app, "two words");
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the refused model id was dropped");
    };
    assert_eq!(input.draft.text(), "two words");
    assert!(!input.focused);
    assert!(
        matches!(&input.kind, InputKind::ModelOf { row: None, endpoint } if endpoint.is_empty()),
        "the model stage lost the endpoint it was typing against"
    );
    let notice = app.notice.as_deref().unwrap_or_default();
    assert!(
        notice.contains("add takes a model id"),
        "the model id refusal vanished: {notice}"
    );
    assert!(
        notice.contains("words are kept") && notice.contains("⏎ back"),
        "the notice did not say how to retry: {notice}"
    );
}

#[rstest]
fn the_wheel_closes_the_picture_picker_before_a_later_digit() {
    let mut app = aimed_app_with_pictures(&["first", "second"]);
    app.set_panes(Panes::Queue);

    app.handle_key(ctrl_alt('k'));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("which picture")),
        "C-M-k did not open the picture picker"
    );

    let wheel = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    app.handle_mouse(wheel);

    assert!(
        !app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("which picture")),
        "the wheel left the choose-one prompt on screen: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('1')));
    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        3,
        "a digit meant for the draft removed a picture"
    );
    assert_eq!(
        input.draft.text(),
        "draft1",
        "the digit after a wheel did not reach the draft"
    );
}

#[rstest]
fn attaching_two_drafts_to_one_row_keeps_each_picture_intact() {
    let (queue, ids) = rows(&["first"]);
    let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(move || {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(ClipboardPicture::png(format!("picture-{n}").into_bytes()))
        });

    for words in ["first steer", "second steer"] {
        app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), words));
        app.paste_picture();
        app.handle_key(key(KeyCode::Enter));
    }

    let images = app.queue.images(ids[0]);
    assert_eq!(
        images.len(),
        2,
        "both drafts did not attach: {:?}",
        app.notice
    );
    assert_ne!(
        images[0].path, images[1].path,
        "a later draft overwrote the earlier picture's scratch file"
    );
    assert_ne!(
        images[0].label, images[1].label,
        "two pictures on one row share a label"
    );
    for image in &images {
        let bytes = std::fs::read(&image.path).expect("scratch picture is still on disk");
        assert!(
            image.matches(&bytes),
            "{} was overwritten after it was attached",
            image.name
        );
        let _ = std::fs::remove_file(&image.path);
    }
}

#[rstest]
fn blurring_a_draft_cancels_its_picture_picker() {
    let mut app = aimed_app_with_pictures(&["first"]);

    app.handle_key(ctrl_alt('k'));
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Char('1')));
    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(
        input.pictures.len(),
        3,
        "a stale picture picker survived Tab and ate a typed digit"
    );
}

/// An app that can stage clipboard pictures, numbered in order.
fn picture_app(queue: Queue) -> App {
    let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(move || {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(ClipboardPicture::png(format!("picture-{n}").into_bytes()))
        })
}

#[rstest]
fn refusing_a_steer_keeps_the_words_and_picture_as_a_new_task() {
    let (queue, ids) = rows(&["first"]);
    let mut app = picture_app(queue);
    app.handle_key(key(KeyCode::Char('s')));
    type_text(&mut app, "change direction");
    app.paste_picture();
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.pictures.len() == 1),
        "setup could not stage a picture: {:?}",
        app.notice
    );
    app.queue.cancel(ids[0]).unwrap();
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the refused steer draft vanished: {:?}", app.notice);
    };
    assert_eq!(
        input.kind,
        InputKind::Append,
        "a settled aim was not retargeted"
    );
    assert_eq!(
        input.draft.text(),
        "change direction",
        "the words were lost"
    );
    assert_eq!(input.pictures.len(), 1, "the staged picture was lost");
    assert!(!input.focused, "the kept draft must be put down");
    let notice = app.notice.clone().unwrap_or_default();
    assert!(notice.contains("steer:"), "refusal missing: {notice}");
    assert!(
        notice.contains("kept as a new task"),
        "kept message missing: {notice}"
    );

    // The kept new task carries its picture once it lands.
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Enter));
    let all = app.queue.view();
    assert_eq!(
        all.len(),
        2,
        "the kept task was not placed: {:?}",
        app.notice
    );
    let landed = all
        .iter()
        .find(|node| node.id != ids[0])
        .expect("the new row is missing")
        .id;
    assert_eq!(
        app.queue.images(landed).len(),
        1,
        "the picture did not reach the new row: {:?}",
        app.notice
    );
    for image in app.queue.images(landed) {
        let _ = std::fs::remove_file(image.path);
    }
}

#[rstest]
fn refusing_an_answer_keeps_the_words_and_picture_as_a_new_task() {
    let queue = Queue::new();
    let (id, _) = queue.append("asker");
    queue.start(id).unwrap();
    queue.ask(id, "which file?").unwrap();
    queue.focus_on(id).unwrap();
    let mut app = picture_app(queue);
    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.kind == InputKind::Answer(id)),
        "s on a waiting row did not open an answer: {:?}",
        app.notice
    );
    type_text(&mut app, "the config one");
    app.paste_picture();
    app.queue.cancel(id).unwrap();
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the refused answer vanished: {:?}", app.notice);
    };
    assert_eq!(
        input.kind,
        InputKind::Append,
        "a settled aim was not retargeted"
    );
    assert_eq!(input.draft.text(), "the config one", "the words were lost");
    assert_eq!(input.pictures.len(), 1, "the answer's picture was lost");
    assert!(!input.focused, "the kept draft must be put down");
    let notice = app.notice.clone().unwrap_or_default();
    assert!(notice.contains("answer:"), "refusal missing: {notice}");
    assert!(
        notice.contains("kept as a new task"),
        "kept message missing: {notice}"
    );
}

#[rstest]
fn a_refused_picture_only_steer_keeps_its_picture() {
    let (queue, _) = rows(&["first"]);
    let mut app = picture_app(queue);
    app.handle_key(key(KeyCode::Char('s')));
    app.paste_picture();
    app.handle_key(key(KeyCode::Enter));

    let Mode::Input(input) = &app.mode else {
        panic!("the picture-only steer draft vanished: {:?}", app.notice);
    };
    assert_eq!(input.pictures.len(), 1, "the staged picture was lost");
    assert!(!input.focused, "the kept draft must be put down");
    let notice = app.notice.clone().unwrap_or_default();
    assert!(notice.contains("kept"), "kept message missing: {notice}");
}

#[rstest]
fn a_repeated_picture_warning_does_not_hide_a_refused_draft() {
    let (queue, ids) = rows(&["earlier", "target"]);
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(|| Some(ClipboardPicture::png(b"same-picture".to_vec())));
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "one"));
    app.paste_picture();
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        app.queue.images(ids[0]).len(),
        1,
        "setup attach failed: {:?}",
        app.notice
    );

    app.queue.focus_on(ids[1]).unwrap();
    app.handle_key(key(KeyCode::Char('s')));
    type_text(&mut app, "two");
    app.paste_picture();
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|note| note.contains("earlier row")),
        "the repeated-picture warning was not shown: {:?}",
        app.notice
    );
    app.queue.cancel(ids[1]).unwrap();
    app.handle_key(key(KeyCode::Enter));

    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("steer:"),
        "the refusal was hidden: {notice}"
    );
    assert!(
        notice.contains("kept as a new task"),
        "the kept message was hidden: {notice}"
    );
    assert!(
        notice.contains("earlier row"),
        "the repeated-picture warning was lost: {notice}"
    );
    for image in app.queue.images(ids[0]) {
        let _ = std::fs::remove_file(image.path);
    }
}

#[rstest]
fn a_clipboard_picture_shrinks_to_the_room_left_on_the_draft() {
    let (queue, ids) = rows(&["first"]);
    let big = solid_png(256, 256);
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut app = App::new(queue)
        .with_rate(vision_card())
        .with_picture_probe(move || {
            let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n == 0 {
                Some(ClipboardPicture::png(b"first".to_vec()))
            } else {
                Some(ClipboardPicture::png(big.clone()))
            }
        });
    app.mode = Mode::Input(Input::new(InputKind::Steer(ids[0]), "draft"));
    app.paste_picture();
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.pictures.len() == 1),
        "setup could not stage the first picture: {:?}",
        app.notice
    );

    let room = 100_000usize;
    let Mode::Input(input) = &mut app.mode else {
        unreachable!()
    };
    input.pictures[0].bytes = vec![0u8; pearl_image::MAX_BYTES_PER_ROW - room];

    app.paste_picture();

    let Mode::Input(input) = &app.mode else {
        unreachable!()
    };
    assert_eq!(
        input.pictures.len(),
        2,
        "the clipboard picture was refused instead of shrunk: {:?}",
        app.notice
    );
    assert!(
        input.pictures[1].bytes.len() <= room,
        "the second picture exceeded the room left on the draft: {}",
        input.pictures[1].bytes.len()
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|note| note.contains("scaled")),
        "the notice did not say the picture was scaled: {:?}",
        app.notice
    );
}

#[rstest]
fn answering_with_a_picture_names_the_label_that_reached_the_row() {
    let queue = Queue::new();
    let (id, _) = queue.append("asker");
    queue.start(id).unwrap();
    queue.ask(id, "which file?").unwrap();
    queue.focus_on(id).unwrap();
    let mut app = picture_app(queue);

    // Seed the row with a picture labeled 1.
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "seed"));
    app.paste_picture();
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        app.queue.images(id).len(),
        1,
        "seed attach failed: {:?}",
        app.notice
    );
    assert_eq!(app.queue.images(id)[0].label, "1");

    // Answer with no words and a second picture: it must reach the row as 2,
    // and the sentence the row reads must name 2 rather than the staged 1.
    app.handle_key(key(KeyCode::Char('s')));
    app.paste_picture();
    app.handle_key(key(KeyCode::Enter));

    let node = app.queue.get(id).unwrap();
    assert_eq!(node.state, pearl_core::NodeState::Running);
    let labels: Vec<&str> = node
        .images
        .iter()
        .map(|image| image.label.as_str())
        .collect();
    assert_eq!(labels, vec!["1", "2"], "the row labels collided");
    let text = node
        .steering
        .last()
        .map(|steering| steering.text.clone())
        .unwrap_or_default();
    assert!(
        text.contains("图2"),
        "the answer named a label that did not reach the row: {text}"
    );
    for image in node.images {
        let _ = std::fs::remove_file(image.path);
    }
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

fn two_line_app() -> (
    App,
    pearl_core::NodeId,
    pearl_core::NodeId,
    pearl_core::NodeId,
) {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (run, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (idle, _) = queue
        .place(
            pearl_core::Request::task("idle work").with_line(other),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(run).unwrap();
    queue.focus_on(run).unwrap();
    let app = App::new(queue);
    (app, run, idle, other)
}

#[rstest]
fn running_view_steps_only_over_shown_rows() {
    let (mut app, run, idle, _other) = two_line_app();
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");

    app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.queue.focus(),
        Some(run),
        "Down moved onto a hidden idle row (idle={idle})"
    );
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.queue.focus(),
        None,
        "Up should leave the shown row for its line header"
    );
    assert_eq!(
        app.queue.focus_line(),
        Some(app.queue.default_line()),
        "Up was not limited to the shown lines"
    );
    app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.queue.focus(),
        Some(run),
        "Down returned to the hidden idle row instead of the shown running row"
    );
}

#[rstest]
fn running_view_focus_repairs_when_its_line_stops_running() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (first, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (second, _) = queue
        .place(
            pearl_core::Request::task("tokenizer work").with_line(other),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(first).unwrap();
    queue.start(second).unwrap();
    queue.focus_on(first).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");
    assert_eq!(app.queue.focus(), Some(first));

    app.queue.complete(first, "done").unwrap();
    app.follow();
    assert_eq!(
        app.queue.focus(),
        Some(first),
        "the cursor row's line is pinned, so its completion does not move the cursor"
    );
    let drawn = screen(&app, 120, 30);
    assert!(
        drawn.contains("default work"),
        "the pinned cursor row vanished when its line stopped running:\n{drawn}"
    );

    app.queue.complete(second, "done").unwrap();
    app.follow();
    app.handle_key(key(KeyCode::Char('s')));
    assert_ne!(
        app.notice.as_deref(),
        Some("steer: nothing is focused"),
        "a pinned row must stay actionable"
    );
}

#[rstest]
fn a_task_added_while_watching_running_lines_stays_visible() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (run, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(run).unwrap();
    queue.focus_on(run).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("tokenizer".into(), "/work/rust/vendored/tks".into()),
    ]);
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "fix vendored/tks/src/lib.rs");
    app.handle_key(key(KeyCode::Enter));

    let placed = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "fix vendored/tks/src/lib.rs")
        .expect("routed row");
    assert_eq!(
        app.queue.focus(),
        Some(placed.id),
        "the new row did not take the cursor"
    );
    assert_eq!(
        app.line_view.as_str(),
        "running lines",
        "adding a row must not silently switch the queue view"
    );
    let drawn = screen(&app, 140, 30);
    assert!(
        drawn.contains("fix vendored/tks/src/lib.rs"),
        "the new row's line is pinned as the cursor line but not drawn:\n{drawn}"
    );
}

#[rstest]
fn selecting_an_empty_line_aims_new_tasks_and_new_forks_at_it() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(other));
    assert_eq!(
        app.queue.focus(),
        None,
        "the cursor rests on the empty line's header, not on a row"
    );

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "runs in the submodule");
    app.handle_key(key(KeyCode::Enter));
    let placed = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "runs in the submodule")
        .expect("new row");
    assert_eq!(
        app.queue.line_of(placed.id),
        Some(other),
        "new task went to the old focused row's line"
    );

    app.handle_key(key(KeyCode::Char('L')));
    let names: Vec<String> = app
        .queue
        .lines()
        .into_iter()
        .map(|line| line.name)
        .collect();
    assert!(
        names.iter().any(|name| name == "tokenizer-2"),
        "L forked the wrong line: {names:?}"
    );
}

#[rstest]
fn selecting_an_empty_line_shows_it_in_the_all_lines_view() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(other));
    assert_eq!(
        app.line_view.as_str(),
        "all lines",
        "choosing an empty line expanded the old focused line instead"
    );

    let drawn = screen(&app, 100, 24);
    assert!(drawn.contains("view:all lines"), "{drawn}");
    assert!(
        drawn.contains("❯ ▾ ⑂ line:tokenizer"),
        "the chosen empty line vanished from the queue panel:\n{drawn}"
    );
    assert!(
        drawn
            .lines()
            .any(|line| line.contains("▾ ⑂ line:tokenizer") && line.contains("empty")),
        "the chosen empty line has no group header in all-lines view:\n{drawn}"
    );

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "next on the empty line");
    app.handle_key(key(KeyCode::Enter));
    let placed = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "next on the empty line")
        .expect("new row");
    assert_eq!(app.queue.line_of(placed.id), Some(other));
}

#[rstest]
fn all_lines_shows_a_group_header_for_every_empty_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let first_empty = queue.add_line(pearl_core::Line::new(
        "empty-one",
        "/work/rust/one",
        "/work/rust/one",
        "pearl/one",
        "abc",
        true,
    ));
    let second_empty = queue.add_line(pearl_core::Line::new(
        "empty-two",
        "/work/rust/two",
        "/work/rust/two",
        "pearl/two",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Home));
    app.handle_key(key(KeyCode::Enter));
    let drawn = screen(&app, 140, 24);
    for (id, name) in [(first_empty, "empty-one"), (second_empty, "empty-two")] {
        assert_eq!(app.queue.line_of(row), Some(app.queue.default_line()));
        assert!(
            drawn
                .lines()
                .any(|line| line.contains(&format!("▾ ⑂ line:{name}"))),
            "empty line {id} has no group header in all-lines view:\n{drawn}"
        );
    }
    // Every header keeps the same gutter, cursor or not: `▾ ⑂ line:` starts
    // on the same column, so the queue does not look ragged.
    let columns: Vec<usize> = drawn
        .lines()
        .filter_map(|line| {
            line.find("▾ ⑂ line:")
                .map(|byte| line[..byte].chars().count())
        })
        .collect();
    assert_eq!(columns.len(), 3, "expected three headers:\n{drawn}");
    assert!(
        columns.windows(2).all(|pair| pair[0] == pair[1]),
        "a line header is indented differently from the rest: {columns:?}\n{drawn}"
    );
}

#[rstest]
fn task_rows_align_under_their_line_header() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    for (title, line) in [
        ("work on main", queue.default_line()),
        ("work on tokenizer", other),
    ] {
        queue
            .place(
                pearl_core::Request::task(title).with_line(line),
                pearl_core::Position::Last,
            )
            .unwrap();
    }
    let first = queue.lines()[0].id;
    let focus = queue.first_row_of_line(first).expect("a shown row");
    queue.focus_on(focus).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Queue);
    assert_eq!(app.line_view.as_str(), "all lines");

    let drawn = screen(&app, 120, 24);
    let header_col = drawn
        .lines()
        .find_map(|line| {
            line.find("▾ ⑂ line:")
                .map(|byte| line[..byte].chars().count())
        })
        .expect("a line header");
    let mut badge_cols: Vec<usize> = drawn
        .lines()
        .filter(|line| line.contains("work on "))
        .map(|line| {
            let byte = line.find('◌').expect("a task row's badge");
            line[..byte].chars().count()
        })
        .collect();
    assert_eq!(badge_cols.len(), 2, "expected two task rows:\n{drawn}");
    // Every task row hangs off its line with `↳` in the cell the header's
    // `⑂` occupies, so the row's badge sits four cells past the header's
    // `▾` -- `❯   ↳ ●` and `❯ ▾ ⑂` differ by the two cells of `▾ `. The
    // cursor's own two cells stay in column 0 for both, which is what keeps
    // the hand findable while it moves between header and rows.
    badge_cols.sort_unstable();
    assert_eq!(
        badge_cols,
        vec![header_col + 4, header_col + 4],
        "task rows do not hang under the line's mark\n{drawn}"
    );
}

#[rstest]
fn s_steers_a_paused_row_instead_of_refusing_it() {
    let queue = Queue::new();
    let (id, _) = queue.append("paused work");
    queue.start(id).unwrap();
    queue.hold(id, "halfway").unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        matches!(app.mode, Mode::Input(ref input) if matches!(input.kind, InputKind::Steer(target) if target == id)),
        "s did not open a steer draft for the paused row: {:?}",
        app.notice
    );
    type_text(&mut app, "also handle errors");
    app.handle_key(key(KeyCode::Enter));

    let node = app.queue.get(id).expect("paused row");
    assert_eq!(node.state, pearl_core::NodeState::Paused);
    assert_eq!(
        node.steering.len(),
        1,
        "the paused row did not accept the steering: {:?}",
        app.notice
    );
    assert_eq!(node.steering[0].text, "also handle errors");
    assert!(
        app.notice.is_none(),
        "steering a paused row reported {:?}",
        app.notice
    );
}

#[rstest]
fn cycling_views_keeps_the_pinned_cursor_row_actionable() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue
        .place(
            pearl_core::Request::task("idle work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "non-empty lines");
    assert_eq!(app.queue.focus(), Some(row));

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");
    assert_eq!(
        app.queue.focus(),
        Some(row),
        "the cursor row's line is pinned so the cursor never hides"
    );
    app.handle_key(key(KeyCode::Char('s')));
    assert_ne!(
        app.notice.as_deref(),
        Some("steer: nothing is focused"),
        "a pinned row stayed actionable"
    );
    // `s` opened the steer prompt; leave it so Tab belongs to the queue again.
    app.handle_key(key(KeyCode::Esc));

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "all lines");
}

#[rstest]
fn switching_to_running_keeps_a_focused_row_when_its_line_is_shown() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (first, _) = queue
        .place(
            pearl_core::Request::task("first work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (settled, _) = queue
        .place(
            pearl_core::Request::task("settled work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (run, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(first).unwrap();
    queue.complete(first, "done").unwrap();
    queue.start(settled).unwrap();
    queue.complete(settled, "done").unwrap();
    queue.start(run).unwrap();
    queue.focus_on(settled).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");
    assert_eq!(
        app.queue.focus(),
        Some(settled),
        "a visible row on a running line was dropped"
    );
}

#[rstest]
fn running_view_counts_only_shown_rows_and_keeps_the_pinned_report() {
    let (mut app, run, _idle, _other) = two_line_app();
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");

    let drawn = pearl_ui::screen(&app, 120, 30);
    assert!(
        drawn.contains("queue 1-1 of 1"),
        "running view counted a hidden non-running row in its range:\n{drawn}"
    );
    assert!(drawn.contains("view:running lines"), "{drawn}");
    assert!(
        !drawn.contains("idle work"),
        "the non-running line's row was drawn in the running view:\n{drawn}"
    );

    app.queue
        .complete(run, "finished text\n\n```next\nleft: polish\n```")
        .unwrap();
    app.follow();
    assert_eq!(
        app.queue.focus(),
        Some(run),
        "the cursor row's line is pinned, so settling keeps the cursor"
    );
    let report = pearl_ui::report_lines(&app, 80);
    let text: String = report
        .iter()
        .flat_map(|line| line.spans.iter().map(|span| span.content.as_ref()))
        .collect();
    assert!(
        text.contains("finished text"),
        "the pinned row's report vanished:\n{text}"
    );

    let drawn = pearl_ui::screen(&app, 120, 30);
    assert!(
        drawn.contains("queue 1-1 of 1"),
        "the pinned completed row left the queue range:\n{drawn}"
    );
}

#[rstest]
fn line_overview_counts_rows_on_the_default_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (implicit, _) = queue.append("implicit work");
    queue.start(implicit).unwrap();
    queue.focus_on(implicit).unwrap();
    let app = App::new(queue);

    let drawn = pearl_ui::screen(&app, 140, 30);
    let overview = drawn
        .lines()
        .find(|line| line.contains("lines ") && line.contains("line:") && !line.contains("view:"))
        .expect("overview strip");
    assert!(
        overview.contains("line:rust"),
        "default line missing from overview: {overview}"
    );
    assert!(
        overview.contains("◉1"),
        "implicit default-line running row was not counted: {overview}"
    );
}

#[rstest]
fn the_line_overview_and_picker_mark_the_line_new_tasks_really_land_on() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let tokenizer = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (default_row, _) = queue
        .place(
            pearl_core::Request::task("default row").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (token_row, _) = queue
        .place(
            pearl_core::Request::task("tokenizer row").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(token_row).unwrap();
    let mut app = App::new(queue);

    let drawn = screen(&app, 160, 30);
    let overview = drawn
        .lines()
        .find(|line| line.contains("lines ") && line.contains("line:") && !line.contains("view:"))
        .expect("overview strip");
    assert!(
        overview.contains("\u{203a}\u{2442} line:tokenizer"),
        "the cursor line is not marked in the overview: {overview}"
    );
    assert!(
        !overview.contains('*'),
        "the overview still reserves a star column: {overview}"
    );
    assert!(
        drawn.lines().any(|row| row.contains("▾ ⑂ line:tokenizer")),
        "the cursor line has no group header:\n{drawn}"
    );
    assert!(
        drawn
            .lines()
            .any(|row| row.contains("❯") && row.contains("tokenizer row")),
        "the cursor row is not drawn under its line header:\n{drawn}"
    );

    app.handle_key(key(KeyCode::Char('l')));
    let picker = app.picker_rows();
    let token_pick = picker
        .iter()
        .find(|row| row.contains("line:tokenizer"))
        .expect("tokenizer row in picker");
    assert!(
        token_pick.starts_with("yours line:tokenizer"),
        "the picker should start with the owner and reserve no mark column: {token_pick:?}"
    );
    let banner = app.line_banner().expect("line banner");
    assert!(
        banner.contains("line:tokenizer") && banner.contains("· 2 lines") && !banner.contains('*'),
        "the queue banner lost the line or kept a star: {banner:?}"
    );
    let _ = default_row;
}

#[rstest]
fn picker_ignores_unrelated_modifiers_and_keeps_notices_until_used() {
    let (mut app, run, _idle, _other) = two_line_app();
    app.handle_key(key(KeyCode::Char('l')));
    assert_eq!(
        app.picker,
        Some(0),
        "picker did not start on the target line"
    );

    app.notice = Some(String::from("kept until the list is used"));
    app.handle_key(key(KeyCode::Char('z')));
    assert_eq!(
        app.notice.as_deref(),
        Some("kept until the list is used"),
        "an unrelated key cleared the list's notice"
    );

    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL));
    assert_eq!(app.picker, Some(0), "Ctrl-Down moved the picker");

    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert_eq!(
        app.line_view.as_str(),
        "all lines",
        "Ctrl-a changed the view"
    );
    assert_eq!(app.picker, Some(0), "Ctrl-a closed the picker");

    app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT));
    assert!(app.picker.is_some(), "Alt-q closed the picker");

    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.picker, Some(1));
    assert_eq!(app.notice, None, "using the list did not end its notice");

    app.handle_key(key(KeyCode::Home));
    app.handle_key(key(KeyCode::Char('m')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("running row cannot move")),
        "m on the focused row's own running line said nothing: {:?}",
        app.notice
    );
    assert!(
        app.picker.is_some(),
        "m on an unchanged line closed the list"
    );

    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    let before = app.queue.line_of(run);
    app.handle_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::CONTROL));
    assert_eq!(
        app.queue.line_of(run),
        before,
        "Ctrl-m moved the focused row"
    );
    assert!(app.picker.is_some(), "Ctrl-m closed the picker");
}

#[rstest]
fn emacs_control_alt_n_does_not_move_the_picker() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let mut app = app_with_keys(Keys::Emacs, queue);
    app.handle_key(key(KeyCode::Char('l')));
    let start = app.picker;

    app.handle_key(KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.picker, start, "C-M-n moved the picker");
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL));
    assert_eq!(
        app.picker,
        start.map(|at| at + 1),
        "C-n stopped moving the picker"
    );
}

#[rstest]
fn model_picker_modifiers_do_not_drop_candidates() {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    settings.apply("add - deepseek-reasoner").unwrap();
    while settings.keys() != Keys::Plain {
        settings.cycle_keys();
    }
    let mut app = App::new(Queue::new()).with_settings(settings);
    app.handle_key(key(KeyCode::Char('M')));
    assert!(app.picker.is_some());

    let before = app.settings.candidates().len();
    assert_eq!(before, 2);
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::ALT));
    assert_eq!(
        app.settings.candidates().len(),
        before,
        "a modified d dropped a candidate"
    );
    assert!(app.picker.is_some(), "a modified d closed the list");

    app.handle_key(key(KeyCode::Char('d')));
    assert_eq!(
        app.settings.candidates().len(),
        before - 1,
        "bare d stopped dropping a candidate"
    );
    assert!(app.picker.is_some(), "dropping a candidate closed the list");
}

#[rstest]
fn line_picker_same_line_move_is_a_noop_and_a_real_move_still_works() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("settled work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(app.queue.line_of(row), Some(app.queue.default_line()));
    assert!(
        app.picker.is_some(),
        "choosing the line the row is already on closed the list"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("already")),
        "same-line m claimed a move: {:?}",
        app.notice
    );

    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(app.queue.line_of(row), Some(other));
    assert!(app.picker.is_none(), "a real move did not close the list");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("moved focused row to line tokenizer")),
        "{:?}",
        app.notice
    );
}

#[rstest]
fn moving_a_row_off_running_lines_keeps_it_visible() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (running, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (settled, _) = queue
        .place(
            pearl_core::Request::task("settled work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(running).unwrap();
    queue.focus_on(settled).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(app.queue.line_of(settled), Some(other));
    assert_eq!(
        app.line_view.as_str(),
        "running lines",
        "a move must not silently switch the queue view"
    );
    assert_eq!(
        app.queue.focus_in(pearl_core::RowsShown::All),
        Some(settled)
    );
    let drawn = screen(&app, 120, 30);
    assert!(
        drawn.contains("settled work"),
        "the moved row's line is pinned as the cursor line but not drawn:\n{drawn}"
    );
}

#[rstest]
fn line_picker_move_without_a_focused_row_explains_itself() {
    let mut app = App::new(Queue::new());

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('m')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("nothing is focused")),
        "m with no focused row said nothing: {:?}",
        app.notice
    );
    assert!(app.picker.is_some());
}

#[rstest]
fn a_stale_picker_index_is_clamped_before_navigation_and_choice() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('l')));
    let rows = app.picker_rows().len();

    app.picker = Some(999);
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.picker,
        Some(rows - 2),
        "Up stepped down from a stale index instead of clamping first"
    );

    app.picker = Some(999);
    app.handle_key(key(KeyCode::Enter));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("focused line:")),
        "a stale Enter closed the list without choosing the clamped line: {:?}",
        app.notice
    );
}

#[rstest]
fn a_line_without_a_branch_does_not_print_an_empty_merge_hint() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    queue.add_line(pearl_core::Line::new(
        "custom",
        "/work/rust",
        "/work/rust",
        "",
        "abc",
        false,
    ));
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    let rows = app.picker_rows();
    let custom = rows
        .iter()
        .find(|row| row.contains("line:custom"))
        .expect("the custom line was not listed");
    assert!(
        !custom.contains("merge:"),
        "a branchless line showed a dangling merge hint: {custom:?}"
    );
}

#[rstest]
fn vim_control_d_still_pages_the_picker() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    for i in 0..15 {
        queue.add_line(pearl_core::Line::new(
            format!("line-{i}"),
            format!("/work/rust/{i}"),
            format!("/work/rust/{i}"),
            format!("pearl/line-{i}"),
            "abc",
            true,
        ));
    }
    let mut app = app_with_keys(Keys::Vim, queue);
    app.handle_key(key(KeyCode::Char('l')));
    let start = app.picker.unwrap();
    let rows = app.picker_rows().len();
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert_eq!(app.picker, Some((start + 10).min(rows - 1)));
}

#[rstest]
fn a_running_row_without_an_explicit_line_still_takes_the_new_task() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (run, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(run).unwrap();
    let mut snapshot: serde_json::Value = serde_json::from_str(&queue.snapshot()).unwrap();
    snapshot["nodes"][run.to_string()]["line"] = serde_json::Value::Null;
    let queue: Queue = serde_json::from_str(&snapshot.to_string()).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "parallel work");
    app.handle_key(key(KeyCode::Enter));

    // The row names no line, so the cursor's line is the default baseline,
    // and a baseline takes no human row: the task gets a workline forked
    // from it instead of landing on the running row's line.
    let lines = app.queue.lines();
    assert_eq!(
        lines.len(),
        2,
        "a task with no explicit line landed on the baseline: {lines:?}"
    );
    let placed = app
        .queue
        .view()
        .into_iter()
        .find(|node| node.title == "parallel work")
        .expect("second row");
    let line = app.queue.line_of(placed.id).expect("row has no line");
    assert_ne!(
        line,
        app.queue.default_line(),
        "the task joined the baseline anyway"
    );
    assert!(
        app.queue.line(line).is_some_and(|held| held.is_workline()),
        "the task did not get a workline"
    );
}

#[rstest]
fn an_unreadable_address_keeps_its_refusal_in_the_reopened_list() {
    let mut app = App::new(Queue::new());
    app.mode = Mode::Input(Input::new(InputKind::Endpoint(None), "not-a-host"));
    app.handle_key(key(KeyCode::Enter));

    assert!(
        app.picker.is_some(),
        "an unreadable address did not send the human back to the list"
    );
    assert!(
        matches!(app.mode, Mode::Normal),
        "the address stage stayed open after its refusal"
    );
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("is not a host"),
        "the refusal vanished from the reopened list: {notice:?}"
    );
}

#[rstest]
fn a_legacy_completions_address_keeps_its_protocol_refusal_in_the_list() {
    let mut app = App::new(Queue::new());
    app.mode = Mode::Input(Input::new(
        InputKind::Endpoint(None),
        "https://api.openai.com/v1/completions",
    ));
    app.handle_key(key(KeyCode::Enter));

    assert!(
        app.picker.is_some(),
        "a protocol complaint did not return to the address list"
    );
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("legacy completions API"),
        "the protocol refusal vanished from the reopened list: {notice:?}"
    );
}

#[rstest]
#[case('a', "append")]
#[case('i', "insert")]
fn a_blank_task_does_not_fork_a_busy_line(#[case] command: char, #[case] verb: &str) {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (run, _) = queue
        .place(
            pearl_core::Request::task("running work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.start(run).unwrap();
    let before = queue.lines().len();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char(command)));
    type_text(&mut app, "   ");
    app.handle_key(key(KeyCode::Enter));

    let lines = app.queue.lines();
    assert_eq!(
        lines.len(),
        before,
        "a blank {verb} forked the busy line: {lines:?}"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("needs a word")),
        "a blank {verb} did not explain itself: {:?}",
        app.notice
    );
}

#[rstest]
fn help_and_telemetry_open_over_a_put_down_draft() {
    let mut app = app_with_keys(Keys::Emacs, Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "draft");
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));

    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help, "? did not open help over a put-down draft");
    assert!(
        matches!(&app.mode, Mode::Input(input) if !input.focused),
        "help disturbed the put-down draft"
    );

    app.handle_key(key(KeyCode::Esc));
    assert!(!app.help, "Esc did not close help");

    app.handle_key(key(KeyCode::Char('d')));
    assert!(
        app.telemetry,
        "d did not open telemetry over a put-down draft"
    );
    assert!(
        matches!(&app.mode, Mode::Input(input) if !input.focused),
        "telemetry disturbed the put-down draft"
    );
}

#[rstest]
fn toggling_thinking_returns_a_scrolled_report_to_its_answer() {
    let queue = Queue::new();
    let (id, _) = queue.append("task");
    queue.start(id).unwrap();
    let thought = (1..=20)
        .map(|n| format!("thought {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    queue.thought(id, thought).unwrap();
    let answer = (1..=30)
        .map(|n| format!("answer line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    queue.complete(id, answer).unwrap();
    queue.focus_on(id).unwrap();

    let mut app = app_with_keys(Keys::Vim, queue);
    app.set_panes(Panes::Report);
    let _ = screen(&app, 80, 12);
    app.scroll_report(-5);
    assert!(
        app.report_moved,
        "scroll_report did not leave the resting place"
    );

    app.handle_key(key(KeyCode::Char('T')));
    assert!(app.show_thinking, "T did not open the thinking");
    let drawn = screen(&app, 80, 12);
    assert!(
        drawn.contains("answer line 1"),
        "toggling thinking left the report at the bottom instead of its answer:\n{drawn}"
    );
}

#[rstest]
fn modified_question_mark_does_not_open_the_key_screen() {
    let mut app = app_with_keys(Keys::Vim, Queue::new());
    app.handle_key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::CONTROL));
    assert!(!app.help, "C-? opened the key screen");
    app.handle_key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::ALT));
    assert!(!app.help, "M-? opened the key screen");
    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help, "bare ? stopped opening the key screen");
}

#[rstest]
fn question_mark_and_d_stay_text_in_a_focused_draft() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "?d");

    assert!(!app.help, "? opened help while the caret was in the draft");
    assert!(
        !app.telemetry,
        "d opened telemetry while the caret was in the draft"
    );
    let Mode::Input(input) = &app.mode else {
        panic!("the draft vanished");
    };
    assert_eq!(input.draft.text(), "?d");
}

#[rstest]
fn l_forks_the_chosen_active_line_while_the_cursor_stays_on_another() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(other));
    assert_eq!(
        app.queue.focus(),
        None,
        "the cursor rests on the empty line's header"
    );

    app.handle_key(key(KeyCode::Char('L')));
    let names: Vec<String> = app
        .queue
        .lines()
        .into_iter()
        .map(|line| line.name)
        .collect();
    assert!(
        names.iter().any(|name| name == "tokenizer-2"),
        "L forked the focused row's line instead of the chosen active line: {names:?}"
    );
}

#[rstest]
fn l_in_the_line_list_forks_the_line_under_the_cursor() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let _other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Down));
    // The cursor walks past `tokenizer`; the press names the line it sits on,
    // not the one the queue happens to be aimed at.
    app.handle_key(key(KeyCode::Char('L')));
    let lines = app.queue.lines();
    let names: Vec<&str> = lines.iter().map(|line| line.name.as_str()).collect();
    assert!(
        names.contains(&"tokenizer-2"),
        "L in the list forked the aimed line instead of the pointed one: {names:?}"
    );
    let forked = lines
        .iter()
        .find(|line| line.name == "tokenizer-2")
        .unwrap();
    assert_eq!(forked.branch, "pearl/tokenizer-2");
    assert_eq!(forked.repo, "/work/rust/vendored/tks");
    assert_eq!(
        app.picker,
        app.queue
            .lines()
            .iter()
            .position(|line| line.id == forked.id),
        "the picker did not stay open on the line it just forked"
    );
    assert_eq!(
        app.queue.focus(),
        Some(row),
        "forking in the picker dropped the focused row that m/c act on"
    );
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        app.queue.focus_line(),
        Some(forked.id),
        "Enter on the forked line did not make it the line new tasks go to"
    );
}

#[rstest]
fn fork_in_the_line_picker_then_m_moves_the_focused_row_onto_the_new_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue
        .place(
            pearl_core::Request::task("old work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    // The human wants a new empty line to hold a row that already exists:
    // open the line list, fork from the pointed line, move the focused row.
    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|line| line.name == "rust-2")
        .expect("the picker did not fork a new line");
    assert_eq!(
        app.picker,
        app.queue
            .lines()
            .iter()
            .position(|line| line.id == forked.id),
        "the picker is not standing on the new empty line"
    );
    assert_eq!(app.queue.focus(), Some(row), "the source row lost focus");
    assert!(
        forked.is_workline() && forked.planned,
        "the destination is not a planned workline"
    );

    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(
        app.queue.line_of(row),
        Some(forked.id),
        "m did not move the focused row onto the new line"
    );
    assert!(app.picker.is_none(), "moving did not close the picker");
    assert!(
        !app.queue
            .empty_lines()
            .iter()
            .any(|line| line.id == forked.id),
        "the new line still reads as empty after receiving the row"
    );
}

#[rstest]
fn fork_in_the_line_picker_then_c_carries_the_focused_row_onto_the_new_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue
        .place(
            pearl_core::Request::task("old work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let main = queue.default_line();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|line| line.name == "rust-2")
        .expect("the picker did not fork a new line");
    app.handle_key(key(KeyCode::Char('c')));

    let carried = app
        .queue
        .view()
        .into_iter()
        .find(|node| node.carried_from == Some(row))
        .expect("c opened no carried row");
    assert_eq!(
        carried.line,
        Some(forked.id),
        "the copy landed on the wrong line"
    );
    assert!(
        carried.held,
        "the carried copy must wait for space before it runs"
    );
    assert_eq!(app.queue.line_of(row), Some(main), "the source moved");
    assert!(app.picker.is_none(), "carrying did not close the picker");
}

#[rstest]
fn fork_in_the_line_picker_with_no_focused_row_leaves_the_new_line_selected() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('L')));
    let forked = app
        .queue
        .lines()
        .into_iter()
        .find(|line| line.name == "rust-2")
        .expect("the picker did not fork a new line");
    assert_eq!(
        app.picker,
        app.queue
            .lines()
            .iter()
            .position(|line| line.id == forked.id),
        "the picker did not land on the new line"
    );
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.focus_line(), Some(forked.id));
    app.handle_key(key(KeyCode::Char('a')));
    let pearl_ui::Mode::Input(draft) = &app.mode else {
        panic!("a did not open an add draft on the new line");
    };
    assert_eq!(
        draft.line,
        Some(forked.id),
        "the add draft after Enter is aimed at the wrong line"
    );
}

#[rstest]
fn pressing_l_twice_makes_numbered_siblings_not_nested_lines() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('L')));
    // `L` leaves the caret in the new line's draft; `Esc` drops the empty
    // draft so the next `L` forks the next sibling.
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('L')));
    let names: Vec<String> = app
        .queue
        .lines()
        .into_iter()
        .map(|line| line.name)
        .collect();
    assert!(
        names.iter().any(|name| name == "rust-3"),
        "repeated L nested the fork instead of making numbered siblings: {names:?}"
    );
}

#[rstest]
fn a_submodule_repo_spelled_differently_does_not_create_or_route_to_a_duplicate_line() {
    let tmp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(tmp.path()).unwrap();
    let superproject = base.join("rust");
    let submodule = superproject.join("tokenizer");
    std::fs::create_dir_all(&submodule).unwrap();
    let queue = Queue::new();
    queue.set_default_line(
        &superproject.to_string_lossy(),
        &superproject.to_string_lossy(),
        "main",
        "abc",
    );
    let existing_repo = format!("{}/", submodule.display());
    let existing = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        &existing_repo,
        "",
        "pearl/tokenizer",
        "abc",
        false,
    ));
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), superproject.clone()),
        ("tokenizer".into(), submodule.clone()),
    ]);

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "fix tokenizer tests");
    app.handle_key(key(KeyCode::Enter));
    let names: Vec<String> = app.queue.lines().into_iter().map(|l| l.name).collect();
    assert_eq!(
        names.iter().filter(|name| *name == "tokenizer").count(),
        1,
        "the same submodule repo got a duplicate line: {names:?}"
    );
    let first = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "fix tokenizer tests")
        .expect("first row");
    // The cursor stood on the superproject's baseline, which takes no human
    // row: the row got a workline of its own there, and was not routed to the
    // submodule line the repo spelling happens to match.
    let first_line = app.queue.line_of(first.id).expect("first row has no line");
    assert_ne!(
        first_line,
        app.queue.default_line(),
        "the surface left a typed row on the superproject baseline"
    );
    assert_ne!(
        first_line, existing,
        "the surface retargeted a task the cursor put on the superproject baseline"
    );

    app.queue.focus_line_on(existing).unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "more tokenizer work");
    app.handle_key(key(KeyCode::Enter));
    let second = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "more tokenizer work")
        .expect("second row");
    // The submodule's line is a baseline of its own repository, and a
    // baseline takes no human row either: the second task forks a workline
    // under the same repository instead of joining the baseline.
    let second_line = app
        .queue
        .line_of(second.id)
        .expect("second row has no line");
    assert_ne!(
        second_line, existing,
        "the second row joined the submodule baseline"
    );
    let held = app.queue.line(second_line).expect("second row's line");
    assert!(
        held.is_workline(),
        "the second row did not get a workline of its own: {held:?}"
    );
    assert_eq!(
        held.repo, existing_repo,
        "the second row's workline left the submodule's repository"
    );
    let after: Vec<String> = app.queue.lines().into_iter().map(|l| l.name).collect();
    assert_eq!(
        after.iter().filter(|name| *name == "tokenizer").count(),
        1,
        "a duplicate tokenizer line appeared: {after:?}"
    );
}

#[rstest]
fn moving_an_automatically_placed_row_aims_new_tasks_at_its_new_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("tokenizer".into(), "/work/rust/vendored/tks".into()),
        ("parser".into(), "/work/rust/vendored/parser".into()),
    ]);

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "fix vendored/parser/src/lib.rs");
    app.handle_key(key(KeyCode::Enter));
    let routed = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "fix vendored/parser/src/lib.rs")
        .expect("routed row");
    assert_ne!(
        app.queue.line_of(routed.id),
        Some(other),
        "the routed row did not start on its own submodule line"
    );

    app.handle_key(key(KeyCode::Char('l')));
    // Walk to the tokenizer line by its place in the list rather than by a
    // fixed step: the routed row forked a workline of its own, so how many
    // lines stand above tokenizer depends on the fixture.
    let wanted = app
        .queue
        .lines()
        .iter()
        .position(|line| line.id == other)
        .expect("the tokenizer line is listed");
    app.handle_key(key(KeyCode::Home));
    while app.picker.unwrap_or(0) < wanted {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(
        app.queue.line_of(routed.id),
        Some(other),
        "the picked line did not become the row's line"
    );

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "next plain task");
    app.handle_key(key(KeyCode::Enter));
    let next = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "next plain task")
        .expect("next row");
    assert_eq!(
        app.queue.line_of(next.id),
        Some(other),
        "a new task ignored the line the human moved the focused row onto"
    );
}

#[rstest]
fn confirming_the_same_line_by_hand_clears_an_automatic_target() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue
        .place(
            pearl_core::Request::task("default work").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue).with_line_repos(vec![
        ("rust".into(), "/work/rust".into()),
        ("parser".into(), "/work/rust/vendored/parser".into()),
    ]);

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "fix vendored/parser/src/lib.rs");
    app.handle_key(key(KeyCode::Enter));
    let routed = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "fix vendored/parser/src/lib.rs")
        .expect("routed row");
    let parser_line = app.queue.line_of(routed.id).expect("routed line");

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::End));
    app.handle_key(key(KeyCode::Char('m')));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("already on line")),
        "the same-line move did not explain itself: {:?}",
        app.notice
    );
    assert_eq!(app.queue.line_of(routed.id), Some(parser_line));
    app.handle_key(key(KeyCode::Esc));

    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "next plain task");
    app.handle_key(key(KeyCode::Enter));
    let next = app
        .queue
        .view()
        .into_iter()
        .find(|n| n.title == "next plain task")
        .expect("next row");
    assert_eq!(
        app.queue.line_of(next.id),
        Some(parser_line),
        "confirming the row's own line by hand did not make it the target"
    );
}

#[rstest]
fn v_without_a_visible_focused_row_does_not_open_an_empty_reader() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('v')));
    assert!(
        !app.read,
        "v opened a blank request screen with nothing focused"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("nothing is focused")),
        "v did not explain that nothing was focused: {:?}",
        app.notice
    );

    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('v')));
    assert!(app.read, "v did not open the focused task's request");

    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('r')));
    app.handle_key(key(KeyCode::Char('v')));
    assert!(!app.read, "v read a row hidden by the running-lines view");
}

/// Type a draft made of eight rows and leave the caret in the middle, so
/// Emacs `C-l` ("middle") and the ordinary following view land on different
/// rows and the difference is visible through `draft_placed`.
fn draft_ready_to_recenter(app: &mut App) {
    app.handle_key(key(KeyCode::Char('a')));
    for n in 0..8 {
        if n > 0 {
            app.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        }
        type_text(app, &format!("zzq{n}"));
    }
    for _ in 0..4 {
        app.handle_key(key(KeyCode::Up));
    }
}

#[rstest]
fn c_l_placement_does_not_leak_past_the_key_or_the_draft() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);

    draft_ready_to_recenter(&mut app);
    app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    let placed = app.draft_placed(40, 4).expect("draft is open");
    assert_eq!(
        placed.caret.0, 2,
        "C-l did not put the caret's row in the middle"
    );

    // Any other key returns the view to following the caret.
    app.handle_key(key(KeyCode::Left));
    let placed = app.draft_placed(40, 4).expect("draft is open");
    assert_eq!(
        placed.caret.0, 3,
        "the view kept the old placement after another key"
    );

    // End the draft with Enter. A draft opened next must start following the
    // caret, not inherit this one's placement. Seed the next draft directly
    // so no typed key can hide a stale placement by resetting it as a side
    // effect: a prefilled draft is where a leak would be seen.
    app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    assert_eq!(app.draft_placed(40, 4).unwrap().caret.0, 2);
    app.handle_key(key(KeyCode::Enter));
    app.mode = Mode::Input(Input::new(InputKind::Append, "a\nb\nc\nd\ne\nf\ng\nh"));
    if let Mode::Input(input) = &mut app.mode {
        input.draft.set_caret(6);
    }
    let placed = app.draft_placed(40, 4).expect("fresh draft is open");
    assert_eq!(placed.caret.0, 3, "the placement leaked across a submit");

    // The same must hold when the draft is only put down and taken back.
    app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    assert_eq!(app.draft_placed(40, 4).unwrap().caret.0, 2);
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Enter));
    let placed = app.draft_placed(40, 4).expect("draft is back");
    assert_eq!(
        placed.caret.0, 3,
        "the placement leaked across put-down and Enter"
    );
}

#[rstest]
fn ending_the_request_reader_leaves_scroll_where_the_glass_can_return() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.read = true;
    app.read_text = Some(
        (1..=60)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );

    // The screen's height decides what End means: eight body rows on a ten
    // row glass, with the header and the position line taking the other two.
    let _ = screen(&app, 80, 10);
    app.handle_key(key(KeyCode::End));
    assert_eq!(
        app.read_at, 52,
        "End parked the scroll at a sentinel instead of the last page"
    );
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.read_at, 52, "Down moved past the end of the text");

    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.read_at, 51, "Up could not leave the end of the text");
    app.handle_key(key(KeyCode::PageUp));
    assert_eq!(app.read_at, 41, "PageUp did not move a page up");

    app.handle_key(key(KeyCode::Home));
    assert_eq!(app.read_at, 0, "Home did not return to the top");
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.read_at, 0, "Up moved above the text");

    app.handle_key(key(KeyCode::End));
    assert_eq!(app.read_at, 52, "End did not return to the last page");

    // A taller glass shrinks the last page. The next Up must move from the
    // glass's end, not from the old, larger offset.
    let _ = screen(&app, 80, 20);
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.read_at, 41,
        "a taller glass swallowed the first Up after End"
    );
}

#[rstest]
fn ending_the_key_screen_leaves_scroll_where_the_glass_can_return() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.help = true;
    let total = app.help_len();
    // Header and hint take two rows; the rest is the scrolling body.
    let room = 8usize;
    let last = total.saturating_sub(room);
    assert!(last > 12, "fixture help must be taller than one page");

    let _ = screen(&app, 100, 10);
    app.handle_key(key(KeyCode::End));
    assert_eq!(
        app.help_at, last,
        "End parked help past the last page the glass can show"
    );
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.help_at, last, "Down moved past the end of help");
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.help_at,
        last - 1,
        "Up could not leave the end of the key screen"
    );
    app.handle_key(key(KeyCode::PageUp));
    assert_eq!(
        app.help_at,
        last - 11,
        "PageUp did not move a page up the key screen"
    );
    app.handle_key(key(KeyCode::Home));
    assert_eq!(app.help_at, 0, "Home did not return to the top of help");
}

#[rstest]
fn a_taller_glass_does_not_swallow_the_first_step_back_up_telemetry() {
    let mut app = App::new(Queue::new());
    app.telemetry = true;

    let _ = screen(&app, 120, 10);
    let total = app.telemetry_total.get();
    let page = app.telemetry_page.get();
    let last = total.saturating_sub(page);
    assert!(last > 2, "fixture dashboard must scroll");
    app.handle_key(key(KeyCode::End));
    assert_eq!(app.telemetry_at, last, "End did not reach the last page");

    // Grow the glass while the dashboard is open. The stored offset is now
    // past the new end; the first Up must move from what the glass shows.
    let _ = screen(&app, 120, 20);
    let total = app.telemetry_total.get();
    let page = app.telemetry_page.get();
    let taller = total.saturating_sub(page);
    assert!(
        taller > 2 && taller < last,
        "fixture must still scroll and have a shorter last page"
    );
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.telemetry_at,
        taller - 1,
        "a taller glass swallowed the first Up after End"
    );
}

#[rstest]
fn chords_do_not_scroll_the_request_reader() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);
    app.read = true;
    app.read_text = Some(
        (1..=60)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let _ = screen(&app, 80, 10);

    app.handle_key(ctrl_alt('v'));
    assert!(
        !app.read,
        "C-M-v must close the request reader instead of paging it"
    );

    app.read = true;
    app.read_at = 0;
    app.handle_key(ctrl_alt('n'));
    assert!(
        !app.read,
        "C-M-n must close the request reader instead of scrolling it"
    );

    app.read = true;
    app.read_at = 0;
    app.read_text = Some(
        (1..=60)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    app.handle_key(ctrl('n'));
    assert!(
        app.read && app.read_at == 1,
        "bare C-n must still scroll the request reader"
    );
    app.read_at = 20;
    app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::ALT));
    assert!(
        app.read && app.read_at == 10,
        "M-v must still page the request reader back up"
    );

    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.read = true;
    let _ = screen(&app, 80, 10);
    app.handle_key(ctrl('j'));
    assert!(
        !app.read,
        "C-j must close the request reader instead of scrolling it"
    );

    app.read = true;
    app.read_at = 0;
    app.read_text = Some(
        (1..=60)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let _ = screen(&app, 80, 10);
    app.handle_key(key(KeyCode::Char('f')));
    assert!(
        app.read && app.read_at == 10,
        "bare f must still page the request reader down"
    );
    app.handle_key(key(KeyCode::Char('b')));
    assert!(
        app.read && app.read_at == 0,
        "bare b must still page the request reader up"
    );
}

#[rstest]
fn chords_do_not_scroll_the_key_screen() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);
    app.help = true;
    let _ = screen(&app, 100, 10);

    app.handle_key(ctrl_alt('v'));
    assert!(
        !app.help,
        "C-M-v must close the key screen instead of paging it"
    );

    app.help = true;
    app.help_at = 0;
    app.handle_key(ctrl_alt('n'));
    assert!(
        !app.help,
        "C-M-n must close the key screen instead of scrolling it"
    );

    app.help = true;
    app.help_at = 0;
    app.handle_key(ctrl('n'));
    assert!(
        app.help && app.help_at == 1,
        "bare C-n must still scroll the key screen"
    );
    app.help_at = 20;
    app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::ALT));
    assert!(
        app.help && app.help_at == 10,
        "M-v must still page the key screen back up"
    );

    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.help = true;
    let _ = screen(&app, 100, 10);
    app.handle_key(ctrl('j'));
    assert!(
        !app.help,
        "C-j must close the key screen instead of scrolling it"
    );
}

#[rstest]
fn chords_do_not_scroll_telemetry() {
    let mut app = app_with_keys(Keys::Vim, Queue::new());
    app.telemetry = true;
    let _ = screen(&app, 120, 10);
    app.handle_key(ctrl('j'));
    assert!(
        !app.telemetry,
        "C-j must close telemetry instead of scrolling it"
    );

    app.telemetry = true;
    app.telemetry_at = 0;
    let _ = screen(&app, 120, 10);
    app.handle_key(key(KeyCode::Char('j')));
    assert!(
        app.telemetry && app.telemetry_at == 1,
        "bare j must still scroll telemetry"
    );
}

#[rstest]
fn the_key_screen_caches_its_drawn_line_count_and_clears_it_on_close() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help, "? did not open the key screen");
    let _ = screen(&app, 100, 10);
    let total = app.help_total.get();
    assert_eq!(
        total,
        app.help_len(),
        "the cached key-screen total drifted from the body it drew"
    );
    assert!(
        total > app.help_page.get(),
        "test needs a scrollable screen"
    );

    app.handle_key(key(KeyCode::End));
    assert_eq!(
        app.help_at,
        total - app.help_page.get(),
        "End did not use the cached total to land on the last page"
    );

    app.handle_key(key(KeyCode::Esc));
    assert!(!app.help, "Esc did not close the key screen");
    assert_eq!(
        app.help_total.get(),
        0,
        "a closed key screen kept its old total for the next open"
    );
}

#[rstest]
fn vim_page_keys_scroll_the_key_screen_instead_of_closing_it() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);
    app.help = true;
    let _ = screen(&app, 100, 10);

    app.handle_key(key(KeyCode::Char('f')));
    assert!(
        app.help && app.help_at == 10,
        "f must page the key screen down, as its footer promises"
    );
    app.handle_key(key(KeyCode::Char('b')));
    assert!(
        app.help && app.help_at == 0,
        "b must page the key screen back up"
    );
}

#[rstest]
fn modified_tab_does_not_toggle_overlay_state() {
    let (queue, ids) = rows(&["first"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);

    app.help = true;
    let before = app.help_lang;
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::CONTROL));
    assert!(
        !app.help,
        "C-Tab must close the key screen instead of toggling its language"
    );
    assert_eq!(app.help_lang, before, "C-Tab changed the help language");

    app.help = true;
    let before = app.help_lang;
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::ALT));
    assert!(
        !app.help,
        "M-Tab must close the key screen instead of toggling its language"
    );
    assert_eq!(app.help_lang, before, "M-Tab changed the help language");

    app.help = true;
    let before = app.help_lang;
    app.handle_key(key(KeyCode::Tab));
    assert!(app.help, "bare Tab must keep the key screen open");
    assert_ne!(
        app.help_lang, before,
        "bare Tab must still toggle the help language"
    );

    let mut app = App::new(Queue::new());
    app.telemetry = true;
    let before = app.telemetry_horizon;
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::CONTROL));
    assert!(
        !app.telemetry,
        "C-Tab must close telemetry instead of switching its span"
    );
    assert_eq!(
        app.telemetry_horizon, before,
        "C-Tab changed the telemetry span"
    );

    app.telemetry = true;
    let before = app.telemetry_horizon;
    app.handle_key(key(KeyCode::Tab));
    assert!(app.telemetry, "bare Tab must keep telemetry open");
    assert_ne!(
        app.telemetry_horizon, before,
        "bare Tab must still switch the telemetry span"
    );
}

#[rstest]
fn drawing_an_empty_queue_does_not_create_a_line() {
    let queue = Queue::new();
    let before = queue.revision();
    let drawn = pearl_ui::render_to_string(&queue, 80, 24);
    assert!(
        !drawn.contains("\u{25be} \u{2442} line:"),
        "an empty queue drew a line header:\n{drawn}"
    );
    assert!(
        !drawn.lines().any(|line| line
            .trim_start_matches('\u{2502}')
            .trim_start()
            .starts_with("lines ")),
        "an empty queue drew a line overview:\n{drawn}"
    );
    assert_eq!(
        queue.line_count(),
        0,
        "drawing an empty queue invented a work line"
    );
    assert_eq!(
        queue.revision(),
        before,
        "drawing an empty queue invalidated the queue's cached views"
    );
}

#[rstest]
fn opening_the_line_picker_or_forking_an_empty_queue_does_not_create_a_line() {
    let mut app = App::new(Queue::new());
    let before = app.queue.revision();

    app.handle_key(key(KeyCode::Char('l')));
    assert_eq!(
        app.picker,
        Some(0),
        "an empty line list should start on its first row"
    );
    let _ = screen(&app, 80, 24);
    assert_eq!(
        app.queue.line_count(),
        0,
        "opening or drawing the line picker invented a work line"
    );
    assert_eq!(
        app.queue.revision(),
        before,
        "opening the line picker invalidated cached views"
    );

    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('L')));
    assert_eq!(
        app.queue.line_count(),
        0,
        "L forked a line before any line existed"
    );
    assert_eq!(
        app.notice.as_deref(),
        Some("line: nothing to fork yet"),
        "L did not explain that there is nothing to fork"
    );
    assert_eq!(app.queue.revision(), before);
}

#[rstest]
fn an_empty_queue_shows_its_default_line_without_creating_a_row() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let before = queue.revision();
    let app = App::new(queue);

    let banner = app
        .line_banner()
        .expect("the default line should be visible before the first task");
    assert!(
        banner.contains("\u{2442} line:rust"),
        "missing line: {banner}"
    );
    assert!(banner.contains("\u{2387} main"), "missing branch: {banner}");
    assert!(
        banner.contains("\u{25a3} /work/rust"),
        "missing worktree: {banner}"
    );

    let drawn = screen(&app, 140, 32);
    assert!(
        drawn.contains("\u{2442} line:rust"),
        "banner missing:\n{drawn}"
    );
    assert!(
        drawn.contains("\u{2387} main"),
        "default branch missing on an empty queue:\n{drawn}"
    );
    assert!(
        drawn
            .lines()
            .any(|line| line.contains("\u{25be} \u{2442} line:rust")),
        "the default line has no group header:\n{drawn}"
    );
    // An empty queue has no row and no header for the cursor to rest on, so
    // the overview names the only line without painting the focus mark.
    assert!(
        drawn.contains("lines \u{2442} line:rust"),
        "the default line has no overview strip:\n{drawn}"
    );
    assert!(
        drawn.contains("empty \u{00b7} a adds a task here"),
        "the empty default line lost its empty header hint:\n{drawn}"
    );
    assert_eq!(
        app.queue.revision(),
        before,
        "drawing the default line must not invalidate cached views"
    );
    assert_eq!(app.queue.focus(), None, "drawing invented a focused row");
}

fn popup_is_open(app: &App) -> bool {
    app.picker.is_some() || app.help || app.telemetry || app.read
}

#[rstest]
#[case('M')]
#[case('l')]
#[case('d')]
#[case('?')]
fn emacs_control_g_closes_every_popup(#[case] opened: char) {
    let mut app = app_with_keys(Keys::Emacs, Queue::new());
    app.handle_key(key(KeyCode::Char(opened)));
    assert!(popup_is_open(&app), "{opened} did not open a popup");
    app.handle_key(ctrl('g'));
    assert!(
        !popup_is_open(&app),
        "C-g did not close the popup opened by {opened}"
    );
}

#[rstest]
#[case(Keys::Plain, "⎋", "⇧⇩", "⇧⇩|PgUp|PgDn")]
#[case(Keys::Vim, "⎋", "j|k", "j|k|f|b")]
#[case(Keys::Emacs, "C-g", "C-n|C-p", "C-n|C-p|C-v|M-v")]
fn every_popup_hint_uses_the_keyboard_style(
    #[case] style: Keys,
    #[case] close: &str,
    #[case] picker_motion: &str,
    #[case] read_motion: &str,
) {
    let mut picker = app_with_keys(style, Queue::new());
    picker.handle_key(key(KeyCode::Char('M')));
    let drawn = screen(&picker, 140, 24);
    assert!(
        drawn.contains(&format!("{close} close")),
        "picker close hint missing {close:?}:\n{drawn}"
    );
    assert!(
        drawn.contains(&format!("{picker_motion} move")),
        "picker motion hint missing {picker_motion:?}:\n{drawn}"
    );
    assert!(drawn.contains("1-9"), "picker digit hint missing:\n{drawn}");

    let mut help = app_with_keys(style, Queue::new());
    help.help = true;
    let drawn = screen(&help, 140, 24);
    assert!(
        drawn.contains(&format!("{close} close")),
        "key screen close hint missing {close:?}:\n{drawn}"
    );
    assert!(
        drawn.contains(&format!("{read_motion} scroll")),
        "key screen scroll hint missing {read_motion:?}:\n{drawn}"
    );

    let mut telemetry = app_with_keys(style, Queue::new());
    telemetry.telemetry = true;
    let drawn = screen(&telemetry, 140, 24);
    assert!(
        drawn.contains(&format!("{close} close")),
        "telemetry close hint missing {close:?}:\n{drawn}"
    );
    assert!(
        drawn.contains(&format!("{read_motion} scroll")),
        "telemetry scroll hint missing {read_motion:?}:\n{drawn}"
    );

    let mut read = app_with_keys(style, Queue::new());
    read.read = true;
    read.read_text = Some(String::from("one\ntwo\nthree"));
    let drawn = screen(&read, 140, 24);
    assert!(
        drawn.contains(&format!("{close} close")),
        "reader close hint missing {close:?}:\n{drawn}"
    );
    assert!(
        drawn.contains(&format!("{read_motion} scroll")),
        "reader scroll hint missing {read_motion:?}:\n{drawn}"
    );
}

#[rstest]
fn bare_digits_choose_numbered_rows_in_setting_pickers() {
    // Model: row 2 is the second candidate.
    let settings = pearl_settings::Settings::new("deepseek-chat");
    settings.apply("add - deepseek-reasoner").unwrap();
    let mut app = App::new(Queue::new()).with_settings(settings);
    app.handle_key(key(KeyCode::Char('M')));
    assert!(app.picker.is_some(), "M did not open the model picker");
    app.handle_key(key(KeyCode::Char('2')));
    assert!(app.picker.is_none(), "2 did not commit the model picker");
    assert_eq!(
        app.settings.chosen().model,
        "deepseek-reasoner",
        "2 chose the wrong model"
    );
}

#[rstest]
fn bare_digits_choose_lines_directly_and_tab_switches_views() {
    let (mut app, _run, _idle, other) = two_line_app();
    app.handle_key(key(KeyCode::Char('l')));
    assert_eq!(app.picker, Some(0), "l did not start on the target line");

    app.handle_key(key(KeyCode::Char('2')));
    assert!(app.picker.is_none(), "2 did not commit the line picker");
    assert_eq!(
        app.queue.focus_line(),
        Some(other),
        "2 did not focus the second line"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("focused line:tokenizer")),
        "2 did not report the chosen line: {:?}",
        app.notice
    );

    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('1')));
    assert!(app.picker.is_none(), "1 did not commit the line picker");
    assert_eq!(
        app.queue.focus_line(),
        Some(app.queue.default_line()),
        "1 did not focus the default line"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.contains("focused line:rust")),
        "1 did not report the chosen line: {:?}",
        app.notice
    );
    assert_eq!(app.line_view.as_str(), "all lines");

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "non-empty lines");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "all lines");
}

#[rstest]
fn a_parked_draft_leaves_tab_to_the_queue_view_and_enter_to_the_words() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    type_text(&mut app, "draft");
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Input(input) if !input.focused));

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "non-empty lines");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.line_view.as_str(), "running lines");

    app.handle_key(key(KeyCode::Enter));
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.focused && input.draft.text() == "draft"),
        "Enter did not bring the parked draft back"
    );
    assert_eq!(
        app.line_view.as_str(),
        "running lines",
        "returning to the draft changed the queue view"
    );
}

#[rstest]
fn picker_digits_outside_the_list_or_with_modifiers_are_ignored() {
    let (mut app, _run, _idle, other) = two_line_app();
    app.handle_key(key(KeyCode::Char('l')));
    app.handle_key(key(KeyCode::Char('0')));
    assert!(app.picker.is_some(), "0 closed the line picker");
    app.handle_key(key(KeyCode::Char('9')));
    assert!(
        app.picker.is_some(),
        "an out-of-range digit closed the picker"
    );
    app.handle_key(KeyEvent::new(KeyCode::Char('4'), KeyModifiers::CONTROL));
    assert!(app.picker.is_some(), "Ctrl-4 committed the picker");
    assert_ne!(
        app.queue.focus_line(),
        Some(other),
        "a modified digit chose a line"
    );
}

#[rstest]
fn endpoint_picker_takes_a_digit_for_the_address() {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    settings.apply("add - deepseek-reasoner").unwrap();
    let mut app = App::new(Queue::new()).with_settings(settings);
    app.handle_key(key(KeyCode::Char('M')));
    app.handle_key(key(KeyCode::Char('e')));
    assert!(
        matches!(app.pick_kind, pearl_ui::Pick::Endpoint(_)),
        "e did not open the endpoint picker"
    );
    app.handle_key(key(KeyCode::Char('1')));
    assert!(app.picker.is_none(), "1 did not commit the endpoint picker");
    assert!(
        matches!(app.mode, Mode::Input(_)),
        "choosing an endpoint did not open the model stage"
    );
}

#[rstest]
fn the_line_picker_reserves_no_star_column() {
    let (mut app, _run, idle, _other) = two_line_app();
    app.queue.focus_on(idle).unwrap();
    app.handle_key(key(KeyCode::Char('l')));
    let drawn = screen(&app, 140, 24);
    let rows: Vec<&str> = drawn
        .lines()
        .filter(|line| line.contains("line:") && !line.contains("view:"))
        .collect();
    assert!(
        rows.len() >= 2,
        "the rendered line picker lost its rows:\n{drawn}"
    );
    for line in &rows {
        assert!(
            !line.contains('*'),
            "the line picker still draws a star column: {line:?}\n{drawn}"
        );
    }
    let tokenizer = rows
        .iter()
        .find(|line| line.contains("line:tokenizer"))
        .expect("tokenizer row in the rendered picker");
    assert!(
        tokenizer.contains("yours line:tokenizer"),
        "the line picker row does not start with its owner: {tokenizer:?}"
    );
}

#[rstest]
fn the_cursor_rests_on_line_headers_and_steps_between_them() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    for name in ["one", "two", "three", "four"] {
        queue.add_line(pearl_core::Line::new(
            name,
            &format!("/work/rust/{name}"),
            &format!("/work/rust/{name}"),
            &format!("pearl/{name}"),
            "abc",
            true,
        ));
    }
    for line in queue.lines() {
        for at in 0..2 {
            queue
                .place(
                    pearl_core::Request::task(format!("work on {} {at}", line.name))
                        .with_line(line.id),
                    pearl_core::Position::Last,
                )
                .unwrap();
        }
    }
    let first = queue.lines()[0].id;
    let first_name = queue.line(first).expect("first line").name.clone();
    let first_row = queue
        .first_row_of_line(first)
        .expect("a shown row on the first line");
    queue.focus_on(first_row).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Queue);
    assert_eq!(app.line_view.as_str(), "all lines");

    // Up from the first row lands on its line header, which is now a cursor
    // position of its own rather than an unselectable decoration.
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.queue.focus(), None);
    assert_eq!(app.queue.focus_line(), Some(first));
    let drawn = screen(&app, 120, 24);
    assert!(
        drawn
            .lines()
            .any(|row| row.contains(&format!("❯ ▾ ⑂ line:{first_name}"))),
        "the cursor line header lacks the cursor gutter:\n{drawn}"
    );

    // Down leaves the header for the first row; walking further reaches every
    // line's header as a normal queue item.
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.queue.focus(), Some(first_row));
    let mut header_focus = Vec::new();
    for _ in 0..20 {
        app.handle_key(key(KeyCode::Down));
        if let Some(line) = app.queue.focus_line() {
            let name = app.queue.line(line).expect("line").name;
            let drawn = screen(&app, 120, 24);
            assert!(
                drawn
                    .lines()
                    .any(|row| row.contains(&format!("❯ ▾ ⑂ line:{name}"))),
                "cursor rested on line:{name} but its header is not drawn:\n{drawn}"
            );
            header_focus.push(name);
        }
    }
    assert_eq!(
        header_focus,
        vec!["one", "two", "three", "four"],
        "stepping down did not visit every line header"
    );
}

#[rstest]
fn the_cursor_rests_on_the_only_lines_header() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let (row, _) = queue.append("only task");
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Queue);
    let line = app.queue.default_line();

    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        app.queue.focus(),
        None,
        "Up from the only row did not rest on its line header"
    );
    assert_eq!(app.queue.focus_line(), Some(line));
    let drawn = screen(&app, 100, 24);
    assert!(
        drawn
            .lines()
            .any(|text| text.contains("\u{276f} \u{25be} \u{2442} line:rust")),
        "the single line header lacks the cursor gutter:\n{drawn}"
    );
    assert!(
        drawn.contains("lines \u{203a}\u{2442} line:rust"),
        "the overview did not mark the single line under the cursor:\n{drawn}"
    );

    app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.queue.focus(),
        Some(row),
        "Down from the only line header did not return to its row"
    );
}

#[rstest]
fn a_far_down_row_does_not_pull_its_offscreen_header_into_view() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    for name in ["one", "two", "three", "four", "five"] {
        queue.add_line(pearl_core::Line::new(
            name,
            &format!("/work/rust/{name}"),
            &format!("/work/rust/{name}"),
            &format!("pearl/{name}"),
            "abc",
            true,
        ));
    }
    for line in queue.lines() {
        for at in 0..2 {
            queue
                .place(
                    pearl_core::Request::task(format!("work on {} {at}", line.name))
                        .with_line(line.id),
                    pearl_core::Position::Last,
                )
                .unwrap();
        }
    }
    let fourth = queue
        .lines()
        .into_iter()
        .find(|line| line.name == "four")
        .expect("the line named four")
        .id;
    let row = queue
        .view_ids()
        .into_iter()
        .find(|id| {
            queue.line_of(*id) == Some(fourth)
                && queue.with_task(*id, |n| n.is_some_and(|n| n.title == "work on four 1"))
        })
        .expect("the second row on line four");
    queue.focus_on(row).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Queue);

    // At five rows tall the queue panel has room for two list items. The
    // focused row's header is one item above and must stay off screen: the
    // cursor can step onto it when the human wants it.
    let drawn = screen(&app, 100, 5);
    assert!(
        drawn.contains("work on four 1"),
        "the focused row is not visible:\n{drawn}"
    );
    assert!(
        !drawn.lines().any(|row| row.contains("▾ ⑂ line:four")),
        "the old header pull forced the offscreen header into view:\n{drawn}"
    );
}

#[rstest]
fn c_in_the_line_picker_carries_a_held_copy_onto_the_chosen_line() {
    let (mut app, _run, _idle, other) = two_line_app();
    let main = app.queue.default_line();
    let (source, _) = app
        .queue
        .place(
            pearl_core::Request::task("the source row"),
            pearl_core::Position::Last,
        )
        .unwrap();
    app.queue.focus_on(source).unwrap();
    app.handle_key(key(KeyCode::Char('l')));
    // The picker lists only lines; step until the cursor stands on the other
    // line.
    let wanted = app
        .queue
        .lines()
        .iter()
        .position(|l| l.id == other)
        .expect("the other line is listed");
    while app.picker.unwrap_or(0) < wanted {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Char('c')));
    let carried = app
        .queue
        .with_view_rows(|view| {
            view.nodes()
                .find(|n| n.carried_from == Some(source))
                .map(|n| (n.id, n.held, n.line))
        })
        .expect("c placed no carried row");
    assert_eq!(carried.2, Some(other), "the copy landed on the wrong line");
    assert!(carried.1, "the carried row must wait for ␠");
    assert_eq!(app.queue.line_of(source), Some(main), "the source moved");
}

#[rstest]
fn the_big_c_key_lands_on_the_newest_carried_row() {
    let (mut app, run, idle, other) = two_line_app();
    let (source, _) = app
        .queue
        .place(
            pearl_core::Request::task("the source row"),
            pearl_core::Position::Last,
        )
        .unwrap();
    app.queue.focus_on(source).unwrap();
    app.handle_key(key(KeyCode::Char('l')));
    let wanted = app
        .queue
        .lines()
        .iter()
        .position(|l| l.id == other)
        .expect("the other line is listed");
    while app.picker.unwrap_or(0) < wanted {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Char('c')));
    let carried = app
        .queue
        .with_view_rows(|view| {
            view.nodes()
                .find(|n| n.carried_from == Some(source))
                .map(|n| n.id)
        })
        .expect("no carried row was opened");
    // Stand on another row, in a view that would hide the carrier's line.
    app.queue.focus_on(run).unwrap();
    app.handle_key(key(KeyCode::Char('C')));
    assert_eq!(
        app.queue.focus(),
        Some(carried),
        "C did not land on the carried row"
    );
    assert_eq!(app.queue.line_of(carried), Some(other));
    assert_ne!(app.queue.focus(), Some(idle), "C went astray");
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("carried row on line tokenizer"),
        "C did not say where it landed: {said}"
    );
}

#[rstest]
fn the_big_c_key_flashes_the_carried_row_on_its_line() {
    let (mut app, run, _idle, other) = two_line_app();
    let (source, _) = app
        .queue
        .place(
            pearl_core::Request::task("the source row"),
            pearl_core::Position::Last,
        )
        .unwrap();
    app.queue.focus_on(source).unwrap();
    app.handle_key(key(KeyCode::Char('l')));
    let wanted = app
        .queue
        .lines()
        .iter()
        .position(|l| l.id == other)
        .expect("the other line is listed");
    while app.picker.unwrap_or(0) < wanted {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Char('c')));
    let carried = app
        .queue
        .with_view_rows(|view| {
            view.nodes()
                .find(|n| n.carried_from == Some(source))
                .map(|n| n.id)
        })
        .expect("no carried row was opened");
    app.queue.focus_on(run).unwrap();
    app.handle_key(key(KeyCode::Char('C')));
    assert_eq!(app.flashing_carrier(), Some(carried));
    let drawn = screen(&app, 100, 30);
    let flash_line = drawn
        .lines()
        .find(|line| line.contains(" \u{21e2} line:"))
        .expect("the carrier flash is not on screen");
    assert!(
        !flash_line.contains("\u{2442} line:"),
        "the carrier flash borrowed the new-line glyph: {flash_line:?}"
    );
    assert!(
        flash_line.contains("\u{22c4}"),
        "the carrier flash did not say the row is held: {flash_line:?}"
    );
    // The badge sits on the box's own top edge, as the new-line flash does.
    let marker = flash_line
        .find("\u{21e2} line:")
        .expect("the carrier flash lost its glyph");
    let gap = &flash_line[..marker];
    assert!(
        gap.chars()
            .all(|c| c == ' ' || c == '\u{2500}' || c == '\u{256d}'),
        "the carrier flash left a stale character underneath it: {flash_line:?}"
    );
}

#[rstest]
fn the_big_c_key_says_so_when_nothing_waits() {
    let (mut app, _run, _idle, _other) = two_line_app();
    app.handle_key(key(KeyCode::Char('C')));
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.is_empty() || said.contains("no carried row waits"),
        "C invented a notice: {said}"
    );
}

#[rstest]
fn c_dropping_the_last_row_of_a_line_keeps_the_cursor_on_that_line() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let other = queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "pearl/tokenizer",
        "abc",
        true,
    ));
    let (first, _) = queue
        .place(
            pearl_core::Request::task("first").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (last, _) = queue
        .place(
            pearl_core::Request::task("last").with_line(queue.default_line()),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (other_row, _) = queue
        .place(
            pearl_core::Request::task("other").with_line(other),
            pearl_core::Position::Last,
        )
        .unwrap();
    for row in [first, last, other_row] {
        queue.start(row).unwrap();
        queue.complete(row, "done").unwrap();
    }
    queue.focus_on(last).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('c')));

    assert_eq!(
        app.queue.focus(),
        Some(first),
        "c jumped to another line instead of staying on the current line"
    );
    assert_eq!(
        app.queue.line_of(first),
        Some(app.queue.default_line()),
        "the cursor left the current line"
    );
}

#[rstest]
fn a_cancelled_row_keeps_the_cursor_so_r_retries_it() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.start(ids[0]).unwrap();
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    // A frame drew while the first row was running, so the surface saw it.
    let _ = screen(&app, 100, 20);
    app.follow();

    app.handle_key(key(KeyCode::Char('c')));
    assert_eq!(
        app.queue.get(ids[0]).unwrap().state,
        pearl_core::NodeState::Cancelled,
        "c did not cancel the running row"
    );
    assert_eq!(
        app.queue.focus(),
        Some(ids[0]),
        "the cursor ran off the cancelled row, so R could not retry it"
    );

    app.handle_key(key(KeyCode::Char('R')));
    assert_eq!(
        app.queue.get(ids[0]).unwrap().state,
        pearl_core::NodeState::Queued,
        "R did not retry the cancelled row: {:?}",
        app.notice
    );
    assert_eq!(
        app.queue.get(ids[1]).unwrap().state,
        pearl_core::NodeState::Queued,
        "R landed on the next row instead"
    );
}

#[rstest]
fn the_legend_offers_r_on_a_cancelled_row() {
    let (queue, ids) = rows(&["the work"]);
    queue.start(ids[0]).unwrap();
    queue.cancel(ids[0]).unwrap();
    queue.focus_on(ids[0]).unwrap();
    let app = App::new(queue);
    let legends: Vec<String> = app
        .key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect();
    assert!(
        legends.iter().any(|item| item.contains("retry")),
        "a cancelled row hid the R retry key: {legends:?}"
    );
}

#[rstest]
fn x_takes_a_path_back_out_with_a_leading_minus() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());
    scope.include("ignored").unwrap();
    let mut app = App::new(Queue::new()).with_scope(scope);

    assert_eq!(app.scope_items(), vec![String::from("scope+1")]);
    app.handle_key(key(KeyCode::Char('X')));
    type_text(&mut app, "-ignored");
    app.handle_key(key(KeyCode::Enter));

    assert!(
        app.scope_items().is_empty(),
        "the header still showed a scope exception after it was taken back"
    );
    let notice = app.notice.as_deref().unwrap_or_default();
    assert!(
        notice.contains("out of scope"),
        "the notice did not confirm the exclusion: {notice}"
    );
}

#[rstest]
fn the_legend_and_the_key_screen_offer_x_for_the_scope() {
    let app = App::new(Queue::new());
    let legends: Vec<String> = app
        .key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect();
    assert!(
        legends.iter().any(|item| item == "X scope"),
        "the bottom row hid the X scope key: {legends:?}"
    );
    let keys: Vec<String> = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .map(|row| row.keys)
        .collect();
    assert!(
        keys.iter().any(|keys| keys == "X"),
        "the key screen hid the X scope key: {keys:?}"
    );

    let drawn = screen(&app, 160, 30);
    assert!(
        drawn.contains("X scope"),
        "the drawn bottom row hid the X scope key:\n{drawn}"
    );
    let mut app = app;
    app.help = true;
    let drawn = screen(&app, 160, 80);
    assert!(
        drawn.contains("put a git-ignored path into discovery"),
        "the drawn key screen hid the X scope row:\n{drawn}"
    );
}

/// `T` reasons about the row's own work, so it rides in the `look` card with
/// the other keys that read a row; the card keeps the row's own order, and no
/// card is left holding one key alone.
#[rstest]
fn the_look_page_keeps_t_reason_with_the_other_reading_keys() {
    let app = App::new(Queue::new());
    let groups = app.help_groups();
    let names: Vec<&str> = groups.iter().map(|(en, _, _)| *en).collect();
    assert!(
        !names.contains(&"ask"),
        "the key screen still held a one-key ask card: {names:?}"
    );
    let (_, zh, rows) = groups
        .iter()
        .find(|(en, _, _)| *en == "look")
        .expect("the key screen has a look card");
    assert_eq!(*zh, "浏览");
    let keys: Vec<&str> = rows.iter().map(|row| row.keys.as_str()).collect();
    assert_eq!(
        keys,
        vec!["queue", "report", "1|2|3", "d", "?", "v", "X", "T"],
        "the look card changed its order: {keys:?}"
    );
    let t = rows.last().expect("T reason closes the look card");
    assert_eq!(t.keys, "T");
    assert!(
        t.en.contains("the detail under each round's line"),
        "the look card's T row lost its sentence: {:?}",
        t.en
    );

    let mut app = app;
    app.handle_key(key(KeyCode::Char('?')));
    let drawn = screen(&app, 160, 80);
    let look = drawn
        .find("look")
        .unwrap_or_else(|| panic!("the drawn key screen hid the look card:\n{drawn}"));
    let t_at = drawn
        .find("the detail under each round's line")
        .unwrap_or_else(|| panic!("the drawn key screen hid T reason:\n{drawn}"));
    let x_at = drawn
        .find("put a git-ignored path into discovery")
        .unwrap_or_else(|| panic!("the drawn key screen hid X scope:\n{drawn}"));
    assert!(
        look < x_at && x_at < t_at,
        "T did not ride after X inside the look card:\n{drawn}"
    );
    assert!(
        !drawn.contains("ask\n") && !drawn.contains("─ ask "),
        "the drawn key screen still drew an ask card:\n{drawn}"
    );
}

/// The key a hand presses to reach the table is a row of the table: the row
/// that carries it says so, in the first group the screen reads, so a human
/// looking up the key they just pressed finds it named rather than missing.
#[rstest]
fn the_key_screen_names_the_key_that_opens_it() {
    let app = App::new(Queue::new());
    let keys: Vec<String> = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .map(|row| row.keys)
        .collect();
    assert!(
        keys.iter().any(|keys| keys == "?"),
        "the key screen did not name the ? that opens it: {keys:?}"
    );
    // `pearl --usage` reads the same table; one row means one count, not two.
    let offered = pearl_ui::offered_keys(Keys::Plain, false);
    assert_eq!(
        offered.iter().filter(|(_, key)| key == "?").count(),
        1,
        "the inventory counted the ? more than once: {offered:?}"
    );
    // The bottom row keeps its own hardcoded `? keys` at the tail, so the new
    // row must not repeat it among the readings.
    let legends: Vec<String> = app
        .key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect();
    assert!(
        legends.iter().all(|item| !item.contains('?')),
        "the bottom row printed ? twice: {legends:?}"
    );
}

#[rstest]
fn the_line_picker_marks_the_human_lines_apart_from_the_pearl_ones() {
    let queue = Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    queue.add_line(pearl_core::Line::new(
        "tokenizer",
        "/work/rust/vendored/tks",
        "/work/rust/vendored/tks",
        "feature/tokenizer",
        "abc",
        true,
    ));
    queue.add_line(
        pearl_core::Line::new(
            "scratch",
            "/work/rust/scratch",
            "/work/rust/scratch",
            "pearl/scratch",
            "abc",
            true,
        )
        .owned(),
    );
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('l')));

    let text = app.picker_rows();
    let yours = text
        .iter()
        .find(|row| row.contains("line:tokenizer"))
        .expect("the branch the human made is listed");
    let pearl = text
        .iter()
        .find(|row| row.contains("line:scratch"))
        .expect("the line Pearl cut is listed");
    assert!(
        yours.contains("yours"),
        "the human's own branch is not named as theirs: {yours:?}"
    );
    assert!(
        pearl.contains("pearl"),
        "the line Pearl cut is not named as Pearl's: {pearl:?}"
    );

    // Park the hand on Pearl's own scratch line so neither human line is the
    // selected row: the reverse of the selected row would hide the difference
    // in weight.
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    let (width, height) = (140u16, 24u16);
    let drawn = screen(&app, width, height);
    let at = |needle: &str| -> (u16, u16) {
        let (y, row) = drawn
            .lines()
            .enumerate()
            .find(|(_, row)| row.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} is not on the drawn picker:\n{drawn}"));
        let x = row
            .chars()
            .collect::<Vec<char>>()
            .windows(needle.chars().count())
            .position(|window| window.iter().collect::<String>() == needle)
            .expect("the needle sits inside its own row");
        (x as u16, y as u16)
    };

    let (pearl_x, pearl_y) = at("line:scratch");
    let (_, pearl_style) = pearl_ui::cell_style(&app, width, height, (pearl_x, pearl_y));
    assert!(
        !pearl_style.contains(ratatui::style::Modifier::BOLD)
            && !pearl_style.contains(ratatui::style::Modifier::UNDERLINED),
        "the Pearl-cut line is drawn like one of the human's own: {pearl_style:?}"
    );

    for needle in ["line:rust", "line:tokenizer"] {
        let (x, y) = at(needle);
        let (_, style) = pearl_ui::cell_style(&app, width, height, (x, y));
        assert!(
            style.contains(ratatui::style::Modifier::BOLD)
                && style.contains(ratatui::style::Modifier::UNDERLINED),
            "{needle} is a line the human owns but its row is not marked as theirs: {style:?}"
        );
    }
}

#[rstest]
fn the_report_ends_on_a_rule_that_says_so_in_the_middle() {
    let queue = Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    queue.complete(id, "the answer").unwrap();
    let app = App::new(queue);

    let report = pearl_ui::report_lines(&app, 60);
    let rows: Vec<String> = report
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect();
    let at = rows
        .iter()
        .position(|row| row.contains("END OF REPORT"))
        .unwrap_or_else(|| panic!("the report said nothing about its end:\n{rows:#?}"));
    let row = &rows[at];
    let label = row
        .find("END OF REPORT")
        .expect("the end mark names itself");
    let before = row[..label].chars().filter(|c| *c == '━').count();
    let after = row[label + "END OF REPORT".len()..]
        .chars()
        .filter(|c| *c == '━')
        .count();
    assert!(
        before.abs_diff(after) <= 1,
        "the end mark is not set into the middle of its rule: {row:?}"
    );
    assert!(
        row.chars()
            .all(|c| c == '━' || c.is_ascii_uppercase() || c == ' '),
        "the end mark is not a rule of capitals: {row:?}"
    );

    // `Line::styled` puts the style on the line, not the span, so both are
    // read here: a story that looked only at the span saw a plain row.
    let style = report[at].style.add_modifier;
    assert!(
        style.contains(ratatui::style::Modifier::BOLD)
            && style.contains(ratatui::style::Modifier::UNDERLINED),
        "the end mark is drawn as quietly as the rule it replaced: {style:?}"
    );

    // No width cuts the label in half: a report too narrow for the words keeps
    // the rule alone, so the row never overflows the pane it is drawn in.
    for width in [20usize, 40, 60, 100] {
        let narrow = pearl_ui::report_lines(&app, width);
        let last = narrow.last().expect("a settled report ends on a row");
        let text: String = last
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            pearl_tui::fit::width_of(&text) <= width,
            "the end mark overflowed a {width}-column report: {text:?}"
        );
    }
}

#[rstest]
fn pressing_t_walks_the_tool_result_ttl_and_the_header_shows_it() {
    let mut app = App::new(Queue::new());
    let drawn = screen(&app, 160, 24);
    let head = drawn.lines().next().unwrap_or_default();
    assert!(
        head.contains("ttl 4(t)"),
        "the header did not name the tool-result ttl: {head:?}"
    );
    app.handle_key(key(KeyCode::Char('t')));
    assert_eq!(app.settings.ttl(), 8, "t did not step the ttl");
    assert!(app.flash.is_active("ttl"), "the ttl reading did not flash");
    let drawn = screen(&app, 160, 24);
    let head = drawn.lines().next().unwrap_or_default();
    assert!(
        head.contains("ttl 8(t)"),
        "the header did not follow the ttl: {head:?}"
    );
}

/// A changed header item blinks rather than sitting inverted for the whole
/// flash: it lights and dims three times, each lit beat as long as the old
/// single flash, and is clear after the last beat.
#[rstest]
fn a_changed_header_item_blinks_three_times_before_it_clears() {
    use std::time::{Duration, Instant};

    let mut app = App::new(Queue::new());
    app.flash =
        pearl_tui::Flash::with_beats(Duration::from_millis(120), Duration::from_millis(60), 3);
    app.handle_key(key(KeyCode::Char('t')));
    assert!(
        app.flash.is_active("ttl"),
        "the ttl reading did not start lit"
    );

    let head = screen(&app, 160, 24)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let at = head
        .find("ttl 8")
        .unwrap_or_else(|| panic!("the header did not follow the ttl: {head:?}"));
    let column = unicode_width::UnicodeWidthStr::width(&head[..at]) as u16;

    let started = Instant::now();
    let mut beats = 0;
    let mut was_lit = false;
    while started.elapsed() < Duration::from_millis(600) {
        let (_, modifier) = pearl_ui::cell_style(&app, 160, 24, (column, 0));
        let lit = modifier.contains(ratatui::style::Modifier::REVERSED);
        if lit && !was_lit {
            beats += 1;
        }
        was_lit = lit;
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(beats, 3, "the header item did not blink three times");
    let (_, modifier) = pearl_ui::cell_style(&app, 160, 24, (column, 0));
    assert!(
        !modifier.contains(ratatui::style::Modifier::REVERSED),
        "the flash did not clear after its span"
    );
}

/// Put the cursor on a ceiling's own row on the oneshot page and press Enter,
/// opening the in-place edit.
fn open_oneshot_field(app: &mut App, field: pearl_ui::OneshotField) {
    if app.oneshot_edit.is_some() {
        app.handle_key(key(KeyCode::Esc));
    }
    if app.picker.is_none() {
        app.handle_key(key(KeyCode::Char('o')));
    }
    let row = match field {
        pearl_ui::OneshotField::Rounds => 4,
        pearl_ui::OneshotField::Tokens => 5,
        pearl_ui::OneshotField::Spend => 6,
    };
    // Home lands on the first row without wrapping, so the walk to the
    // ceiling's row is the same however many rows the page carries.
    app.handle_key(key(KeyCode::Home));
    for _ in 0..row {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Enter));
}

/// Type a whole ceiling into its row, replacing what is there, and press Enter.
fn commit_oneshot_value(app: &mut App, field: pearl_ui::OneshotField, text: &str) {
    open_oneshot_field(app, field);
    assert!(
        app.oneshot_edit.is_some(),
        "Enter on the row did not open the in-place edit"
    );
    for _ in 0..64 {
        app.handle_key(key(KeyCode::Backspace));
    }
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

#[rstest]
fn oneshot_picker_offers_tokens_and_hides_spend_without_a_cost_reading() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('o')));
    assert!(
        matches!(app.pick_kind, pearl_ui::Pick::Oneshot),
        "o did not open the oneshot page"
    );
    let rows = app.picker_rows();
    assert!(
        rows.iter().any(|row| row.contains("tokens   ∞")),
        "the fresh-token ceiling is missing from the oneshot page: {rows:?}"
    );
    assert!(
        rows.iter().all(|row| !row.starts_with("spend")),
        "spend was offered with no cost reading to name its unit: {rows:?}"
    );
    assert_eq!(
        rows.last().map(String::as_str),
        Some("write the task"),
        "the oneshot page has no action row: {rows:?}"
    );
}

#[rstest]
fn oneshot_picker_shows_spend_in_the_balance_unit_when_a_cost_reading_exists() {
    let mut app = App::new(Queue::new()).with_balance(
        "deepseek",
        pearl_ui::BalanceState::Ready(pearl_balance::Balance::new("deepseek", "10.00", "CNY")),
        0,
    );
    app.handle_key(key(KeyCode::Char('o')));
    let rows = app.picker_rows();
    assert!(
        rows.iter().any(|row| row.contains("spend    ∞")),
        "the spend row is missing though the balance named CNY: {rows:?}"
    );
    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Spend, "12.5");
    assert_eq!(app.settings.oneshot_spend(), Some(12_500_000_000));
    assert_eq!(app.settings.oneshot_spend_unit().as_deref(), Some("CNY"));
    assert_eq!(app.picker, Some(6), "the picker did not return to spend");
    let rows = app.picker_rows();
    assert!(
        rows.iter().any(|row| row.contains("spend    ¥12.5")),
        "the spend ceiling was rounded or lost its currency: {rows:?}"
    );
}

#[rstest]
fn typing_an_infinity_ceiling_keeps_the_oneshot_page_open_under_the_prompt() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('o')));
    // Row 5 is rounds: Enter on it opens the edit on its own row, not a draft
    // and not the footer.
    for _ in 0..4 {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Enter));
    let edit = app
        .oneshot_edit
        .as_ref()
        .expect("Enter on rounds did not open the in-place edit");
    assert_eq!(edit.field, pearl_ui::OneshotField::Rounds);
    assert_eq!(
        edit.buffer, "",
        "a ceiling at ∞ did not open on an empty buffer"
    );
    assert!(
        matches!(&app.mode, Mode::Normal),
        "the ceiling opened a draft: {:?}",
        app.mode
    );
    assert!(
        app.picker.is_some(),
        "typing a ceiling closed the oneshot page"
    );
    // Type the ceiling in on the row itself.
    app.handle_key(key(KeyCode::Char('∞')));
    assert!(
        matches!(&app.mode, Mode::Normal),
        "typing a ceiling left Mode::Normal: {:?}",
        app.mode
    );
    let drawn = screen(&app, 120, 24);
    let (y, row) = drawn
        .lines()
        .enumerate()
        .find(|(_, row)| row.contains("rounds"))
        .unwrap_or_else(|| panic!("the oneshot page vanished while ∞ was being typed: {drawn:?}"));
    assert!(
        row.contains("rounds   ∞"),
        "the row lost the typed ceiling: {row:?}"
    );
    let after = row
        .chars()
        .collect::<Vec<char>>()
        .windows("rounds   ∞".chars().count())
        .position(|w| w.iter().collect::<String>() == "rounds   ∞")
        .unwrap()
        + "rounds   ∞".chars().count();
    let (_, caret_style) = pearl_ui::cell_style(&app, 120, 24, (after as u16, y as u16));
    assert!(
        caret_style.contains(ratatui::style::Modifier::BOLD),
        "the caret is not drawn on the edited row: {caret_style:?}"
    );
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        app.picker,
        Some(4),
        "the page did not stay on the rounds row"
    );
    assert_eq!(app.settings.oneshot_rounds(), None);
    assert!(
        app.oneshot_edit.is_none(),
        "the edit did not close once the ceiling was kept"
    );
}

#[rstest]
fn an_infinite_ceiling_opens_empty_and_enter_on_nothing_keeps_infinity() {
    let mut app = App::new(Queue::new());
    open_oneshot_field(&mut app, pearl_ui::OneshotField::Rounds);
    let edit = app.oneshot_edit.as_ref().expect("the edit did not open");
    assert_eq!(edit.buffer, "", "∞ did not open on an empty buffer");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.settings.oneshot_rounds(), None, "empty Enter left ∞");
    assert!(app.oneshot_edit.is_none(), "the edit stayed open");

    open_oneshot_field(&mut app, pearl_ui::OneshotField::Tokens);
    for c in "250000".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.settings.oneshot_tokens(), Some(250_000));
    open_oneshot_field(&mut app, pearl_ui::OneshotField::Tokens);
    assert_eq!(
        app.oneshot_edit.as_ref().map(|e| e.buffer.as_str()),
        Some("250000"),
        "a finite ceiling did not open on the value in force"
    );
    for c in "9".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Esc));
    assert!(app.oneshot_edit.is_none(), "Esc left the edit open");
    assert_eq!(
        app.settings.oneshot_tokens(),
        Some(250_000),
        "Esc did not restore the value the edit began on"
    );
}

#[rstest]
fn oneshot_rounds_and_tokens_take_whole_numbers_and_zero_or_negative_is_infinity() {
    let mut app = App::new(Queue::new());
    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Rounds, "12");
    assert_eq!(app.settings.oneshot_rounds(), Some(12));
    assert_eq!(app.picker, Some(4), "the picker did not return to rounds");

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Rounds, "0");
    assert_eq!(app.settings.oneshot_rounds(), None);
    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Rounds, "-9");
    assert_eq!(app.settings.oneshot_rounds(), None);

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Tokens, "250000");
    assert_eq!(app.settings.oneshot_tokens(), Some(250_000));

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Tokens, "3.5");
    assert_eq!(
        app.settings.oneshot_tokens(),
        Some(250_000),
        "a fractional token ceiling was accepted"
    );
    let edit = app
        .oneshot_edit
        .as_ref()
        .expect("a refused token ceiling was not kept on its row");
    assert_eq!(edit.field, pearl_ui::OneshotField::Tokens);
    assert_eq!(edit.buffer, "3.5", "the refused buffer was not kept intact");
    assert!(
        edit.error
            .as_deref()
            .is_some_and(|why| why.contains("whole number")),
        "the refusal did not say what a token ceiling is: {:?}",
        edit.error
    );
    assert!(
        matches!(&app.mode, Mode::Normal),
        "a refused token ceiling opened a draft: {:?}",
        app.mode
    );
    assert_eq!(app.picker, Some(5), "the page left the tokens row");
}

#[rstest]
fn oneshot_spend_row_takes_the_balance_unit_and_a_typed_one() {
    // The spend row is offered only when a cost reading names its unit, so it
    // is the balance's unit that an amount without one lands in.
    let mut app = App::new(Queue::new()).with_balance(
        "deepseek",
        pearl_ui::BalanceState::Ready(pearl_balance::Balance::new("deepseek", "10.00", "CNY")),
        0,
    );
    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Spend, "5");
    assert_eq!(app.settings.oneshot_spend(), Some(5_000_000_000));
    assert_eq!(app.settings.oneshot_spend_unit().as_deref(), Some("CNY"));

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Spend, "5 USD");
    assert_eq!(app.settings.oneshot_spend(), Some(5_000_000_000));
    assert_eq!(app.settings.oneshot_spend_unit().as_deref(), Some("USD"));

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Spend, "3.5.1");
    let edit = app
        .oneshot_edit
        .as_ref()
        .expect("an unreadable amount left its row");
    assert_eq!(edit.buffer, "3.5.1");
    assert!(
        edit.error
            .as_deref()
            .is_some_and(|why| why.contains("spend is an amount")),
        "the refusal did not name what spend takes: {:?}",
        edit.error
    );
    assert_eq!(app.settings.oneshot_spend(), Some(5_000_000_000));

    commit_oneshot_value(&mut app, pearl_ui::OneshotField::Spend, "0");
    assert_eq!(app.settings.oneshot_spend(), None);
    assert_eq!(app.settings.oneshot_spend_unit(), None);
}

#[rstest]
fn oneshot_picker_action_row_opens_the_oneshot_task_prompt() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('o')));
    // No cost reading: six readings plus the action row, numbered 7.
    app.handle_key(key(KeyCode::Char('7')));
    assert!(
        app.picker.is_none(),
        "the action row did not close the picker"
    );
    assert!(
        matches!(&app.mode, Mode::Input(input) if input.kind == InputKind::Oneshot),
        "the action row did not open the oneshot task prompt: {:?}",
        app.mode
    );
}
