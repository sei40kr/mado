use mado::git::Git;
use mado::git::op::{ApplyTo, Op};
use mado::git::patch::{LineOp, hunk_patch, line_patch};
use mado::git::types::StatusSnapshot;

use crate::common::{Repo, rev};

fn snapshot(repo: &Repo) -> StatusSnapshot {
    repo.cli().snapshot().unwrap()
}

fn apply(patch: String, to: ApplyTo, reverse: bool) -> Op {
    Op::Apply { patch, to, reverse }
}

/// `a.txt` gains two lines, `alpha` and `beta`, in one unstaged hunk.
fn two_added_lines() -> Repo {
    Repo::init()
        .commit("a.txt", "one\ntwo\n", "init")
        .file("a.txt", "one\nalpha\nbeta\ntwo\n")
}

#[test]
fn a_hunk_stages_and_unstages_through_the_index() {
    let repo = Repo::init()
        .commit("a.txt", "one\ntwo\nthree\n", "init")
        .file("a.txt", "one\nTWO\nthree\n");

    let snap = snapshot(&repo);
    let fd = &snap.unstaged[0];
    repo.run_ok(&apply(hunk_patch(fd, &fd.hunks[0]), ApplyTo::Index, false));

    assert_eq!(repo.status(), ["M  a.txt"]);

    let snap = snapshot(&repo);
    let fd = &snap.staged[0];
    repo.run_ok(&apply(hunk_patch(fd, &fd.hunks[0]), ApplyTo::Index, true));

    assert_eq!(repo.status(), [" M a.txt"]);
    assert_eq!(repo.read("a.txt"), "one\nTWO\nthree\n");
}

#[test]
fn one_line_of_a_hunk_stages_alone() {
    let repo = two_added_lines();

    let snap = snapshot(&repo);
    let (fd, hunk) = (&snap.unstaged[0], &snap.unstaged[0].hunks[0]);
    let alpha = hunk.lines.iter().position(|l| l == "+alpha").unwrap();
    let patch = line_patch(fd, hunk, alpha, LineOp::Stage).unwrap();
    repo.run_ok(&apply(patch, ApplyTo::Index, false));

    assert_eq!(repo.show("", "a.txt"), "one\nalpha\ntwo\n");
    assert_eq!(repo.read("a.txt"), "one\nalpha\nbeta\ntwo\n");
}

#[test]
fn one_line_of_a_staged_hunk_unstages_alone() {
    let repo = two_added_lines().git(&["add", "a.txt"]);

    let snap = snapshot(&repo);
    let (fd, hunk) = (&snap.staged[0], &snap.staged[0].hunks[0]);
    let alpha = hunk.lines.iter().position(|l| l == "+alpha").unwrap();
    let patch = line_patch(fd, hunk, alpha, LineOp::Unstage).unwrap();
    repo.run_ok(&apply(patch, ApplyTo::Index, true));

    assert_eq!(repo.show("", "a.txt"), "one\nbeta\ntwo\n");
    assert_eq!(repo.read("a.txt"), "one\nalpha\nbeta\ntwo\n");
}

#[test]
fn a_reversed_hunk_discards_it_from_the_worktree() {
    let repo = two_added_lines();

    let snap = snapshot(&repo);
    let fd = &snap.unstaged[0];
    repo.run_ok(&apply(
        hunk_patch(fd, &fd.hunks[0]),
        ApplyTo::Worktree,
        true,
    ));

    assert_eq!(repo.read("a.txt"), "one\ntwo\n");
    assert!(repo.status().is_empty());
}

#[test]
fn a_committed_hunk_applies_to_the_worktree_only() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["checkout", "-q", "-b", "topic"])
        .commit("a.txt", "one\ntwo\n", "topic change")
        .git(&["checkout", "-q", "main"]);

    let view = repo.cli().revision(&rev("topic")).unwrap();
    let fd = &view.files[0];
    repo.run_ok(&apply(
        hunk_patch(fd, &fd.hunks[0]),
        ApplyTo::Worktree,
        false,
    ));

    assert_eq!(repo.read("a.txt"), "one\ntwo\n");
    assert_eq!(repo.status(), [" M a.txt"]);
}
