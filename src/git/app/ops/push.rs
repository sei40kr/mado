//! The push menu: the current branch to its push-remote, upstream or a
//! picked remote branch, another branch, explicit refspecs, matching
//! branches, a tag or all tags. Also the lookups pull and fetch share: the
//! push-remote (`branch.<name>.pushRemote`, else `remote.pushDefault`) and
//! the upstream (`branch.<name>.remote` and `.merge`).

use crate::git::op::{BranchVar, List, Name, Op, Push, PushOptions, Refspec, Variable};

use super::super::menu::{Group, Item, MenuDef, TransientAction, switch};
use super::super::{App, Input};
use super::branch::BranchAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushAction {
    /// The current branch to its push-remote.
    PushRemote,
    /// The current branch to its upstream.
    Upstream,
    /// The current branch to a picked remote branch.
    Elsewhere,
    /// A picked branch to a picked remote branch.
    Other,
    Refspecs,
    Matching,
    Tag,
    Tags,
}

macro_rules! action {
    ($key:literal, $desc:literal, $action:ident) => {
        Item::Action {
            key: $key,
            desc: $desc,
            build: |o: &PushOptions| TransientAction::Push(PushAction::$action, *o),
        }
    };
}

pub static PUSH: MenuDef<PushOptions> = MenuDef {
    title: "Push",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                switch!(
                    "-f",
                    "--force-with-lease",
                    "Force with lease",
                    PushOptions,
                    force_with_lease
                ),
                switch!("-F", "--force", "Force", PushOptions, force),
                switch!("-h", "--no-verify", "Disable hooks", PushOptions, no_verify),
                switch!("-n", "--dry-run", "Dry run", PushOptions, dry_run),
                switch!("-T", "--tags", "Include all tags", PushOptions, tags),
                switch!(
                    "-t",
                    "--follow-tags",
                    "Include related annotated tags",
                    PushOptions,
                    follow_tags
                ),
            ],
        },
        Group {
            title: "Push current branch to",
            items: &[
                action!("p", "push-remote", PushRemote),
                action!("u", "upstream", Upstream),
                action!("e", "elsewhere", Elsewhere),
            ],
        },
        Group {
            title: "Push",
            items: &[
                action!("o", "another branch", Other),
                action!("r", "explicit refspecs", Refspecs),
                action!("m", "matching branches", Matching),
                action!("T", "a tag", Tag),
                action!("t", "all tags", Tags),
            ],
        },
        Group {
            title: "Configure",
            items: &[Item::Action {
                key: "C",
                desc: "Set variables...",
                build: |_| TransientAction::Branch(BranchAction::Configure),
            }],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn push_action(&mut self, action: PushAction, options: PushOptions) {
        let push = move |remote, refspecs| {
            Op::Push(Push {
                remote,
                refspecs,
                options,
            })
        };
        match action {
            PushAction::PushRemote => {
                let Some(branch) = self.need_branch() else {
                    return;
                };
                let Some(remote) = self.push_remote(&branch) else {
                    return;
                };
                let desc = format!("push {branch} to {remote}");
                self.run_op(desc, push(remote, vec![Refspec::name(&branch)]));
            }
            PushAction::Upstream => {
                let Some(branch) = self.need_branch() else {
                    return;
                };
                let Some((remote, merge)) = self.upstream_of(&branch) else {
                    return;
                };
                let short = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
                let desc = format!("push {branch} to {remote}/{short}");
                self.run_op(desc, push(remote, vec![Refspec::map(&branch, &merge)]));
            }
            PushAction::Elsewhere => {
                if let Some(branch) = self.need_branch() {
                    self.push_elsewhere(branch, options);
                }
            }
            PushAction::Other => {
                let branches = self.git.list(List::Branches);
                self.pick_strict(
                    "Push branch",
                    branches,
                    "no branches",
                    move |app, branch| {
                        if let Some(branch) = app.accept(Name::parse(&branch)) {
                            app.push_elsewhere(branch, options);
                        }
                    },
                );
            }
            PushAction::Refspecs => self.pick_remote("Push to remote", move |app, remote| {
                let prompt = "Push refspecs (e.g. src:dst)";
                app.input = Some(Input::plain(prompt, move |app, specs| {
                    let refspecs = specs.split_whitespace().map(Refspec::parse).collect();
                    if let Some(refspecs) = app.accept(refspecs) {
                        app.run_op(format!("push {specs} to {remote}"), push(remote, refspecs));
                    }
                }));
            }),
            PushAction::Matching => {
                self.pick_remote("Push matching branches to", move |app, remote| {
                    let desc = format!("push matching branches to {remote}");
                    app.run_op(desc, push(remote, vec![Refspec::matching()]));
                })
            }
            PushAction::Tag => {
                let tags = self.git.list(List::Tags);
                self.pick_strict("Push tag", tags, "no tags", move |app, tag| {
                    let Some(tag) = app.accept(Name::parse(&tag)) else {
                        return;
                    };
                    app.pick_remote(format!("Push tag {tag} to"), move |app, remote| {
                        let desc = format!("push tag {tag} to {remote}");
                        app.run_op(desc, push(remote, vec![Refspec::name(&tag)]));
                    });
                });
            }
            PushAction::Tags => self.pick_remote("Push all tags to", move |app, remote| {
                let options = PushOptions {
                    tags: true,
                    ..options
                };
                let refspecs = Vec::new();
                let desc = format!("push all tags to {remote}");
                app.run_op(
                    desc,
                    Op::Push(Push {
                        remote,
                        refspecs,
                        options,
                    }),
                );
            }),
        }
    }

    /// Push `branch` to a picked remote branch.
    fn push_elsewhere(&mut self, branch: Name, options: PushOptions) {
        let targets = self.git.list(List::RemoteBranches);
        self.pick(format!("Push {branch} to"), targets, move |app, target| {
            let Some((remote, target)) = app.split_remote_branch(&target) else {
                return;
            };
            let desc = format!("push {branch} to {remote}/{target}");
            let refspecs = vec![Refspec::map(&branch, &format!("refs/heads/{target}"))];
            app.run_op(
                desc,
                Op::Push(Push {
                    remote,
                    refspecs,
                    options,
                }),
            );
        });
    }

    /// The current branch, or a message that there is none.
    pub(in crate::git::app) fn need_branch(&mut self) -> Option<Name> {
        let branch = self.current_branch_name();
        if branch.is_none() {
            self.message = Some("not on a branch".into());
        }
        branch
    }

    /// Where `branch` pushes by default, or a message on how to set it.
    pub(in crate::git::app) fn push_remote(&mut self, branch: &Name) -> Option<Name> {
        let own = Variable::Branch(branch.clone(), BranchVar::PushRemote);
        let remote = self.git.variable(&own);
        let Some(remote) = remote.or_else(|| self.git.variable(&Variable::RemotePushDefault))
        else {
            self.message =
                Some("no push-remote (set branch.<name>.pushRemote or remote.pushDefault)".into());
            return None;
        };
        self.accept(Name::parse(&remote))
    }

    /// The upstream of `branch` as its remote and merge ref
    /// (`refs/heads/main`), or a message that it has none.
    pub(in crate::git::app) fn upstream_of(&mut self, branch: &Name) -> Option<(Name, String)> {
        let var = |v| self.git.variable(&Variable::Branch(branch.clone(), v));
        let Some((remote, merge)) = var(BranchVar::Remote).zip(var(BranchVar::Merge)) else {
            self.message = Some("no upstream configured".into());
            return None;
        };
        Some((self.accept(Name::parse(&remote))?, merge))
    }

    /// Split `remote/branch` at a known remote, so a remote whose name has a
    /// slash splits right.
    pub(in crate::git::app) fn split_remote_branch(&mut self, value: &str) -> Option<(Name, Name)> {
        let remotes = self.git.list(List::Remotes);
        let known = remotes.iter().find_map(|r| {
            let rest = value.strip_prefix(r.as_str())?.strip_prefix('/')?;
            (!rest.is_empty()).then_some((r.as_str(), rest))
        });
        let Some((remote, branch)) = known.or_else(|| value.split_once('/')) else {
            self.message = Some("expected remote/branch".into());
            return None;
        };
        Some((
            self.accept(Name::parse(remote))?,
            self.accept(Name::parse(branch))?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use crate::git::app::App;
    use crate::git::app::tests::{keys, settle, status_app};
    use crate::git::op::{BranchVar, List, Name, Op, Push, PushOptions, Refspec, Variable};

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn answer(app: &mut App, text: &str) {
        app.input.as_mut().unwrap().state.text = text.into();
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    fn push(remote: &str, refspecs: Vec<Refspec>) -> Op {
        Op::Push(Push {
            remote: name(remote),
            refspecs,
            options: PushOptions::default(),
        })
    }

    #[test]
    fn push_menu_over_the_status_buffer() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "p-f");
        let mut terminal = Terminal::new(TestBackend::new(72, 26)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn push_remote_pushes_the_branch_with_the_switches() {
        let (mut app, fake, rx) = status_app();
        fake.set_variable(&Variable::RemotePushDefault, "fork");
        keys(&mut app, "p-f-tp");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Push(Push {
                remote: name("fork"),
                refspecs: vec![Refspec::name(&name("main"))],
                options: PushOptions {
                    force_with_lease: true,
                    follow_tags: true,
                    ..Default::default()
                },
            })]
        );
        assert_eq!(app.message.as_deref(), Some("push main to fork done"));
    }

    #[test]
    fn the_branch_push_remote_wins_over_the_default() {
        let (mut app, fake, rx) = status_app();
        fake.set_variable(&Variable::RemotePushDefault, "fork");
        let own = Variable::Branch(name("main"), BranchVar::PushRemote);
        fake.set_variable(&own, "origin");
        keys(&mut app, "pp");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![push("origin", vec![Refspec::name(&name("main"))])]
        );
    }

    #[test]
    fn push_remote_unset_says_how_to_set_it() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "pp");
        assert_eq!(
            app.message.as_deref(),
            Some("no push-remote (set branch.<name>.pushRemote or remote.pushDefault)")
        );
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn upstream_pushes_to_the_merge_ref() {
        let (mut app, fake, rx) = status_app();
        let var = |v| Variable::Branch(name("main"), v);
        fake.set_variable(&var(BranchVar::Remote), "origin");
        fake.set_variable(&var(BranchVar::Merge), "refs/heads/trunk");
        keys(&mut app, "pu");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![push(
                "origin",
                vec![Refspec::map(&name("main"), "refs/heads/trunk")]
            )]
        );
        assert_eq!(
            app.message.as_deref(),
            Some("push main to origin/trunk done")
        );
    }

    #[test]
    fn current_branch_actions_need_a_branch() {
        let (mut app, _fake, _rx) = status_app();
        app.snapshot.as_mut().unwrap().branch.head = None;
        keys(&mut app, "pu");
        assert_eq!(app.message.as_deref(), Some("not on a branch"));
    }

    #[test]
    fn elsewhere_splits_the_target_at_a_known_remote() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::Remotes, &["team/a"]);
        fake.set_list(List::RemoteBranches, &["team/a/feature"]);
        keys(&mut app, "pe");
        assert_eq!(app.input.as_ref().unwrap().state.prompt, "Push main to");
        answer(&mut app, "team/a/feature");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![push(
                "team/a",
                vec![Refspec::map(&name("main"), "refs/heads/feature")]
            )]
        );
    }

    #[test]
    fn another_branch_picks_the_branch_then_the_target() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::Branches, &["main", "topic"]);
        keys(&mut app, "po");
        answer(&mut app, "topic");
        answer(&mut app, "origin/topic");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![push(
                "origin",
                vec![Refspec::map(&name("topic"), "refs/heads/topic")]
            )]
        );
    }

    #[test]
    fn remote_actions_push_to_a_picked_remote() {
        let tag = || Refspec::name(&name("v1.0"));
        let cases: [(&str, &[&str], Op); 4] = [
            (
                "pr",
                &["origin", "main:next  :gone"],
                push(
                    "origin",
                    vec![
                        Refspec::parse("main:next").unwrap(),
                        Refspec::parse(":gone").unwrap(),
                    ],
                ),
            ),
            ("pm", &["origin"], push("origin", vec![Refspec::matching()])),
            ("pT", &["v1.0", "origin"], push("origin", vec![tag()])),
            (
                "pt",
                &["origin"],
                Op::Push(Push {
                    remote: name("origin"),
                    refspecs: Vec::new(),
                    options: PushOptions {
                        tags: true,
                        ..Default::default()
                    },
                }),
            ),
        ];
        for (keys_, answers, op) in cases {
            let (mut app, fake, rx) = status_app();
            fake.set_list(List::Remotes, &["origin"]);
            fake.set_list(List::Tags, &["v1.0"]);
            keys(&mut app, keys_);
            for a in answers {
                answer(&mut app, a);
            }
            settle(&mut app, &rx);
            assert_eq!(fake.ops(), vec![op], "{keys_}");
        }
    }

    #[test]
    fn configure_opens_the_branch_variables() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::LocalBranches, &["main"]);
        keys(&mut app, "pC");
        answer(&mut app, "main");
        assert_eq!(app.transient.as_ref().unwrap().title(), "Configure branch");
    }
}
