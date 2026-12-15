//! The worktree menu: check out an existing or a new branch in a new linked
//! worktree, move one, or delete one. Delete confirms, since it removes a
//! checked-out tree. `--force` overrides git's safety checks on each.

use crate::git::op::{List, Location, Name, Op, Rev, WorktreeOp};

use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::{App, Input};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeAction {
    Checkout,
    CheckoutNew,
    Move,
    Delete,
}

/// The menu's only choice is `--force`.
pub static WORKTREE: MenuDef<bool> = MenuDef {
    title: "Worktree",
    groups: &[
        Group {
            title: "Arguments",
            items: &[Item::Switch {
                key: "-f",
                label: "--force",
                desc: "Force",
                toggle: |force| *force = !*force,
                is_on: |force| *force,
            }],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "b",
                    desc: "Checkout branch",
                    build: |f| TransientAction::Worktree(WorktreeAction::Checkout, *f),
                },
                Item::Action {
                    key: "c",
                    desc: "Checkout new branch",
                    build: |f| TransientAction::Worktree(WorktreeAction::CheckoutNew, *f),
                },
                Item::Action {
                    key: "m",
                    desc: "Move",
                    build: |f| TransientAction::Worktree(WorktreeAction::Move, *f),
                },
                Item::Action {
                    key: "k",
                    desc: "Delete",
                    build: |f| TransientAction::Worktree(WorktreeAction::Delete, *f),
                },
            ],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn worktree_action(&mut self, action: WorktreeAction, force: bool) {
        match action {
            WorktreeAction::Checkout => {
                self.prompt
                    .open(Input::plain("Create worktree at path", move |app, path| {
                        if let Some(path) = app.accept(Location::parse(&path)) {
                            app.checkout_in_worktree(path, force);
                        }
                    }));
            }
            WorktreeAction::CheckoutNew => {
                self.prompt
                    .open(Input::plain("New branch name", move |app, name| {
                        if let Some(name) = app.accept(Name::parse(&name)) {
                            app.new_branch_worktree(name, force);
                        }
                    }));
            }
            WorktreeAction::Move => {
                let worktrees = self.git.list(List::LinkedWorktrees);
                self.pick_strict(
                    "Move worktree",
                    worktrees,
                    "no linked worktrees",
                    move |app, from| {
                        app.prompt
                            .open(Input::plain(format!("Move {from} to"), move |app, to| {
                                if let Some(to) = app.accept(Location::parse(&to)) {
                                    let desc = format!("move worktree {from} to {to}");
                                    app.run_op(
                                        desc,
                                        Op::Worktree(WorktreeOp::Move { from, to, force }),
                                    );
                                }
                            }));
                    },
                );
            }
            WorktreeAction::Delete => {
                let worktrees = self.git.list(List::LinkedWorktrees);
                self.pick_strict(
                    "Delete worktree",
                    worktrees,
                    "no linked worktrees",
                    move |app, path| {
                        app.confirm_op(
                            format!("Delete worktree {path}?"),
                            vec![format!("{path} and the changes uncommitted there")],
                            format!("remove worktree {path}"),
                            Op::Worktree(WorktreeOp::Remove { path, force }),
                        );
                    },
                );
            }
        }
    }

    fn checkout_in_worktree(&mut self, path: Location, force: bool) {
        let branches = self.git.list(List::Branches);
        self.pick(
            format!("Checkout branch in {path}"),
            branches,
            move |app, branch| {
                if let Some(branch) = app.accept(Rev::parse(&branch)) {
                    let desc = format!("worktree {path} checkout {branch}");
                    app.run_op(
                        desc,
                        Op::Worktree(WorktreeOp::Add {
                            path,
                            branch,
                            force,
                        }),
                    );
                }
            },
        );
    }

    /// Pick the new branch's start, then the worktree path.
    fn new_branch_worktree(&mut self, name: Name, force: bool) {
        let revs = self.revs_at_point();
        self.pick(
            format!("Create branch {name} starting at"),
            revs,
            move |app, start| {
                let Some(start) = app.accept(Rev::parse(&start)) else {
                    return;
                };
                app.prompt
                    .open(Input::plain("Create worktree at path", move |app, path| {
                        if let Some(path) = app.accept(Location::parse(&path)) {
                            let desc = format!("worktree {path} new branch {name}");
                            let op = WorktreeOp::AddBranch {
                                name,
                                path,
                                start,
                                force,
                            };
                            app.run_op(desc, Op::Worktree(op));
                        }
                    }));
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, status_app};
    use crate::git::op::{List, Location, Name, Op, Rev, WorktreeOp};

    use super::super::testing::{answer, finish, render_menu};

    fn location(s: &str) -> Location {
        Location::parse(s).unwrap()
    }

    fn prompt(app: &crate::git::app::App) -> &str {
        &app.prompt.input().unwrap().state.prompt
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Worktree));
    }

    #[test]
    fn checkout_asks_for_the_path_then_the_branch() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::Branches, &["main", "topic"]);
        keys(&mut app, "W-fb");
        answer(&mut app, "../topic tree");
        assert_eq!(prompt(&app), "Checkout branch in ../topic tree");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(
            app.message.as_deref(),
            Some("worktree ../topic tree checkout topic done")
        );
        assert_eq!(
            fake.ops(),
            vec![Op::Worktree(WorktreeOp::Add {
                path: location("../topic tree"),
                branch: Rev::parse("topic").unwrap(),
                force: true,
            })]
        );
    }

    #[test]
    fn checkout_new_asks_for_name_start_and_path() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "Wc");
        answer(&mut app, "wip");
        assert_eq!(prompt(&app), "Create branch wip starting at");
        answer(&mut app, "main");
        assert_eq!(prompt(&app), "Create worktree at path");
        answer(&mut app, "../wip");
        finish(&mut app, &rx);
        assert_eq!(
            app.message.as_deref(),
            Some("worktree ../wip new branch wip done")
        );
        assert_eq!(
            fake.ops(),
            vec![Op::Worktree(WorktreeOp::AddBranch {
                name: Name::parse("wip").unwrap(),
                path: location("../wip"),
                start: Rev::parse("main").unwrap(),
                force: false,
            })]
        );
    }

    #[test]
    fn move_and_delete_pick_a_linked_worktree() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "Wm");
        assert_eq!(app.message.as_deref(), Some("no linked worktrees"));
        fake.set_list(List::LinkedWorktrees, &["/src/wip", "/src/topic"]);
        keys(&mut app, "Wm");
        answer(&mut app, "wip");
        assert_eq!(prompt(&app), "Move /src/wip to");
        answer(&mut app, "/src/old wip");
        finish(&mut app, &rx);
        assert_eq!(
            app.message.as_deref(),
            Some("move worktree /src/wip to /src/old wip done")
        );
        keys(&mut app, "W-fk");
        answer(&mut app, "topic");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Delete worktree /src/topic?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![
                Op::Worktree(WorktreeOp::Move {
                    from: "/src/wip".into(),
                    to: location("/src/old wip"),
                    force: false,
                }),
                Op::Worktree(WorktreeOp::Remove {
                    path: "/src/topic".into(),
                    force: true,
                }),
            ]
        );
    }
}
