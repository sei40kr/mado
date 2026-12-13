//! The fetch menu: from the current branch's push-remote or upstream, a
//! picked remote or all of them, down to one remote branch or an explicit
//! refspec.

use crate::git::op::{Fetch, FetchFrom, FetchOptions, List, Op, Refspec};

use super::super::menu::{Group, Item, MenuDef, TransientAction, switch};
use super::super::{App, Input};
use super::branch::BranchAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchAction {
    PushRemote,
    Upstream,
    /// A picked remote.
    Elsewhere,
    All,
    /// One picked remote branch.
    Branch,
    Refspec,
}

macro_rules! action {
    ($key:literal, $desc:literal, $action:ident) => {
        Item::Action {
            key: $key,
            desc: $desc,
            build: |o: &FetchOptions| TransientAction::Fetch(FetchAction::$action, *o),
        }
    };
}

pub static FETCH: MenuDef<FetchOptions> = MenuDef {
    title: "Fetch",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                switch!(
                    "-p",
                    "--prune",
                    "Prune deleted branches",
                    FetchOptions,
                    prune
                ),
                switch!("-t", "--tags", "Fetch all tags", FetchOptions, tags),
                switch!("-F", "--force", "Force", FetchOptions, force),
            ],
        },
        Group {
            title: "Fetch from",
            items: &[
                action!("p", "push-remote", PushRemote),
                action!("u", "upstream", Upstream),
                action!("e", "elsewhere", Elsewhere),
                action!("a", "all remotes", All),
            ],
        },
        Group {
            title: "Fetch",
            items: &[
                action!("o", "another branch", Branch),
                action!("r", "explicit refspec", Refspec),
            ],
        },
        Group {
            title: "Configure",
            items: &[Item::Action {
                key: "C",
                desc: "variables...",
                build: |_| TransientAction::Branch(BranchAction::Configure),
            }],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn fetch_action(&mut self, action: FetchAction, options: FetchOptions) {
        let fetch = move |remote, refspec| {
            Op::Fetch(Fetch {
                from: FetchFrom::Remote(remote),
                refspec,
                options,
            })
        };
        match action {
            FetchAction::PushRemote => {
                let Some(branch) = self.need_branch() else {
                    return;
                };
                if let Some(remote) = self.push_remote(&branch) {
                    self.run_op(format!("fetch {remote}"), fetch(remote, None));
                }
            }
            FetchAction::Upstream => {
                let Some(branch) = self.need_branch() else {
                    return;
                };
                if let Some((remote, _)) = self.upstream_of(&branch) {
                    self.run_op(format!("fetch {remote}"), fetch(remote, None));
                }
            }
            FetchAction::Elsewhere => self.pick_remote("Fetch from remote", move |app, remote| {
                app.run_op(format!("fetch {remote}"), fetch(remote, None));
            }),
            FetchAction::All => {
                let from = FetchFrom::All;
                let op = Op::Fetch(Fetch {
                    from,
                    refspec: None,
                    options,
                });
                self.run_op("fetch --all", op);
            }
            FetchAction::Branch => {
                let targets = self.git.list(List::RemoteBranches);
                self.pick("Fetch branch", targets, move |app, target| {
                    if let Some((remote, branch)) = app.split_remote_branch(&target) {
                        let desc = format!("fetch {remote} {branch}");
                        app.run_op(desc, fetch(remote, Some(Refspec::name(&branch))));
                    }
                });
            }
            FetchAction::Refspec => self.pick_remote("Fetch from remote", move |app, remote| {
                app.input = Some(Input::plain("Fetch refspec", move |app, spec| {
                    if let Some(spec) = app.accept(Refspec::parse(&spec)) {
                        let desc = format!("fetch {spec} from {remote}");
                        app.run_op(desc, fetch(remote, Some(spec)));
                    }
                }));
            }),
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
    use crate::git::op::{
        BranchVar, Fetch, FetchFrom, FetchOptions, List, Name, Op, Refspec, Variable,
    };

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn answer(app: &mut App, text: &str) {
        app.input.as_mut().unwrap().state.text = text.into();
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    fn fetch(remote: &str, refspec: Option<&str>) -> Op {
        Op::Fetch(Fetch {
            from: FetchFrom::Remote(name(remote)),
            refspec: refspec.map(|r| Refspec::parse(r).unwrap()),
            options: FetchOptions::default(),
        })
    }

    #[test]
    fn fetch_menu_over_the_status_buffer() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "f-p");
        let mut terminal = Terminal::new(TestBackend::new(72, 22)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn all_remotes_with_the_switches() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "f-p-ta");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Fetch(Fetch {
                from: FetchFrom::All,
                refspec: None,
                options: FetchOptions {
                    prune: true,
                    tags: true,
                    force: false,
                },
            })]
        );
        assert_eq!(app.message.as_deref(), Some("fetch --all done"));
    }

    #[test]
    fn push_remote_fetches_its_remote() {
        let (mut app, fake, rx) = status_app();
        fake.set_variable(&Variable::RemotePushDefault, "fork");
        keys(&mut app, "fp");
        settle(&mut app, &rx);
        assert_eq!(fake.ops(), vec![fetch("fork", None)]);
    }

    #[test]
    fn upstream_fetches_its_remote() {
        let (mut app, fake, rx) = status_app();
        let var = |v| Variable::Branch(name("main"), v);
        fake.set_variable(&var(BranchVar::Remote), "origin");
        fake.set_variable(&var(BranchVar::Merge), "refs/heads/main");
        keys(&mut app, "fu");
        settle(&mut app, &rx);
        assert_eq!(fake.ops(), vec![fetch("origin", None)]);
    }

    #[test]
    fn upstream_without_one_says_so() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "fu");
        assert_eq!(app.message.as_deref(), Some("no upstream configured"));
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn picked_remote_branch_or_refspec() {
        let cases: [(&str, &[&str], Op); 3] = [
            ("fe", &["origin"], fetch("origin", None)),
            ("fo", &["origin/topic"], fetch("origin", Some("topic"))),
            (
                "fr",
                &["origin", "refs/tags/*:refs/tags/*"],
                fetch("origin", Some("refs/tags/*:refs/tags/*")),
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
            assert_eq!(fake.ops(), vec![op], "{keys_}");
        }
    }
}
