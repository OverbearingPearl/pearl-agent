//! watch --- wake on a fixed period and act when a sampled value changes.
//!
//! The surface keeps a state snapshot in the log while the human edits the
//! list, and the runner serves work placed between runs. Both are periodic
//! looks at shared state; this is their one loop, so the period and the
//! change test live in one place and a caller does not grow another copy.

use std::time::Duration;

/// Call `act` with each new `sample` value until the task is dropped.
///
/// `initial` is what the caller starts from, so an unchanged first sample
/// does not call `act`.
pub fn watch<T>(
    period: Duration,
    initial: T,
    mut sample: impl FnMut() -> T + Send + 'static,
    mut act: impl FnMut(&T) + Send + 'static,
) -> tokio::task::JoinHandle<()>
where
    T: PartialEq + Send + 'static,
{
    tokio::spawn(async move {
        let mut last = initial;
        loop {
            tokio::time::sleep(period).await;
            let now = sample();
            if now != last {
                act(&now);
                last = now;
            }
        }
    })
}
