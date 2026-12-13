//! `SubmoduleOp::Add`, and `Populate` of a submodule never cloned, are not
//! covered: cloning from a local path needs `protocol.file.allow=always`,
//! which the adapter does not pass. Setup passes it to its own `git`.

use mado::git::Git;
use mado::git::op::{List, Op, SubmoduleOp};

use crate::common::Repo;

/// A repo with `lib` (two commits) checked out as the submodule `sub`.
fn with_submodule() -> (Repo, Repo) {
    let lib = Repo::init()
        .commit("lib.txt", "v1\n", "v1")
        .commit("lib.txt", "v2\n", "v2");
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            lib.url(),
            "sub",
        ])
        .git(&["commit", "-q", "-m", "add sub"]);
    (lib, repo)
}

#[test]
fn submodules_list_their_paths() {
    let (_lib, repo) = with_submodule();

    assert_eq!(repo.cli().list(List::Submodules), ["sub"]);
}

#[test]
fn register_copies_the_url_into_the_config() {
    let (lib, repo) = with_submodule();
    let repo = repo.git(&["config", "--remove-section", "submodule.sub"]);

    repo.run_ok(&Op::Submodule(SubmoduleOp::Register));

    assert_eq!(repo.config("submodule.sub.url").as_deref(), Some(lib.url()));
}

#[test]
fn sync_copies_a_changed_url_into_the_config() {
    let (_lib, repo) = with_submodule();
    let repo = repo.git(&[
        "config",
        "--file",
        ".gitmodules",
        "submodule.sub.url",
        "/elsewhere",
    ]);

    repo.run_ok(&Op::Submodule(SubmoduleOp::Sync { recursive: false }));

    assert_eq!(
        repo.config("submodule.sub.url").as_deref(),
        Some("/elsewhere")
    );
}

#[test]
fn update_checks_the_recorded_commit_out_again() {
    let (_lib, repo) = with_submodule();
    let repo = repo.git(&["-C", "sub", "checkout", "-q", "HEAD~1"]);

    repo.run_ok(&Op::Submodule(SubmoduleOp::Update {
        recursive: false,
        no_fetch: true,
        force: false,
    }));

    assert_eq!(repo.read("sub/lib.txt"), "v2\n");
}

#[test]
fn unpopulate_empties_the_checkout_and_populate_restores_it() {
    let (_lib, repo) = with_submodule();

    repo.run_ok(&Op::Submodule(SubmoduleOp::Unpopulate {
        path: "sub".into(),
        force: false,
    }));

    assert!(repo.exists("sub"));
    assert!(!repo.exists("sub/lib.txt"));
    assert_eq!(repo.config("submodule.sub.url"), None);

    // Its repository survives in `.git/modules`, so this clones nothing.
    repo.run_ok(&Op::Submodule(SubmoduleOp::Populate {
        recursive: false,
        force: false,
    }));

    assert_eq!(repo.read("sub/lib.txt"), "v2\n");
}

#[test]
fn remove_drops_it_from_the_index_and_gitmodules() {
    let (_lib, repo) = with_submodule();

    repo.run_ok(&Op::Submodule(SubmoduleOp::Remove("sub".into())));

    assert!(!repo.exists("sub"));
    assert!(repo.lines(&["ls-files"]).iter().all(|p| p != "sub"));
    assert!(repo.cli().list(List::Submodules).is_empty());
}
