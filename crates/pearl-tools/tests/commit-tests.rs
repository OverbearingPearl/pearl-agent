//! Stories for committing a worktree whole, and for the sync and merge that
//! carry a topic's branch to and from the main line.

use pearl_tools::worktree::{
    CommitOutcome, DropCheck, MergeOutcome, SyncOutcome, TopicCommits, active_repos,
    cached_worktree_label, check_drop, commit_topic, commit_worktree, ensure_worktree, head_sha,
    merge_into_main, remember_worktree_label_from_paths, remove_worktree, require, sync_from_main,
};
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

fn super_with_submodule() -> (TempDir, TempDir) {
    let child = TempDir::new().unwrap();
    git(child.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(child.path().join("a.txt"), "one").unwrap();
    git(child.path(), &["add", "a.txt"]);
    git(child.path(), &["commit", "-qm", "child base"]);

    let main = TempDir::new().unwrap();
    git(main.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(main.path().join("root.txt"), "root").unwrap();
    git(main.path(), &["add", "root.txt"]);
    git(main.path(), &["commit", "-qm", "root base"]);
    git(
        main.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            child.path().to_str().unwrap(),
            "agent",
        ],
    );
    git(main.path(), &["commit", "-qm", "add agent"]);
    (main, child)
}

fn porcelain(dir: &Path) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(out.status.success(), "git status failed");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[rstest]
fn given_a_superproject_with_an_initialized_submodule_when_a_worktree_is_cut_then_the_submodule_is_checked_out_in_it()
 {
    let (main, _child) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-sub", repo.current_head().as_deref()).unwrap();

    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/a.txt")).unwrap(),
        "one",
        "the topic worktree left its submodule directory empty"
    );
    assert!(
        porcelain(&wt.root).is_empty(),
        "the populated submodule dirtied the topic worktree: {}",
        porcelain(&wt.root)
    );
    assert!(
        porcelain(main.path()).is_empty(),
        "cutting the topic worktree dirtied the main tree: {}",
        porcelain(main.path())
    );
}

#[rstest]
#[cfg(unix)]
fn given_a_submodule_shaped_repository_with_a_submodule_when_a_worktree_is_cut_then_the_inner_submodule_is_checked_out()
 {
    let (main, _child) = super_with_submodule();
    // Shape the main repository like a submodule checkout: the working tree is
    // here and the repository lives outside it, the layout that put topic
    // worktrees under the superproject's .git/modules/... .
    let home = TempDir::new().unwrap();
    let tree = home.path().join("tree");
    let gitdir = home.path().join("stored-git-dir");
    let init = Command::new("git")
        .args(["init", "-q", "-b", "main", "--separate-git-dir"])
        .arg(&gitdir)
        .arg(&tree)
        .status()
        .unwrap();
    assert!(init.success(), "git init --separate-git-dir failed");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join("root.txt"), "root").unwrap();
    git(&tree, &["add", "root.txt"]);
    git(&tree, &["commit", "-qm", "root base"]);
    git(
        &tree,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            main.path().join("agent").to_str().unwrap(),
            "agent",
        ],
    );
    git(&tree, &["commit", "-qm", "add agent"]);

    let repo = require(&tree).unwrap();
    let wt = ensure_worktree(&repo, "topic-inside", repo.current_head().as_deref()).unwrap();

    assert!(
        wt.root.starts_with(
            std::fs::canonicalize(&repo.common_dir).unwrap_or(repo.common_dir.clone())
        ),
        "the worktree landed outside the repository's own git directory"
    );
    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/a.txt")).unwrap(),
        "one",
        "the worktree left the inner submodule empty"
    );
    let listed = pearl_sandbox::repository_dirs(&wt.root);
    let agent_gitdir = Command::new("git")
        .arg("-C")
        .arg(wt.root.join("agent"))
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .unwrap();
    let agent_gitdir = std::fs::canonicalize(
        String::from_utf8_lossy(&agent_gitdir.stdout)
            .trim()
            .to_string(),
    )
    .unwrap();
    assert!(
        listed.contains(&agent_gitdir),
        "the sandbox write root does not name the inner submodule's repository: {listed:?}"
    );
}

