//! drive --- the lanes a launch runs the queue on.
//!
//! A launch may run several lines at once: each lane takes a row from a
//! different line and settles it in its own worktree. The sweep that retires
//! an emptied line's worktree runs on a timer while serving and after a
//! one-shot drain, so a line emptied by a cancel or a merge made outside the
//! runner is reclaimed as soon as git proves it safe. Everything here is
//! called from `runner`; the module keeps the public names where they were.

use crate::runner::{Runner, RunnerError};
use pearl_core::{NodeId, Queue};
use pearl_provider::Provider;
use pearl_runtime::WorkerError;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

/// How often a serving launch looks for work lines that were emptied while it
/// runs.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

impl<P: Provider + Sync> Runner<P> {
    /// Drain the queue with `lanes` runners at once. Each takes a row from a
    /// different line; rows on one line still run in their original order.
    pub async fn run_lanes(&mut self, lanes: usize) -> Result<usize, RunnerError>
    where
        P: Clone + Send + 'static,
    {
        let claims = crate::LineClaims::default();
        let workers = (0..lanes.max(1))
            .map(|number| self.fork(number).with_claims(claims.clone()))
            .collect();
        let ran = pearl_runtime::run_lanes(workers)
            .await
            .map_err(line_error)?;
        sweep_serialized(&self.queue, &self.releases);
        Ok(ran)
    }

    /// Serve the queue with several lines, waiting for new work between runs
    /// just as the single runner does.
    pub async fn serve_lanes(
        &mut self,
        stop: watch::Receiver<bool>,
        lanes: usize,
    ) -> Result<usize, RunnerError>
    where
        P: Clone + Send + 'static,
    {
        let claims = crate::LineClaims::default();
        let workers = (0..lanes.max(1))
            .map(|number| self.fork(number).with_claims(claims.clone()))
            .collect();
        let sweeper = self.spawn_line_sweeper(&stop);
        let result = pearl_runtime::serve_lanes(workers, stop)
            .await
            .map_err(line_error);
        sweeper.abort();
        result
    }
}

impl<P: Provider + Sync> Runner<P> {
    /// Release an empty line whose branch is now in main. The git cleanup
    /// runs conservatively before the queue forgets the line, so a dirty or
    /// unmerged worktree stays visible. This is deliberately not limited to
    /// Pearl-owned lines: a worktree whose rows are all gone and whose branch
    /// is provably in HEAD is finished whether an older snapshot remembered
    /// to call it owned or not.
    pub(crate) fn release_line(&mut self, line: NodeId) {
        let _guard = self.releases.lock().unwrap_or_else(|e| e.into_inner());
        let Some(empty) = self.queue.empty_line(line) else {
            return;
        };
        release_empty_line(&self.queue, &empty, false);
    }

    /// Keep the worktree of an empty merged line from waiting for the next
    /// launch. The sweep runs on a timer while serving and after a one-shot
    /// drain, so a line emptied by a cancel or a merge made outside the
    /// runner is reclaimed as soon as git proves it safe.
    pub(crate) fn spawn_line_sweeper(
        &self,
        stop: &watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let queue = self.queue.clone();
        let releases = Arc::clone(&self.releases);
        let mut stop = stop.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(SWEEP_EVERY);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                if *stop.borrow() {
                    break;
                }
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = every.tick() => sweep_serialized(&queue, &releases),
                }
            }
        })
    }
}

/// Retire every non-default work line outside a submodule's main line that
/// holds no row and whose branch is already integrated into its repository.
/// Numbered siblings of a submodule line are ordinary work lines and retire;
/// the submodule's main line itself stays. Git is the judge: a missing branch,
/// an ancestor branch, and a cherry-picked branch whose patch is already in
/// HEAD all count as merged; a dirty checkout, an unmerged branch, or a
/// worktree Pearl cannot prove safe is kept.
///
/// A planned line (a fork whose checkout the runner has not materialized yet)
/// is kept: the human may still be typing its first task. The runner runs this
/// on a timer and after a drain, so a materialized line emptied while the
/// launch runs is reclaimed without a restart. Returns how many lines were
/// retired.
pub fn sweep_empty_lines(queue: &Queue) -> usize {
    sweep_empty_lines_with(queue, false)
}

