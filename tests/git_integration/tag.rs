use mado::git::op::{Op, TagOp, TagOptions};

use crate::common::{linear, name, rev};

fn create(at: &str, force: bool) -> Op {
    Op::Tag(TagOp::Create {
        name: name("v1"),
        rev: rev(at),
        options: TagOptions {
            force,
            ..Default::default()
        },
    })
}

#[test]
fn create_points_a_lightweight_tag_at_the_revision() {
    let repo = linear();

    repo.run_ok(&create("HEAD~1", false));

    assert_eq!(repo.out(&["cat-file", "-t", "refs/tags/v1"]), "commit");
    assert_eq!(repo.id("v1"), repo.id("HEAD~1"));
}

#[test]
fn create_refuses_an_existing_tag_unless_forced() {
    let repo = linear().git(&["tag", "v1", "HEAD~2"]);

    assert!(!repo.run(&create("HEAD", false)).ok());
    assert_eq!(repo.id("v1"), repo.id("HEAD~2"));

    repo.run_ok(&create("HEAD", true));
    assert_eq!(repo.id("v1"), repo.id("HEAD"));
}

#[test]
fn delete_removes_the_tag() {
    let repo = linear().git(&["tag", "v1"]);

    repo.run_ok(&Op::Tag(TagOp::Delete(name("v1"))));

    assert!(!repo.resolves("refs/tags/v1"));
}