#[rstest]
fn given_a_change_inside_a_worktree_submodule_when_it_commits_and_merges_then_the_main_tree_carries_it()
 {
    let (main, _child) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-agent", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    std::fs::write(wt.root.join("agent/new.txt"), "new").unwrap();

    let done = commit_worktree(&wt.root, "topic: agent work").unwrap();
    let CommitOutcome::Committed { paths, .. } = done else {
        panic!("the worktree's submodule changes were not committed: {done:?}");
    };
    assert!(paths.contains(&String::from("agent")), "{paths:?}");
    assert!(porcelain(&wt.root).is_empty(), "{}", porcelain(&wt.root));

    let outcome = merge_into_main(&repo.root, &wt.branch).unwrap();
    assert_eq!(outcome, MergeOutcome::Merged);
    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/a.txt")).unwrap(),
        "two",
        "the merged submodule commit did not reach the main checkout"
    );
    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/new.txt")).unwrap(),
        "new"
    );
    assert!(
        porcelain(main.path()).is_empty(),
        "the merge left the main tree dirty: {}",
        porcelain(main.path())
    );
}

#[rstest]
fn given_the_main_line_moved_a_submodule_when_the_worktree_syncs_then_the_worktree_carries_it() {
    let (main, _child) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-sync", repo.current_head().as_deref()).unwrap();

    std::fs::write(main.path().join("agent/a.txt"), "main moved").unwrap();
    git(&main.path().join("agent"), &["add", "a.txt"]);
    git(
        &main.path().join("agent"),
        &["commit", "-qm", "agent moves"],
    );
    git(main.path(), &["add", "agent"]);
    git(main.path(), &["commit", "-qm", "main bumps agent"]);

    let outcome = sync_from_main(&wt.root, &repo.root).unwrap();
    assert_eq!(outcome, SyncOutcome::Merged);
    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/a.txt")).unwrap(),
        "main moved",
        "the synced worktree did not check out the submodule the main line records"
    );
    assert!(
        porcelain(&wt.root).is_empty(),
        "the sync left the worktree dirty: {}",
        porcelain(&wt.root)
    );
}

#[rstest]
fn given_a_fresh_topic_worktree_when_a_submodule_changes_then_active_repos_names_it() {
    let (main, _agent) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-active", repo.current_head().as_deref()).unwrap();
    assert!(
        active_repos(&wt.root, &repo.root, "topic-active").is_empty(),
        "a fresh topic named a submodule before any work was done"
    );
    let fresh = cached_worktree_label(&wt.root, &repo.root);
    assert_ne!(fresh, "agent", "a fresh topic named a submodule");

    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    assert_eq!(
        active_repos(&wt.root, &repo.root, "topic-active"),
        vec![String::from("agent")],
        "the dirty submodule was not named as active"
    );
    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-active", "topic: edit").unwrap()
    else {
        panic!("the submodule change reported conflicts");
    };
    assert_eq!(commits.len(), 1);
    assert_eq!(
        active_repos(&wt.root, &repo.root, "topic-active"),
        vec![String::from("agent")],
        "the committed submodule was not named as active"
    );
    assert_eq!(
        cached_worktree_label(&wt.root, &repo.root),
        "agent",
        "the rendered label did not pick up the committed submodule"
    );
}

#[rstest]
fn given_a_submodule_commit_made_by_hand_when_the_topic_commits_then_the_branch_is_still_queued_for_merge()
 {
    let (main, _agent) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-hand", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    let sub = wt.root.join("agent");
    git(&sub, &["add", "a.txt"]);
    git(&sub, &["commit", "-qm", "Manual change"]);

    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-hand", "topic: row").unwrap()
    else {
        panic!("the topic reported conflicts");
    };
    assert_eq!(
        commits.len(),
        1,
        "a commit made by hand on the submodule's topic branch was not queued for merge"
    );
    assert!(commits[0].repo.ends_with("agent"));
    assert!(commits[0].paths.contains(&String::from("a.txt")));
    let target = require(&commits[0].repo).unwrap();
    assert_eq!(
        merge_into_main(&target.root, &commits[0].branch).unwrap(),
        MergeOutcome::Merged
    );
    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/a.txt")).unwrap(),
        "two"
    );
}

