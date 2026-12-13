use mado::git::Git;
use mado::git::op::{self, Name, Op};

use crate::common::{forked, linear, name, rev};

#[test]
fn checkout_a_branch_moves_head_onto_it() {
    let repo = forked();

    repo.run_ok(&Op::Checkout(rev("topic")));

    assert_eq!(repo.current().as_deref(), Some("topic"));
    assert!(repo.exists("t.txt"));
    assert!(!repo.exists("m.txt"));
}

#[test]
fn checkout_a_commit_detaches_head() {
    let repo = linear();
    let target = repo.id("HEAD~1");

    repo.run_ok(&Op::Checkout(rev(&target)));

    assert_eq!(repo.current(), None);
    assert_eq!(repo.id("HEAD"), target);
    assert!(repo.cli().snapshot().unwrap().branch.detached);
}

#[test]
fn create_branch_without_checkout_leaves_head_alone() {
    let repo = linear();

    repo.run_ok(&Op::CreateBranch {
        name: name("topic"),
        start: Some(rev("HEAD~1")),
        checkout: false,
    });

    assert_eq!(repo.id("topic"), repo.id("HEAD~1"));
    assert_eq!(repo.current().as_deref(), Some("main"));
}

#[test]
fn create_branch_with_checkout_switches_to_it() {
    let repo = linear();

    repo.run_ok(&Op::CreateBranch {
        name: name("topic"),
        start: None,
        checkout: true,
    });

    assert_eq!(repo.current().as_deref(), Some("topic"));
    assert_eq!(repo.id("topic"), repo.id("main"));
}

#[test]
fn rename_branch_moves_the_name() {
    let repo = linear().git(&["branch", "old"]);

    repo.run_ok(&Op::RenameBranch {
        from: name("old"),
        to: name("new"),
    });

    assert!(!repo.resolves("refs/heads/old"));
    assert_eq!(repo.id("refs/heads/new"), repo.id("main"));
}

#[test]
fn reset_branch_points_another_branch_elsewhere() {
    let repo = linear().git(&["branch", "topic"]);

    repo.run_ok(&Op::ResetBranch {
        branch: name("topic"),
        to: rev("HEAD~2"),
    });

    assert_eq!(repo.id("topic"), repo.id("HEAD~2"));
    assert_eq!(repo.subjects("main").len(), 3);
}

#[test]
fn delete_branch_removes_a_merged_branch() {
    let repo = linear().git(&["branch", "done", "HEAD~1"]);

    repo.run_ok(&Op::DeleteBranch {
        name: name("done"),
        force: false,
    });

    assert!(!repo.resolves("refs/heads/done"));
}

#[test]
fn delete_branch_refuses_unmerged_work_unless_forced() {
    let repo = forked();
    let delete = |force| Op::DeleteBranch {
        name: name("topic"),
        force,
    };

    assert!(!repo.run(&delete(false)).ok());
    assert!(repo.resolves("refs/heads/topic"));

    repo.run_ok(&delete(true));
    assert!(!repo.resolves("refs/heads/topic"));
}

#[test]
fn branch_names_are_judged_as_git_judges_them() {
    let repo = linear();
    let names = [
        "feat/x", "fix-1.2", "a.b/c", "x@y", "v1", "a..b", "a~1", "a^", "a:b", "a?", "a*", "a[b",
        "a\\b", "a@{1}", "a//b", "HEAD", "@", "/a", "a/", "a.", ".a", "a/.b", "a.lock", "a.lock/b",
    ];
    for name in names {
        // Each name is valid as a `Name`; only git's ref rules tell them apart.
        let create = Op::CreateBranch {
            name: Name::parse(name).unwrap(),
            start: None,
            checkout: false,
        };
        let created = repo.run(&create).status == 0;
        assert_eq!(op::branch_name(name).is_ok(), created, "{name}");
    }
}
