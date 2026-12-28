//! settle --- what a row's end reads out of the tree and the log.
//!
//! A row ends in its line's worktree: the paths it changed are recorded, the
//! uncommitted ones are named, a merge left in progress is reported, and the
//! commits the branch gained are counted so a linked line can merge back. The
//! same end writes the bills the log has not seen and the contract a row gets
//! in a tree other than the launch root, then drops the per-row bookkeeping.
//! The loop calls into this from `runner`; everything here is `pub(crate)` so
//! the public surface does not move with it.

use crate::facts;
use crate::runner::{Runner, RunnerError};
use crate::tools::path_matches;
use pearl_core::{NodeId, NodeState};
use pearl_log::Role as EntryRole;
use pearl_provider::Provider;
use std::path::{Path, PathBuf};

impl<P: Provider + Sync> Runner<P> {
    /// Settle a row in its line's worktree without committing what it wrote.
    /// Work enters git through Pearl's commit tool (or a commit the model made
    /// in a shell). The row's end records the paths it changed, says so when
    /// changes were left uncommitted or a resolved merge was not committed,
    /// and counts the commits the line's branch gained so a linked line can
    /// merge back.
    pub(crate) fn after_row(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let before = self.row_head.take();
        let workspace = self.queue.get(id).and_then(|node| node.workspace);
        let Some(line) = self.queue.line_of(id).and_then(|lid| self.queue.line(lid)) else {
            return Ok(());
        };
        let root = match workspace.as_deref().filter(|root| !root.is_empty()) {
            Some(workspace) => PathBuf::from(workspace),
            None if !line.checkout().is_empty() => PathBuf::from(line.checkout()),
            None => match self.root.as_ref() {
                Some(root) => root.clone(),
                None => return Ok(()),
            },
        };
        if !pearl_git::worktree::is_checkout(&root) {
            // A row's end is not a reason to retire its line: a missing
            // worktree is repaired before the next dispatch, and releasing
            // from here could drop a line the human still has work on.
            return Ok(());
        }
        let mut changed = self
            .tools
            .as_ref()
            .map(|t| t.paths_of(&id.to_string()))
            .unwrap_or_default();
        for path in self
            .queue
            .get(id)
            .map(|n| n.changed_paths.clone())
            .unwrap_or_default()
        {
            if !changed.contains(&path) {
                changed.push(path);
            }
        }
        if !changed.is_empty() {
            let links = self
                .tools
                .as_ref()
                .and_then(|t| t.cached_gitlinks(&root))
                .unwrap_or_else(|| std::sync::Arc::new(pearl_git::worktree::gitlink_paths(&root)));
            for link in links.iter() {
                if changed
                    .iter()
                    .any(|p| p == link || p.starts_with(&format!("{link}/")))
                {
                    let name = link.rsplit('/').next().unwrap_or(link);
                    let _ = self.queue.notice_topic(
                        id,
                        0,
                        format!("git: {link} is a submodule; use a line targeting it (L, then `name @ {name}`)"),
                    );
                }
            }
            let _ = self.queue.changed_to(id, changed.clone());
        }
        let merging = pearl_git::worktree::in_merge(&root);
        if merging {
            let conflicts = pearl_git::worktree::conflict_paths(&root);
            if conflicts.is_empty() {
                // The row resolved the merge but did not commit it. Pearl does
                // not invent a merge message or bypass the repository's
                // commit-msg hook: the commit tool is what finishes it.
                let _ = self.queue.notice_topic(
                    id,
                    0,
                    "git: the merge is resolved but not committed; the commit tool finishes it",
                );
            } else {
                let list = conflicts.join(", ");
                let resolving = self.queue.get(id).is_some_and(|n| n.resolve);
                // A oneshot row settles inside itself: a conflict it leaves
                // behind is said in a notice, not answered by opening a row.
                let oneshot = self.queue.get(id).is_some_and(|n| n.oneshot.is_some());
                let opened = if resolving || oneshot {
                    None
                } else {
                    self.queue
                        .resolve_after(id, format!("Resolve merge conflicts: {list}"))
                        .map(|(next, _)| next)
                        .ok()
                };
                let label = opened
                    .and_then(|next| self.queue.get(next).map(|n| (next, n.serial)))
                    .map(|(next, serial)| {
                        if serial > 0 {
                            format!("#{serial}")
                        } else {
                            next.to_string()
                        }
                    })
                    .unwrap_or_default();
                let _ = self.queue.notice_topic(
                    id,
                    0,
                    match opened {
                        Some(_) => {
                            format!("git: conflicts in {list}; queued row {label} after this one")
                        }
                        None if oneshot => {
                            format!("git: merge conflicts remain in {list}; a oneshot row opens no resolve row")
                        }
                        None => format!("git: merge conflicts remain in {list}"),
                    },
                );
            }
        } else if !changed.is_empty() {
            let tools = self.tools.as_ref();
            // A row whose last write was its own commit already knows every
            // changed path is clean; do not spend a git status to confirm it.
            let clean = tools.is_some_and(|t| !t.ran_shell() && t.committed_clean(&changed));
            let dirty: Vec<String> = if clean {
                Vec::new()
            } else {
                let reported = tools.and_then(|t| t.dirty_snapshot().map(<[String]>::to_vec));
                let paths = match reported {
                    Some(paths) => paths,
                    None => pearl_git::worktree::dirty_paths(&root),
                };
                paths
                    .into_iter()
                    .filter(|path| changed.iter().any(|own| path_matches(own, path)))
                    .collect()
            };
            if !dirty.is_empty() {
                self.queue.uncommitted_to(id, dirty.clone())?;
                // A line with no next row queued still lands its work: the
                // commit row is opened here rather than left to whichever row
                // is chosen next (ADR 196). A row cut off at its round ceiling
                // already queued its continuation and the rest of its work is
                // in that continuation's hands (ADR 207); a commit, resolve or
                // oneshot row opens none.
                let node = self.queue.get(id);
                let handoff = node.as_ref().is_some_and(|n| {
                    n.commit_of.is_some() || n.commit_only || n.resolve || n.oneshot.is_some()
                });
                let continued = self.queue.continuation_of(id).is_some();
                let commit = if handoff || continued {
                    None
                } else {
                    let title = format!(
                        "Commit the {} path(s) row #{} left uncommitted: {}; use the commit tool so the next row on this line can run",
                        dirty.len(),
                        node.as_ref().map(|n| n.serial).unwrap_or(0),
                        dirty.join(", ")
                    );
                    match self.queue.resolve_after(id, title) {
                        Ok((commit, _)) => {
                            self.queue.commit_of_to(commit, id)?;
                            Some(commit)
                        }
                        Err(_) => None,
                    }
                };
                let said = match commit {
                    Some(commit) => {
                        let serial = self.queue.get(commit).map(|n| n.serial).unwrap_or(0);
                        format!(
                            "git: {} changed path(s) left uncommitted on {}; queued commit row #{serial} after this one",
                            dirty.len(),
                            line.branch
                        )
                    }
                    None => format!(
                        "git: {} changed path(s) left uncommitted on {}; the next row on this line commits them first",
                        dirty.len(),
                        line.branch
                    ),
                };
                let _ = self.queue.notice_topic(id, 0, said);
            }
        }
        // A row Pearl opened to commit another row's uncommitted paths forgets
        // them only when git no longer sees any of those paths dirty. Leftover
        // paths stay recorded on the row that left them; the commit row is
        // never blocked again, so this settles in one attempt.
        if let Some(blocker) = self.queue.commit_of(id) {
            let still = pearl_git::worktree::dirty_paths(&root);
            let left: Vec<String> = self
                .queue
                .uncommitted_of(blocker)
                .into_iter()
                .filter(|path| still.iter().any(|dirty| path_matches(path, dirty)))
                .collect();
            if left.is_empty() {
                self.queue.clear_uncommitted(blocker);
            } else {
                let _ = self.queue.uncommitted_to(blocker, left);
            }
        }
        // What the branch gained while this row held the line. A row that
        // committed through the tool and one that committed in a shell both
        // show up here: the badge and the merge back read this, not the number
        // of times a tool was called.
        let gained = match before.as_deref() {
            None => 0,
            Some(head) if pearl_git::worktree::head_sha(&root).as_deref() == Some(head) => 0,
            Some(head) => {
                let counted = self.tools.as_ref().and_then(|t| {
                    (!t.ran_shell())
                        .then(|| t.commits_of(&id.to_string()))
                        .flatten()
                });
                counted.unwrap_or_else(|| pearl_git::worktree::commits_since(&root, head))
            }
        };
        self.count_row_commits(id, &line, gained);
        // The commit this row left behind is where a fork made at or below it
        // stands. A row that committed nothing records none, so a fork looks
        // past it to the last row that did.
        if gained > 0 {
            let _ = self
                .queue
                .end_head_to(id, pearl_git::worktree::head_sha(&root));
        }
        // A push the remote refused because another line moved that branch
        // first is not a failed row: the commits are already here, and the
        // fix is fetch, rebase and push again. Queue one retry row after this
        // one on the same line; a retry row that loses the race again is said
        // in a notice rather than chained without end.
        if let Some(reason) = self
            .tools
            .as_ref()
            .and_then(|tools| tools.push_rejected().map(str::to_string))
        {
            let settles_itself = self
                .queue
                .get(id)
                .is_some_and(|node| node.resolve || node.oneshot.is_some());
            let said = if settles_itself {
                format!(
                    "git: push was rejected ({reason}); this row already settles itself, so no retry row is opened"
                )
            } else {
                let title = format!(
                    "Retry the rejected push: the remote moved while this line worked; fetch the remote branch, rebase this branch onto it, and push again ({reason})"
                );
                match self.queue.resolve_after(id, title) {
                    Ok((next, _)) => {
                        let serial = self.queue.get(next).map(|node| node.serial).unwrap_or(0);
                        format!(
                            "git: push was rejected ({reason}); queued retry row #{serial} after this one"
                        )
                    }
                    Err(e) => format!(
                        "git: push was rejected ({reason}); the retry row was refused ({e})"
                    ),
                }
            };
            let _ = self.queue.notice_topic(id, 0, said);
        }
        Ok(())
    }