#[rstest]
fn given_the_main_checkout_changed_the_same_file_after_the_topic_started_when_it_merges_then_both_edits_land()
 {
    let (main, _agent) = super_with_submodule();
    let sub = main.path().join("agent");
    let lines: String = (1..=10).map(|n| format!("{n}\n")).collect();
    std::fs::write(sub.join("b.txt"), &lines).unwrap();
    git(&sub, &["add", "b.txt"]);
    git(&sub, &["commit", "-qm", "add b"]);
    // The main submodule is dirty when the topic starts.
    std::fs::write(sub.join("a.txt"), "two").unwrap();

    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-concurrent", repo.current_head().as_deref()).unwrap();
    let topic_sub = wt.root.join("agent");
    std::fs::write(
        topic_sub.join("b.txt"),
        lines.replacen("1\n", "topic-first\n", 1),
    )
    .unwrap();
    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-concurrent", "topic: edit top").unwrap()
    else {
        panic!("the topic reported conflicts");
    };
    assert_eq!(commits.len(), 1);

    // While the topic was open, the human also edited another line of b.txt.
    std::fs::write(sub.join("b.txt"), lines.replacen("10\n", "main-last\n", 1)).unwrap();

    let target = require(&commits[0].repo).unwrap();
    assert_eq!(
        merge_into_main(&target.root, &commits[0].branch).unwrap(),
        MergeOutcome::Merged
    );
    let merged = std::fs::read_to_string(sub.join("b.txt")).unwrap();
    assert!(merged.starts_with("topic-first\n"), "{merged}");
    assert!(merged.ends_with("main-last\n"), "{merged}");
    assert_eq!(std::fs::read_to_string(sub.join("a.txt")).unwrap(), "two");
    assert_eq!(
        porcelain(&sub).trim(),
        "M b.txt",
        "only the human's later edit should remain uncommitted"
    );
}

#[rstest]
#[cfg(unix)]
fn given_a_repository_whose_hook_rejects_non_ascii_subjects_when_a_topic_commits_then_it_lands() {
    let (main, _child) = super_with_submodule();
    let hook = Command::new("git")
        .arg("-C")
        .arg(main.path().join("agent"))
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "hooks/commit-msg",
        ])
        .output()
        .unwrap();
    let hook_path =
        std::path::PathBuf::from(String::from_utf8_lossy(&hook.stdout).trim().to_string());
    std::fs::create_dir_all(hook_path.parent().unwrap()).unwrap();
    std::fs::write(
        &hook_path,
        "#!/bin/sh\nsubject=$(sed -n '1p' \"$1\")\ncase \"$subject\" in [A-Z]*) ;; *) echo 'not capital' >&2; exit 1;; esac\ncase \"$subject\" in *:*) p=${subject%%:*}; case \"$p\" in *\\ *) ;; *) echo 'prefix' >&2; exit 1;; esac;; esac\nif printf %s \"$subject\" | LC_ALL=C grep -q '[^ -~]'; then echo 'non-ascii' >&2; exit 1; fi\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-hook", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    let rejected = commit_topic(
        &wt.root,
        &repo.root,
        "topic-hook",
        "流光: 在 pearl-agent worktree 提交 queue.rs 与 view.rs 这两处改动",
    );
    assert!(
        rejected.is_err(),
        "a repository hook rejection was silently bypassed"
    );
    // The model can correct the message and commit the staged work itself.
    git(
        &wt.root.join("agent"),
        &["commit", "-m", "Pearl-agent worktree queue.rs and view.rs"],
    );
    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-hook", "topic: row").unwrap()
    else {
        panic!("the topic reported conflicts");
    };
    assert_eq!(commits.len(), 1);
    let log = Command::new("git")
        .arg("-C")
        .arg(&commits[0].repo)
        .args(["log", "-1", "--format=%s", &commits[0].branch])
        .output()
        .unwrap();
    let subject = String::from_utf8_lossy(&log.stdout);
    assert_eq!(
        subject.trim(),
        "Pearl-agent worktree queue.rs and view.rs",
        "the corrected commit message did not survive"
    );
}

