use mado::git::op::{Op, Push, PushOptions, Refspec};

use crate::common::{Repo, name};

/// An empty bare remote and a clone of it with one commit on `main`.
fn unpublished() -> (Repo, Repo) {
    let remote = Repo::bare();
    let repo = Repo::clone_of(&remote).commit("a.txt", "one\n", "base");
    (remote, repo)
}

fn push(refspecs: Vec<Refspec>, options: PushOptions) -> Op {
    Op::Push(Push {
        remote: name("origin"),
        refspecs,
        options,
    })
}

fn main_branch() -> Vec<Refspec> {
    vec![Refspec::name(&name("main"))]
}

#[test]
fn a_branch_lands_on_the_remote() {
    let (remote, repo) = unpublished();

    repo.run_ok(&push(main_branch(), PushOptions::default()));

    assert_eq!(remote.id("main"), repo.id("main"));
}

#[test]
fn a_mapped_refspec_names_the_remote_branch() {
    let (remote, repo) = unpublished();

    repo.run_ok(&push(
        vec![Refspec::map(&name("main"), "refs/heads/other")],
        PushOptions::default(),
    ));

    assert_eq!(remote.id("refs/heads/other"), repo.id("main"));
    assert!(!remote.resolves("refs/heads/main"));
}

#[test]
fn dry_run_touches_nothing() {
    let (remote, repo) = unpublished();

    repo.run_ok(&push(
        main_branch(),
        PushOptions {
            dry_run: true,
            ..Default::default()
        },
    ));

    assert!(!remote.resolves("refs/heads/main"));
}

#[test]
fn a_rewritten_branch_needs_force_with_lease() {
    let (remote, repo) = unpublished();
    let repo = repo
        .git(&["push", "-q", "origin", "main"])
        .git(&["commit", "-q", "--amend", "-m", "reworded"]);

    assert!(!repo.run(&push(main_branch(), PushOptions::default())).ok());
    assert_ne!(remote.id("main"), repo.id("main"));

    repo.run_ok(&push(
        main_branch(),
        PushOptions {
            force_with_lease: true,
            ..Default::default()
        },
    ));
    assert_eq!(remote.id("main"), repo.id("main"));
}

#[test]
fn tags_pushes_every_tag() {
    let (remote, repo) = unpublished();
    let repo = repo.git(&["tag", "v1"]);

    repo.run_ok(&push(
        Vec::new(),
        PushOptions {
            tags: true,
            ..Default::default()
        },
    ));

    assert_eq!(remote.id("refs/tags/v1"), repo.id("v1"));
}
