use mado::git::Git;
use mado::git::op::{
    Commit, CommitKind, CommitOptions, Op, Plan, Rebase, RebaseOnto, RebaseOptions, Sequencer,
    SequencerStep,
};
use mado::git::todo::{self, TodoAction, TodoEntry};
use mado::git::types::RepoState;

use crate::common::{Repo, conflicting, forked, linear, rev};

fn rebase(onto: RebaseOnto, options: RebaseOptions, plan: Plan) -> Op {
    Op::Rebase(Rebase {
        onto,
        options,
        plan,
    })
}

fn sequencer(step: SequencerStep) -> Op {
    Op::Sequencer(Sequencer::Rebase, step)
}

fn state(repo: &Repo) -> Option<RepoState> {
    repo.cli().snapshot().unwrap().state
}

/// The pick-everything plan for `base..HEAD`, with `action` on the commit
/// whose subject is `subject`: what the rebase menu prepares for its
/// modify, reword and remove actions.
fn plan_with(repo: &Repo, base: &str, subject: &str, action: TodoAction) -> Vec<TodoEntry> {
    repo.cli()
        .plan(&rev(base))
        .unwrap()
        .into_iter()
        .map(|e| TodoEntry {
            action: if e.subject == subject {
                action
            } else {
                e.action
            },
            ..e
        })
        .collect()
}

/// A rebase of `topic` onto `main` that stopped on the conflict in `a.txt`.
fn stopped_on_a_conflict() -> Repo {
    let repo = conflicting().git(&["checkout", "-q", "topic"]);
    let out = repo.run(&rebase(
        RebaseOnto::Upstream(rev("main")),
        RebaseOptions::default(),
        Plan::None,
    ));
    assert!(!out.ok(), "the rebase did not stop: {}", out.output);
    repo
}

#[test]
fn upstream_replays_the_branch_onto_it() {
    let repo = forked().git(&["checkout", "-q", "topic"]);

    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("main")),
        RebaseOptions::default(),
        Plan::None,
    ));

    assert_eq!(
        repo.subjects("HEAD"),
        ["topic change", "main change", "base"]
    );
    assert_eq!(repo.current().as_deref(), Some("topic"));
}

#[test]
fn subset_moves_only_the_commits_after_the_cut() {
    let repo = linear().git(&["branch", "target", "HEAD~2"]);

    repo.run_ok(&rebase(
        RebaseOnto::Subset {
            onto: rev("target"),
            after: rev("HEAD~1"),
        },
        RebaseOptions {
            autostash: true,
            ..Default::default()
        },
        Plan::None,
    ));

    assert_eq!(repo.subjects("HEAD"), ["add b", "base"]);
    assert!(!repo.exists("a.txt"));
}

#[test]
fn root_with_autosquash_folds_a_fixup_into_the_first_commit() {
    let repo = Repo::init()
        .commit("base.txt", "base\n", "base")
        .commit("a.txt", "one\n", "add a")
        .commit("base.txt", "base fixed\n", "fixup! base");

    repo.run_ok(&rebase(
        RebaseOnto::Root,
        RebaseOptions {
            autosquash: true,
            ..Default::default()
        },
        Plan::Generated,
    ));

    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert_eq!(repo.show("HEAD~1", "base.txt"), "base fixed\n");
}

/// The sequence behind instant fixup: a `--fixup` commit, then a headless
/// interactive rebase that accepts git's autosquashed todo.
#[test]
fn instant_fixup_folds_staged_changes_into_the_target() {
    let repo = linear()
        .file("a.txt", "one fixed\n")
        .git(&["add", "a.txt"])
        // Unstaged work the autostash must carry across.
        .file("b.txt", "two, dirty\n");
    let target = rev(&repo.id("HEAD~1"));

    repo.run_ok(&Op::Seq(vec![
        Op::Commit(Commit {
            kind: CommitKind::Fixup(target.clone()),
            options: CommitOptions::default(),
        }),
        rebase(
            RebaseOnto::Upstream(target.parent()),
            RebaseOptions {
                autosquash: true,
                autostash: true,
                ..Default::default()
            },
            Plan::Generated,
        ),
    ]));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add b", "add a", "base"]);
    assert_eq!(repo.show("HEAD~1", "a.txt"), "one fixed\n");
    assert_eq!(repo.read("b.txt"), "two, dirty\n");
}

