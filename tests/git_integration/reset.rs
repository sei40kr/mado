use mado::git::op::{Op, ResetMode};

use crate::common::{linear, rev};

fn reset(mode: ResetMode) -> Op {
    Op::Reset {
        mode,
        to: rev("HEAD~1"),
    }
}

#[test]
fn mixed_moves_head_and_the_index() {
    let repo = linear();

    repo.run_ok(&reset(ResetMode::Mixed));

    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert_eq!(repo.status(), ["?? b.txt"]);
}

#[test]
fn soft_moves_head_only() {
    let repo = linear();

    repo.run_ok(&reset(ResetMode::Soft));

    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert_eq!(repo.status(), ["A  b.txt"]);
}

#[test]
fn hard_moves_head_and_drops_every_change() {
    let repo = linear().file("a.txt", "dirty\n");

    repo.run_ok(&reset(ResetMode::Hard));

    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert!(repo.status().is_empty());
    assert!(!repo.exists("b.txt"));
    assert_eq!(repo.read("a.txt"), "one\n");
}

#[test]
fn keep_moves_head_and_keeps_uncommitted_changes() {
    let repo = linear().file("a.txt", "dirty\n");

    repo.run_ok(&reset(ResetMode::Keep));

    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert!(!repo.exists("b.txt"));
    assert_eq!(repo.read("a.txt"), "dirty\n");
}

#[test]
fn keep_refuses_to_overwrite_a_changed_file() {
    let repo = linear().file("b.txt", "dirty\n");
    let head = repo.id("HEAD");

    assert!(!repo.run(&reset(ResetMode::Keep)).ok());

    assert_eq!(repo.id("HEAD"), head);
    assert_eq!(repo.read("b.txt"), "dirty\n");
}

#[test]
fn index_resets_only_the_index() {
    let repo = linear();
    let head = repo.id("HEAD");

    repo.run_ok(&reset(ResetMode::Index));

    assert_eq!(repo.id("HEAD"), head);
    assert_eq!(repo.status(), ["D  b.txt", "?? b.txt"]);
}

#[test]
fn worktree_resets_only_the_worktree() {
    let repo = linear();
    let head = repo.id("HEAD");

    repo.run_ok(&reset(ResetMode::Worktree));

    assert_eq!(repo.id("HEAD"), head);
    assert!(!repo.exists("b.txt"));
    assert_eq!(repo.status(), [" D b.txt"]);
}