    /// How many commits this row left on its line's branch, counted in git
    /// rather than in the tools: a row that commits in a shell makes the same
    /// commit as one that calls the commit tool, and the line's branch is the
    /// record of it. A linked worktree is a line of its own whose work is
    /// merged back; the default line already is the current branch and has
    /// nothing to merge.
    pub(crate) fn count_row_commits(&self, id: NodeId, line: &pearl_core::Line, gained: u32) {
        if gained == 0 {
            return;
        }
        let _ = self.queue.commits_to(id, Some(gained));
        if line.is_workline() && line.has_linked_worktree() {
            self.queue.request_merge(line.id);
        }
    }

    /// Tell the surface which submodule this row's line is working in, from
    /// the paths the row has written so far.
    pub(crate) fn name_topic_work(&self, id: NodeId) {
        let Some(line) = self.queue.line_of(id).and_then(|lid| self.queue.line(lid)) else {
            return;
        };
        let Some(tools) = self.tools.as_ref() else {
            return;
        };
        let workspace = self.queue.get(id).and_then(|node| node.workspace);
        let root: &Path = match workspace.as_deref().filter(|root| !root.is_empty()) {
            Some(root) => Path::new(root),
            None if !line.checkout().is_empty() => Path::new(line.checkout()),
            None => Path::new(&line.repo),
        };
        if root.as_os_str().is_empty() {
            return;
        }
        let paths = tools.paths_of(&id.to_string());
        pearl_git::worktree::remember_worktree_label_from_paths(
            root,
            Path::new(&line.repo),
            &paths,
        );
    }

