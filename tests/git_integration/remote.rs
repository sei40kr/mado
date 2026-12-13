use mado::git::op::{Op, RemoteOp};

use crate::common::{Repo, location, name};

/// A bare repository holding `main` and `topic`.
fn published() -> Repo {
    let remote = Repo::bare();
    Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["branch", "topic"])
        .git(&["push", "-q", remote.url(), "main", "topic"]);
    remote
}

fn add(remote: &Repo, fetch: bool) -> Op {
    Op::Remote(RemoteOp::Add {
        name: name("origin"),
        url: location(remote.url()),
        fetch,
    })
}

#[test]
fn add_with_fetch_reads_its_branches() {
    let remote = published();
    let repo = Repo::init();

    repo.run_ok(&add(&remote, true));

    assert_eq!(
        repo.config("remote.origin.url").as_deref(),
        Some(remote.url())
    );
    assert_eq!(repo.id("refs/remotes/origin/main"), remote.id("main"));
}

#[test]
fn add_without_fetch_reads_nothing_yet() {
    let remote = published();
    let repo = Repo::init();

    repo.run_ok(&add(&remote, false));

    assert_eq!(
        repo.config("remote.origin.url").as_deref(),
        Some(remote.url())
    );
    assert!(!repo.resolves("refs/remotes/origin/main"));
}

#[test]
fn rename_moves_its_config_and_tracking_branches() {
    let remote = published();
    let repo = Repo::clone_of(&remote);

    repo.run_ok(&Op::Remote(RemoteOp::Rename {
        from: name("origin"),
        to: name("upstream"),
    }));

    assert_eq!(repo.config("remote.origin.url"), None);
    assert_eq!(
        repo.config("remote.upstream.url").as_deref(),
        Some(remote.url())
    );
    assert!(!repo.resolves("refs/remotes/origin/main"));
    assert!(repo.resolves("refs/remotes/upstream/main"));
}

#[test]
fn remove_forgets_it_and_its_tracking_branches() {
    let remote = published();
    let repo = Repo::clone_of(&remote);

    repo.run_ok(&Op::Remote(RemoteOp::Remove(name("origin"))));

    assert_eq!(repo.config("remote.origin.url"), None);
    assert!(!repo.resolves("refs/remotes/origin/main"));
}

#[test]
fn prune_deletes_tracking_branches_the_remote_lost() {
    let remote = published();
    let repo = Repo::clone_of(&remote);
    let remote = remote.git(&["branch", "-D", "topic"]);

    repo.run_ok(&Op::Remote(RemoteOp::Prune(name("origin"))));

    assert!(!repo.resolves("refs/remotes/origin/topic"));
    assert_eq!(repo.id("refs/remotes/origin/main"), remote.id("main"));
}
