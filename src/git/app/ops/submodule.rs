//! The submodule menu. Add, register, populate, update and synchronize act
//! on every submodule; unpopulate and remove pick one, and remove confirms
//! since it deletes the submodule's working tree. Each action takes only
//! the switches git accepts on it.

use crate::git::op::{List, Location, Op, SubmoduleOp};

use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::{App, Input};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubmoduleChoices {
    force: bool,
    recursive: bool,
    no_fetch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmoduleAction {
    Add,
    Register,
    Populate,
    Update,
    Synchronize,
    Unpopulate,
    Remove,
}

pub static SUBMODULE: MenuDef<SubmoduleChoices> = MenuDef {
    title: "Submodule",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-f",
                    label: "--force",
                    desc: "Force",
                    toggle: |c| c.force = !c.force,
                    is_on: |c| c.force,
                },
                Item::Switch {
                    key: "-r",
                    label: "--recursive",
                    desc: "Recursive",
                    toggle: |c| c.recursive = !c.recursive,
                    is_on: |c| c.recursive,
                },
                Item::Switch {
                    key: "-N",
                    label: "--no-fetch",
                    desc: "Do not fetch",
                    toggle: |c| c.no_fetch = !c.no_fetch,
                    is_on: |c| c.no_fetch,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "a",
                    desc: "Add",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Add, *c),
                },
                Item::Action {
                    key: "r",
                    desc: "Register",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Register, *c),
                },
                Item::Action {
                    key: "p",
                    desc: "Populate",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Populate, *c),
                },
                Item::Action {
                    key: "u",
                    desc: "Update",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Update, *c),
                },
                Item::Action {
                    key: "s",
                    desc: "Synchronize",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Synchronize, *c),
                },
                Item::Action {
                    key: "d",
                    desc: "Unpopulate",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Unpopulate, *c),
                },
                Item::Action {
                    key: "k",
                    desc: "Remove",
                    build: |c| TransientAction::Submodule(SubmoduleAction::Remove, *c),
                },
            ],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn submodule_action(
        &mut self,
        action: SubmoduleAction,
        c: SubmoduleChoices,
    ) {
        let SubmoduleChoices {
            force,
            recursive,
            no_fetch,
        } = c;
        let run = |app: &mut App, desc: &str, op| app.run_op(desc, Op::Submodule(op));
        match action {
            SubmoduleAction::Add => {
                self.prompt
                    .open(Input::plain("Submodule url", move |app, url| {
                        if let Some(url) = app.accept(Location::parse(&url)) {
                            app.add_submodule(url, force);
                        }
                    }));
            }
            SubmoduleAction::Register => run(self, "register submodules", SubmoduleOp::Register),
            SubmoduleAction::Populate => run(
                self,
                "populate submodules",
                SubmoduleOp::Populate { recursive, force },
            ),
            SubmoduleAction::Update => run(
                self,
                "update submodules",
                SubmoduleOp::Update {
                    recursive,
                    no_fetch,
                    force,
                },
            ),
            SubmoduleAction::Synchronize => {
                run(self, "sync submodules", SubmoduleOp::Sync { recursive });
            }
            SubmoduleAction::Unpopulate => {
                let subs = self.git.list(List::Submodules);
                self.pick_strict(
                    "Unpopulate submodule",
                    subs,
                    "no submodules",
                    move |app, path| {
                        let desc = format!("deinit submodule {path}");
                        app.run_op(desc, Op::Submodule(SubmoduleOp::Unpopulate { path, force }));
                    },
                );
            }
            SubmoduleAction::Remove => {
                let subs = self.git.list(List::Submodules);
                self.pick_strict("Remove submodule", subs, "no submodules", |app, path| {
                    app.confirm_op(
                        format!("Remove submodule {path} and its working tree?"),
                        vec![path.to_string()],
                        format!("remove submodule {path}"),
                        Op::Submodule(SubmoduleOp::Remove(path)),
                    );
                });
            }
        }
    }

    fn add_submodule(&mut self, url: Location, force: bool) {
        let prompt = "Submodule path (blank for default)";
        let input = Input::plain(prompt, move |app, path| {
            let path = if path.is_empty() {
                None
            } else {
                let Some(path) = app.accept(Location::parse(&path)) else {
                    return;
                };
                Some(path)
            };
            let desc = format!("add submodule {url}");
            app.run_op(desc, Op::Submodule(SubmoduleOp::Add { url, path, force }));
        });
        self.prompt.open(input.allow_empty());
    }
}

#[cfg(test)]
mod tests {
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, status_app};
    use crate::git::op::{List, Location, Op, SubmoduleOp};

    use super::super::testing::{answer, finish, render_menu};

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Submodule));
    }

    #[test]
    fn add_asks_for_the_url_then_an_optional_path() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "oa");
        answer(&mut app, "https://example.com/lib.git");
        assert_eq!(
            app.prompt.input().unwrap().state.prompt,
            "Submodule path (blank for default)"
        );
        answer(&mut app, "");
        finish(&mut app, &rx);
        assert_eq!(
            app.message.as_deref(),
            Some("add submodule https://example.com/lib.git done")
        );
        keys(&mut app, "o-fa");
        answer(&mut app, "../lib");
        answer(&mut app, "vendor/my lib");
        finish(&mut app, &rx);
        let location = |s| Some(Location::parse(s).unwrap());
        assert_eq!(
            fake.ops(),
            vec![
                Op::Submodule(SubmoduleOp::Add {
                    url: location("https://example.com/lib.git").unwrap(),
                    path: None,
                    force: false,
                }),
                Op::Submodule(SubmoduleOp::Add {
                    url: location("../lib").unwrap(),
                    path: location("vendor/my lib"),
                    force: true,
                }),
            ]
        );
    }

    #[test]
    fn whole_set_actions_take_only_their_switches() {
        let (mut app, fake, rx) = status_app();
        for pressed in ["o-f-r-Nr", "o-f-r-Np", "o-f-r-Nu", "o-f-r-Ns"] {
            keys(&mut app, pressed);
            finish(&mut app, &rx);
        }
        assert_eq!(app.message.as_deref(), Some("sync submodules done"));
        assert_eq!(
            fake.ops(),
            [
                SubmoduleOp::Register,
                SubmoduleOp::Populate {
                    recursive: true,
                    force: true,
                },
                SubmoduleOp::Update {
                    recursive: true,
                    no_fetch: true,
                    force: true,
                },
                SubmoduleOp::Sync { recursive: true },
            ]
            .map(Op::Submodule)
        );
    }

    #[test]
    fn unpopulate_and_remove_pick_a_submodule() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "od");
        assert_eq!(app.message.as_deref(), Some("no submodules"));
        fake.set_list(List::Submodules, &["vendor/lib", "vendor/other"]);
        keys(&mut app, "o-fd");
        answer(&mut app, "other");
        finish(&mut app, &rx);
        assert_eq!(
            app.message.as_deref(),
            Some("deinit submodule vendor/other done")
        );
        keys(&mut app, "ok");
        answer(&mut app, "lib");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Remove submodule vendor/lib and its working tree?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![
                Op::Submodule(SubmoduleOp::Unpopulate {
                    path: "vendor/other".into(),
                    force: true,
                }),
                Op::Submodule(SubmoduleOp::Remove("vendor/lib".into())),
            ]
        );
    }
}