    pub(crate) fn keep_facts(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let changed = self
            .tools
            .as_ref()
            .map(|tools| tools.paths_of(&id.to_string()))
            .unwrap_or_default();
        self.queue.changed_to(id, changed)?;
        let commits = self
            .tools
            .as_ref()
            .and_then(|t| t.commits_of(&id.to_string()));
        self.queue.commits_to(id, commits)?;
        Ok(())
    }

    /// A row that has answered is a question and an answer to whoever reads
    /// the conversation next; the rounds between them were the working, and
    /// they say how the answer was reached. Nothing asks again once it has
    /// been reached, but the window carries them into every request of every
    /// row after it, and the endpoint charges for them again each time. On
    /// this repository's own log a ten-row session spent nine tenths of its
    /// prompt on work that had already been read as a conclusion -- the
    /// largest single cost the loop has, and the one nothing was watching.
    ///
    /// The log keeps every round, so this is a projection and not a rewrite
    /// (ADR 7): the conversation gets shorter, the record does not. A row still
    /// in hand is left whole, and so is one the human has held or one that ran
    /// out of rounds: those are waiting for an answer that is still unwritten,
    /// and their rounds are what that answer will be made of.
    pub(crate) fn close_the_row(&mut self, id: NodeId) -> Result<(), RunnerError> {
        let Some(row) = self.queue.get(id) else {
            // The human dropped the row while it was the last one this runner
            // held. Nothing can read its cache watch or picture marks again.
            self.forget(id);
            return Ok(());
        };
        if !matches!(
            row.state,
            NodeState::Done | NodeState::Failed | NodeState::Cancelled
        ) {
            return Ok(());
        }
        let stopped = match row.state {
            NodeState::Failed => row.error.clone(),
            NodeState::Cancelled => Some(String::from("the human stopped it")),
            _ => None,
        };
        self.queue
            .leave(id, facts::handover(&row, stopped.as_deref()))?;
        // A settled row's spend notices, cache watch and picture marks belong
        // to that run. A retry starts a new run and must not inherit them; a
        // row the human drops must not leave a map entry behind for the life
        // of the process.
        self.forget(id);
        Ok(())
    }

