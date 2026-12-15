//! The guard against a real colocated repository: what it reads of jj, the
//! snapshot before a discard, and blocked operations leaving the repository
//! as it was.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use mado::app::{AppEvent, JjBeside};
use mado::git::app::guard::Colocated;
use mado::git::app::{App, command::default_keymaps};
use mado::git::guard::{JjSide, Policy};
use mado::jj::cli::JjCli;
use mado::theme::Theme;
use mado::ui::component::Component;
use mado::ui::keymap::KeyPress;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use crate::common::Repo;

/// jj in `repo`, which must succeed.
fn jj(repo: &Repo, args: &[&str]) -> String {
    let out = Command::new("jj")
        .args(args)
        .current_dir(repo.url())
        .output()
        .expect("the integration tests need a `jj` binary on PATH");
    assert!(
        out.status.success(),
        "jj {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A git repository with one commit, then colocated with jj.
fn colocated() -> Repo {
    let repo = Repo::init().commit("a.txt", "base\n", "add a");
    jj(&repo, &["git", "init", "--colocate"]);
    jj(
        &repo,
        &["config", "set", "--repo", "user.name", "Test User"],
    );
    jj(
        &repo,
        &["config", "set", "--repo", "user.email", "test@example.com"],
    );
    repo
}

fn jj_side(repo: &Repo) -> JjBeside {
    JjBeside(Arc::new(JjCli::discover(Path::new(repo.url())).unwrap()))
}

/// The git backend over `repo`, with the guard at its defaults, its status
/// read.
fn app(repo: &Repo) -> (App, Receiver<AppEvent>) {
    let (tx, rx) = crossbeam_channel::unbounded();
    let mut app = App::new(
        Arc::new(repo.cli()),
        tx,
        default_keymaps(),
        Theme::default(),
        3,
    );
    app.colocated = Some(Colocated {
        policy: Policy::default(),
        jj: Arc::new(jj_side(repo)),
    });
    app.refresh();
    settle(&mut app, &rx);
    (app, rx)
}

/// Feed the next worker event back, as the main loop would.
fn settle(app: &mut App, rx: &Receiver<AppEvent>) {
    match rx.recv().unwrap() {
        AppEvent::Git(event) => app.update(event),
        other => panic!("expected a git event, got {other:?}"),
    }
}

fn keys(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = if c == '\n' {
            KeyCode::Enter
        } else {
            KeyCode::Char(c)
        };
        app.handle_key(&KeyPress::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn reads_jj_working_copy_and_parent() {
    let repo = colocated();
    let state = jj_side(&repo).state().unwrap();
    assert!(repo.id("HEAD").starts_with(&state.parent), "{state:?}");
    assert!(!state.change.is_empty());
    assert!(!state.conflicted);
}

#[test]
fn sees_conflicts_at_the_working_copy() {
    let repo = colocated();
    jj(&repo, &["describe", "-m", "one"]);
    std::fs::write(Path::new(repo.url()).join("a.txt"), "one\n").unwrap();
    jj(&repo, &["bookmark", "create", "one", "-r", "@"]);
    jj(&repo, &["new", "@-", "-m", "two"]);
    std::fs::write(Path::new(repo.url()).join("a.txt"), "two\n").unwrap();
    jj(&repo, &["bookmark", "create", "two", "-r", "@"]);
    jj(&repo, &["new", "one", "two"]);
    assert!(jj_side(&repo).state().unwrap().conflicted);
}

#[test]
fn a_discard_is_snapshotted_by_jj_first() {
    let repo = colocated();
    std::fs::write(Path::new(repo.url()).join("a.txt"), "base\nedited\n").unwrap();
    let (mut app, rx) = app(&repo);
    keys(&mut app, "/a.txt\n");
    keys(&mut app, "xy");
    settle(&mut app, &rx);
    assert_eq!(repo.status(), Vec::<String>::new(), "git discarded it");
    // jj recorded the edit before git threw it away: `jj undo` brings it back.
    let at = jj(
        &repo,
        &["file", "show", "-r", "@", "a.txt", "--ignore-working-copy"],
    );
    assert_eq!(at, "base\nedited\n");
}

#[test]
fn blocked_operations_leave_the_repository_as_it_was() {
    let repo = colocated();
    std::fs::write(Path::new(repo.url()).join("b.txt"), "new\n").unwrap();
    let head = repo.id("HEAD");
    let (mut app, _rx) = app(&repo);
    keys(&mut app, "r");
    assert!(!app.transient.is_open());
    assert_eq!(app.message.as_deref(), Some("r: rebase was not run"));
    // Checkout, from the branch menu that stays open for what it allows.
    keys(&mut app, "bb");
    assert!(app.transient.is_open());
    assert!(!app.prompt.is_open(), "no picker opened");
    assert_eq!(repo.id("HEAD"), head);
}

#[test]
fn a_refspec_led_by_plus_is_blocked_as_a_force_push() {
    let remote = Repo::bare();
    let repo = Repo::clone_of(&remote)
        .commit("a.txt", "base\n", "add a")
        .git(&["push", "-q", "origin", "main"])
        .commit("a.txt", "rewritten\n", "rewrite a");
    jj(&repo, &["git", "init", "--colocate"]);
    let published = remote.id("main");
    let (mut app, _rx) = app(&repo);
    // Push, explicit refspecs, to origin.
    keys(&mut app, "Pr");
    keys(&mut app, "origin\n");
    keys(&mut app, "+main:main\n");
    assert_eq!(app.message.as_deref(), Some("git push --force was not run"));
    assert_eq!(remote.id("main"), published);
}
