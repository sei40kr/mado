//! The commit menu: commit and amend hand the terminal to `$EDITOR`; extend
//! runs headless. Fixup and squash create a marker commit for a picked
//! target; the instant variants fold it in right away with an autosquash
//! rebase (magit-commit-instant-fixup/-squash).

use crate::git::op::{
    Commit, CommitKind, CommitOptions, Op, Plan, Rebase, RebaseOnto, RebaseOptions, Rev, RevQuery,
};

use super::super::App;
use super::super::menu::CommitAction;

impl App {
    pub(in crate::git::app) fn commit_action(
        &mut self,
        action: CommitAction,
        options: CommitOptions,
    ) {
        let commit = |kind| Op::Commit(Commit { kind, options });
        match action {
            CommitAction::Create => {
                let op = commit(CommitKind::New);
                self.request_editor("commit", move |git| git.run_in_editor(&op));
            }
            CommitAction::Amend => {
                let op = commit(CommitKind::Amend);
                self.request_editor("amend", move |git| git.run_in_editor(&op));
            }
            CommitAction::Extend => self.run_op("extend commit", commit(CommitKind::Extend)),
            CommitAction::Fixup => self.marker_commit(Meld::Fixup, false, options),
            CommitAction::InstantFixup => self.marker_commit(Meld::Fixup, true, options),
            CommitAction::Squash => self.marker_commit(Meld::Squash, false, options),
            CommitAction::InstantSquash => self.marker_commit(Meld::Squash, true, options),
        }
    }

    /// Pick the target, create the `fixup!`/`squash!` marker commit, and for
    /// the instant variants rebase it into the target.
    fn marker_commit(&mut self, meld: Meld, instant: bool, options: CommitOptions) {
        // With nothing to commit the marker commit, and half of an instant
        // rebase, would only fail later.
        let staged = self.snapshot.as_ref().is_some_and(|s| !s.staged.is_empty());
        if !staged && !options.all {
            self.message = Some("nothing staged".into());
            return;
        }
        let prompt = match (meld, instant) {
            (Meld::Fixup, false) => "Fixup commit",
            (Meld::Fixup, true) => "Instant fixup commit",
            (Meld::Squash, false) => "Squash commit",
            (Meld::Squash, true) => "Instant squash commit",
        };
        let revs = self.revs_at_point();
        self.pick(prompt, revs, move |app, rev| {
            let Some(rev) = app.accept(Rev::parse(&rev)) else {
                return;
            };
            let kind = match meld {
                Meld::Fixup => CommitKind::Fixup(rev.clone()),
                Meld::Squash => CommitKind::Squash(rev.clone()),
            };
            let commit = Op::Commit(Commit { kind, options });
            if instant {
                app.instant_rebase(meld, commit, rev);
            } else {
                app.run_op(format!("{} onto {rev}", meld.word()), commit);
            }
        });
    }

    /// The instant half: an autosquash rebase from the target's parent whose
    /// generated todo is accepted as is, so it never stops for editing.
    fn instant_rebase(&mut self, meld: Meld, commit: Op, rev: Rev) {
        // A root commit has no parent to rebase onto.
        let onto = match self.git.rev_parse(&RevQuery::Verify(rev.parent())) {
            Some(_) => RebaseOnto::Upstream(rev.parent()),
            None => RebaseOnto::Root,
        };
        let rebase = Op::Rebase(Rebase {
            onto,
            options: RebaseOptions {
                autosquash: true,
                autostash: true,
                ..Default::default()
            },
            plan: Plan::Generated,
        });
        let desc = format!("instant {} onto {rev}", meld.word());
        match meld {
            // A fixup never stops for a message, so both run headless.
            Meld::Fixup => self.run_op(desc, Op::Seq(vec![commit, rebase])),
            // The squash step opens `$EDITOR` to combine the messages, so
            // the rebase takes the foreground.
            Meld::Squash => self.request_editor(desc, move |git| {
                let first = git.run(&commit)?;
                if !first.ok() {
                    return Ok(first);
                }
                let second = git.run_in_editor(&rebase)?;
                Ok(crate::git::Outcome {
                    cmd: format!("{} && {}", first.cmd, second.cmd),
                    status: second.status,
                    output: first.output + &second.output,
                })
            }),
        }
    }
}

/// How a marker commit melds into its target once a rebase reaches it:
/// fixup keeps only the target's message, squash combines both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meld {
    Fixup,
    Squash,
}

impl Meld {
    fn word(self) -> &'static str {
        match self {
            Meld::Fixup => "fixup",
            Meld::Squash => "squash",
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Action;
    use crate::app::tests::actions;
    use crate::git::app::tests::{keys, settle, status_app};
    use crate::git::fake::Call;
    use crate::git::op::{
        Commit, CommitKind, CommitOptions, Op, Plan, Rebase, RebaseOnto, RebaseOptions, Rev,
        RevQuery,
    };
    use crate::ui::component::Component;

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    #[test]
    fn commit_hands_the_terminal_to_git() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "c-sc");
        assert!(matches!(actions(&rx)[..], [Action::Suspend]));
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(Op::Commit(Commit {
                kind: CommitKind::New,
                options: CommitOptions {
                    signoff: true,
                    ..Default::default()
                },
            }))]
        );
    }

    #[test]
    fn instant_fixup_commits_then_autosquashes_from_the_parent() {
        let (mut app, fake, rx) = status_app();
        fake.set_rev(RevQuery::Verify(rev("def5678^")), "0123456");
        keys(&mut app, "cF");
        // The picker offers branches with the commit at point first; type
        // the target instead.
        app.prompt.input_mut().unwrap().state.text = "def5678".into();
        app.handle_key(&crate::ui::keymap::KeyPress::new(
            ratatui::crossterm::event::KeyCode::Enter,
            ratatui::crossterm::event::KeyModifiers::NONE,
        ));
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![
                Op::Commit(Commit {
                    kind: CommitKind::Fixup(rev("def5678")),
                    options: CommitOptions::default(),
                }),
                Op::Rebase(Rebase {
                    onto: RebaseOnto::Upstream(rev("def5678^")),
                    options: RebaseOptions {
                        autosquash: true,
                        autostash: true,
                        ..Default::default()
                    },
                    plan: Plan::Generated,
                }),
            ])]
        );
    }

    #[test]
    fn fixup_refuses_with_nothing_staged() {
        let (mut app, fake, _rx) = status_app();
        let mut snapshot = app.snapshot.clone().unwrap();
        snapshot.staged = Default::default();
        app.snapshot = Some(snapshot);
        keys(&mut app, "cf");
        assert_eq!(app.message.as_deref(), Some("nothing staged"));
        assert!(!app.prompt.is_open());
        assert!(fake.ops().is_empty());
    }
}
