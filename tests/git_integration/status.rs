use mado::git::Git;
use mado::git::types::{RepoState, StatusSnapshot};

use crate::common::{Repo, conflicting};

fn snapshot(repo: &Repo) -> StatusSnapshot {
    repo.cli().snapshot().unwrap()
}

#[test]
fn fresh_repo_with_a_staged_file() {
    let repo = Repo::init().file("a.txt", "hello\n").git(&["add", "a.txt"]);

    // Unborn branch: the staged diff must fall back to the empty tree.
    let snap = snapshot(&repo);

    assert_eq!(snap.branch.head.as_deref(), Some("main"));
    assert!(snap.branch.oid.is_none());
    assert_eq!(snap.staged.len(), 1);
    assert!(snap.staged[0].is_new);
    assert_eq!(snap.staged[0].path, "a.txt");
    assert!(snap.recent.is_empty());
    assert!(snap.head_summary.is_none());
}

#[test]
fn untracked_and_unstaged() {
    let repo = Repo::init()
        .commit("a.txt", "one\ntwo\nthree\n", "init")
        .file("a.txt", "one\nTWO\nthree\n")
        .file("new.txt", "x\n");

    let snap = snapshot(&repo);

    assert_eq!(snap.branch.head.as_deref(), Some("main"));
    assert_eq!(snap.branch.oid.as_deref(), Some(repo.id("HEAD").as_str()));
    assert_eq!(snap.untracked, ["new.txt"]);
    assert_eq!(snap.unstaged.len(), 1);
    assert_eq!(
        snap.unstaged[0].hunks[0].lines,
        [" one", "-two", "+TWO", " three"]
    );
    assert!(snap.staged.is_empty());
    assert_eq!(
        snap.head_summary,
        Some(repo.out(&["log", "-1", "--format=%h %s"]))
    );
    assert_eq!(snap.recent.len(), 1);
}

#[test]
fn detached_head() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "one")
        .commit("a.txt", "two\n", "two")
        .git(&["checkout", "-q", "--detach", "HEAD~1"]);

    let snap = snapshot(&repo);

    assert!(snap.branch.detached);
    assert_eq!(snap.branch.head, None);
    assert_eq!(snap.branch.oid, Some(repo.id("HEAD")));
}

#[test]
fn upstream_ahead_and_behind() {
    let remote = Repo::bare();
    let theirs = Repo::clone_of(&remote)
        .commit("base.txt", "base\n", "base")
        .git(&["push", "-q", "origin", "main"]);
    let repo = Repo::clone_of(&remote).commit("mine.txt", "mine\n", "mine");
    theirs
        .commit("theirs.txt", "theirs\n", "theirs")
        .git(&["push", "-q", "origin", "main"]);
    let repo = repo.git(&["fetch", "-q", "origin"]);

    let snap = snapshot(&repo);

    assert_eq!(snap.branch.upstream.as_deref(), Some("origin/main"));
    assert_eq!((snap.branch.ahead, snap.branch.behind), (1, 1));
}

#[test]
fn push_target_and_latest_tag() {
    let remote = Repo::bare();
    let repo = Repo::clone_of(&remote)
        .commit("base.txt", "base\n", "base")
        .git(&["push", "-q", "-u", "origin", "main"])
        .git(&["tag", "v0.1.0-rc-1"])
        .commit("mine.txt", "mine\n", "mine")
        .commit("more.txt", "more\n", "more");

    let snap = snapshot(&repo);

    let push = snap.push.expect("main pushes to origin/main");
    assert_eq!((push.name.as_str(), push.ahead), ("origin/main", 2));
    let tag = snap.tag.expect("HEAD descends from the tag");
    assert_eq!((tag.name.as_str(), tag.ahead), ("v0.1.0-rc-1", 2));
}

#[test]
fn no_push_target_or_tag_reads_as_none() {
    let snap = snapshot(&Repo::init().commit("a.txt", "a\n", "base"));

    assert_eq!(snap.push, None);
    assert_eq!(snap.tag, None);
}

#[test]
fn stashes_newest_first() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("a.txt", "first\n")
        .git(&["stash", "push", "-q", "-m", "first"])
        .file("a.txt", "second\n")
        .git(&["stash", "push", "-q", "-m", "second"]);

    let snap = snapshot(&repo);

    let stashes: Vec<_> = snap
        .stashes
        .iter()
        .map(|s| (s.index, s.message.as_str()))
        .collect();
    assert_eq!(stashes, [(0, "On main: second"), (1, "On main: first")]);
}

#[test]
fn a_clean_repo_is_in_no_state() {
    let repo = Repo::init().commit("a.txt", "one\n", "base");

    assert_eq!(snapshot(&repo).state, None);
}

#[test]
fn a_stopped_rebase_reads_as_rebasing() {
    let repo = conflicting()
        .git(&["checkout", "-q", "topic"])
        .stopped(&["rebase", "main"]);

    let snap = snapshot(&repo);

    assert_eq!(snap.state, Some(RepoState::Rebasing));
    assert_eq!(snap.unmerged, ["a.txt"]);
}

#[test]
fn a_stopped_merge_reads_as_merging() {
    let repo = conflicting().stopped(&["merge", "--no-edit", "topic"]);

    let snap = snapshot(&repo);

    assert_eq!(snap.state, Some(RepoState::Merging));
    assert_eq!(snap.unmerged, ["a.txt"]);
}

#[test]
fn a_stopped_cherry_pick_reads_as_cherry_picking() {
    let repo = conflicting().stopped(&["cherry-pick", "topic"]);

    let snap = snapshot(&repo);

    assert_eq!(snap.state, Some(RepoState::CherryPicking));
    assert_eq!(snap.unmerged, ["a.txt"]);
}

#[test]
fn a_stopped_revert_reads_as_reverting() {
    let repo = Repo::init()
        .commit("a.txt", "base\n", "base")
        .commit("a.txt", "one\n", "one")
        .commit("a.txt", "two\n", "two")
        .stopped(&["revert", "--no-edit", "HEAD~1"]);

    let snap = snapshot(&repo);

    assert_eq!(snap.state, Some(RepoState::Reverting));
    assert_eq!(snap.unmerged, ["a.txt"]);
}

#[test]
fn a_bisect_reads_as_bisecting() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["bisect", "start"]);

    assert_eq!(snapshot(&repo).state, Some(RepoState::Bisecting));
}
