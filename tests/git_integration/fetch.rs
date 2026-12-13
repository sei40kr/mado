use mado::git::op::{Fetch, FetchFrom, FetchOptions, Op, Refspec};

use crate::common::{Repo, name};

/// A bare remote with `main` and `topic`, and a clone of it.
fn cloned() -> (Repo, Repo) {
    let remote = Repo::bare();
    Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["branch", "topic"])
        .git(&["push", "-q", remote.url(), "main", "topic"]);
    let repo = Repo::clone_of(&remote);
    (remote, repo)
}

/// Push a new commit on `main` to `remote` from a fresh clone.
fn advance(remote: &Repo) {
    Repo::clone_of(remote)
        .commit("b.txt", "two\n", "more")
        .git(&["push", "-q", "origin", "main"]);
}

fn fetch(from: FetchFrom, refspec: Option<Refspec>, options: FetchOptions) -> Op {
    Op::Fetch(Fetch {
        from,
        refspec,
        options,
    })
}

fn origin() -> FetchFrom {
    FetchFrom::Remote(name("origin"))
}

#[test]
fn a_remote_updates_its_tracking_branches_only() {
    let (remote, repo) = cloned();
    let head = repo.id("HEAD");
    advance(&remote);

    repo.run_ok(&fetch(origin(), None, FetchOptions::default()));

    assert_eq!(repo.id("refs/remotes/origin/main"), remote.id("main"));
    assert_eq!(repo.id("HEAD"), head);
}

#[test]
fn all_fetches_every_remote() {
    let (remote, repo) = cloned();
    let second = Repo::bare();
    Repo::clone_of(&remote).git(&["push", "-q", second.url(), "main:refs/heads/side"]);
    let repo = repo.git(&["remote", "add", "second", second.url()]);
    advance(&remote);

    repo.run_ok(&fetch(FetchFrom::All, None, FetchOptions::default()));

    assert_eq!(repo.id("refs/remotes/origin/main"), remote.id("main"));
    assert_eq!(repo.id("refs/remotes/second/side"), second.id("side"));
}

#[test]
fn a_refspec_fetches_into_the_named_ref() {
    let (remote, repo) = cloned();

    repo.run_ok(&fetch(
        origin(),
        Some(Refspec::parse("topic:refs/heads/local-topic").unwrap()),
        FetchOptions::default(),
    ));

    assert_eq!(repo.id("refs/heads/local-topic"), remote.id("topic"));
}

#[test]
fn prune_drops_tracking_branches_the_remote_lost() {
    let (remote, repo) = cloned();
    let _remote = remote.git(&["branch", "-D", "topic"]);

    repo.run_ok(&fetch(
        origin(),
        None,
        FetchOptions {
            prune: true,
            ..Default::default()
        },
    ));

    assert!(!repo.resolves("refs/remotes/origin/topic"));
}

#[test]
fn tags_fetches_tags_no_branch_reaches() {
    let (remote, repo) = cloned();
    // A tag on a commit only the tag reaches, which a plain fetch skips.
    Repo::clone_of(&remote)
        .git(&["checkout", "-q", "--detach"])
        .commit("c.txt", "loose\n", "loose")
        .git(&["tag", "loose"])
        .git(&["push", "-q", "origin", "refs/tags/loose"]);

    repo.run_ok(&fetch(origin(), None, FetchOptions::default()));
    assert!(!repo.resolves("refs/tags/loose"));

    repo.run_ok(&fetch(
        origin(),
        None,
        FetchOptions {
            tags: true,
            ..Default::default()
        },
    ));
    assert_eq!(repo.id("refs/tags/loose"), remote.id("refs/tags/loose"));
}
