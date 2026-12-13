use mado::jj::Jj;
use mado::jj::op::{Destination, Revert};

use crate::common::{Repo, rev};

fn revert(repo: &Repo, destination: Destination) {
    let out = repo
        .cli()
        .revert(&Revert {
            revisions: rev("a"),
            destination,
        })
        .unwrap();
    assert!(out.ok(), "{}", out.output);
}

/// `a` adds `f`, `b` (working copy) on top of it.
fn two(repo: Repo) -> Repo {
    repo.file("f", "a\n")
        .describe("a")
        .bookmark("a")
        .new_change("b")
}

#[test]
fn onto_applies_the_reverse_on_top() {
    let repo = two(Repo::init());

    revert(&repo, Destination::Onto(rev("@")));

    assert_eq!(repo.changed_paths("@+"), vec!["f"]);
    assert!(repo.show("@+", "description").contains("Revert"));
}

#[test]
fn after_inserts_the_reverse_before_the_children() {
    let repo = two(Repo::init());

    revert(&repo, Destination::After(rev("a")));

    assert!(repo.show("@-", "description").contains("Revert"));
    assert_eq!(repo.show("@--", "description.first_line()"), "a");
}

#[test]
fn before_inserts_the_reverse_under_the_revision() {
    let repo = two(Repo::init());

    revert(&repo, Destination::Before(rev("@")));

    assert!(repo.show("@-", "description").contains("Revert"));
    assert_eq!(repo.show("@--", "description.first_line()"), "a");
}

#[test]
fn between_inserts_the_reverse_in_place() {
    let repo = two(Repo::init());

    revert(
        &repo,
        Destination::Between {
            after: rev("a"),
            before: rev("@"),
        },
    );

    assert!(repo.show("@-", "description").contains("Revert"));
    assert_eq!(repo.show("@--", "description.first_line()"), "a");
}
