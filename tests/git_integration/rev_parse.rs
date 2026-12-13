use mado::git::Git;
use mado::git::op::RevQuery;

use crate::common::{Repo, forked, linear, rev};

/// A clone of a remote holding `main`, tracking `origin/main`.
fn tracking() -> (Repo, Repo) {
    let remote = Repo::bare();
    Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["push", "-q", remote.url(), "main"]);
    let repo = Repo::clone_of(&remote);
    (remote, repo)
}

#[test]
fn verify_resolves_to_the_full_id_or_nothing() {
    let repo = linear();
    let cli = repo.cli();

    assert_eq!(
        cli.rev_parse(&RevQuery::Verify(rev("HEAD~1"))),
        Some(repo.id("HEAD~1"))
    );
    assert_eq!(cli.rev_parse(&RevQuery::Verify(rev("nowhere"))), None);
}

#[test]
fn short_abbreviates_the_id() {
    let repo = linear();

    let short = repo.cli().rev_parse(&RevQuery::Short(rev("HEAD"))).unwrap();

    assert!(repo.id("HEAD").starts_with(&short));
    assert!(short.len() < 40);
}

#[test]
fn upstream_and_push_name_the_remote_branch() {
    let (_remote, repo) = tracking();
    let cli = repo.cli();

    assert_eq!(
        cli.rev_parse(&RevQuery::Upstream(rev("HEAD"))).as_deref(),
        Some("origin/main")
    );
    assert_eq!(
        cli.rev_parse(&RevQuery::Upstream(rev("main"))).as_deref(),
        Some("origin/main")
    );
    assert_eq!(
        cli.rev_parse(&RevQuery::Push).as_deref(),
        Some("origin/main")
    );
}

#[test]
fn upstream_and_push_are_none_without_a_remote() {
    let repo = linear();
    let cli = repo.cli();

    assert_eq!(cli.rev_parse(&RevQuery::Upstream(rev("HEAD"))), None);
    assert_eq!(cli.rev_parse(&RevQuery::Push), None);
}

#[test]
fn is_ancestor_follows_history_one_way() {
    let repo = linear();
    let cli = repo.cli();

    assert!(cli.is_ancestor(&rev("HEAD~2"), &rev("HEAD")));
    assert!(!cli.is_ancestor(&rev("HEAD"), &rev("HEAD~2")));
}

#[test]
fn merge_base_finds_the_fork_point() {
    let repo = forked();

    assert_eq!(
        repo.cli().merge_base(&rev("main"), &rev("topic")),
        Some(repo.id("main~1"))
    );
}
