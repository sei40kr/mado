//! The rebase menu. Plain rebases run in the background; the interactive
//! switch, and the interactive action, open the in-app todo editor on the
//! commits to replay. Modify, reword and remove rebase from a commit's
//! parent with a prepared plan that sets just that commit's action (Magit's
//! magit-rebase-edit/reword/remove-commit); autosquash accepts the todo git
//! generates. While a rebase is in progress the menu continues, skips,
//! edits the todo or aborts it.

use crate::git::op::{
    BranchVar, Name, Op, Plan, Rebase, RebaseOnto, RebaseOptions, Rev, RevQuery, Sequencer,
    SequencerStep, Variable,
};
use crate::git::todo::{self, TodoAction, TodoEntry};
use crate::git::types::RepoState;

use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::{App, TodoTarget};

/// The rebase menu's choices: the options git gets, and whether to edit
/// the todo first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RebaseChoices {
    pub options: RebaseOptions,
    pub interactive: bool,
}

impl Default for RebaseChoices {
    /// Autostash starts on, as in Magit.
    fn default() -> Self {
        Self {
            options: RebaseOptions {
                autostash: true,
                ..Default::default()
            },
            interactive: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebaseAction {
    OntoPushRemote,
    OntoUpstream,
    Elsewhere,
    Interactive,
    /// Replay the commits from a picked one onto a picked base.
    Subset,
    /// Fold the `fixup!`/`squash!` commits not on the upstream into their
    /// targets.
    Autosquash,
    /// Stop at a commit to amend it.
    Modify,
    Reword,
    Remove,
}

pub static REBASE: MenuDef<RebaseChoices> = MenuDef {
    title: "Rebase",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-k",
                    label: "--keep-empty",
                    desc: "Keep empty commits",
                    toggle: |c| c.options.keep_empty = !c.options.keep_empty,
                    is_on: |c| c.options.keep_empty,
                },
                Item::Switch {
                    key: "-d",
                    label: "--committer-date-is-author-date",
                    desc: "Use author date as committer date",
                    toggle: |c| {
                        c.options.committer_date_is_author_date =
                            !c.options.committer_date_is_author_date
                    },
                    is_on: |c| c.options.committer_date_is_author_date,
                },
                Item::Switch {
                    key: "-t",
                    label: "--ignore-date",
                    desc: "Use current time as author date",
                    toggle: |c| c.options.ignore_date = !c.options.ignore_date,
                    is_on: |c| c.options.ignore_date,
                },
                Item::Switch {
                    key: "-a",
                    label: "--autosquash",
                    desc: "Autosquash",
                    toggle: |c| c.options.autosquash = !c.options.autosquash,
                    is_on: |c| c.options.autosquash,
                },
                Item::Switch {
                    key: "-A",
                    label: "--autostash",
                    desc: "Autostash",
                    toggle: |c| c.options.autostash = !c.options.autostash,
                    is_on: |c| c.options.autostash,
                },
                Item::Switch {
                    key: "-i",
                    label: "--interactive",
                    desc: "Interactive",
                    toggle: |c| c.interactive = !c.interactive,
                    is_on: |c| c.interactive,
                },
                Item::Switch {
                    key: "-h",
                    label: "--no-verify",
                    desc: "Disable hooks",
                    toggle: |c| c.options.no_verify = !c.options.no_verify,
                    is_on: |c| c.options.no_verify,
                },
            ],
        },
        Group {
            title: "Rebase onto",
            items: &[
                Item::Action {
                    key: "p",
                    desc: "Rebase onto push-remote",
                    build: |c| TransientAction::Rebase(RebaseAction::OntoPushRemote, *c),
                },
                Item::Action {
                    key: "u",
                    desc: "Rebase onto upstream",
                    build: |c| TransientAction::Rebase(RebaseAction::OntoUpstream, *c),
                },
                Item::Action {
                    key: "e",
                    desc: "Rebase onto elsewhere",
                    build: |c| TransientAction::Rebase(RebaseAction::Elsewhere, *c),
                },
            ],
        },
        Group {
            title: "Rebase",
            items: &[
                Item::Action {
                    key: "i",
                    desc: "Rebase interactively",
                    build: |c| TransientAction::Rebase(RebaseAction::Interactive, *c),
                },
                Item::Action {
                    key: "s",
                    desc: "Rebase a subset",
                    build: |c| TransientAction::Rebase(RebaseAction::Subset, *c),
                },
                Item::Action {
                    key: "f",
                    desc: "Autosquash",
                    build: |c| TransientAction::Rebase(RebaseAction::Autosquash, *c),
                },
                Item::Action {
                    key: "m",
                    desc: "Modify a commit",
                    build: |c| TransientAction::Rebase(RebaseAction::Modify, *c),
                },
                Item::Action {
                    key: "w",
                    desc: "Reword a commit",
                    build: |c| TransientAction::Rebase(RebaseAction::Reword, *c),
                },
                Item::Action {
                    key: "k",
                    desc: "Remove a commit",
                    build: |c| TransientAction::Rebase(RebaseAction::Remove, *c),
                },
            ],
        },
    ],
};

