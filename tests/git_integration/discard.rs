use mado::git::op::{Op, Pathspec};

use crate::common::Repo;

/// `a.txt` has a staged change and an unstaged one on top; `b.txt` has an
/// unstaged change.
fn layered() -> Repo {
    Repo::init()
        .commit("a.txt", "one\n", "a")
        .commit("b.txt", "one\n", "b")
        .file("a.txt", "staged\n")
        .git(&["add", "a.txt"])
        .file("a.txt", "unstaged\n")
        .file("b.txt", "unstaged\n")
}

#[test]
fn discard_unstaged_keeps_what_is_staged() {
    let repo = layered();

    repo.run_ok(&Op::DiscardUnstaged(Pathspec::All));

    assert_eq!(repo.read("a.txt"), "staged\n");
    assert_eq!(repo.read("b.txt"), "one\n");
    assert_eq!(repo.status(), ["M  a.txt"]);
}

#[test]
fn discard_unstaged_paths_touches_only_those() {
    let repo = layered();

    repo.run_ok(&Op::DiscardUnstaged(Pathspec::Paths(vec!["b.txt".into()])));

    assert_eq!(repo.read("a.txt"), "unstaged\n");
    assert_eq!(repo.read("b.txt"), "one\n");
}

#[test]
fn discard_staged_resets_index_and_worktree_to_head() {
    let repo = layered();

    repo.run_ok(&Op::DiscardStaged(vec!["a.txt".into()]));

    assert_eq!(repo.read("a.txt"), "one\n");
    assert_eq!(repo.status(), [" M b.txt"]);
}

#[test]
fn discard_staged_undoes_a_rename_given_both_paths() {
    let repo = Repo::init()
        .commit("old.txt", "one\n", "base")
        .git(&["mv", "old.txt", "new.txt"]);

    repo.run_ok(&Op::DiscardStaged(vec!["new.txt".into(), "old.txt".into()]));

    assert!(repo.status().is_empty());
    assert!(repo.exists("old.txt"));
    assert!(!repo.exists("new.txt"));
}

#[test]
fn discard_staged_removes_a_new_file() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("new.txt", "new\n")
        .git(&["add", "new.txt"]);

    repo.run_ok(&Op::DiscardStaged(vec!["new.txt".into()]));

    assert!(repo.status().is_empty());
    assert!(!repo.exists("new.txt"));
}

#[test]
fn clean_deletes_the_listed_untracked_files_and_directories() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("junk.txt", "junk\n")
        .file("dir/x.txt", "x\n")
        .file("keep.txt", "keep\n");

    repo.run_ok(&Op::Clean(vec!["junk.txt".into(), "dir/".into()]));

    assert!(!repo.exists("junk.txt"));
    assert!(!repo.exists("dir"));
    assert_eq!(repo.status(), ["?? keep.txt"]);
}
