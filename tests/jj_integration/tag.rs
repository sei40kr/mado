use mado::jj::Jj;
use mado::jj::op::{TagName, TagOp};

use crate::common::{Repo, rev};

fn tag(repo: &Repo, op: TagOp) -> bool {
    repo.cli().tag(&op).unwrap().ok()
}

fn v1() -> TagName {
    TagName::parse("v1").unwrap()
}

fn tagged_a() -> Repo {
    Repo::init()
        .describe("a")
        .new_change("b")
        .jj(&["tag", "set", "v1", "-r", "@-"])
}

#[test]
fn create_tags_the_revision() {
    let repo = Repo::init().describe("a").new_change("b");

    assert!(tag(
        &repo,
        TagOp::Create {
            name: v1(),
            at: rev("@-")
        }
    ));

    assert_eq!(repo.show("v1", "description.first_line()"), "a");
}

#[test]
fn create_refuses_an_existing_tag() {
    let repo = tagged_a();

    assert!(!tag(
        &repo,
        TagOp::Create {
            name: v1(),
            at: rev("@")
        }
    ));

    assert_eq!(repo.show("v1", "description.first_line()"), "a");
}

#[test]
fn move_retargets_an_existing_tag() {
    let repo = tagged_a();

    assert!(tag(
        &repo,
        TagOp::Move {
            name: v1(),
            at: rev("@")
        }
    ));

    assert_eq!(repo.show("v1", "description.first_line()"), "b");
}

#[test]
fn delete_removes_the_tag() {
    let repo = tagged_a();

    assert!(tag(&repo, TagOp::Delete(v1())));

    assert_eq!(repo.show("tags()", "change_id"), "");
}

#[test]
fn snapshot_lists_the_tags() {
    let repo = tagged_a();

    let snapshot = repo.cli().snapshot(None).unwrap();

    assert_eq!(snapshot.tags, [v1()]);
}