/// Shown while a rebase is in progress: another cannot start, so the menu
/// only manages this one.
pub static REBASE_IN_PROGRESS: MenuDef<()> = MenuDef {
    title: "Rebase (in progress)",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "r",
                desc: "Continue",
                build: |_| TransientAction::Sequencer(Sequencer::Rebase, SequencerStep::Continue),
            },
            Item::Action {
                key: "s",
                desc: "Skip this commit",
                build: |_| TransientAction::Sequencer(Sequencer::Rebase, SequencerStep::Skip),
            },
            Item::Action {
                key: "e",
                desc: "Edit the todo list",
                build: |_| TransientAction::RebaseEditTodo,
            },
            Item::Action {
                key: "a",
                desc: "Abort rebase",
                build: |_| TransientAction::Sequencer(Sequencer::Rebase, SequencerStep::Abort),
            },
        ],
    }],
};

fn rebase(onto: RebaseOnto, options: RebaseOptions, plan: Plan) -> Op {
    Op::Rebase(Rebase {
        onto,
        options,
        plan,
    })
}

impl App {
    pub(in crate::git::app) fn rebase_action(&mut self, action: RebaseAction, c: RebaseChoices) {
        match action {
            RebaseAction::OntoPushRemote => {
                let Some(branch) = self.current_branch() else {
                    self.message = Some("not on a branch".into());
                    return;
                };
                let Some(name) = self.accept(Name::parse(&branch)) else {
                    return;
                };
                let remote = self
                    .git
                    .variable(&Variable::Branch(name, BranchVar::PushRemote))
                    .or_else(|| self.git.variable(&Variable::RemotePushDefault));
                let Some(remote) = remote else {
                    self.message = Some(
                        "no push-remote (set branch.<name>.pushRemote or remote.pushDefault)"
                            .into(),
                    );
                    return;
                };
                if let Some(rev) = self.accept(Rev::parse(&format!("{remote}/{branch}"))) {
                    self.rebase_onto(rev, c);
                }
            }
            RebaseAction::OntoUpstream => {
                if let Some(upstream) = self.rebase_upstream() {
                    self.rebase_onto(upstream, c);
                }
            }
            RebaseAction::Elsewhere => {
                let revs = self.revs_at_point();
                self.pick("Rebase onto", revs, move |app, rev| {
                    if let Some(rev) = app.accept(Rev::parse(&rev)) {
                        app.rebase_onto(rev, c);
                    }
                });
            }
            RebaseAction::Interactive => {
                let revs = self.revs_at_point();
                self.pick("Interactive rebase onto", revs, move |app, rev| {
                    if let Some(rev) = app.accept(Rev::parse(&rev)) {
                        app.edit_rebase_plan(&rev, RebaseOnto::Upstream(rev.clone()), c.options);
                    }
                });
            }
            RebaseAction::Subset => self.rebase_subset(c),
            RebaseAction::Autosquash => self.rebase_autosquash(c.options),
            RebaseAction::Modify => self.pick_rebase_commit("Modify commit", TodoAction::Edit, c),
            RebaseAction::Reword => {
                self.pick_rebase_commit("Reword commit", TodoAction::Reword, c);
            }
            RebaseAction::Remove => self.pick_rebase_commit("Remove commit", TodoAction::Drop, c),
        }
    }

