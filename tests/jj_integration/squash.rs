use mado::jj::Jj;
use mado::jj::op::{
    Destination, EmptiedSource, Fileset, HunkSelection, Squash, SquashMessage, SquashSource,
};

use crate::common::{Repo, msg, rev};

/// `a` adds a.txt; the working copy `b` edits a.txt and adds b.txt.
fn stacked(repo: Repo) -> Repo {
    repo.file("a.txt", "one\n")
        .describe("a")
        .new_change("b")
        .file("a.txt", "one\ntwo\n")
        .file("b.txt", "new\n")
}

fn op(source: SquashSource) -> Squash {
    Squash {
        source,
        fileset: None,
        hunks: HunkSelection::All,
        emptied: EmptiedSource::Abandon,
    }
}

fn squash(repo: &Repo, op: Squash, m: SquashMessage) {
    let out = repo.cli().squash(&op, &m).unwrap();
    assert!(out.ok(), "{}", out.output);
}

#[test]
fn revision_folds_into_its_parent() {
    let repo = stacked(Repo::init());

    squash(
        &repo,
        op(SquashSource::Revision(rev("@"))),
        SquashMessage::Given(msg("merged")),
    );

    assert_eq!(repo.show("@-", "description.first_line()"), "merged");
    assert_eq!(repo.changed_paths("@-"), ["a.txt", "b.txt"]);
    assert_eq!(repo.show("@", "empty"), "true");
    assert_eq!(repo.subjects().len(), 3); // merged + new empty @ + root
}

#[test]
fn fileset_moves_just_those_paths() {
    let repo = stacked(Repo::init());

    squash(
        &repo,
        Squash {
            fileset: Some(Fileset::parse("b.txt").unwrap()),
            ..op(SquashSource::Revision(rev("@")))
        },
        SquashMessage::Given(msg("a with b")),
    );

    assert_eq!(repo.changed_paths("@-"), ["a.txt", "b.txt"]);
    assert_eq!(repo.changed_paths("@"), ["a.txt"]);
    assert_eq!(repo.show("@", "description.first_line()"), "b");
}

#[test]
fn between_moves_from_one_revision_into_another() {
    let repo = stacked(Repo::init()).new_change("c").file("c.txt", "c\n");

    squash(
        &repo,
        op(SquashSource::Between {
            from: Some(rev("@")),
            into: Some(rev("@--")),
        }),
        SquashMessage::UseDestination,
    );

    // The emptied `c` is abandoned, so `@` is a new change on `b`.
    assert_eq!(repo.show("@--", "description.first_line()"), "a");
    assert_eq!(repo.changed_paths("@--"), ["a.txt", "c.txt"]);
}

#[test]
fn into_new_creates_a_revision_at_the_destination() {
    let repo = stacked(Repo::init());

    squash(
        &repo,
        Squash {
            fileset: Some(Fileset::parse("b.txt").unwrap()),
            ..op(SquashSource::IntoNew {
                from: rev("@"),
                at: Destination::Before(rev("@")),
            })
        },
        SquashMessage::Given(msg("just b")),
    );

    assert_eq!(repo.show("@-", "description.first_line()"), "just b");
    assert_eq!(repo.changed_paths("@-"), ["b.txt"]);
    assert_eq!(repo.changed_paths("@"), ["a.txt"]);
}

#[test]
fn keep_emptied_leaves_the_source_in_place() {
    let repo = stacked(Repo::init());

    squash(
        &repo,
        Squash {
            emptied: EmptiedSource::Keep,
            ..op(SquashSource::Revision(rev("@")))
        },
        SquashMessage::Given(msg("merged")),
    );

    assert_eq!(repo.show("@", "empty"), "true");
    assert_eq!(repo.show("@", "description.first_line()"), "b");
    assert_eq!(repo.subjects().len(), 3); // merged + kept b + root
}

#[test]
fn from_alone_squashes_into_the_working_copy() {
    let repo = stacked(Repo::init());

    squash(
        &repo,
        op(SquashSource::Between {
            from: Some(rev("@-")),
            into: None,
        }),
        SquashMessage::UseDestination,
    );

    assert_eq!(repo.show("@", "description.first_line()"), "b");
    assert_eq!(repo.changed_paths("@"), ["a.txt", "b.txt"]);
}

#[test]
fn into_alone_squashes_the_working_copy() {
    let repo = stacked(Repo::init()).new_change("c").file("c.txt", "c\n");

    squash(
        &repo,
        op(SquashSource::Between {
            from: None,
            into: Some(rev("@--")),
        }),
        SquashMessage::UseDestination,
    );

    assert_eq!(repo.changed_paths("@--"), ["a.txt", "c.txt"]);
}
