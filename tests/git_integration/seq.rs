use mado::git::op::{Merge, MergeKind, MergeOptions, Op};

use crate::common::{forked, linear, name, rev};

fn create(branch: &str) -> Op {
    Op::CreateBranch {
        name: name(branch),
        start: None,
        checkout: false,
    }
}

#[test]
fn runs_every_step_in_order() {
    let repo = forked();

    repo.run_ok(&Op::Seq(vec![
        Op::Merge(Merge {
            rev: rev("topic"),
            kind: MergeKind::Commit,
            options: MergeOptions::default(),
        }),
        // Only merged work deletes without force.
        Op::DeleteBranch {
            name: name("topic"),
            force: false,
        },
    ]));

    assert!(repo.exists("t.txt"));
    assert!(!repo.resolves("refs/heads/topic"));
}

#[test]
fn stops_at_the_first_failure() {
    let repo = linear();

    let out = repo.run(&Op::Seq(vec![
        create("first"),
        Op::DeleteBranch {
            name: name("missing"),
            force: false,
        },
        create("third"),
    ]));

    assert!(!out.ok());
    assert!(repo.resolves("refs/heads/first"));
    assert!(!repo.resolves("refs/heads/third"));
}
