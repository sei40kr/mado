//! The cherry-pick menu: pick a revision and apply it onto HEAD, as a new
//! commit or onto the worktree and index only. While a cherry-pick is
//! stopped the menu continues, skips or aborts it.

use std::num::NonZeroUsize;

use crate::git::op::{CherryPick, CherryPickOptions, Op, Rev, Sequencer, SequencerStep, Strategy};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::args;

/// The cherry-pick menu's choices. `--ff` and `-x` exclude each other: a
/// fast-forward reuses the commit, so no new message can reference it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CherryPickChoices {
    pub mainline: Option<NonZeroUsize>,
    pub strategy: Option<Strategy>,
    pub reuse: Option<Reuse>,
    pub edit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reuse {
    FastForward,
    Reference,
}

impl Default for CherryPickChoices {
    /// `--ff` starts on, as in Magit.
    fn default() -> Self {
        Self {
            mainline: None,
            strategy: None,
            reuse: Some(Reuse::FastForward),
            edit: false,
        }
    }
}

impl CherryPickChoices {
    fn toggle(&mut self, reuse: Reuse) {
        self.reuse = (self.reuse != Some(reuse)).then_some(reuse);
    }

    fn options(&self) -> CherryPickOptions {
        CherryPickOptions {
            mainline: self.mainline,
            strategy: self.strategy.clone(),
            ff: self.reuse == Some(Reuse::FastForward),
            reference: self.reuse == Some(Reuse::Reference),
            edit: self.edit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CherryPickAction {
    Pick,
    /// Apply the changes without committing.
    Apply,
}

pub static CHERRY_PICK: MenuDef<CherryPickChoices> = MenuDef {
    title: "Cherry-pick",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-m",
                    label: "--mainline",
                    desc: "Replay merge relative to parent",
                    set: |c, t| {
                        c.mainline = args::count(t)?;
                        Ok(())
                    },
                    shown: |c| c.mainline.map(|n| n.to_string()),
                    picker: true,
                },
                Item::Arg {
                    key: "=s",
                    label: "--strategy",
                    desc: "Strategy",
                    set: |c, t| {
                        c.strategy = args::optional(t, Strategy::parse)?;
                        Ok(())
                    },
                    shown: |c| c.strategy.as_ref().map(ToString::to_string),
                    picker: true,
                },
                Item::Switch {
                    key: "-F",
                    label: "--ff",
                    desc: "Attempt fast-forward",
                    toggle: |c| c.toggle(Reuse::FastForward),
                    is_on: |c| c.reuse == Some(Reuse::FastForward),
                },
                Item::Switch {
                    key: "-x",
                    label: "-x",
                    desc: "Reference cherry in commit message",
                    toggle: |c| c.toggle(Reuse::Reference),
                    is_on: |c| c.reuse == Some(Reuse::Reference),
                },
                Item::Switch {
                    key: "-e",
                    label: "--edit",
                    desc: "Edit commit messages",
                    toggle: |c| c.edit = !c.edit,
                    is_on: |c| c.edit,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "A",
                    desc: "Pick",
                    build: |c| TransientAction::CherryPick(CherryPickAction::Pick, c.options()),
                },
                Item::Action {
                    key: "a",
                    desc: "Apply",
                    build: |c| TransientAction::CherryPick(CherryPickAction::Apply, c.options()),
                },
            ],
        },
    ],
};

/// Shown while a cherry-pick is stopped: the sequencer can only go on,
/// skip or give up.
pub static CHERRY_PICK_IN_PROGRESS: MenuDef<()> = MenuDef {
    title: "Cherry-pick (in progress)",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "A",
                desc: "Continue",
                build: |_| {
                    TransientAction::Sequencer(Sequencer::CherryPick, SequencerStep::Continue)
                },
            },
            Item::Action {
                key: "s",
                desc: "Skip this commit",
                build: |_| TransientAction::Sequencer(Sequencer::CherryPick, SequencerStep::Skip),
            },
            Item::Action {
                key: "a",
                desc: "Abort cherry-pick",
                build: |_| TransientAction::Sequencer(Sequencer::CherryPick, SequencerStep::Abort),
            },
        ],
    }],
};

