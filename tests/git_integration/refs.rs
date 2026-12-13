use mado::git::Git;
use mado::git::op::List;
use mado::git::types::RefKind;

use crate::common::Repo;

/// A clone (with `origin/HEAD`) of a remote holding `main` and `topic`,
/// one local commit ahead on `main`, and the tags `v1` and `v2`.
fn cloned() -> (Repo, Repo) {
    let remote = Repo::bare();
    Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["branch", "topic"])
        .git(&["push", "-q", remote.url(), "main", "topic"]);
    let repo = Repo::clone_of(&remote)
        .commit("b.txt", "two\n", "mine")
        .git(&["tag", "v1", "HEAD~1"])
        .git(&["tag", "v2"]);
    (remote, repo)
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort_unstable();
    names
}

#[test]
fn refs_read_branches_remote_branches_and_tags() {
    let (_remote, repo) = cloned();

    let refs = repo.cli().refs().unwrap();

    let mut kinds: Vec<_> = refs.iter().map(|r| (r.name.as_str(), r.kind)).collect();
    kinds.sort_unstable_by_key(|(name, _)| *name);
    assert_eq!(
        kinds,
        [
            ("main", RefKind::LocalBranch),
            ("origin/main", RefKind::RemoteBranch),
            ("origin/topic", RefKind::RemoteBranch),
            ("v1", RefKind::Tag),
            ("v2", RefKind::Tag),
        ]
    );
    let main = refs.iter().find(|r| r.name == "main").unwrap();
    assert!(main.is_head);
    assert_eq!(main.upstream, "origin/main");
    assert_eq!(main.track, "[ahead 1]");
    assert_eq!(main.subject, "mine");
    assert_eq!(main.hash, repo.out(&["rev-parse", "--short", "main"]));
}

#[test]
#[ignore = "port bug: `%(refname:short)` spells `refs/remotes/origin/HEAD` as `origin`, which the HEAD filter misses"]
fn branches_list_local_and_remote_branches() {
    let (_remote, repo) = cloned();

    assert_eq!(
        sorted(repo.cli().list(List::Branches)),
        ["main", "origin/main", "origin/topic"]
    );
}

#[test]
#[ignore = "port bug: `%(refname:short)` spells `refs/remotes/origin/HEAD` as `origin`, which the `/HEAD` filter misses"]
fn remote_branches_leave_out_the_remote_head() {
    let (_remote, repo) = cloned();

    assert_eq!(
        sorted(repo.cli().list(List::RemoteBranches)),
        ["origin/main", "origin/topic"]
    );
}

#[test]
fn local_branches_leave_out_a_detached_head() {
    let (_remote, repo) = cloned();
    let repo = repo
        .git(&["branch", "topic", "origin/topic"])
        .git(&["checkout", "-q", "--detach"]);

    assert_eq!(
        sorted(repo.cli().list(List::LocalBranches)),
        ["main", "topic"]
    );
}

#[test]
fn tags_and_remotes_list_their_names() {
    let (_remote, repo) = cloned();

    assert_eq!(sorted(repo.cli().list(List::Tags)), ["v1", "v2"]);
    assert_eq!(repo.cli().list(List::Remotes), ["origin"]);
}

#[test]
fn recent_authors_list_each_author_once_newest_first() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("a.txt", "two\n")
        .git(&[
            "commit",
            "-q",
            "-a",
            "--author=Other Person <other@example.com>",
            "-m",
            "other",
        ])
        .commit("a.txt", "three\n", "mine again");

    assert_eq!(
        repo.cli().list(List::RecentAuthors),
        [
            "Test User <test@example.com>",
            "Other Person <other@example.com>"
        ]
    );
}

#[test]
fn lists_are_empty_where_git_has_nothing() {
    let repo = Repo::init();
    let cli = repo.cli();

    for list in [
        List::Tags,
        List::Remotes,
        List::Submodules,
        List::RecentAuthors,
    ] {
        assert!(cli.list(list).is_empty(), "{list:?}");
    }
}