    pub(in crate::git::app) fn rebase_edit_todo(&mut self) {
        if self.require_stopped(RepoState::Rebasing, "rebase") {
            self.edit_todo_in_progress();
        }
    }

    /// Rebase onto `rev`, through the todo editor when interactive.
    fn rebase_onto(&mut self, rev: Rev, c: RebaseChoices) {
        let onto = RebaseOnto::Upstream(rev.clone());
        if c.interactive {
            self.edit_rebase_plan(&rev, onto, c.options);
        } else {
            self.run_op(
                format!("rebase onto {rev}"),
                rebase(onto, c.options, Plan::None),
            );
        }
    }

    fn rebase_subset(&mut self, c: RebaseChoices) {
        let bases = self.revs_at_point();
        self.pick("Rebase subset onto", bases, move |app, onto| {
            let Some(onto) = app.accept(Rev::parse(&onto)) else {
                return;
            };
            let starts = app.revs_at_point();
            let prompt = format!("Rebase from commit (inclusive) onto {onto}");
            app.pick(prompt, starts, move |app, start| {
                let Some(start) = app.accept(Rev::parse(&start)) else {
                    return;
                };
                // The picked commit moves too, so the span starts at its parent.
                let after = start.parent();
                let subset = RebaseOnto::Subset {
                    onto: onto.clone(),
                    after: after.clone(),
                };
                if c.interactive {
                    app.edit_rebase_plan(&after, subset, c.options);
                } else {
                    let op = rebase(subset, c.options, Plan::None);
                    app.run_op(format!("rebase subset onto {onto}"), op);
                }
            });
        });
    }

    /// Open the todo editor on `base..HEAD`. mado, not git, writes this
    /// todo, so it applies `--autosquash` itself.
    fn edit_rebase_plan(&mut self, base: &Rev, onto: RebaseOnto, mut options: RebaseOptions) {
        let Some(mut entries) = self.rebase_plan(base) else {
            return;
        };
        if options.autosquash {
            entries = todo::autosquash(entries);
            options.autosquash = false;
        }
        let target = match &onto {
            RebaseOnto::Subset { onto, .. } => onto,
            _ => base,
        };
        let title = format!("Interactive rebase onto {target}");
        let plan = Plan::Prepared(entries.clone());
        let target = TodoTarget::Start(Rebase {
            onto,
            options,
            plan,
        });
        self.open_todo_editor(title, entries, target);
    }

    /// Autosquash onto the merge base with the upstream, which squashes
    /// without moving the branch. A `squash!` step opens `$EDITOR` for the
    /// combined message, so the rebase takes the foreground.
    fn rebase_autosquash(&mut self, mut options: RebaseOptions) {
        let Some(upstream) = self.rebase_upstream() else {
            return;
        };
        let Some(base) = self.git.merge_base(&upstream, &Rev::head()) else {
            self.message = Some(format!("no merge base with {upstream}"));
            return;
        };
        let Some(base) = self.accept(Rev::parse(&base)) else {
            return;
        };
        options.autosquash = true;
        let op = rebase(RebaseOnto::Upstream(base), options, Plan::Generated);
        self.request_editor("autosquash", move |git| git.run_in_editor(&op));
    }

    fn pick_rebase_commit(&mut self, prompt: &str, action: TodoAction, c: RebaseChoices) {
        let revs = self.revs_at_point();
        self.pick(prompt, revs, move |app, rev| {
            if let Some(rev) = app.accept(Rev::parse(&rev)) {
                app.rebase_commit(action, rev, c.options);
            }
        });
    }

