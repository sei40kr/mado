use std::num::NonZeroUsize;

use mado::git::Git;
use mado::git::op::{Op, Revert, RevertOptions, Sequencer, SequencerStep};
use mado::git::types::RepoState;

use crate::common::{Repo, forked, linear, rev};

fn revert(target: &str, commit: bool, mainline: Option<usize>) -> Op {
    Op::Revert(Revert {
        rev: rev(target),
        commit,
        options: RevertOptions {
            mainline: mainline.and_then(NonZeroUsize::new),
            strategy: None,
            edit: false,
        },
    })
}

fn sequencer(step: SequencerStep) -> Op {
    Op::Sequencer(Sequencer::Revert, step)
}

fn state(repo: &Repo) -> Option<RepoState> {
    repo.cli().snapshot().unwrap().state
}

/// `a.txt` goes `base` → `one` → `two`; reverting `one` then conflicts.
fn stopped_on_a_conflict() -> Repo {
    let repo = Repo::init()
        .commit("a.txt", "base\n", "base")
        .commit("a.txt", "one\n", "one")
        .commit("a.txt", "two\n", "two");
    let out = repo.run(&revert("HEAD~1", true, None));
    assert!(!out.ok(), "the revert did not stop: {}", out.output);
    repo
}

#[test]
fn revert_commits_git_s_message_without_an_editor() {
    let repo = linear();

    repo.run_ok(&revert("HEAD", true, None));

    assert_eq!(repo.subjects("HEAD")[0], "Revert \"add b\"");
    assert!(!repo.exists("b.txt"));
    assert!(repo.status().is_empty());
}

#[test]
fn no_commit_stages_the_revert() {
    let repo = linear();
    let head = repo.id("HEAD");

    repo.run_ok(&revert("HEAD", false, None));

    assert_eq!(repo.id("HEAD"), head);
    assert_eq!(repo.status(), ["D  b.txt"]);
}

#[test]
fn mainline_reverts_a_merge_against_that_parent() {
    let repo = forked().git(&["merge", "-q", "--no-edit", "topic"]);

    repo.run_ok(&revert("HEAD", true, Some(1)));

    assert!(!repo.exists("t.txt"));
    assert!(repo.exists("m.txt"));
}

#[test]
fn a_conflict_stops_as_reverting_and_abort_restores() {
    let repo = stopped_on_a_conflict();
    let head = repo.id("HEAD");

    assert_eq!(state(&repo), Some(RepoState::Reverting));

    repo.run_ok(&sequencer(SequencerStep::Abort));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.id("HEAD"), head);
    assert_eq!(repo.read("a.txt"), "two\n");
}

#[test]
fn continue_after_resolving_a_conflict_commits_the_revert() {
    let repo = stopped_on_a_conflict()
        .editor_accepts()
        .file("a.txt", "resolved\n")
        .git(&["add", "a.txt"]);

    repo.run_ok(&sequencer(SequencerStep::Continue));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD")[0], "Revert \"one\"");
    assert_eq!(repo.show("HEAD", "a.txt"), "resolved\n");
}

#[test]
fn skip_leaves_the_conflicting_revert_out() {
    let repo = stopped_on_a_conflict();
    let head = repo.id("HEAD");

    repo.run_ok(&sequencer(SequencerStep::Skip));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.id("HEAD"), head);
    assert!(repo.status().is_empty());
}
