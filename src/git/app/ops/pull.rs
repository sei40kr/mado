//! The pull menu: into the current branch from its push-remote, its
//! upstream or a picked remote branch, plus the branch's `rebase` variable.

use crate::git::op::{BranchVar, List, Name, Op, Pull, PullMode, PullOptions, Variable};
use crate::ui::transient::{OpenMenu, TransientState};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::branch::BranchAction;
use super::variable::{VarState, variable};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullChoices {
    pub options: PullOptions,
    /// `branch.<current>.rebase`; `None` while detached hides it.
    pub rebase: Option<VarState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullAction {
    PushRemote,
    Upstream,
    /// A picked remote branch.
    Elsewhere,
}

/// A switch over one `PullMode`; turning it on replaces the other mode.
macro_rules! mode {
    ($key:literal, $label:literal, $desc:literal, $mode:ident) => {
        Item::Switch {
            key: $key,
            label: $label,
            desc: $desc,
            toggle: |s: &mut PullChoices| {
                s.options.mode = match s.options.mode {
                    PullMode::$mode => PullMode::Default,
                    _ => PullMode::$mode,
                }
            },
            is_on: |s: &PullChoices| s.options.mode == PullMode::$mode,
        }
    };
}

macro_rules! action {
    ($key:literal, $desc:literal, $action:ident) => {
        Item::Action {
            key: $key,
            desc: $desc,
            build: |s: &PullChoices| TransientAction::Pull(PullAction::$action, s.options),
        }
    };
}

pub static PULL: MenuDef<PullChoices> = MenuDef {
    title: "Pull",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                mode!("-f", "--ff-only", "Fast-forward only", FfOnly),
                mode!("-r", "--rebase", "Rebase local commits", Rebase),
                Item::Switch {
                    key: "-F",
                    label: "--force",
                    desc: "Force",
                    toggle: |s| s.options.force = !s.options.force,
                    is_on: |s| s.options.force,
                },
            ],
        },
        Group {
            title: "Pull into current branch from",
            items: &[
                action!("p", "push-remote", PushRemote),
                action!("u", "upstream", Upstream),
                action!("e", "elsewhere", Elsewhere),
            ],
        },
        Group {
            title: "Configure",
            items: &[
                variable!("r", PullChoices, rebase),
                Item::Action {
                    key: "C",
                    desc: "variables...",
                    build: |_| TransientAction::Branch(BranchAction::Configure),
                },
            ],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn pull_menu(&self) -> Box<dyn OpenMenu<TransientAction>> {
        let rebase = self
            .current_branch_name()
            .map(|b| self.var_state(Variable::Branch(b, BranchVar::Rebase)));
        let choices = PullChoices {
            options: PullOptions::default(),
            rebase,
        };
        Box::new(TransientState::with_choices(&PULL, choices))
    }

    pub(in crate::git::app) fn pull_action(&mut self, action: PullAction, options: PullOptions) {
        match action {
            PullAction::PushRemote => {
                let Some(branch) = self.need_branch() else {
                    return;
                };
                let Some(remote) = self.push_remote(&branch) else {
                    return;
                };
                let desc = format!("pull {remote}/{branch}");
                self.run_op(
                    desc,
                    Op::Pull(Pull {
                        remote,
                        branch,
                        options,
                    }),
                );
            }
            PullAction::Upstream => {
                let Some(current) = self.need_branch() else {
                    return;
                };
                let Some((remote, merge)) = self.upstream_of(&current) else {
                    return;
                };
                let short = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
                let Some(branch) = self.accept(Name::parse(short)) else {
                    return;
                };
                let desc = format!("pull {remote}/{branch}");
                self.run_op(
                    desc,
                    Op::Pull(Pull {
                        remote,
                        branch,
                        options,
                    }),
                );
            }
            PullAction::Elsewhere => {
                let targets = self.git.list(List::RemoteBranches);
                self.pick("Pull from", targets, move |app, target| {
                    if let Some((remote, branch)) = app.split_remote_branch(&target) {
                        let desc = format!("pull {remote}/{branch}");
                        app.run_op(
                            desc,
                            Op::Pull(Pull {
                                remote,
                                branch,
                                options,
                            }),
                        );
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use crate::git::app::App;
    use crate::git::app::tests::{keys, settle, status_app};
    use crate::git::op::{BranchVar, List, Name, Op, Pull, PullMode, PullOptions, Variable};

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn answer(app: &mut App, text: &str) {
        app.input.as_mut().unwrap().state.text = text.into();
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    fn pull(remote: &str, branch: &str, options: PullOptions) -> Op {
        Op::Pull(Pull {
            remote: name(remote),
            branch: name(branch),
            options,
        })
    }

    #[test]
    fn pull_menu_over_the_status_buffer() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "F-r");
        let mut terminal = Terminal::new(TestBackend::new(72, 22)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn ff_only_and_rebase_replace_each_other() {
        let (mut app, fake, rx) = status_app();
        fake.set_variable(&Variable::RemotePushDefault, "origin");
        // --rebase replaces --ff-only; --force rides along.
        keys(&mut app, "F-f-r-Fp");
        settle(&mut app, &rx);
        let rebase = PullOptions {
            mode: PullMode::Rebase,
            force: true,
        };
        assert_eq!(fake.ops(), vec![pull("origin", "main", rebase)]);

        // --ff-only replaces --rebase, and toggling it again leaves neither.
        let (mut app, fake, rx) = status_app();
        fake.set_variable(&Variable::RemotePushDefault, "origin");
        keys(&mut app, "F-r-f-fp");
        settle(&mut app, &rx);
        let options = PullOptions::default();
        assert_eq!(fake.ops(), vec![pull("origin", "main", options)]);
    }

    #[test]
    fn upstream_pulls_the_merge_branch() {
        let (mut app, fake, rx) = status_app();
        let var = |v| Variable::Branch(name("main"), v);
        fake.set_variable(&var(BranchVar::Remote), "origin");
        fake.set_variable(&var(BranchVar::Merge), "refs/heads/trunk");
        keys(&mut app, "Fu");
        settle(&mut app, &rx);
        let options = PullOptions::default();
        assert_eq!(fake.ops(), vec![pull("origin", "trunk", options)]);
        assert_eq!(app.message.as_deref(), Some("pull origin/trunk done"));
    }

    #[test]
    fn push_remote_without_one_says_so() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "Fp");
        assert!(app.message.unwrap().starts_with("no push-remote"));
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn elsewhere_pulls_a_picked_remote_branch() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::Remotes, &["origin"]);
        keys(&mut app, "Fe");
        answer(&mut app, "origin/topic");
        settle(&mut app, &rx);
        let options = PullOptions::default();
        assert_eq!(fake.ops(), vec![pull("origin", "topic", options)]);
    }

    #[test]
    fn elsewhere_needs_remote_and_branch() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "Fe");
        answer(&mut app, "topic");
        assert_eq!(app.message.as_deref(), Some("expected remote/branch"));
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn rebase_variable_cycles_in_the_menu() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "Fr");
        assert_eq!(
            fake.ops(),
            vec![Op::SetVariable(
                Variable::Branch(name("main"), BranchVar::Rebase),
                Some("true".into())
            )]
        );
        assert_eq!(app.transient.as_ref().unwrap().title(), "Pull");
    }
}
