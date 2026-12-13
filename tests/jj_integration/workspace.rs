use mado::jj::Jj;
use mado::jj::op::{WorkspaceName, WorkspaceOp};

use crate::common::Repo;

fn name(s: &str) -> WorkspaceName {
    WorkspaceName::parse(s).unwrap()
}

fn workspace(repo: &Repo, op: WorkspaceOp) -> bool {
    repo.cli().workspace(&op).unwrap().ok()
}

fn names(repo: &Repo) -> Vec<String> {
    let snapshot = repo.cli().snapshot(None).unwrap();
    snapshot
        .workspaces
        .iter()
        .map(|w| w.name.to_string())
        .collect()
}

/// A destination outside the repo; the temp dir cleans it up.
fn sibling() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn add_creates_a_listed_workspace() {
    let repo = Repo::init().describe("a");
    let dir = sibling();
    let destination = dir.path().join("ws2");

    assert!(workspace(&repo, WorkspaceOp::Add { destination }));

    assert_eq!(names(&repo), ["default", "ws2"]);
}

#[test]
fn snapshot_marks_the_current_workspace_and_its_target() {
    let repo = Repo::init().describe("a");
    let dir = sibling();
    let destination = dir.path().join("ws2");
    assert!(workspace(
        &repo,
        WorkspaceOp::Add {
            destination: destination.clone()
        }
    ));

    let snapshot = repo.cli().snapshot(None).unwrap();

    let current: Vec<_> = snapshot.workspaces.iter().filter(|w| w.current).collect();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].name, name("default"));
    assert_eq!(current[0].subject, "a");
    assert_eq!(current[0].root, repo.path().canonicalize().unwrap());
    let ws2 = snapshot
        .workspaces
        .iter()
        .find(|w| w.name == name("ws2"))
        .unwrap();
    assert_eq!(ws2.root, destination.canonicalize().unwrap());
}

#[test]
fn forget_removes_the_workspace() {
    let repo = Repo::init().describe("a");
    let dir = sibling();
    let destination = dir.path().join("ws2");
    assert!(workspace(&repo, WorkspaceOp::Add { destination }));

    assert!(workspace(&repo, WorkspaceOp::Forget(name("ws2"))));

    assert_eq!(names(&repo), ["default"]);
}

#[test]
fn rename_renames_the_current_workspace() {
    let repo = Repo::init().describe("a");

    assert!(workspace(&repo, WorkspaceOp::Rename(name("main"))));

    assert_eq!(names(&repo), ["main"]);
}

#[test]
fn update_stale_succeeds_on_a_fresh_workspace() {
    let repo = Repo::init().describe("a");

    assert!(workspace(&repo, WorkspaceOp::UpdateStale));
}