    /// Rebase from `rev`'s parent with a plan that picks every commit but
    /// `rev`, which gets `action`. Reword opens `$EDITOR` for the message, so
    /// it takes the foreground; edit and drop never prompt.
    fn rebase_commit(&mut self, action: TodoAction, rev: Rev, options: RebaseOptions) {
        let base = rev.parent();
        if self
            .git
            .rev_parse(&RevQuery::Verify(base.clone()))
            .is_none()
        {
            self.message = Some(format!("{rev} has no parent to rebase from"));
            return;
        }
        let Some(mut entries) = self.rebase_plan(&base) else {
            return;
        };
        // The plan names commits by short hash; `rev` may be a branch.
        let Some(short) = self.git.rev_parse(&RevQuery::Short(rev.clone())) else {
            self.message = Some(format!("cannot resolve {rev}"));
            return;
        };
        let Some(entry) = entries.iter_mut().find(|e| e.hash == short) else {
            self.message = Some(format!("{rev} is not an ancestor of HEAD"));
            return;
        };
        entry.action = action;
        let verb = match action {
            TodoAction::Drop => "remove",
            other => other.word(),
        };
        let desc = format!("{verb} commit {short}");
        let op = rebase(RebaseOnto::Upstream(base), options, Plan::Prepared(entries));
        if action == TodoAction::Reword {
            self.request_editor(desc, move |git| git.run_in_editor(&op));
        } else {
            self.run_op(desc, op);
        }
    }

    /// The pick-everything plan for `base..HEAD`, or `None` with a message
    /// when it cannot be listed or is empty.
    fn rebase_plan(&mut self, base: &Rev) -> Option<Vec<TodoEntry>> {
        match self.git.plan(base) {
            Err(e) => self.message = Some(format!("rebase onto {base} failed: {e}")),
            Ok(entries) if entries.is_empty() => {
                self.message = Some(format!("no commits in {base}..HEAD"));
            }
            Ok(entries) => return Some(entries),
        }
        None
    }