/// The pipeline behind the in-app todo editor's confirm: seed picks with
/// `plan`, autosquash them, and let git's sequencer run the result.
#[test]
fn prepared_plan_drives_an_interactive_rebase() {
    let repo = linear().commit("a.txt", "one fixed\n", "fixup! add a");

    let entries = repo.cli().plan(&rev("HEAD~3")).unwrap();
    let seeded: Vec<_> = entries
        .iter()
        .map(|e| (e.action, e.subject.as_str()))
        .collect();
    assert_eq!(
        seeded,
        [
            (TodoAction::Pick, "add a"),
            (TodoAction::Pick, "add b"),
            (TodoAction::Pick, "fixup! add a"),
        ]
    );

    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("HEAD~3")),
        RebaseOptions::default(),
        Plan::Prepared(todo::autosquash(entries)),
    ));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add b", "add a", "base"]);
    assert_eq!(repo.read("a.txt"), "one fixed\n");
}

#[test]
fn prepared_drop_removes_a_commit() {
    let repo = linear();
    let plan = plan_with(&repo, "HEAD~2", "add a", TodoAction::Drop);

    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("HEAD~2")),
        RebaseOptions::default(),
        Plan::Prepared(plan),
    ));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add b", "base"]);
    assert!(!repo.exists("a.txt"));
}

#[test]
fn prepared_edit_stops_at_the_commit_and_continue_finishes() {
    let repo = linear();
    let plan = plan_with(&repo, "HEAD~2", "add a", TodoAction::Edit);

    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("HEAD~2")),
        RebaseOptions::default(),
        Plan::Prepared(plan),
    ));

    assert_eq!(state(&repo), Some(RepoState::Rebasing));
    assert_eq!(repo.subjects("HEAD")[0], "add a");
    let rest: Vec<_> = repo
        .cli()
        .rebase_todo()
        .unwrap()
        .into_iter()
        .map(|e| (e.action, e.subject))
        .collect();
    assert_eq!(rest, [(TodoAction::Pick, "add b".to_string())]);

    repo.run_ok(&sequencer(SequencerStep::Continue));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add b", "add a", "base"]);
}

#[test]
fn prepared_reword_takes_the_message_from_the_editor() {
    let repo = linear().editor_writes("add a, reworded");
    let plan = plan_with(&repo, "HEAD~2", "add a", TodoAction::Reword);

    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("HEAD~2")),
        RebaseOptions::default(),
        Plan::Prepared(plan),
    ));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add b", "add a, reworded", "base"]);
    assert_eq!(repo.read("a.txt"), "one\n");
}

#[test]
fn edit_todo_rewrites_the_rest_of_the_plan() {
    let repo = linear();
    let plan = plan_with(&repo, "HEAD~2", "add a", TodoAction::Edit);
    repo.run_ok(&rebase(
        RebaseOnto::Upstream(rev("HEAD~2")),
        RebaseOptions::default(),
        Plan::Prepared(plan),
    ));
    let rest = repo.cli().rebase_todo().unwrap();

    repo.run_ok(&Op::EditTodo(Some(
        rest.into_iter()
            .map(|e| TodoEntry {
                action: TodoAction::Drop,
                ..e
            })
            .collect(),
    )));
    repo.run_ok(&sequencer(SequencerStep::Continue));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["add a", "base"]);
    assert!(!repo.exists("b.txt"));
}

#[test]
fn rebase_todo_is_none_without_a_rebase() {
    assert_eq!(linear().cli().rebase_todo(), None);
}

#[test]
fn a_conflict_stops_as_rebasing_and_abort_restores_the_branch() {
    let repo = stopped_on_a_conflict();
    let topic = repo.id("topic");

    let snap = repo.cli().snapshot().unwrap();
    assert_eq!(snap.state, Some(RepoState::Rebasing));
    assert_eq!(snap.unmerged, ["a.txt"]);

    repo.run_ok(&sequencer(SequencerStep::Abort));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.current().as_deref(), Some("topic"));
    assert_eq!(repo.id("HEAD"), topic);
}

#[test]
fn continue_after_resolving_a_conflict_finishes() {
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
fn skip_drops_the_conflicting_commit() {
    let repo = stopped_on_a_conflict();

    repo.run_ok(&sequencer(SequencerStep::Skip));

    assert_eq!(state(&repo), None);
    assert_eq!(repo.subjects("HEAD"), ["main change", "base"]);
}
