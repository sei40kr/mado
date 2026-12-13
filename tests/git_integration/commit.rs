use mado::git::op::{Commit, CommitKind, CommitOptions, Op};

use crate::common::{Repo, linear, rev};

fn commit(kind: CommitKind, options: CommitOptions) -> Op {
    Op::Commit(Commit { kind, options })
}

/// `linear` with a fix to `a.txt` staged.
fn staged_fix() -> Repo {
    linear().file("a.txt", "fixed\n").git(&["add", "a.txt"])
}

#[test]
fn new_takes_its_message_from_the_editor() {
    let repo = staged_fix().editor_writes("fix a");

    repo.run_ok(&commit(CommitKind::New, CommitOptions::default()));

    assert_eq!(repo.subjects("HEAD"), ["fix a", "add b", "add a", "base"]);
    assert!(repo.status().is_empty());
}

#[test]
fn amend_rewrites_the_message_of_head() {
    let repo = linear().editor_writes("add b, reworded");

    repo.run_ok(&commit(CommitKind::Amend, CommitOptions::default()));

    assert_eq!(repo.subjects("HEAD"), ["add b, reworded", "add a", "base"]);
}

#[test]
fn extend_folds_staged_changes_into_head_keeping_its_message() {
    let repo = staged_fix();

    repo.run_ok(&commit(CommitKind::Extend, CommitOptions::default()));

    assert_eq!(repo.subjects("HEAD"), ["add b", "add a", "base"]);
    assert_eq!(repo.show("HEAD", "a.txt"), "fixed\n");
    assert!(repo.status().is_empty());
}

#[test]
fn fixup_commits_a_marker_for_the_target() {
    let repo = staged_fix();

    repo.run_ok(&commit(
        CommitKind::Fixup(rev("HEAD~1")),
        CommitOptions::default(),
    ));

    assert_eq!(
        repo.subjects("HEAD"),
        ["fixup! add a", "add b", "add a", "base"]
    );
}

#[test]
fn squash_commits_a_marker_without_an_editor() {
    let repo = staged_fix();

    repo.run_ok(&commit(
        CommitKind::Squash(rev("HEAD~1")),
        CommitOptions::default(),
    ));

    assert_eq!(
        repo.subjects("HEAD"),
        ["squash! add a", "add b", "add a", "base"]
    );
}

#[test]
fn all_commits_tracked_changes_that_were_not_staged() {
    let repo = linear().file("a.txt", "fixed\n").file("new.txt", "new\n");

    repo.run_ok(&commit(
        CommitKind::Extend,
        CommitOptions {
            all: true,
            ..Default::default()
        },
    ));

    assert_eq!(repo.show("HEAD", "a.txt"), "fixed\n");
    assert_eq!(repo.status(), ["?? new.txt"]);
}

#[test]
fn allow_empty_commits_with_nothing_staged() {
    let repo = linear().editor_writes("empty");

    let refused = repo.run(&commit(CommitKind::New, CommitOptions::default()));
    assert!(!refused.ok());
    repo.run_ok(&commit(
        CommitKind::New,
        CommitOptions {
            allow_empty: true,
            ..Default::default()
        },
    ));

    assert_eq!(repo.subjects("HEAD"), ["empty", "add b", "add a", "base"]);
}

#[test]
fn signoff_adds_the_trailer() {
    // Extend opens no editor, which would own the whole message.
    let repo = linear();

    repo.run_ok(&commit(
        CommitKind::Extend,
        CommitOptions {
            signoff: true,
            ..Default::default()
        },
    ));

    assert_eq!(
        repo.message("HEAD"),
        "add b\n\nSigned-off-by: Test User <test@example.com>"
    );
}

#[test]
fn no_verify_skips_a_refusing_pre_commit_hook() {
    let repo = staged_fix().hook("pre-commit", "#!/bin/sh\nexit 1\n");

    let refused = repo.run(&commit(CommitKind::Extend, CommitOptions::default()));
    assert!(!refused.ok());
    assert_eq!(repo.show("HEAD", "a.txt"), "one\n");

    repo.run_ok(&commit(
        CommitKind::Extend,
        CommitOptions {
            no_verify: true,
            ..Default::default()
        },
    ));
    assert_eq!(repo.show("HEAD", "a.txt"), "fixed\n");
}
