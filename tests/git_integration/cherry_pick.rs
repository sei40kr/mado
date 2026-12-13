use mado::git::Git;
use mado::git::op::{CherryPick, CherryPickOptions, Op, Sequencer, SequencerStep};
use mado::git::types::RepoState;

use crate::common::{Repo, conflicting, forked, rev};

fn pick(commit: bool, options: CherryPickOptions) -> Op {
    Op::CherryPick(CherryPick {
        rev: rev("topic"),
        commit,
        options,
    })
}

fn sequencer(step: SequencerStep) -> Op {
    Op::Sequencer(Sequencer::CherryPick, step)
}

fn state(repo: &Repo) -> Option<RepoState> {
    repo.cli().snapshot().unwrap().state
}

/// A pick of `topic` onto `main` that stopped on the conflict in `a.txt`.
fn stopped_on_a_conflict() -> Repo {
    let repo = conflicting();
    let out = repo.run(&pick(true, CherryPickOptions::default()));
    assert!(!out.ok(), "the cherry-pick did not stop: {}", out.output);
    repo
}

#[test]
fn commit_copies_the_change_without_an_editor() {
    let repo = forked();
    let main = repo.id("main");

    repo.run_ok(&pick(true, CherryPickOptions::default()));

    assert_eq!(repo.parents("HEAD"), [main]);
    assert_eq!(repo.subjects("HEAD")[0], "topic change");
    assert!(repo.exists("t.txt"));
}

#[test]
fn reference_records_the_picked_commit() {
    let repo = forked();

    repo.run_ok(&pick(
        true,
        CherryPickOptions {
            reference: true,
            ..Default::default()
        },
    ));

    assert_eq!(
        repo.message("HEAD"),
        format!(
            "topic change\n\n(cherry picked from commit {})",
            repo.id("topic")
        )
    );
}

#[test]
fn no_commit_stages_the_change() {
    let repo = forked();
    let main = repo.id("main");

    repo.run_ok(&pick(false, CherryPickOptions::default()));

    assert_eq!(repo.id("HEAD"), main);
    assert_eq!(repo.status(), ["A  t.txt"]);
}

#[test]
fn a_conflict_stops_as_cherry_picking_and_abort_restores() {
    let repo = stopped_on_a_conflict();
    let main = repo.id("main");

    assert_eq!(state(&repo), Some(RepoState::CherryPicking));

    repo.run_ok(&sequencer(SequencerStep::Abort));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.id("HEAD"), main);
    assert_eq!(repo.read("a.txt"), "main\n");
}

#[test]
fn continue_after_resolving_a_conflict_commits_the_pick() {
    let repo = stopped_on_a_conflict()
        .editor_accepts()
        .file("a.txt", "resolved\n")
        .git(&["add", "a.txt"]);

    repo.run_ok(&sequencer(SequencerStep::Continue));

    assert_eq!(state(&repo), None);
    assert_eq!(
        repo.subjects("HEAD"),
        ["topic change", "main change", "base"]
    );
    assert_eq!(repo.show("HEAD", "a.txt"), "resolved\n");
}

#[test]
fn skip_leaves_the_conflicting_commit_out() {
    let repo = stopped_on_a_conflict();
    let main = repo.id("main");

    repo.run_ok(&sequencer(SequencerStep::Skip));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.id("HEAD"), main);
    assert!(repo.status().is_empty());
}
