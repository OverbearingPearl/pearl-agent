//! What the surface offers on each terminal support tier.

use pearl_core::Queue;
use pearl_settings::{Keys, Settings};
use pearl_ui::{App, Encoding, Platform, Support, Terminal, bindings, notice, suggest};
use rstest::rstest;

fn app_for(keys: Keys, terminal: &Terminal) -> App {
    let settings = Settings::new("deepseek-chat");
    while settings.keys() != keys {
        settings.cycle_keys();
    }
    let mut app = App::new(Queue::new()).with_settings(settings);
    app.set_terminal(terminal);
    app
}

#[rstest]
fn bindings_keep_encoded_chords_only_on_a_full_terminal() {
    let full = bindings(Keys::Vim, Support::Full);
    assert!(
        full.iter()
            .any(|row| row.keys.split('|').any(|key| key == "C-i")),
        "full bindings must carry Ctrl+I"
    );
    let degraded = bindings(Keys::Vim, Support::Degraded);
    assert!(
        degraded.iter().all(|row| !row.needs_encoded_chords()),
        "degraded bindings still carried an encoded chord"
    );
    assert!(
        full.len() > degraded.len(),
        "degraded bindings were not trimmed"
    );

    let emacs_full = bindings(Keys::Emacs, Support::Full);
    assert!(
        emacs_full
            .iter()
            .any(|row| row.keys.split('|').any(|key| key == "M-f")),
        "full emacs bindings must carry Alt+f"
    );
    let emacs_degraded = bindings(Keys::Emacs, Support::Degraded);
    assert!(
        emacs_degraded
            .iter()
            .all(|row| !row.keys.split('|').any(|key| key == "M-f")),
        "degraded emacs bindings still carried Alt+f"
    );
}

#[rstest]
fn the_key_screen_drops_rows_the_degraded_terminal_cannot_send() {
    let terminal = Terminal::new("WezTerm", Encoding::Plain);
    assert_eq!(terminal.support(), Support::Degraded);
    let full = app_for(Keys::Vim, &Terminal::new("Ghostty", Encoding::Enhanced));
    let degraded = app_for(Keys::Vim, &terminal);

    let full_keys: Vec<String> = full
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .map(|row| row.keys)
        .collect();
    let degraded_keys: Vec<String> = degraded
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .map(|row| row.keys)
        .collect();
    assert!(
        full_keys.iter().any(|keys| keys.contains("C-i")),
        "the full key screen did not name C-i: {full_keys:?}"
    );
    assert!(
        degraded_keys.iter().all(|keys| !keys.contains("C-i")),
        "the degraded key screen named a key it cannot read: {degraded_keys:?}"
    );
    assert!(
        degraded_keys.len() < full_keys.len(),
        "no rows were dropped"
    );
}

#[rstest]
fn the_legacy_notice_names_a_terminal_to_install() {
    let windows = notice(&Terminal::unknown(), Platform::Windows).expect("Windows legacy notice");
    assert!(windows.contains("Windows Terminal"), "{windows}");
    assert!(
        windows.contains("winget install Microsoft.WindowsTerminal"),
        "{windows}"
    );
    let mac = notice(&Terminal::unknown(), Platform::MacOs).expect("macOS legacy notice");
    assert!(mac.contains("Ghostty"), "{mac}");
    assert!(mac.contains("brew install --cask ghostty"), "{mac}");
    assert!(suggest(Platform::Linux).is_some());
}

#[rstest]
fn a_degraded_or_full_terminal_gets_no_legacy_notice() {
    let wez = Terminal::new("WezTerm", Encoding::Plain);
    assert_eq!(wez.support(), Support::Degraded);
    assert!(notice(&wez, Platform::Windows).is_none());
    let ghostty = Terminal::new("Ghostty", Encoding::Enhanced);
    assert_eq!(ghostty.support(), Support::Full);
    assert!(notice(&ghostty, Platform::MacOs).is_none());
}
