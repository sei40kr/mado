use mado::git::op::{Op, Pull, PullMode, PullOptions};

use crate::common::{Repo, name};

/// A clone one commit behind its remote, which gained `theirs`.
fn behind() -> (Repo, Repo) {
    let remote = Repo::bare();
    let theirs = Repo::clone_of(&remote)
        .commit("base.txt", "base\n", "base")
        .git(&["push", "-q", "origin", "main"]);
    let repo = Repo::clone_of(&remote);
    theirs
        .commit("theirs.txt", "theirs\n", "theirs")
        .git(&["push", "-q", "origin", "main"]);
    (remote, repo)
}

fn pull(mode: PullMode) -> Op {
    Op::Pull(Pull {
        remote: name("origin"),
        branch: name("main"),
        options: PullOptions { mode, force: false },
    })
}

#[test]
fn default_fast_forwards() {
    let (_remote, repo) = behind();

    repo.run_ok(&pull(PullMode::Default));

    assert_eq!(repo.subjects("HEAD"), ["theirs", "base"]);
}

#[test]
fn ff_only_refuses_diverged_history() {
    let (remote, repo) = behind();
    let repo = repo.commit("mine.txt", "mine\n", "mine");

    assert!(!repo.run(&pull(PullMode::FfOnly)).ok());

    // It fetched, then refused to merge.
    assert_eq!(repo.id("refs/remotes/origin/main"), remote.id("main"));
    assert_eq!(repo.subjects("HEAD"), ["mine", "base"]);
}

#[test]
fn rebase_replays_local_commits_on_top() {
    let (_remote, repo) = behind();
    let repo = repo.commit("mine.txt", "mine\n", "mine");

    repo.run_ok(&pull(PullMode::Rebase));

    assert_eq!(repo.subjects("HEAD"), ["mine", "theirs", "base"]);
    assert_eq!(repo.parents("HEAD").len(), 1);
}
