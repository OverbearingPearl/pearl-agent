//! worker --- how workers are started, served and stopped.
//!
//! The queue decides what work exists and the runner carries one row; this
//! module owns the loop around them: how many lanes start, how an idle worker
//! waits for new work, how a stop signal ends the fleet, and how an error in
//! one line is brought back to the launch. The worker is a trait so this crate
//! does not depend on the runner's types.

use std::fmt;
use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;

/// How long an idle worker sleeps before looking at the queue again. Short
/// enough that a row placed by the surface starts before a human notices.
pub const IDLE_POLL: Duration = Duration::from_millis(50);

/// One worker a launch can drive: it says whether it has work now and runs
/// one unit when asked.
pub trait Worker {
    /// Why a step failed.
    type Error;

    /// Whether this worker has work it may take right now.
    fn ready(&self) -> bool;

    /// Run one unit of work; `true` when something ran.
    fn advance(&mut self) -> impl Future<Output = Result<bool, Self::Error>> + Send;
}

/// Why a spawned fleet stopped.
#[derive(Debug)]
pub enum WorkerError<E> {
    /// A worker failed.
    Worker(E),
    /// A worker task ended without an answer.
    Stopped(String),
}

impl<E: fmt::Display> fmt::Display for WorkerError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Worker(e) => write!(f, "{e}"),
            Self::Stopped(why) => write!(f, "{why}"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for WorkerError<E> {}

/// Serve one worker until `stop` trips: run what is ready, then wait for more
/// instead of returning.
pub async fn serve<W: Worker>(
    worker: &mut W,
    mut stop: watch::Receiver<bool>,
) -> Result<usize, W::Error> {
    let mut count = 0;
    while !*stop.borrow() {
        if !worker.ready() {
            tokio::select! {
                _ = stop.changed() => break,
                _ = tokio::time::sleep(IDLE_POLL) => {}
            }
            continue;
        }
        if worker.advance().await? {
            count += 1;
        } else {
            tokio::select! {
                _ = stop.changed() => break,
                _ = tokio::time::sleep(IDLE_POLL) => {}
            }
        }
    }
    Ok(count)
}

/// Drain a set of workers, each in its own task.
pub async fn run_lanes<W>(workers: Vec<W>) -> Result<usize, WorkerError<W::Error>>
where
    W: Worker + Send + 'static,
    W::Error: Send + 'static,
{
    let mut hands = Vec::new();
    for mut worker in workers {
        hands.push(tokio::spawn(async move {
            let mut ran = 0;
            while worker.ready() {
                if worker.advance().await.map_err(WorkerError::Worker)? {
                    ran += 1;
                } else {
                    break;
                }
            }
            Ok::<usize, WorkerError<W::Error>>(ran)
        }));
    }
    join(hands).await
}

/// Serve a set of workers until `stop` trips, waiting for new work between
/// runs.
pub async fn serve_lanes<W>(
    workers: Vec<W>,
    stop: watch::Receiver<bool>,
) -> Result<usize, WorkerError<W::Error>>
where
    W: Worker + Send + 'static,
    W::Error: Send + 'static,
{
    let mut hands = Vec::new();
    for mut worker in workers {
        let mut stop = stop.clone();
        hands.push(tokio::spawn(async move {
            let mut ran = 0;
            while !*stop.borrow() {
                if !worker.ready() {
                    tokio::select! {
                        _ = stop.changed() => break,
                        _ = tokio::time::sleep(IDLE_POLL) => {}
                    }
                    continue;
                }
                if worker.advance().await.map_err(WorkerError::Worker)? {
                    ran += 1;
                } else {
                    tokio::select! {
                        _ = stop.changed() => break,
                        _ = tokio::time::sleep(IDLE_POLL) => {}
                    }
                }
            }
            Ok::<usize, WorkerError<W::Error>>(ran)
        }));
    }
    join(hands).await
}

async fn join<W: Send + 'static>(
    hands: Vec<tokio::task::JoinHandle<Result<usize, WorkerError<W>>>>,
) -> Result<usize, WorkerError<W>> {
    let mut ran = 0;
    for hand in hands {
        ran += hand
            .await
            .map_err(|e| WorkerError::Stopped(format!("a line stopped: {e}")))??;
    }
    Ok(ran)
}
