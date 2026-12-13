use mado::git::Git;
use mado::git::op::{
    Commit, CommitKind, CommitOptions, FastForward, Merge, MergeKind, MergeOptions, Op,
};
use mado::git::types::RepoState;

use crate::common::{Repo, conflicting, forked, rev};

fn merge(kind: MergeKind, ff: FastForward) -> Op {
    Op::Merge(Merge {
        rev: rev("topic"),
        kind,
        options: MergeOptions {
            ff,
            ..Default::default()
        },
    })
}

/// `topic` is one commit ahead of `main`, which is checked out.
fn behind() -> Repo {
    Repo::init()
        .commit("base.txt", "base\n", "base")
        .git(&["branch", "topic"])
        .git(&["checkout", "-q", "topic"])
        .commit("t.txt", "topic\n", "topic change")
        .git(&["checkout", "-q", "main"])
}

fn state(repo: &Repo) -> Option<RepoState> {
    repo.cli().snapshot().unwrap().state
}

#[test]
fn commit_records_a_merge_without_an_editor() {
    let repo = forked();
    let main = repo.id("main");

    repo.run_ok(&merge(MergeKind::Commit, FastForward::Allow));

    assert_eq!(repo.parents("HEAD"), [main, repo.id("topic")]);
    assert_eq!(repo.subjects("HEAD")[0], "Merge branch 'topic'");
    assert!(repo.exists("t.txt"));
}

#[test]
fn commit_fast_forwards_when_it_can() {
    let repo = behind();

    repo.run_ok(&merge(MergeKind::Commit, FastForward::Allow));

    assert_eq!(repo.id("main"), repo.id("topic"));
}

#[test]
fn ff_only_fast_forwards() {
    let repo = behind();

    repo.run_ok(&merge(MergeKind::Commit, FastForward::Only));

    assert_eq!(repo.id("main"), repo.id("topic"));
}

#[test]
fn ff_only_refuses_diverged_branches() {
    let repo = forked();
    let main = repo.id("main");

    assert!(!repo.run(&merge(MergeKind::Commit, FastForward::Only)).ok());

    assert_eq!(repo.id("main"), main);
    assert_eq!(state(&repo), None);
}

#[test]
fn never_fast_forward_records_a_merge_commit() {
    let repo = behind();

    repo.run_ok(&merge(MergeKind::Commit, FastForward::Never));

    assert_eq!(repo.parents("HEAD").len(), 2);
}

#[test]
fn edit_takes_the_message_from_the_editor() {
    let repo = forked().editor_writes("bring in topic");

    repo.run_ok(&merge(MergeKind::Edit, FastForward::Allow));

    assert_eq!(repo.subjects("HEAD")[0], "bring in topic");
    assert_eq!(repo.parents("HEAD").len(), 2);
}

#[test]
fn squash_stages_the_changes_without_merging() {
    let repo = forked();
    let main = repo.id("main");

    repo.run_ok(&merge(MergeKind::Squash, FastForward::Allow));

    assert_eq!(repo.id("HEAD"), main);
    assert_eq!(repo.status(), ["A  t.txt"]);
    assert_eq!(state(&repo), None);
}

#[test]
fn no_commit_stops_before_a_real_merge_that_committing_concludes() {
    let repo = behind().editor_accepts();
    let main = repo.id("main");

    // Fast-forward allowed, yet it stops for a merge commit.
    repo.run_ok(&merge(MergeKind::NoCommit, FastForward::Allow));

    assert_eq!(repo.id("HEAD"), main);
    assert_eq!(state(&repo), Some(RepoState::Merging));
    assert_eq!(repo.status(), ["A  t.txt"]);

    repo.run_ok(&Op::Commit(Commit {
        kind: CommitKind::New,
        options: CommitOptions::default(),
    }));

    assert_eq!(repo.parents("HEAD"), [main, repo.id("topic")]);
    assert_eq!(state(&repo), None);
}

#[test]
fn abort_after_a_conflict_restores_the_branch() {
    let repo = conflicting();
    let main = repo.id("main");

    assert!(!repo.run(&merge(MergeKind::Commit, FastForward::Allow)).ok());
    let snap = repo.cli().snapshot().unwrap();
    assert_eq!(snap.state, Some(RepoState::Merging));
    assert_eq!(snap.unmerged, ["a.txt"]);

    repo.run_ok(&Op::MergeAbort);

    assert_eq!(state(&repo), None);
    assert_eq!(repo.id("HEAD"), main);
    assert_eq!(repo.read("a.txt"), "main\n");
    assert!(repo.status().is_empty());
}
