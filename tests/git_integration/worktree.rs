use std::path::PathBuf;

use mado::git::Git;
use mado::git::op::{List, Op, WorktreeOp};
use tempfile::TempDir;

use crate::common::{Repo, linear, location, name, rev};

/// Where linked worktrees go: a directory of their own, outside the repo.
/// The name has a space so it must reach git as one argument.
fn place() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("linked tree");
    (dir, path)
}

fn linked(repo: &Repo) -> Vec<String> {
    repo.cli().list(List::LinkedWorktrees)
}

fn s(path: &std::path::Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn add_checks_out_an_existing_branch() {
    let repo = linear().git(&["branch", "topic", "HEAD~1"]);
    let (_dir, path) = place();

    repo.run_ok(&Op::Worktree(WorktreeOp::Add {
        path: location(s(&path)),
        branch: rev("topic"),
        force: false,
    }));

    assert_eq!(linked(&repo), [s(&path)]);
    assert!(path.join("a.txt").exists());
    assert!(!path.join("b.txt").exists());
    assert!(
        repo.lines(&["worktree", "list", "--porcelain"])
            .contains(&"branch refs/heads/topic".to_string())
    );
}

#[test]
fn add_branch_creates_the_branch_at_start() {
    let repo = linear();
    let (_dir, path) = place();

    repo.run_ok(&Op::Worktree(WorktreeOp::AddBranch {
        name: name("wip"),
        path: location(s(&path)),
        start: rev("HEAD~2"),
        force: false,
    }));

    assert_eq!(repo.id("refs/heads/wip"), repo.id("HEAD~2"));
    assert_eq!(linked(&repo), [s(&path)]);
    assert!(!path.join("a.txt").exists());
}

#[test]
fn move_relocates_a_linked_worktree() {
    let (_dir, path) = place();
    let repo = linear().git(&["worktree", "add", "-q", s(&path), "-b", "wip"]);
    let to = path.with_file_name("moved tree");

    repo.run_ok(&Op::Worktree(WorktreeOp::Move {
        from: s(&path).into(),
        to: location(s(&to)),
        force: false,
    }));

    assert!(!path.exists());
    assert!(to.join("a.txt").exists());
    assert_eq!(linked(&repo), [s(&to)]);
}

#[test]
fn remove_deletes_a_clean_linked_worktree() {
    let (_dir, path) = place();
    let repo = linear().git(&["worktree", "add", "-q", s(&path), "-b", "wip"]);

    repo.run_ok(&Op::Worktree(WorktreeOp::Remove {
        path: s(&path).into(),
        force: false,
    }));

    assert!(!path.exists());
    assert!(linked(&repo).is_empty());
}

#[test]
fn remove_refuses_a_dirty_worktree_unless_forced() {
    let (_dir, path) = place();
    let repo = linear().git(&["worktree", "add", "-q", s(&path), "-b", "wip"]);
    std::fs::write(path.join("a.txt"), "dirty\n").unwrap();
    let remove = |force| {
        Op::Worktree(WorktreeOp::Remove {
            path: s(&path).into(),
            force,
        })
    };

    assert!(!repo.run(&remove(false)).ok());
    assert!(path.exists());

    repo.run_ok(&remove(true));
    assert!(!path.exists());
}
