use std::sync::Arc;

use mado::app::AppEvent;
use mado::jj::Jj;
use mado::jj::app::section::SectionValue;
use mado::jj::app::{App, command::default_keymaps};
use mado::jj::op::{EmptiedCommits, Rebase, RebaseKind};
use mado::jj::types::OpLogRow;
use mado::theme::Theme;
use mado::ui::component::Component;
use mado::ui::keymap::KeyPress;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use crate::common::{Repo, rev};

/// `a` ─ `b` ─ `c` (working copy), plus `d` branching off `a`. Each change
/// carries a bookmark of the same name so revsets can address it.
fn forked(repo: Repo) -> Repo {
    repo.file("f", "a\n")
        .describe("a")
        .bookmark("a")
        .new_change("b")
        .file("f", "b\n")
        .bookmark("b")
        .new_change("c")
        .file("f", "c\n")
        .bookmark("c")
        .new_change_on("a", "d")
        .file("g", "d\n")
        .bookmark("d")
        .jj(&["edit", "c"])
}

fn rebase(repo: &Repo, kind: RebaseKind, what: &str, emptied: EmptiedCommits) {
    let out = repo
        .cli()
        .rebase(&Rebase {
            kind,
            rev: rev(what),
            onto: rev("d"),
            emptied,
        })
        .unwrap();
    assert!(out.ok(), "{}", out.output);
}

fn parent(repo: &Repo, of: &str) -> String {
    repo.show(&format!("{of}-"), "description.first_line()")
}

#[test]
fn revision_moves_alone_and_its_child_closes_the_gap() {
    let repo = Repo::init();
    let repo = forked(repo);

    rebase(&repo, RebaseKind::Revision, "b", EmptiedCommits::Keep);

    assert_eq!(parent(&repo, "b"), "d");
    assert_eq!(parent(&repo, "c"), "a");
}

#[test]
fn with_descendants_moves_the_subtree() {
    let repo = Repo::init();
    let repo = forked(repo);

    rebase(
        &repo,
        RebaseKind::WithDescendants,
        "b",
        EmptiedCommits::Keep,
    );

    assert_eq!(parent(&repo, "b"), "d");
    assert_eq!(parent(&repo, "c"), "b");
}

#[test]
fn branch_moves_everything_not_already_on_the_destination() {
    let repo = Repo::init();
    let repo = forked(repo);

    rebase(&repo, RebaseKind::Branch, "c", EmptiedCommits::Keep);

    assert_eq!(parent(&repo, "b"), "d");
    assert_eq!(parent(&repo, "c"), "b");
}

#[test]
fn skip_emptied_abandons_a_change_the_destination_already_has() {
    let repo = Repo::init();
    // `d` carries the same edit as `b`, so `b` becomes empty on top of it.
    let repo = forked(repo)
        .jj(&["edit", "d"])
        .file("f", "b\n")
        .jj(&["edit", "c"]);

    rebase(&repo, RebaseKind::Revision, "b", EmptiedCommits::Skip);

    // The abandoned change's bookmark falls back onto its parent.
    assert_eq!(repo.show("b", "commit_id"), repo.show("d", "commit_id"));
}

#[test]
fn commit_ids_resolve_what_with_descendants_would_move() {
    let repo = forked(Repo::init());
    let id = |r: &str| repo.show(r, "commit_id");

    let moved = repo
        .cli()
        .commit_ids(&rev("b:: & (a | b | c | d)"))
        .unwrap();

    let mut moved: Vec<String> = moved.iter().map(ToString::to_string).collect();
    moved.sort();
    let mut want = vec![id("b"), id("c")];
    want.sort();
    assert_eq!(moved, want);
}

#[test]
fn the_command_line_is_the_one_rebase_runs() {
    let repo = Repo::init();
    let line = repo.cli().rebase_command_line(&Rebase {
        kind: RebaseKind::WithDescendants,
        rev: rev("b"),
        onto: rev("main@origin"),
        emptied: EmptiedCommits::Skip,
    });
    assert_eq!(line, "jj rebase -s b -d main@origin --skip-emptied");
}

/// Feed the next worker event back, as the main loop would.
fn settle(app: &mut App, rx: &crossbeam_channel::Receiver<AppEvent>) {
    match rx.recv().unwrap() {
        AppEvent::Jj(event) => app.update(event),
        other => panic!("expected a jj event, got {other:?}"),
    }
}

#[test]
fn every_destination_the_picker_offers_for_with_descendants_is_accepted() {
    let mut repo = forked(Repo::init());
    let (tx, rx) = crossbeam_channel::unbounded();
    let cli = Arc::new(repo.cli());
    let mut app = App::new(cli.clone(), tx, default_keymaps(), Theme::default(), 3);
    app.refresh();
    settle(&mut app, &rx);
    let b = repo.show("b", "change_id.shortest(8)");
    let pane = &mut app.buffers.last_mut().unwrap().pane;
    assert!(pane.seek(
        |v| matches!(v, SectionValue::Revision { change_id, .. } if change_id.as_str() == b)
    ));
    // `r` opens the Rebase menu, which reads what -s moves; `s` picks it.
    app.handle_key(&KeyPress::new(KeyCode::Char('r'), KeyModifiers::NONE));
    settle(&mut app, &rx);
    app.handle_key(&KeyPress::new(KeyCode::Char('s'), KeyModifiers::NONE));
    let offered: Vec<String> = app
        .prompt
        .input()
        .unwrap()
        .state
        .candidates
        .iter()
        .map(|c| c.value.clone())
        .collect();
    for refused in [
        "b",
        "c",
        b.as_str(),
        &repo.show("c", "change_id.shortest(8)"),
    ] {
        assert!(
            !offered.iter().any(|o| o == refused),
            "{refused} offered: {offered:?}"
        );
    }
    assert!(offered.iter().any(|o| o == "d"), "{offered:?}");

    let op = cli
        .op_log()
        .unwrap()
        .into_iter()
        .find_map(|r| match r {
            OpLogRow::Op(op) if op.is_current => Some(op.id),
            _ => None,
        })
        .unwrap();
    // Names of one commit get one try: jj rewrites a commit to the same id,
    // which it refuses to create twice.
    let mut tried = Vec::new();
    for dest in offered {
        let commit = repo.show(&dest, "commit_id");
        if tried.contains(&commit) {
            continue;
        }
        tried.push(commit);
        let out = cli
            .rebase(&Rebase {
                kind: RebaseKind::WithDescendants,
                rev: rev("b"),
                onto: rev(&dest),
                emptied: EmptiedCommits::Keep,
            })
            .unwrap();
        assert!(out.ok(), "-s b -o {dest}: {}", out.output);
        repo = repo.jj(&["op", "restore", op.as_str()]);
    }
}