#[rstest]
fn given_a_topic_that_touches_two_submodules_when_it_commits_then_each_submodule_merges_into_its_own_repository()
 {
    let (main, _agent) = super_with_submodule();
    let chat = TempDir::new().unwrap();
    git(chat.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(chat.path().join("c.txt"), "c1").unwrap();
    git(chat.path(), &["add", "c.txt"]);
    git(chat.path(), &["commit", "-qm", "chat base"]);
    git(
        main.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            chat.path().to_str().unwrap(),
            "chat",
        ],
    );
    git(main.path(), &["commit", "-qm", "add chat"]);

    let repo = require(main.path()).unwrap();
    let rust_head = repo.current_head();
    let wt = ensure_worktree(&repo, "topic-multi", rust_head.as_deref()).unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    std::fs::write(wt.root.join("chat/c.txt"), "c2").unwrap();

    let TopicCommits::Committed(commits) = commit_topic(
        &wt.root,
        &repo.root,
        "topic-multi",
        "topic: work in two submodules",
    )
    .unwrap() else {
        panic!("the submodule changes reported conflicts");
    };
    assert_eq!(commits.len(), 2, "{commits:?}");
    for committed in &commits {
        let target = require(&committed.repo).unwrap();
        assert_eq!(
            merge_into_main(&target.root, &committed.branch).unwrap(),
            MergeOutcome::Merged
        );
    }

    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/a.txt")).unwrap(),
        "two"
    );
    assert_eq!(
        std::fs::read_to_string(main.path().join("chat/c.txt")).unwrap(),
        "c2"
    );
    assert_eq!(
        head_sha(&repo.root),
        rust_head,
        "submodule work was committed into the superproject's branch"
    );
}

#[rstest]
fn given_uncommitted_work_in_a_submodule_when_a_topic_edits_it_then_the_merge_lands_on_the_humans_files()
 {
    let (main, _agent) = super_with_submodule();
    std::fs::write(main.path().join("agent/a.txt"), "two").unwrap();
    std::fs::write(main.path().join("agent/new.txt"), "new").unwrap();

    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-dirty", repo.current_head().as_deref()).unwrap();
    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/a.txt")).unwrap(),
        "two",
        "the topic did not start from the submodule's uncommitted work"
    );
    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/new.txt")).unwrap(),
        "new"
    );

    std::fs::write(wt.root.join("agent/a.txt"), "three").unwrap();
    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-dirty", "topic: edit").unwrap()
    else {
        panic!("the submodule change reported conflicts");
    };
    assert_eq!(commits.len(), 1, "{commits:?}");
    let target = require(&commits[0].repo).unwrap();
    assert_eq!(
        merge_into_main(&target.root, &commits[0].branch).unwrap(),
        MergeOutcome::Merged
    );

    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/a.txt")).unwrap(),
        "three"
    );
    assert_eq!(
        std::fs::read_to_string(main.path().join("agent/new.txt")).unwrap(),
        "new"
    );
    assert!(
        porcelain(&main.path().join("agent")).is_empty(),
        "the merge left the human's submodule dirty: {}",
        porcelain(&main.path().join("agent"))
    );
    let branch = Command::new("git")
        .arg("-C")
        .arg(main.path().join("agent"))
        .args(["branch", "--show-current"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&branch.stdout).trim(),
        "main",
        "the merge detached the human's submodule branch"
    );
}

#[rstest]
fn given_committed_work_in_a_submodule_when_the_topic_is_checked_for_drop_then_it_waits_for_the_submodule_merge()
 {
    let (main, _agent) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-drop-sub", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    let TopicCommits::Committed(commits) =
        commit_topic(&wt.root, &repo.root, "topic-drop-sub", "topic: edit").unwrap()
    else {
        panic!("the submodule change reported conflicts");
    };
    assert_eq!(commits.len(), 1);

    assert_eq!(
        check_drop(&repo, &wt.root, &wt.branch),
        DropCheck::Unmerged,
        "the topic was ready to drop before its submodule work merged"
    );
    let target = require(&commits[0].repo).unwrap();
    merge_into_main(&target.root, &commits[0].branch).unwrap();
    assert_eq!(
        check_drop(&repo, &wt.root, &wt.branch),
        DropCheck::Ready,
        "the topic was not ready to drop after its submodule work merged"
    );
}

