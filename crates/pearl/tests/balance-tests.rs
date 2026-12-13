//! Stories for the balance a person can read beside the model on the status
//! line. A balance is only shown for a house that publishes one, only for the
//! key the selected row uses, and never without the age of the reading.

use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_tui::{App, BalanceState};

const NOW: i64 = 1797249600000;

gwt! {
    given "a supported house with a balance answer this minute"
    when "the status line is read"
    then "the line names the amount, its unit and the age of the reading" {
        let app = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Ready("110.00 CNY".into()),
            NOW - 120_000,
        );
        let line = app.balance_item_at(NOW).expect("no balance was shown");
        assert!(line.contains("bal 110.00 CNY"), "wrong amount: {line}");
        assert!(line.contains("2m"), "the reading has no age: {line}");
    }
}

gwt! {
    given "a refresh that failed after a successful reading"
    when "the status line is read"
    then "the last value stands with a wave and its old age" {
        let app = App::new(Queue::new()).with_balance(
            "deepseek",
            BalanceState::Stale("110.00 CNY".into()),
            NOW - 420_000,
        );
        let line = app.balance_item_at(NOW).expect("the known balance was erased");
        assert!(line.contains("bal ~110.00 CNY"), "no stale mark: {line}");
        assert!(
            line.contains("7m"),
            "the age was taken from the failed refresh: {line}"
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
