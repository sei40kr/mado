//! The remote menu: add, rename, remove and prune remotes, chaining
//! prompts, and the variables of the current remote or a picked one.

use crate::git::op::{BranchVar, List, Location, Name, Op, RemoteOp, RemoteVar, Variable};
use crate::ui::transient::{OpenMenu, TransientState};

use super::super::command::Menu;
use super::super::menu::{Group, Item, MenuDef, TransientAction, switch};
use super::super::{App, Input};
use super::variable::{VarState, variable};

/// The remote menus' choices; the variables are read when the menu opens,
/// and `None` hides one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteChoices {
    /// Fetch the remote right after adding it.
    pub fetch_after_add: bool,
    pub url: Option<VarState>,
    pub fetch: Option<VarState>,
    pub push_url: Option<VarState>,
    pub push: Option<VarState>,
    pub tag_opt: Option<VarState>,
    pub follow_remote_head: Option<VarState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteAction {
    Add {
        fetch: bool,
    },
    Rename,
    Remove,
    /// Open the variables of a picked remote.
    Configure,
    /// Delete its stale remote-tracking branches.
    Prune,
}

macro_rules! action {
    ($key:literal, $desc:literal, $action:ident) => {
        Item::Action {
            key: $key,
            desc: $desc,
            build: |_| TransientAction::Remote(RemoteAction::$action),
        }
    };
}

/// The per-remote variables: the current remote's in the remote menu, a
/// picked one's in the configure menu.
const REMOTE_VARIABLES: Group<RemoteChoices> = Group {
    title: "Variables",
    items: &[
        variable!("u", RemoteChoices, url),
        variable!("U", RemoteChoices, fetch),
        variable!("s", RemoteChoices, push_url),
        variable!("S", RemoteChoices, push),
        variable!("O", RemoteChoices, tag_opt),
        variable!("h", RemoteChoices, follow_remote_head),
    ],
};

pub static REMOTE: MenuDef<RemoteChoices> = MenuDef {
    title: "Remote",
    groups: &[
        REMOTE_VARIABLES,
        Group {
            title: "Arguments for add",
            items: &[switch!(
                "-f",
                "-f",
                "Fetch after add",
                RemoteChoices,
                fetch_after_add
            )],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "a",
                    desc: "Add",
                    build: |s| {
                        let fetch = s.fetch_after_add;
                        TransientAction::Remote(RemoteAction::Add { fetch })
                    },
                },
                action!("r", "Rename", Rename),
                action!("k", "Remove", Remove),
                action!("C", "Configure...", Configure),
                action!("p", "Prune stale branches", Prune),
            ],
        },
    ],
};

/// The variables of an explicitly picked remote.
pub static REMOTE_CONFIGURE: MenuDef<RemoteChoices> = MenuDef {
    title: "Configure remote",
    groups: &[REMOTE_VARIABLES],
};

impl App {
    /// The remote menu with the current remote's variables.
    pub(in crate::git::app) fn remote_menu(&self) -> Box<dyn OpenMenu<TransientAction>> {
        let choices = self.remote_choices(self.current_remote());
        Box::new(TransientState::with_choices(&REMOTE, choices))
    }

    /// `fetch_after_add` starts on; the variables are hidden without a
    /// remote.
    fn remote_choices(&self, remote: Option<Name>) -> RemoteChoices {
        let var = |v| {
            let remote = remote.clone()?;
            Some(self.var_state(Variable::Remote(remote, v)))
        };
        RemoteChoices {
            fetch_after_add: true,
            url: var(RemoteVar::Url),
            fetch: var(RemoteVar::Fetch),
            push_url: var(RemoteVar::PushUrl),
            push: var(RemoteVar::Push),
            tag_opt: var(RemoteVar::TagOpt),
            follow_remote_head: var(RemoteVar::FollowRemoteHead),
        }
    }