impl App {
    pub(in crate::git::app) fn cherry_pick_action(
        &mut self,
        action: CherryPickAction,
        options: CherryPickOptions,
    ) {
        let (prompt, commit) = match action {
            CherryPickAction::Pick => ("Cherry-pick", true),
            CherryPickAction::Apply => ("Apply changes from commit", false),
        };
        let revs = self.revs_at_point();
        self.pick(prompt, revs, move |app, rev| {
            let Some(rev) = app.accept(Rev::parse(&rev)) else {
                return;
            };
            let desc = format!("cherry-pick {rev}");
            // `--edit` stops for the message, which applying never commits.
            let edits = commit && options.edit;
            let op = Op::CherryPick(CherryPick {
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
    use crate::git::op::{
        CherryPick, CherryPickOptions, Op, Rev, Sequencer, SequencerStep, Strategy,
    };
    use crate::git::types::RepoState;

    use super::super::testing::{answer, finish, render_menu, stopped_app};

    fn pick(commit: bool, options: CherryPickOptions) -> Op {
        Op::CherryPick(CherryPick {
            rev: Rev::parse("abc1234").unwrap(),
            commit,
            options,
        })
    }

    fn ff() -> CherryPickOptions {
        CherryPickOptions {
            ff: true,
            ..Default::default()
        }
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::CherryPick));
    }

    #[test]
    fn pick_fast_forwards_by_default_with_the_chosen_arguments() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "A-m");
        assert_eq!(app.input.as_ref().unwrap().state.candidates, ["1", "2"]);
        answer(&mut app, "2");
        keys(&mut app, "=s");
        answer(&mut app, "ours");
        keys(&mut app, "A");
        answer(&mut app, "abc1234");
        finish(&mut app, &rx);
        let options = CherryPickOptions {
            mainline: NonZeroUsize::new(2),
            strategy: Some(Strategy::parse("ours").unwrap()),
            ..ff()
        };
        assert_eq!(fake.ops(), vec![pick(true, options)]);
        assert_eq!(app.message.as_deref(), Some("cherry-pick abc1234 done"));
    }

    #[test]
    fn a_mainline_must_be_positive() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "A-m");
        answer(&mut app, "0");
        assert_eq!(app.message.as_deref(), Some("0 is not a positive number"));
    }

    #[test]
    fn ff_and_reference_replace_each_other() {
        let (mut app, fake, rx) = status_app();
        for pressed in ["A-xA", "A-x-FA", "A-FA"] {
            keys(&mut app, pressed);
            answer(&mut app, "abc1234");
            finish(&mut app, &rx);
        }
        let reference = CherryPickOptions {
            reference: true,
            ..Default::default()
        };
        assert_eq!(
            fake.ops(),
            vec![
                pick(true, reference),
                pick(true, ff()),
                pick(true, CherryPickOptions::default()),
            ]
        );
    }

    #[test]
    fn edit_takes_the_foreground_but_apply_never_does() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "A-eA");
        answer(&mut app, "abc1234");
        app.run_editor();
        keys(&mut app, "A-ea");
        answer(&mut app, "abc1234");
        finish(&mut app, &rx);
        let edit = CherryPickOptions { edit: true, ..ff() };
        assert_eq!(
            fake.calls(),
            vec![
                Call::RunInEditor(pick(true, edit.clone())),
                Call::Run(pick(false, edit)),
            ]
        );
    }

    #[test]
    fn in_progress_continues_skips_or_aborts() {
        let (mut app, fake, rx) = stopped_app(RepoState::CherryPicking);
        keys(&mut app, "AA");
        app.run_editor();
        keys(&mut app, "Aa");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Abort the cherry-pick in progress?")
        );
        keys(&mut app, "n");
        keys(&mut app, "As");
        finish(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![
                Call::RunInEditor(Op::Sequencer(
                    Sequencer::CherryPick,
                    SequencerStep::Continue
                )),
                Call::Run(Op::Sequencer(Sequencer::CherryPick, SequencerStep::Skip)),
            ]
        );
    }
}