    /// Drop the per-row runner bookkeeping. Called once a row has settled or
    /// vanished, so a long-lived runner does not grow with every row ever run.
    pub(crate) fn forget(&mut self, id: NodeId) {
        self.row_oneshot = None;
        self.spend_told.remove(&id);
        self.cache.remove(&id);
        self.images_logged.remove(&id);
    }

    /// Write the rounds this task has been billed for and the log has not
    /// seen. The bill is the round's own, and the round is over once its
    /// tools have run: that is why it is written here and not when the model
    /// answers.
    pub(crate) fn log_bills(&mut self, id: NodeId) -> Result<(), RunnerError> {
        for bill in self.queue.bills_since(id, self.billed) {
            let bill =
                serde_json::to_string(&bill).map_err(|e| RunnerError::Record(e.to_string()))?;
            self.store.append(EntryRole::Bill, bill)?;
            self.billed += 1;
        }
        Ok(())
    }

    /// The contract a row gets when it works in a different tree from the one
    /// the launch ground described. The launch walk stops at a nested checkout,
    /// so a submodule row's AGENTS.md is not in System; a worktree row's words
    /// are the same as the launch tree's and must not be paid for twice.
    pub(crate) fn row_contract(&mut self, row_root: &Path) -> String {
        let Some(launch) = self.root.clone() else {
            return String::new();
        };
        if row_root == launch.as_path() {
            return String::new();
        }
        if self.launch_tree.is_none() {
            self.launch_tree = Some(pearl_instructions::block_for(None, &launch));
            self.launch_skills = Some(pearl_skills::names_block_for(None, &launch));
        }
        let launch_tree = self.launch_tree.as_deref().unwrap_or("");
        let launch_skills = self.launch_skills.as_deref().unwrap_or("");
        let tree = pearl_instructions::block_for(None, row_root);
        let skills = pearl_skills::names_block_for(None, row_root);
        if tree == launch_tree && skills == launch_skills {
            return String::new();
        }
        let mut note = format!(
            "This row works in {}, a different tree from the launch root. The words below are this tree's own and are part of the task.",
            pearl_core::paths::display_path(row_root)
        );
        if tree != launch_tree {
            note.push_str(&tree);
        }
        if skills != launch_skills {
            note.push_str(&skills);
        }
        note
    }
}
