//! Stories for the balance a person can read beside the model on the status
//! line. A balance is only shown for a house that publishes one, only for the
//! key the selected row uses, and never without the age of the reading.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_ui::{App, BalanceState};

const NOW: i64 = 1797249600000;

gwt! {
    given "a supported house with a balance answer this minute"
    when "the status line is read"
    then "the line names the amount, its sign and the seconds until refresh" {
        let app = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Ready(pearl_balance::Balance::new("deepseek", "110.00", "CNY")),
            NOW - 120_000,
        );
        let line = app.balance_item_at(NOW).expect("no balance was shown");
        assert!(line.contains("bal ¥110"), "wrong amount: {line}");
        assert!(line.contains("180s"), "no countdown to refresh: {line}");
    }
}

gwt! {
    given "a refresh that failed after a successful reading"
    when "the status line is read"
    then "the last value stands with a wave and a due mark" {
        let app = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Stale(pearl_balance::Balance::new("deepseek", "110.00", "CNY")),
            NOW - 420_000,
        );
        let line = app.balance_item_at(NOW).expect("the known balance was erased");
        assert!(line.contains("bal ~¥110"), "no stale mark: {line}");
        assert!(
            line.contains("due"),
            "an overdue reading did not say due: {line}"
        );
    }
}

gwt! {
    given "a house that publishes no balance endpoint"
    when "the status line is read"
    then "no balance item stands" {
        let app = App::new(Queue::new()).with_balance("openai", BalanceState::Unsupported, NOW);
        assert_eq!(app.balance_item_at(NOW), None);
    }
}

gwt! {
    given "a balance still being fetched"
    when "the status line is read"
    then "the line waits without claiming a number" {
        let app = App::new(Queue::new()).with_balance("deepseek", BalanceState::Pending, NOW);
        assert_eq!(app.balance_item_at(NOW).as_deref(), Some("bal …"));
    }
}

gwt! {
    given "a balance that never answered"
    when "the status line is read"
    then "the line says a question without claiming a zero" {
        let app = App::new(Queue::new()).with_balance("deepseek", BalanceState::Failed, NOW);
        assert_eq!(app.balance_item_at(NOW).as_deref(), Some("bal ?"));
    }
}

gwt! {
    given "a balance signal held by the surface"
    when "the refresh key is pressed"
    then "the fetcher is asked again without waiting for a round trip" {
        let signal = pearl_balance::Signal::default();
        let mut app = App::new(Queue::new())
            .with_balance("deepseek", BalanceState::Ready(pearl_balance::Balance::new("deepseek", "110.00", "CNY")), NOW)
            .with_balance_signal(signal.clone());
        app.handle_key(pearl_ui::key(KeyCode::Char('B')));
        assert!(signal.take(), "the key did not ask for a fresh balance");
        assert!(
            app.balance_item_at(NOW).is_some(),
            "asking erased the known balance"
        );
    }
}

gwt! {
    given "a house with no balance endpoint"
    when "the refresh key is pressed"
    then "no fetch is asked for and the row stays silent" {
        let signal = pearl_balance::Signal::default();
        let mut app = App::new(Queue::new())
            .with_balance("openai", BalanceState::Unsupported, NOW)
            .with_balance_signal(signal.clone());
        app.handle_key(pearl_ui::key(KeyCode::Char('B')));
        assert!(!signal.take(), "an unsupported house asked for a balance");
        assert_eq!(app.balance_item_at(NOW), None);
    }
}

gwt! {
    given "a candidate that names no endpoint of its own"
    when "the balance target is resolved from its address"
    then "the house and the key both come from the launch address" {
        // A row like `candidate - deepseek-flash` has an empty endpoint. The
        // address it actually speaks to is the launch base; deriving the
        // house from the empty string would name it `local` and lose the
        // balance that the base can answer.
        let launch = "https://api.deepseek.com";
        let houses = pearl_provider::Houses::new(launch, String::new);
        let address = houses.endpoint();
        let house = pearl_settings::catalog::house_of(&address)
            .unwrap_or_else(|| String::from("local"));
        assert_eq!(address, launch);
        assert_eq!(house, "deepseek");
        assert!(pearl_balance::supports(&house));
    }
}

gwt! {
    given "a balance under the built-in floor"
    when "the status line is read"
    then "the item carries the warning mark before the amount" {
        let app = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Ready(pearl_balance::Balance::new("deepseek", "3.50", "CNY")),
            NOW - 120_000,
        );
        let line = app.balance_item_at(NOW).expect("no balance was shown");
        assert!(line.starts_with("bal !¥"), "no warning mark on a low balance: {line}");
        let stale = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Stale(pearl_balance::Balance::new("deepseek", "3.50", "CNY")),
            NOW - 420_000,
        )
        .balance_item_at(NOW)
        .expect("no stale balance");
        assert!(stale.starts_with("bal ~!¥"), "no warning mark on a low stale balance: {stale}");
    }
}