    /// The current branch's upstream, or `None` with a message.
    fn rebase_upstream(&mut self) -> Option<Rev> {
        let upstream = self
            .snapshot
            .as_ref()
            .and_then(|s| s.branch.upstream.clone());
        let Some(upstream) = upstream else {
            self.message = Some("no upstream configured".into());
            return None;
        };
        self.accept(Rev::parse(&upstream))
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use crate::git::app::command::Menu;
    use crate::git::app::tests::{goto, keys, status_app};
    use crate::git::app::{BufferKind, TodoTarget};
    use crate::git::fake::Call;
    use crate::git::op::{
        BranchVar, Name, Op, Plan, Rebase, RebaseOnto, RebaseOptions, Rev, RevQuery, Sequencer,
        SequencerStep, Variable,
    };
    use crate::git::todo::{TodoAction, TodoEntry};
    use crate::git::types::RepoState;

    use super::super::testing::{answer, finish, render_menu, stopped_app};

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    fn entry(action: TodoAction, hash: &str, subject: &str) -> TodoEntry {
        TodoEntry {
            action,
            hash: hash.into(),
            subject: subject.into(),
        }
    }

    fn autostash() -> RebaseOptions {
        RebaseOptions {
            autostash: true,
            ..Default::default()
        }
    }

    fn rebase(onto: RebaseOnto, options: RebaseOptions, plan: Plan) -> Op {
        Op::Rebase(Rebase {
            onto,
            options,
            plan,
        })
    }

    fn onto(r: &str) -> RebaseOnto {
        RebaseOnto::Upstream(rev(r))
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Rebase));
    }

    #[test]
    fn onto_upstream_autostashes_by_default() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "ru");
        finish(&mut app, &rx);
        keys(&mut app, "r-A-ku");
        finish(&mut app, &rx);
        let keep_empty = RebaseOptions {
            keep_empty: true,
            ..Default::default()
        };
        assert_eq!(
            fake.ops(),
            vec![
                rebase(onto("origin/main"), autostash(), Plan::None),
                rebase(onto("origin/main"), keep_empty, Plan::None),
            ]
        );
        assert_eq!(app.message.as_deref(), Some("rebase onto origin/main done"));
    }

    #[test]
    fn onto_push_remote_falls_back_to_the_push_default() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "rp");
        assert_eq!(
            app.message.as_deref(),
            Some("no push-remote (set branch.<name>.pushRemote or remote.pushDefault)")
        );
        fake.set_variable(&Variable::RemotePushDefault, "fork");
        keys(&mut app, "rp");
        finish(&mut app, &rx);
        let main = Name::parse("main").unwrap();
        fake.set_variable(&Variable::Branch(main, BranchVar::PushRemote), "mine");
        keys(&mut app, "rp");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![
                rebase(onto("fork/main"), autostash(), Plan::None),
                rebase(onto("mine/main"), autostash(), Plan::None),
            ]
        );
    }

    #[test]
    fn elsewhere_rebases_onto_the_picked_revision() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "re");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![rebase(onto("topic"), autostash(), Plan::None)]
        );
    }

    #[test]
    fn subset_replays_from_the_picked_commit() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "rs");
        answer(&mut app, "topic");
        assert_eq!(
            app.prompt.input().unwrap().state.prompt,
            "Rebase from commit (inclusive) onto topic"
        );
        answer(&mut app, "def5678");
        finish(&mut app, &rx);
        let subset = RebaseOnto::Subset {
            onto: rev("topic"),
            after: rev("def5678^"),
        };
        assert_eq!(fake.ops(), vec![rebase(subset, autostash(), Plan::None)]);
    }

    #[test]
    fn interactive_edits_the_plan_then_runs_it_in_the_foreground() {
        let (mut app, fake, _rx) = status_app();
        let plan = vec![
            entry(TodoAction::Pick, "def5678", "first"),
            entry(TodoAction::Pick, "abc1234", "second"),
        ];
        fake.set_plan(plan.clone());
        keys(&mut app, "ri");
        answer(&mut app, "origin/main");
        let buf = app.buffers.last().unwrap();
        assert_eq!(buf.kind, BufferKind::RebaseTodo);
        assert_eq!(buf.title, "Interactive rebase onto origin/main");
        goto(&mut app, "def5678");
        keys(&mut app, "d");
        let ctrl_c = KeyPress::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        app.handle_key(&ctrl_c);
        app.handle_key(&ctrl_c);
        app.run_editor();
        let mut edited = plan;
        edited[0].action = TodoAction::Drop;
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(rebase(
                onto("origin/main"),
                autostash(),
                Plan::Prepared(edited)
            ))]
        );
    }

    #[test]
    fn the_interactive_switch_autosquashes_the_plan_itself() {
        let (mut app, fake, _rx) = status_app();
        fake.set_plan(vec![
            entry(TodoAction::Pick, "aaa1111", "first"),
            entry(TodoAction::Pick, "bbb2222", "second"),
            entry(TodoAction::Pick, "ccc3333", "fixup! first"),
        ]);
        keys(&mut app, "r-i-au");
        let todo = app.buffers.last().unwrap().todo.clone().unwrap();
        assert_eq!(
            todo.entries,
            vec![
                entry(TodoAction::Pick, "aaa1111", "first"),
                entry(TodoAction::Fixup, "ccc3333", "fixup! first"),
                entry(TodoAction::Pick, "bbb2222", "second"),
            ]
        );
        let TodoTarget::Start(Rebase {
            onto: o, options, ..
        }) = todo.target
        else {
            panic!("expected a new rebase");
        };
        assert_eq!(o, onto("origin/main"));
        assert_eq!(options, autostash());
    }

    #[test]
    fn an_empty_plan_opens_nothing() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "ri");
        answer(&mut app, "HEAD");
        assert_eq!(app.message.as_deref(), Some("no commits in HEAD..HEAD"));
        assert_eq!(app.buffers.len(), 1);
    }

    #[test]
    fn autosquash_rebases_onto_the_merge_base_in_the_foreground() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "rf");
        assert_eq!(
            app.message.as_deref(),
            Some("no merge base with origin/main")
        );
        fake.set_merge_base("0123456");
        keys(&mut app, "rf");
        app.run_editor();
        let options = RebaseOptions {
            autosquash: true,
            ..autostash()
        };
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(rebase(
                onto("0123456"),
                options,
                Plan::Generated
            ))]
        );
    }

    /// `def5678` with a parent, and `topic` naming it.
    fn one_commit_rebase() -> (
        crate::git::app::App,
        std::sync::Arc<crate::git::fake::FakeGit>,
        crossbeam_channel::Receiver<crate::app::AppEvent>,
    ) {
        let (app, fake, rx) = status_app();
        fake.set_rev(RevQuery::Verify(rev("topic^")), "0123456789");
        fake.set_rev(RevQuery::Short(rev("topic")), "def5678");
        fake.set_plan(vec![
            entry(TodoAction::Pick, "def5678", "first"),
            entry(TodoAction::Pick, "abc1234", "second"),
        ]);
        (app, fake, rx)
    }

    fn one_commit_plan(action: TodoAction) -> Op {
        rebase(
            onto("topic^"),
            autostash(),
            Plan::Prepared(vec![
                entry(action, "def5678", "first"),
                entry(TodoAction::Pick, "abc1234", "second"),
            ]),
        )
    }

    #[test]
    fn modify_and_remove_run_a_prepared_plan_in_the_background() {
        let (mut app, fake, rx) = one_commit_rebase();
        keys(&mut app, "rm");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(app.message.as_deref(), Some("edit commit def5678 done"));
        keys(&mut app, "rk");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(app.message.as_deref(), Some("remove commit def5678 done"));
        assert_eq!(
            fake.ops(),
            vec![
                one_commit_plan(TodoAction::Edit),
                one_commit_plan(TodoAction::Drop)
            ]
        );
    }

    #[test]
    fn reword_takes_the_foreground() {
        let (mut app, fake, _rx) = one_commit_rebase();
        keys(&mut app, "rw");
        answer(&mut app, "topic");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(one_commit_plan(TodoAction::Reword))]
        );
    }

    #[test]
    fn a_root_commit_cannot_be_rebased_alone() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "rk");
        answer(&mut app, "def5678");
        assert_eq!(
            app.message.as_deref(),
            Some("def5678 has no parent to rebase from")
        );
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn in_progress_continues_in_the_foreground_and_edits_the_todo() {
        let (mut app, fake, _rx) = stopped_app(RepoState::Rebasing);
        keys(&mut app, "rr");
        app.run_editor();
        // The fake has no todo the editor can show, so `$EDITOR` opens.
        keys(&mut app, "re");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![
                Call::RunInEditor(Op::Sequencer(Sequencer::Rebase, SequencerStep::Continue)),
                Call::RunInEditor(Op::EditTodo(None)),
            ]
        );
    }

    #[test]
    fn in_progress_skips_in_the_background_and_aborts_after_asking() {
        let (mut app, fake, rx) = stopped_app(RepoState::Rebasing);
        keys(&mut app, "rs");
        finish(&mut app, &rx);
        assert_eq!(app.message.as_deref(), Some("rebase skip done"));
        // The refresh after the skip reads the fake's snapshot, which is
        // not stopped; stop it again.
        app.snapshot.as_mut().unwrap().state = Some(RepoState::Rebasing);
        keys(&mut app, "ra");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Abort the rebase in progress?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![
                Op::Sequencer(Sequencer::Rebase, SequencerStep::Skip),
                Op::Sequencer(Sequencer::Rebase, SequencerStep::Abort),
            ]
        );
    }

    #[test]
    fn in_progress_steps_refuse_once_the_rebase_is_over() {
        let (mut app, fake, _rx) = stopped_app(RepoState::Rebasing);
        keys(&mut app, "r");
        app.snapshot.as_mut().unwrap().state = None;
        keys(&mut app, "a");
        assert_eq!(app.message.as_deref(), Some("no rebase in progress"));
        // Nor does the menu offer them any longer.
        keys(&mut app, "r");
        assert_eq!(app.transient.menu().unwrap().title(), "Rebase");
        assert!(app.confirm.is_none() && fake.calls().is_empty());
    }
}