    /// The current branch's remote, else the only remote.
    fn current_remote(&self) -> Option<Name> {
        let branch = self.current_branch_name();
        let remote = branch
            .and_then(|b| self.git.variable(&Variable::Branch(b, BranchVar::Remote)))
            .filter(|r| r != ".")
            .or_else(|| match self.git.list(List::Remotes).as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            })?;
        Name::parse(&remote).ok()
    }

    pub(in crate::git::app) fn remote_action(&mut self, action: RemoteAction) {
        match action {
            RemoteAction::Add { fetch } => {
                self.input = Some(Input::plain("Remote name", move |app, name| {
                    let Some(name) = app.accept(Name::parse(&name)) else {
                        return;
                    };
                    app.input = Some(Input::plain("Remote url", move |app, url| {
                        if let Some(url) = app.accept(Location::parse(&url)) {
                            let desc = format!("add remote {name}");
                            app.run_op(desc, Op::Remote(RemoteOp::Add { name, url, fetch }));
                        }
                    }));
                }));
            }
            RemoteAction::Rename => self.pick_remote("Rename remote", |app, from| {
                app.input = Some(Input::plain(format!("Rename {from} to"), move |app, to| {
                    if let Some(to) = app.accept(Name::parse(&to)) {
                        let desc = format!("rename remote {from} to {to}");
                        app.run_op(desc, Op::Remote(RemoteOp::Rename { from, to }));
                    }
                }));
            }),
            RemoteAction::Remove => self.pick_remote("Remove remote", |app, remote| {
                let desc = format!("remove remote {remote}");
                app.run_op(desc, Op::Remote(RemoteOp::Remove(remote)));
            }),
            RemoteAction::Configure => self.pick_remote("Configure remote", |app, remote| {
                let choices = app.remote_choices(Some(remote));
                let menu = TransientState::with_choices(&REMOTE_CONFIGURE, choices);
                app.transient = Some(Box::new(menu));
                app.menu = Some(Menu::Remote);
            }),
            RemoteAction::Prune => {
                self.pick_remote("Prune stale branches of remote", |app, remote| {
                    let desc = format!("prune remote {remote}");
                    app.run_op(desc, Op::Remote(RemoteOp::Prune(remote)));
                })
            }
        }
    }

    pub(in crate::git::app) fn pick_remote(
        &mut self,
        prompt: impl Into<String>,
        on_pick: impl FnOnce(&mut App, Name) + 'static,
    ) {
        let remotes = self.git.list(List::Remotes);
        self.pick_strict(prompt, remotes, "no remotes", move |app, remote| {
            if let Some(remote) = app.accept(Name::parse(&remote)) {
                on_pick(app, remote);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use crate::git::app::App;
    use crate::git::app::tests::{keys, settle, status_app};
    use crate::git::op::{BranchVar, List, Location, Name, Op, RemoteOp, RemoteVar, Variable};

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn answer(app: &mut App, text: &str) {
        app.input.as_mut().unwrap().state.text = text.into();
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    #[test]
    fn remote_menu_over_the_status_buffer() {
        let (mut app, fake, _rx) = status_app();
        let origin = |v| Variable::Remote(name("origin"), v);
        fake.set_variable(&Variable::Branch(name("main"), BranchVar::Remote), "origin");
        fake.set_variable(&origin(RemoteVar::Url), "https://example.com/repo.git");
        fake.set_variable(
            &origin(RemoteVar::Fetch),
            "+refs/heads/*:refs/remotes/origin/*",
        );
        fake.set_variable(&origin(RemoteVar::TagOpt), "--no-tags");
        keys(&mut app, "M");
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn add_asks_for_the_name_then_the_url_and_fetches() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "Ma");
        answer(&mut app, "upstream");
        assert_eq!(app.input.as_ref().unwrap().state.prompt, "Remote url");
        answer(&mut app, "../upstream repo");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Remote(RemoteOp::Add {
                name: name("upstream"),
                url: Location::parse("../upstream repo").unwrap(),
                fetch: true,
            })]
        );
    }

    #[test]
    fn add_without_fetch() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "M-fa");
        answer(&mut app, "upstream");
        answer(&mut app, "../up");
        settle(&mut app, &rx);
        let ops = fake.ops();
        assert!(
            matches!(
                ops.as_slice(),
                [Op::Remote(RemoteOp::Add { fetch: false, .. })]
            ),
            "{ops:?}"
        );
    }

    #[test]
    fn rename_remove_and_prune_act_on_a_picked_remote() {
        let cases: [(&str, &[&str], Op); 3] = [
            (
                "Mr",
                &["origin", "mirror"],
                Op::Remote(RemoteOp::Rename {
                    from: name("origin"),
                    to: name("mirror"),
                }),
            ),
            (
                "Mk",
                &["origin"],
                Op::Remote(RemoteOp::Remove(name("origin"))),
            ),
            (
                "Mp",
                &["origin"],
                Op::Remote(RemoteOp::Prune(name("origin"))),
            ),
        ];
        for (keys_, answers, op) in cases {
            let (mut app, fake, rx) = status_app();
            fake.set_list(List::Remotes, &["origin"]);
            keys(&mut app, keys_);
            for a in answers {
                answer(&mut app, a);
            }
            settle(&mut app, &rx);
            assert_eq!(fake.ops(), vec![op]);
        }
    }

    #[test]
    fn remote_pickers_without_remotes_say_so() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "Mk");
        assert!(app.input.is_none());
        assert_eq!(app.message.as_deref(), Some("no remotes"));
    }

    #[test]
    fn variables_scope_to_the_only_remote_and_tag_opt_cycles() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Remotes, &["origin"]);
        keys(&mut app, "MOO");
        let tag_opt = Variable::Remote(name("origin"), RemoteVar::TagOpt);
        assert_eq!(
            fake.ops(),
            vec![
                Op::SetVariable(tag_opt.clone(), Some("--no-tags".into())),
                Op::SetVariable(tag_opt, Some("--tags".into())),
            ]
        );
    }

    #[test]
    fn variables_hide_without_a_remote() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Remotes, &["origin", "fork"]);
        keys(&mut app, "Mu");
        assert_eq!(app.message.as_deref(), Some("key not bound in this menu"));
    }

    #[test]
    fn configure_opens_the_variables_of_a_picked_remote() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Remotes, &["origin", "fork"]);
        keys(&mut app, "MC");
        answer(&mut app, "fork");
        assert_eq!(app.transient.as_ref().unwrap().title(), "Configure remote");
        keys(&mut app, "u");
        let input = &app.input.as_ref().unwrap().state;
        assert_eq!(input.prompt, "Set remote.fork.url");
        assert_eq!(input.candidates, vec!["(unset)"]);
        answer(&mut app, "../fork");
        assert_eq!(
            fake.ops(),
            vec![Op::SetVariable(
                Variable::Remote(name("fork"), RemoteVar::Url),
                Some("../fork".into())
            )]
        );
    }
}
