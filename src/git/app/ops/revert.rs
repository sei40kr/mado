//! The revert menu: pick a revision and revert it with a new commit, or
//! onto the worktree and index only. While a revert is stopped the menu
//! continues, skips or aborts it.

use crate::git::op::{Op, Rev, Revert, RevertOptions, Sequencer, SequencerStep, Strategy};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::args;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevertAction {
    Commit,
    /// Revert onto the worktree and index without committing.
    Changes,
}

// `--edit` and `--no-edit` are the two values of `edit`, which starts on.
// Without either git would still edit, so neither lit reads as no-edit.
pub static REVERT: MenuDef<RevertOptions> = MenuDef {
    title: "Revert",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-m",
                    label: "--mainline",
                    desc: "Replay merge relative to parent",
                    set: |o, t| {
                        o.mainline = args::count(t)?;
                        Ok(())
                    },
                    shown: |o| o.mainline.map(|n| n.to_string()),
                    picker: true,
                },
                Item::Switch {
                    key: "-e",
                    label: "--edit",
                    desc: "Edit commit message",
                    toggle: |o| o.edit = !o.edit,
                    is_on: |o| o.edit,
                },
                Item::Switch {
                    key: "-E",
                    label: "--no-edit",
                    desc: "Don't edit commit message",
                    toggle: |o| o.edit = !o.edit,
                    is_on: |o| !o.edit,
                },
                Item::Arg {
                    key: "=s",
                    label: "--strategy",
                    desc: "Strategy",
                    set: |o, t| {
                        o.strategy = args::optional(t, Strategy::parse)?;
                        Ok(())
                    },
                    shown: |o| o.strategy.as_ref().map(ToString::to_string),
                    picker: true,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "V",
                    desc: "Revert commit",
                    build: |o| TransientAction::Revert(RevertAction::Commit, o.clone()),
                },
                Item::Action {
                    key: "v",
                    desc: "Revert changes",
                    build: |o| TransientAction::Revert(RevertAction::Changes, o.clone()),
                },
            ],
        },
    ],
};

/// Shown while a revert is stopped: the sequencer can only go on, skip or
/// give up.
pub static REVERT_IN_PROGRESS: MenuDef<()> = MenuDef {
    title: "Revert (in progress)",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "V",
                desc: "Continue",
                build: |_| TransientAction::Sequencer(Sequencer::Revert, SequencerStep::Continue),
            },
            Item::Action {
                key: "s",
                desc: "Skip this commit",
                build: |_| TransientAction::Sequencer(Sequencer::Revert, SequencerStep::Skip),
            },
            Item::Action {
                key: "a",
                desc: "Abort revert",
                build: |_| TransientAction::Sequencer(Sequencer::Revert, SequencerStep::Abort),
            },
        ],
    }],
};

impl App {
    pub(in crate::git::app) fn revert_action(
        &mut self,
        action: RevertAction,
        options: RevertOptions,
    ) {
        let (prompt, commit) = match action {
            RevertAction::Commit => ("Revert commit", true),
            RevertAction::Changes => ("Revert changes", false),
        };
        let revs = self.revs_at_point();
        self.pick(prompt, revs, move |app, rev| {
            let Some(rev) = app.accept(Rev::parse(&rev)) else {
                return;
            };
            let desc = format!("revert {rev}");
            // `--edit` stops for the message, which reverting changes never
            // commits.
            let edits = commit && options.edit;
            let op = Op::Revert(Revert {
                rev,
                commit,
                options,
            });
            if edits {
                app.request_editor(desc, move |git| git.run_in_editor(&op));
            } else {
                app.run_op(desc, op);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, status_app};
    use crate::git::fake::Call;
    use crate::git::op::{Op, Rev, Revert, RevertOptions, Sequencer, SequencerStep, Strategy};
    use crate::git::types::RepoState;

    use super::super::testing::{answer, finish, render_menu, stopped_app};

    fn revert(commit: bool, options: RevertOptions) -> Op {
        Op::Revert(Revert {
            rev: Rev::parse("abc1234").unwrap(),
            commit,
            options,
        })
    }

    fn no_edit() -> RevertOptions {
        RevertOptions {
            edit: false,
            ..Default::default()
        }
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Revert));
    }

    #[test]
    fn revert_commit_edits_the_message_by_default() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "_V");
        answer(&mut app, "abc1234");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(revert(true, RevertOptions::default()))]
        );
    }

    #[test]
    fn edit_and_no_edit_replace_each_other() {
        let (mut app, fake, rx) = status_app();
        for pressed in ["_-EV", "_-eV"] {
            keys(&mut app, pressed);
            answer(&mut app, "abc1234");
            finish(&mut app, &rx);
        }
        keys(&mut app, "_-E-EV");
        answer(&mut app, "abc1234");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![
                Call::Run(revert(true, no_edit())),
                Call::Run(revert(true, no_edit())),
                Call::RunInEditor(revert(true, RevertOptions::default())),
            ]
        );
    }

    #[test]
    fn revert_changes_runs_in_the_background_with_the_chosen_arguments() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "_-m");
        assert_eq!(app.prompt.input().unwrap().state.candidates, ["1", "2"]);
        answer(&mut app, "1");
        keys(&mut app, "=s");
        answer(&mut app, "resolve");
        keys(&mut app, "v");
        answer(&mut app, "abc1234");
        finish(&mut app, &rx);
        let options = RevertOptions {
            mainline: NonZeroUsize::new(1),
            strategy: Some(Strategy::parse("resolve").unwrap()),
            edit: true,
        };
        assert_eq!(fake.ops(), vec![revert(false, options)]);
        assert_eq!(app.message.as_deref(), Some("revert abc1234 done"));
    }

    #[test]
    fn in_progress_continues_skips_or_aborts() {
        let (mut app, fake, rx) = stopped_app(RepoState::Reverting);
        keys(&mut app, "_V");
        app.run_editor();
        keys(&mut app, "_a");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Abort the revert in progress?")
        );
        keys(&mut app, "n_s");
        finish(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![
                Call::RunInEditor(Op::Sequencer(Sequencer::Revert, SequencerStep::Continue)),
                Call::Run(Op::Sequencer(Sequencer::Revert, SequencerStep::Skip)),
            ]
        );
    }

    #[test]
    fn in_progress_steps_refuse_once_the_revert_is_over() {
        let (mut app, fake, _rx) = stopped_app(RepoState::Reverting);
        keys(&mut app, "_");
        app.snapshot.as_mut().unwrap().state = None;
        keys(&mut app, "s");
        assert_eq!(app.message.as_deref(), Some("no revert in progress"));
        assert!(fake.calls().is_empty() && app.busy.is_none());
    }
}
