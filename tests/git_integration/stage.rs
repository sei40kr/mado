use mado::git::op::{Op, Pathspec};

use crate::common::Repo;

/// `a.txt` modified, `new.txt` and `other.txt` untracked; nothing staged.
fn dirty() -> Repo {
    Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("a.txt", "two\n")
        .file("new.txt", "new\n")
        .file("other.txt", "other\n")
}

fn unstage(paths: Pathspec, unborn: bool) -> Op {
    Op::Unstage { paths, unborn }
}

#[test]
fn stage_adds_only_the_listed_paths() {
    let repo = dirty();

    repo.run_ok(&Op::Stage(vec!["a.txt".into(), "new.txt".into()]));

    assert_eq!(repo.status(), ["M  a.txt", "A  new.txt", "?? other.txt"]);
}

#[test]
fn stage_tracked_leaves_untracked_files_alone() {
    let repo = dirty();

    repo.run_ok(&Op::StageTracked);

    assert_eq!(repo.status(), ["M  a.txt", "?? new.txt", "?? other.txt"]);
}

#[test]
fn unstage_restores_the_listed_paths_from_head() {
    let repo = dirty().git(&["add", "a.txt", "new.txt"]);

    repo.run_ok(&unstage(Pathspec::Paths(vec!["a.txt".into()]), false));

    assert_eq!(repo.status(), [" M a.txt", "A  new.txt", "?? other.txt"]);
}

#[test]
fn unstage_all_empties_the_index_of_changes() {
    let repo = dirty().git(&["add", "a.txt", "new.txt"]);

    repo.run_ok(&unstage(Pathspec::All, false));

    assert_eq!(repo.status(), [" M a.txt", "?? new.txt", "?? other.txt"]);
    assert_eq!(repo.read("a.txt"), "two\n");
}

#[test]
fn unstage_on_an_unborn_branch_drops_the_paths_from_the_index() {
    let repo = Repo::init()
        .file("a.txt", "a\n")
        .file("b.txt", "b\n")
        .git(&["add", "a.txt", "b.txt"]);

    repo.run_ok(&unstage(Pathspec::Paths(vec!["a.txt".into()]), true));

    assert_eq!(repo.status(), ["A  b.txt", "?? a.txt"]);
}

#[test]
fn unstage_all_on_an_unborn_branch_empties_the_index() {
    let repo = Repo::init()
        .file("a.txt", "a\n")
        .file("dir/b.txt", "b\n")
        .git(&["add", "a.txt", "dir/b.txt"]);

    repo.run_ok(&unstage(Pathspec::All, true));

    assert_eq!(repo.status(), ["?? a.txt", "?? dir/b.txt"]);
}
