use mado::jj::Jj;
use mado::jj::op::{Metaedit, MetaeditOptions, Signature};

use crate::common::{Repo, rev};

fn metaedit(repo: &Repo, options: MetaeditOptions) {
    let out = repo
        .cli()
        .metaedit(&Metaedit {
            revisions: rev("@"),
            options,
        })
        .unwrap();
    assert!(out.ok(), "{}", out.output);
}

#[test]
fn author_replaces_the_author() {
    let repo = Repo::init().describe("x");

    metaedit(
        &repo,
        MetaeditOptions {
            author: Some(Signature::parse("Someone Else <else@example.com>").unwrap()),
            ..Default::default()
        },
    );

    assert_eq!(repo.show("@", "author.name()"), "Someone Else");
}

#[test]
fn update_change_id_keeps_the_content() {
    let repo = Repo::init().file("f", "x\n").describe("x");
    let before = repo.show("@", "change_id");

    metaedit(
        &repo,
        MetaeditOptions {
            update_change_id: true,
            ..Default::default()
        },
    );

    assert_ne!(repo.show("@", "change_id"), before);
    assert_eq!(repo.changed_paths("@"), ["f"]);
}

#[test]
fn update_author_resets_the_author_to_the_user() {
    let repo =
        Repo::init()
            .describe("x")
            .jj(&["metaedit", "--author", "Someone Else <else@example.com>"]);

    metaedit(
        &repo,
        MetaeditOptions {
            update_author: true,
            ..Default::default()
        },
    );

    assert_eq!(repo.show("@", "author.name()"), "Test User");
}

#[test]
fn update_author_timestamp_sets_the_author_date_to_now() {
    let repo =
        Repo::init()
            .describe("x")
            .jj(&["metaedit", "--author-timestamp", "2000-01-01T00:00:00Z"]);

    metaedit(
        &repo,
        MetaeditOptions {
            update_author_timestamp: true,
            ..Default::default()
        },
    );

    assert_ne!(repo.show("@", "author.timestamp().format('%Y')"), "2000");
}

#[test]
fn force_rewrite_makes_a_new_commit_for_the_same_change() {
    let repo = Repo::init().describe("x");
    let change = repo.show("@", "change_id");
    let commit = repo.show("@", "commit_id");

    metaedit(
        &repo,
        MetaeditOptions {
            force_rewrite: true,
            ..Default::default()
        },
    );

    assert_eq!(repo.show("@", "change_id"), change);
    assert_ne!(repo.show("@", "commit_id"), commit);
}