/// Clean up at launch, before any surface can hold an unsaved draft. Like
/// `sweep_empty_lines`, except a plan that survived a restart with neither a
/// worktree directory nor a branch is forgotten: no draft survives a restart,
/// so such a line is an abandoned fork rather than one being written into.
pub fn cleanup_empty_lines(queue: &Queue) -> usize {
    sweep_empty_lines_with(queue, true)
}

fn sweep_empty_lines_with(queue: &Queue, prune_planned: bool) -> usize {
    let mut retired = 0;
    for line in queue.empty_lines() {
        if release_empty_line(queue, &line, prune_planned) {
            retired += 1;
        }
    }
    retired
}

/// One sweep with the fleet's release lock held.
fn sweep_serialized(queue: &Queue, releases: &std::sync::Mutex<()>) {
    let _guard = releases.lock().unwrap_or_else(|e| e.into_inner());
    sweep_empty_lines(queue);
    sweep_merge_requests(queue);
}

/// Ask for a merge row for every workline whose branch stands ahead of its own
/// repository's baseline and has no merge row waiting. A row that commits asks
/// at its own end; this catches the work that landed another way -- a commit
/// made in a shell, a request lost to a restart, a branch moved while Pearl
/// was not serving -- so a workline's commits reach its baseline without the
/// human pressing anything.
pub fn sweep_merge_requests(queue: &Queue) -> usize {
    let mut asked = 0;
    for line in queue.lines() {
        if !line.is_workline() || !line.has_linked_worktree() || line.branch.is_empty() {
            continue;
        }
        if queue.merge_row_for(line.id).is_some() {
            continue;
        }
        let Some(baseline) = queue.baseline_for_repo(&line.repo) else {
            continue;
        };
        if baseline.id == line.id {
            continue;
        }
        let repo = Path::new(&line.repo);
        let Some(base) = pearl_git::worktree::branch_head_sha(repo, &baseline.branch) else {
            continue;
        };
        if pearl_git::worktree::branch_commits_ahead(repo, &base, &line.branch) == 0 {
            continue;
        }
        let Some(head) = pearl_git::worktree::branch_head_sha(repo, &line.branch) else {
            continue;
        };
        if queue.merge_failed_at(line.id, &head) {
            continue;
        }
        if queue.request_merge(line.id) {
            asked += 1;
        }
    }
    asked
}

/// Release one empty line's worktree and branch, then forget the line when git
/// proves that safe. The queue's `empty_lines`/`empty_line` already refuse the
/// default line, a submodule's main line, a line holding a row, and one with
/// an unsettled merge; git refuses a dirty or unmerged checkout.
fn release_empty_line(queue: &Queue, line: &pearl_core::Line, prune_planned: bool) -> bool {
    let Some(worktree) = line.worktree_path() else {
        return false;
    };
    if line.repo.is_empty() || !line.has_linked_worktree() {
        return false;
    }
    let repo = Path::new(&line.repo);
    if line.planned {
        // A live sweep must never erase the line the human just created with
        // `L` while they are still typing its task. At launch no draft can
        // survive, so a plan with neither a directory nor a branch is stale
        // and can be forgotten without touching git.
        if !prune_planned {
            return false;
        }
        if !Path::new(worktree).exists() && !pearl_git::worktree::branch_exists(repo, &line.branch)
        {
            return queue.retire_empty_line(line.id).is_some();
        }
    }
    // `release_line_worktree` also returns true when both the worktree and the
    // branch are already gone, which is how a materialized line whose checkout
    // was removed outside Pearl finally retires instead of lingering forever.
    let released =
        pearl_git::worktree::release_line_worktree(repo, Path::new(worktree), &line.branch)
            .unwrap_or(false);
    released && queue.retire_empty_line(line.id).is_some()
}

/// Map a fleet failure into the runner's error vocabulary.
fn line_error(error: WorkerError<RunnerError>) -> RunnerError {
    match error {
        WorkerError::Worker(error) => error,
        WorkerError::Stopped(why) => RunnerError::Workspace(why),
    }
}