#[rstest]
#[cfg(unix)]
fn given_a_topic_worktree_with_a_submodule_when_a_confined_command_edits_and_commits_there_then_it_lands()
 {
    let (main, _child) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-sandbox", repo.current_head().as_deref()).unwrap();
    let root = wt.root.to_string_lossy().into_owned();
    let command = "printf two > agent/a.txt && cd agent \
         && git -c user.email=a@b -c user.name=a add a.txt \
         && git -c user.email=a@b -c user.name=a commit -qm sandbox-change";
    let mut child = pearl_sandbox::spawn(
        "sh",
        &[String::from("-c"), String::from(command)],
        pearl_sandbox::Policy::WorkspaceWrite,
        pearl_sandbox::Network::Loopback,
        &root,
        pearl_sandbox::Sink::None,
    )
    .expect("spawn");
    let code = child.wait_code().expect("wait");
    assert_eq!(
        code,
        Some(0),
        "a confined command could not edit and commit inside the worktree's submodule"
    );
    assert_eq!(
        std::fs::read_to_string(wt.root.join("agent/a.txt")).unwrap(),
        "two"
    );
    let log = Command::new("git")
        .arg("-C")
        .arg(wt.root.join("agent"))
        .args(["log", "--format=%s", "-1"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("sandbox-change"),
        "the submodule commit did not land: {}",
        String::from_utf8_lossy(&log.stderr)
    );
}

#[rstest]
fn given_a_worktree_with_a_checked_out_submodule_when_it_is_removed_then_the_submodule_worktree_goes_too()
 {
    let (main, _child) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-drop", repo.current_head().as_deref()).unwrap();
    let sub_wt = wt.root.join("agent");
    assert!(sub_wt.join("a.txt").exists());

    remove_worktree(&repo, &wt.root, &wt.branch);

    assert!(!wt.root.exists(), "the topic worktree was left behind");
    assert!(!sub_wt.exists(), "the submodule worktree was left behind");
    let out = Command::new("git")
        .arg("-C")
        .arg(main.path().join("agent"))
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    let listing = String::from_utf8_lossy(&out.stdout);
    assert!(
        !listing.contains(&sub_wt.to_string_lossy().to_string()),
        "a stale submodule worktree entry remained: {listing}"
    );
    let branches = Command::new("git")
        .arg("-C")
        .arg(main.path().join("agent"))
        .args([
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/pearl/topic",
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&branches.stdout).trim().is_empty(),
        "the topic branch survived in the submodule: {}",
        String::from_utf8_lossy(&branches.stdout)
    );
    let bases = Command::new("git")
        .arg("-C")
        .arg(main.path().join("agent"))
        .args(["for-each-ref", "--format=%(refname)", "refs/pearl"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&bases.stdout).trim().is_empty(),
        "the topic's base reference survived in the submodule: {}",
        String::from_utf8_lossy(&bases.stdout)
    );
    assert!(
        porcelain(main.path()).is_empty(),
        "{}",
        porcelain(main.path())
    );
}

#[rstest]
fn given_a_plain_directory_when_it_is_required_as_a_repository_then_it_is_refused() {
    let dir = TempDir::new().unwrap();
    let err = require(dir.path()).expect_err("a plain directory was accepted");
    assert!(
        err.to_string().contains("not a git repository"),
        "the refusal did not say why: {err}"
    );
}

#[rstest]
fn given_a_subdirectory_of_a_repository_when_it_is_required_as_a_repository_then_it_is_refused() {
    let dir = repo();
    let sub = dir.path().join("inside");
    std::fs::create_dir(&sub).unwrap();
    let err = require(&sub).expect_err("a subdirectory used its parent repository");
    assert!(
        err.to_string().contains("not a repository root"),
        "the refusal did not point at the real root: {err}"
    );
}

#[rstest]
fn given_a_topic_worktree_when_a_row_commits_then_every_change_lands_whole() {
    let dir = repo();
    let repo = require(dir.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-1", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("a.txt"), "changed").unwrap();
    std::fs::write(wt.root.join("new.txt"), "created").unwrap();

    let done = commit_worktree(&wt.root, "topic: work").unwrap();
    let CommitOutcome::Committed { head, paths } = done else {
        panic!("the worktree's changes were not committed: {done:?}");
    };
    assert!(paths.contains(&String::from("a.txt")), "{paths:?}");
    assert!(paths.contains(&String::from("new.txt")), "{paths:?}");
    assert_eq!(head_sha(&wt.root).as_deref(), Some(head.as_str()));
    let again = commit_worktree(&wt.root, "topic: nothing").unwrap();
    assert_eq!(again, CommitOutcome::Empty);
}

#[rstest]
fn given_a_topic_branch_when_it_is_merged_into_the_main_line_then_the_main_line_holds_the_work() {
    let dir = repo();
    let repo = require(dir.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-2", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("a.txt"), "topic work").unwrap();
    commit_worktree(&wt.root, "topic: change a").unwrap();

    let outcome = merge_into_main(&repo.root, &wt.branch).unwrap();
    assert_eq!(outcome, MergeOutcome::Merged);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "topic work"
    );
}

#[rstest]
fn given_the_main_line_moved_when_the_worktree_syncs_then_it_contains_the_main_commit() {
    let dir = repo();
    let repo = require(dir.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-3", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("topic.txt"), "topic").unwrap();
    commit_worktree(&wt.root, "topic: file").unwrap();

    std::fs::write(dir.path().join("main.txt"), "main").unwrap();
    git(dir.path(), &["add", "main.txt"]);
    git(dir.path(), &["commit", "-qm", "main moves"]);

    let outcome = sync_from_main(&wt.root, &repo.root).unwrap();
    assert_eq!(outcome, SyncOutcome::Merged);
    assert_eq!(
        std::fs::read_to_string(wt.root.join("main.txt")).unwrap(),
        "main"
    );
    assert!(wt.root.join("topic.txt").exists());
}

#[rstest]
fn given_both_sides_changed_one_line_when_the_worktree_syncs_then_the_conflict_is_named() {
    let dir = repo();
    let repo = require(dir.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-4", repo.current_head().as_deref()).unwrap();
    std::fs::write(wt.root.join("a.txt"), "topic side").unwrap();
    commit_worktree(&wt.root, "topic: change a").unwrap();
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "main changes a"]);

    let outcome = sync_from_main(&wt.root, &repo.root).unwrap();
    assert_eq!(outcome, SyncOutcome::Conflicts(vec![String::from("a.txt")]));
}

#[rstest]
fn given_a_tree_with_a_ci_subtree_when_a_worktree_is_cut_then_the_main_tree_stays_clean_and_the_worktree_carries_it()
 {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(dir.path().join("ci")).unwrap();
    std::fs::write(dir.path().join("ci/run-checks.sh"), "#!/bin/sh\nexit 0\n").unwrap();
    git(dir.path(), &["add", "ci/run-checks.sh"]);
    git(dir.path(), &["commit", "-qm", "install the ci subtree"]);
    let repo = require(dir.path()).unwrap();

    let wt = ensure_worktree(&repo, "topic-ci", repo.current_head().as_deref()).unwrap();
    assert!(wt.root.join("ci/run-checks.sh").exists());
    let status = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(
        status.status.success() && String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "the worktree polluted the main tree a subtree pull needs clean: {}",
        String::from_utf8_lossy(&status.stdout)
    );
    std::fs::write(wt.root.join("ci/run-checks.sh"), "#!/bin/sh\nexit 1\n").unwrap();
    commit_worktree(&wt.root, "topic: ci change").unwrap();
    let status = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(
        status.status.success() && String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "work in a topic worktree dirtied the main tree: {}",
        String::from_utf8_lossy(&status.stdout)
    );
}

#[rstest]
fn given_a_checkout_whose_git_dir_lives_outside_the_tree_when_required_then_worktrees_land_under_that_git_dir()
 {
    let home = TempDir::new().unwrap();
    let tree = home.path().join("submodule-tree");
    let gitdir = home.path().join("stored-git-dir");
    std::fs::create_dir_all(&tree).unwrap();
    let out = Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .arg("--separate-git-dir")
        .arg(&gitdir)
        .arg(&tree)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git init --separate-git-dir failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(tree.join("a.txt"), "base").unwrap();
    git(&tree, &["add", "a.txt"]);
    git(&tree, &["commit", "-qm", "base"]);

    let repo = require(&tree).expect("a submodule-shaped checkout was refused");
    assert_eq!(
        std::fs::canonicalize(&repo.root).unwrap(),
        std::fs::canonicalize(&tree).unwrap(),
        "the checkout used the wrong git root"
    );
    let wt = ensure_worktree(&repo, "topic-sub", repo.current_head().as_deref()).unwrap();
    assert!(
        wt.root.starts_with(
            std::fs::canonicalize(&repo.common_dir).unwrap_or(repo.common_dir.clone())
        ),
        "the worktree landed outside the repository's own git directory: {}",
        wt.root.display()
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&tree)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "the worktree appeared inside the working tree"
    );
}

#[rstest]
fn given_a_submodule_holding_only_a_pearl_run_when_a_worktree_is_cut_then_no_base_commit_carries_it()
 {
    let (main, _agent) = super_with_submodule();
    let sub = main.path().join("agent");
    let head = head_sha(&sub).unwrap();
    std::fs::write(sub.join("pearl-log.jsonl"), "{}\n").unwrap();
    std::fs::write(sub.join("pearl-log.lock"), "1\n").unwrap();
    std::fs::create_dir_all(sub.join(".pearl-children/one")).unwrap();
    std::fs::write(sub.join(".pearl-children/one/x"), "x").unwrap();

    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-run", repo.current_head().as_deref()).unwrap();
    let topic_sub = wt.root.join("agent");

    assert_eq!(
        head_sha(&topic_sub).as_deref(),
        Some(head.as_str()),
        "a Pearl run file became the topic's base commit"
    );
    assert!(
        !topic_sub.join("pearl-log.jsonl").exists(),
        "Pearl's own log was carried into the topic worktree"
    );
    assert!(
        porcelain(&sub).contains("pearl-log.jsonl"),
        "the human's run files were taken from the main checkout: {}",
        porcelain(&sub)
    );
}

#[rstest]
fn given_a_running_row_wrote_in_a_submodule_when_its_paths_are_named_then_the_topic_names_it() {
    let (main, _agent) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-paths", repo.current_head().as_deref()).unwrap();
    let fallback = Path::new(main.path())
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(cached_worktree_label(&wt.root, &repo.root), fallback);

    let named =
        remember_worktree_label_from_paths(&wt.root, &repo.root, &[String::from("agent/a.txt")]);
    assert_eq!(named.as_deref(), Some("agent"));
    assert_eq!(cached_worktree_label(&wt.root, &repo.root), "agent");

    assert_eq!(
        remember_worktree_label_from_paths(&wt.root, &repo.root, &[String::from("root.txt")]),
        None,
        "a path outside the submodules renamed the topic"
    );
    assert_eq!(
        cached_worktree_label(&wt.root, &repo.root),
        "agent",
        "a later path outside the submodules lost the name"
    );
}

#[rstest]
fn given_a_topic_named_a_submodule_when_a_probe_sees_nothing_then_the_name_stays() {
    let (main, _agent) = super_with_submodule();
    let repo = require(main.path()).unwrap();
    let wt = ensure_worktree(&repo, "topic-sticky", repo.current_head().as_deref()).unwrap();

    remember_worktree_label_from_paths(&wt.root, &repo.root, &[String::from("agent/a.txt")]);
    assert_eq!(cached_worktree_label(&wt.root, &repo.root), "agent");

    // Every prepare re-probes the worktree, and a topic whose work is already
    // committed has a clean tree with its head level with its base: the probe
    // answers with nothing. That answer must not take the name back -- the
    // row would wear the superproject's name again.
    pearl_tools::worktree::remember_worktree_label(&wt.root, &[], &repo.root);
    assert_eq!(
        cached_worktree_label(&wt.root, &repo.root),
        "agent",
        "an empty probe erased the submodule the topic was working in"
    );
    assert_eq!(
        remember_worktree_label_from_paths(&wt.root, &repo.root, &[String::from("agent/b.txt")])
            .as_deref(),
        Some("agent"),
        "the name was listed twice"
    );
}
