//! The stash menu: stash the index and worktree three ways, or apply, pop
//! or drop a picked stash. The picker offers the stash at point first;
//! drop confirms, since the stash is lost.

use crate::git::op::{Op, Rev, StashOp, StashWhat, Untracked};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::section::SectionValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashAction {
    Push(StashWhat),
    /// Apply, pop or drop a picked stash.
    Use(StashUse),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashUse {
    Apply,
    Pop,
    Drop,
}

// `--include-untracked` and `--all` are two values of one choice, so
// turning one on turns the other off.
pub static STASH: MenuDef<Untracked> = MenuDef {
    title: "Stash",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-u",
                    label: "--include-untracked",
                    desc: "Also save untracked files",
                    toggle: |u| *u = toggled(*u, Untracked::Include),
                    is_on: |u| *u == Untracked::Include,
                },
                Item::Switch {
                    key: "-a",
                    label: "--all",
                    desc: "Also save untracked and ignored files",
                    toggle: |u| *u = toggled(*u, Untracked::All),
                    is_on: |u| *u == Untracked::All,
                },
            ],
        },
        Group {
            title: "Stash",
            items: &[
                Item::Action {
                    key: "z",
                    desc: "both (index and worktree)",
                    build: |u| TransientAction::Stash(StashAction::Push(StashWhat::Both), *u),
                },
                Item::Action {
                    key: "i",
                    desc: "index (staged changes only)",
                    build: |u| TransientAction::Stash(StashAction::Push(StashWhat::Index), *u),
                },
                Item::Action {
                    key: "x",
                    desc: "keeping index",
                    build: |u| TransientAction::Stash(StashAction::Push(StashWhat::KeepIndex), *u),
                },
            ],
        },
        Group {
            title: "Use",
            items: &[
                Item::Action {
                    key: "a",
                    desc: "Apply",
                    build: |u| TransientAction::Stash(StashAction::Use(StashUse::Apply), *u),
                },
                Item::Action {
                    key: "p",
                    desc: "Pop",
                    build: |u| TransientAction::Stash(StashAction::Use(StashUse::Pop), *u),
                },
                Item::Action {
                    key: "k",
                    desc: "Drop",
                    build: |u| TransientAction::Stash(StashAction::Use(StashUse::Drop), *u),
                },
            ],
        },
    ],
};

fn toggled(current: Untracked, switch: Untracked) -> Untracked {
    if current == switch {
        Untracked::Leave
    } else {
        switch
    }
}

impl App {
    pub(in crate::git::app) fn stash_action(&mut self, action: StashAction, untracked: Untracked) {
        match action {
            StashAction::Push(what) => {
                let desc = match what {
                    StashWhat::Both => "stash",
                    StashWhat::Index => "stash index",
                    StashWhat::KeepIndex => "stash keeping index",
                };
                self.run_op(desc, Op::Stash(StashOp::Push { what, untracked }));
            }
            StashAction::Use(how) => self.use_stash(how),
        }
    }

    fn use_stash(&mut self, how: StashUse) {
        let prompt = match how {
            StashUse::Apply => "Apply stash",
            StashUse::Pop => "Pop stash",
            StashUse::Drop => "Drop stash",
        };
        let stashes = self.stashes_at_point();
        self.pick_strict(prompt, stashes, "no stashes", move |app, picked| {
            let Some(index) = stash_index(&picked) else {
                return;
            };
            let stash = Rev::stash(index);
            match how {
                StashUse::Apply => {
                    app.run_op(format!("apply {stash}"), Op::Stash(StashOp::Apply(index)));
                }
                StashUse::Pop => app.run_op(format!("pop {stash}"), Op::Stash(StashOp::Pop(index))),
                StashUse::Drop => app.confirm_op(
                    format!("Drop {stash}?"),
                    vec![picked.clone()],
                    format!("drop {stash}"),
                    Op::Stash(StashOp::Drop(index)),
                ),
            }
        });
    }

    /// The stash list as `stash@{N}: message`, the stash at point first.
    fn stashes_at_point(&self) -> Vec<String> {
        let mut stashes = self
            .snapshot
            .as_ref()
            .map_or_else(Vec::new, |s| s.stashes.clone());
        if let SectionValue::Stash { index } = self.value_at_point()
            && let Some(i) = stashes.iter().position(|s| s.index == index)
        {
            let at_point = stashes.remove(i);
            stashes.insert(0, at_point);
        }
        stashes
            .iter()
            .map(|s| format!("{}: {}", Rev::stash(s.index), s.message))
            .collect()
    }
}

/// The `N` of a `stash@{N}: message` candidate.
fn stash_index(candidate: &str) -> Option<usize> {
    let rest = candidate.strip_prefix("stash@{")?;
    rest.split_once('}')?.0.parse().ok()
}

#[cfg(test)]
mod tests {
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{goto, keys, recv, status_app};
    use crate::git::op::{Op, StashOp, StashWhat, Untracked};
    use crate::git::types::StashInfo;

    use super::super::testing::{answer, finish, render_menu};

    fn push(what: StashWhat, untracked: Untracked) -> Op {
        Op::Stash(StashOp::Push { what, untracked })
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Stash));
    }

    #[test]
    fn push_stashes_with_the_untracked_choice() {
        let (mut app, fake, rx) = status_app();
        for pressed in ["Z-uz", "Z-u-ax", "Z-a-ai"] {
            keys(&mut app, pressed);
            finish(&mut app, &rx);
        }
        assert_eq!(app.message.as_deref(), Some("stash index done"));
        assert_eq!(
            fake.ops(),
            vec![
                push(StashWhat::Both, Untracked::Include),
                push(StashWhat::KeepIndex, Untracked::All),
                push(StashWhat::Index, Untracked::Leave),
            ]
        );
    }

    #[test]
    fn use_picks_a_stash_the_one_at_point_first() {
        let (mut app, fake, rx) = status_app();
        let mut snapshot = app.snapshot.clone().unwrap();
        snapshot.stashes = vec![
            StashInfo {
                index: 0,
                message: "WIP on main".into(),
            },
            StashInfo {
                index: 1,
                message: "On main: fix".into(),
            },
        ];
        fake.set_snapshot(snapshot);
        app.refresh();
        let ev = recv(&rx);
        app.update(ev);
        goto(&mut app, "stash@{1}");
        keys(&mut app, "Za");
        assert_eq!(
            app.prompt.input().unwrap().state.candidates,
            ["stash@{1}: On main: fix", "stash@{0}: WIP on main"]
        );
        answer(&mut app, "");
        finish(&mut app, &rx);
        assert_eq!(app.message.as_deref(), Some("apply stash@{1} done"));
        keys(&mut app, "Zp");
        answer(&mut app, "WIP");
        finish(&mut app, &rx);
        keys(&mut app, "Zk");
        answer(&mut app, "fix");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Drop stash@{1}?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![
                Op::Stash(StashOp::Apply(1)),
                Op::Stash(StashOp::Pop(0)),
                Op::Stash(StashOp::Drop(1)),
            ]
        );
    }

    #[test]
    fn use_without_stashes_says_so() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "Zk");
        assert_eq!(app.message.as_deref(), Some("no stashes"));
        assert!(!app.prompt.is_open());
    }
}
