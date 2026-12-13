use mado::git::op::{Op, StashOp, StashWhat, Untracked};

use crate::common::Repo;

fn push(what: StashWhat, untracked: Untracked) -> Op {
    Op::Stash(StashOp::Push { what, untracked })
}

/// A staged change to `a.txt`, an unstaged one to `b.txt`, the untracked
/// `new.txt` and the ignored `x.log`.
fn dirty() -> Repo {
    Repo::init()
        .commit(".gitignore", "*.log\n", "ignore logs")
        .commit("a.txt", "one\n", "a")
        .commit("b.txt", "one\n", "b")
        .file("a.txt", "staged\n")
        .git(&["add", "a.txt"])
        .file("b.txt", "unstaged\n")
        .file("new.txt", "new\n")
        .file("x.log", "log\n")
}

#[test]
fn both_stashes_index_and_worktree_and_leaves_untracked_files() {
    let repo = dirty();

    repo.run_ok(&push(StashWhat::Both, Untracked::Leave));

    assert_eq!(repo.status(), ["?? new.txt"]);
    assert_eq!(repo.stash_count(), 1);
}

#[test]
fn include_untracked_stashes_new_files_too() {
    let repo = dirty();

    repo.run_ok(&push(StashWhat::Both, Untracked::Include));

    assert!(repo.status().is_empty());
    assert!(repo.exists("x.log"));
}

#[test]
fn all_stashes_ignored_files_too() {
    let repo = dirty();

    repo.run_ok(&push(StashWhat::Both, Untracked::All));

    assert!(repo.status().is_empty());
    assert!(!repo.exists("x.log"));
}

#[test]
fn index_stashes_only_what_is_staged() {
    let repo = dirty();

    repo.run_ok(&push(StashWhat::Index, Untracked::Include));

    assert_eq!(repo.read("a.txt"), "one\n");
    assert_eq!(repo.status(), [" M b.txt", "?? new.txt"]);
}

#[test]
fn keep_index_stashes_everything_and_leaves_the_index_applied() {
    let repo = dirty();

    repo.run_ok(&push(StashWhat::KeepIndex, Untracked::Leave));

    assert_eq!(repo.read("b.txt"), "one\n");
    assert_eq!(repo.status(), ["M  a.txt", "?? new.txt"]);
    assert_eq!(repo.stash_count(), 1);
}

/// Two stashes: `stash@{1}` changes `a.txt`, `stash@{0}` changes `b.txt`.
fn two_stashes() -> Repo {
    Repo::init()
        .commit("a.txt", "one\n", "a")
        .commit("b.txt", "one\n", "b")
        .file("a.txt", "older\n")
        .git(&["stash", "push", "-q"])
        .file("b.txt", "newer\n")
        .git(&["stash", "push", "-q"])
}

#[test]
fn apply_restores_the_stash_and_keeps_it() {
    let repo = two_stashes();

    repo.run_ok(&Op::Stash(StashOp::Apply(0)));

    assert_eq!(repo.read("b.txt"), "newer\n");
    assert_eq!(repo.stash_count(), 2);
}

#[test]
fn pop_restores_the_chosen_stash_and_drops_it() {
    let repo = two_stashes();

    repo.run_ok(&Op::Stash(StashOp::Pop(1)));

    assert_eq!(repo.read("a.txt"), "older\n");
    assert_eq!(repo.read("b.txt"), "one\n");
    assert_eq!(repo.stash_count(), 1);
}

#[test]
fn drop_discards_the_stash_without_applying_it() {
    let repo = two_stashes();

    repo.run_ok(&Op::Stash(StashOp::Drop(0)));

    assert!(repo.status().is_empty());
    assert_eq!(repo.stash_count(), 1);
    // The older one is left, now at the top.
    repo.run_ok(&Op::Stash(StashOp::Pop(0)));
    assert_eq!(repo.read("a.txt"), "older\n");
}
