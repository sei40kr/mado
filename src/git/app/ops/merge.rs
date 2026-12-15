//! The merge menu: pick a revision and merge it into HEAD. Absorb deletes
//! the merged branch afterwards; "into" merges the current branch into the
//! picked one and deletes it; preview shows the would-be merge without
//! committing. While a merge is in progress the menu commits or aborts it.

use crate::git::op::{
    CommitOptions, DiffAlgorithm, FastForward, Merge, MergeKind, MergeOptions, Name, Op, Rev,
};
use crate::git::types::RepoState;

use super::super::App;
use super::super::menu::{CommitAction, Group, Item, MenuDef, TransientAction};
use super::args;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeAction {
    Merge(MergeKind),
    /// Merge, then delete the merged branch.
    Absorb,
    Preview,
    /// Merge the current branch into the picked one, then delete it.
    Into,
}

pub static MERGE: MenuDef<MergeOptions> = MenuDef {
    title: "Merge",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-f",
                    label: "--ff-only",
                    desc: "Fast-forward only",
                    toggle: |o| o.ff = toggled(o.ff, FastForward::Only),
                    is_on: |o| o.ff == FastForward::Only,
                },
                Item::Switch {
                    key: "-n",
                    label: "--no-ff",
                    desc: "No fast-forward",
                    toggle: |o| o.ff = toggled(o.ff, FastForward::Never),
                    is_on: |o| o.ff == FastForward::Never,
                },
                Item::Arg {
                    key: "-A",
                    label: "-Xdiff-algorithm",
                    desc: "Diff algorithm",
                    set: |o, t| {
                        o.diff_algorithm = args::optional(t, DiffAlgorithm::parse)?;
                        Ok(())
                    },
                    shown: |o| o.diff_algorithm.as_ref().map(ToString::to_string),
                    picker: true,
                },
                Item::Arg {
                    key: "-S",
                    label: "--gpg-sign",
                    desc: "Sign using gpg",
                    set: |o, t| {
                        o.gpg_sign = args::key_id(t)?;
                        Ok(())
                    },
                    shown: |o| o.gpg_sign.as_ref().map(ToString::to_string),
                    picker: true,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "m",
                    desc: "Merge",
                    build: |o| {
                        TransientAction::Merge(MergeAction::Merge(MergeKind::Commit), o.clone())
                    },
                },
                Item::Action {
                    key: "e",
                    desc: "Merge and edit message",
                    build: |o| {
                        TransientAction::Merge(MergeAction::Merge(MergeKind::Edit), o.clone())
                    },
                },
                Item::Action {
                    key: "n",
                    desc: "Merge but don't commit",
                    build: |o| {
                        TransientAction::Merge(MergeAction::Merge(MergeKind::NoCommit), o.clone())
                    },
                },
                Item::Action {
                    key: "a",
                    desc: "Absorb",
                    build: |o| TransientAction::Merge(MergeAction::Absorb, o.clone()),
                },
                Item::Action {
                    key: "p",
                    desc: "Preview merge",
                    build: |o| TransientAction::Merge(MergeAction::Preview, o.clone()),
                },
                Item::Action {
                    key: "s",
                    desc: "Squash merge",
                    build: |o| {
                        TransientAction::Merge(MergeAction::Merge(MergeKind::Squash), o.clone())
                    },
                },
                Item::Action {
                    key: "i",
                    desc: "Merge into",
                    build: |o| TransientAction::Merge(MergeAction::Into, o.clone()),
                },
            ],
        },
    ],
};

/// Shown while a merge is in progress: another merge cannot start, so the
/// menu only concludes or abandons this one.
pub static MERGE_IN_PROGRESS: MenuDef<()> = MenuDef {
    title: "Merge (in progress)",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "m",
                desc: "Commit merge",
                build: |_| TransientAction::Commit(CommitAction::Create, CommitOptions::default()),
            },
            Item::Action {
                key: "a",
                desc: "Abort merge",
                build: |_| TransientAction::MergeAbort,
            },
        ],
    }],
};

/// `--ff-only` and `--no-ff` replace each other; toggling the one that is
/// on turns it off.
fn toggled(current: FastForward, switch: FastForward) -> FastForward {
    if current == switch {
        FastForward::Allow
    } else {
        switch
    }
}

impl App {
    pub(in crate::git::app) fn merge_action(&mut self, action: MergeAction, options: MergeOptions) {
        let revs = self.revs_at_point();
        self.pick("Merge", revs, move |app, rev| {
            if let Some(rev) = app.accept(Rev::parse(&rev)) {
                app.merge_rev(action, rev, options);
            }
        });
    }

    fn merge_rev(&mut self, action: MergeAction, rev: Rev, options: MergeOptions) {
        let merge = |rev: Rev, kind| {
            Op::Merge(Merge {
                rev,
                kind,
                options: options.clone(),
            })
        };
        match action {
            MergeAction::Merge(MergeKind::Edit) => {
                let op = merge(rev.clone(), MergeKind::Edit);
                self.request_editor(format!("merge {rev}"), move |git| git.run_in_editor(&op));
            }
            MergeAction::Merge(kind) => self.run_op(format!("merge {rev}"), merge(rev, kind)),
            MergeAction::Absorb => {
                let Some(name) = self.accept(Name::parse(rev.as_str())) else {
                    return;
                };
                let op = Op::Seq(vec![
                    merge(rev.clone(), MergeKind::Commit),
                    Op::DeleteBranch { name, force: false },
                ]);
                self.run_op(format!("absorb {rev}"), op);
            }
            MergeAction::Preview => {
                let title = format!("merge preview: {rev}");
                self.load_revision(title, None, move |git| git.merge_preview(&rev));
            }
            MergeAction::Into => {
                let Some(current) = self.current_branch() else {
                    self.message = Some("cannot merge into: not on a branch".into());
                    return;
                };
                let Some(name) = self.accept(Name::parse(&current)) else {
                    return;
                };
                // The merge leaves the current branch fully merged, so the
                // safe delete suffices.
                let op = Op::Seq(vec![
                    Op::Checkout(rev.clone()),
                    merge(Rev::from(&name), MergeKind::Commit),
                    Op::DeleteBranch { name, force: false },
                ]);
                self.run_op(format!("merge {current} into {rev}"), op);
            }
        }
    }

    pub(in crate::git::app) fn merge_abort(&mut self) {
        if self.require_stopped(RepoState::Merging, "merge") {
            self.confirm_op(
                "Abort the merge in progress?".into(),
                self.lost_uncommitted(),
                "abort merge",
                Op::MergeAbort,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::git::app::Event;
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, recv, status_app};
    use crate::git::fake::Call;
    use crate::git::op::{
        Commit, CommitKind, CommitOptions, DiffAlgorithm, FastForward, KeyId, List, Merge,
        MergeKind, MergeOptions, Name, Op, Rev,
    };
    use crate::git::types::RepoState;

    use super::super::testing::{answer, finish, render_menu, stopped_app};

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    fn merge(r: &str, kind: MergeKind, options: MergeOptions) -> Op {
        Op::Merge(Merge {
            rev: rev(r),
            kind,
            options,
        })
    }

    fn delete(name: &str) -> Op {
        Op::DeleteBranch {
            name: Name::parse(name).unwrap(),
            force: false,
        }
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Merge));
    }

    #[test]
    fn merge_runs_with_the_chosen_arguments() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::SigningKeys, &["ABCD1234 A U Thor <a@example.com>"]);
        keys(&mut app, "m-A");
        assert_eq!(
            app.prompt.input().unwrap().state.candidates,
            ["histogram", "minimal", "patience", "myers"]
        );
        answer(&mut app, "patience");
        keys(&mut app, "-S");
        answer(&mut app, "ABCD");
        keys(&mut app, "-nm");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        let options = MergeOptions {
            ff: FastForward::Never,
            diff_algorithm: Some(DiffAlgorithm::parse("patience").unwrap()),
            gpg_sign: Some(KeyId::parse("ABCD1234").unwrap()),
        };
        assert_eq!(fake.ops(), vec![merge("topic", MergeKind::Commit, options)]);
    }

    #[test]
    fn ff_only_and_no_ff_replace_each_other() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "m-f-ns");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        keys(&mut app, "m-n-n-fs");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        let with = |ff| MergeOptions {
            ff,
            ..Default::default()
        };
        assert_eq!(
            fake.ops(),
            vec![
                merge("topic", MergeKind::Squash, with(FastForward::Never)),
                merge("topic", MergeKind::Squash, with(FastForward::Only)),
            ]
        );
    }

    #[test]
    fn edit_hands_the_terminal_to_git() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "me");
        answer(&mut app, "topic");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(merge(
                "topic",
                MergeKind::Edit,
                MergeOptions::default()
            ))]
        );
    }

    #[test]
    fn no_commit_runs_in_the_background() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "mn");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![merge("topic", MergeKind::NoCommit, MergeOptions::default())]
        );
    }

    #[test]
    fn absorb_merges_then_deletes_the_branch() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "ma");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![
                merge("topic", MergeKind::Commit, MergeOptions::default()),
                delete("topic"),
            ])]
        );
        assert_eq!(app.message.as_deref(), Some("absorb topic done"));
    }

    #[test]
    fn into_merges_the_current_branch_into_the_picked_one() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "mi");
        answer(&mut app, "topic");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![
                Op::Checkout(rev("topic")),
                merge("main", MergeKind::Commit, MergeOptions::default()),
                delete("main"),
            ])]
        );
    }

    #[test]
    fn into_refuses_off_a_branch() {
        let (mut app, fake, _rx) = status_app();
        app.snapshot.as_mut().unwrap().branch.head = None;
        keys(&mut app, "mi");
        answer(&mut app, "topic");
        assert_eq!(
            app.message.as_deref(),
            Some("cannot merge into: not on a branch")
        );
        assert!(fake.ops().is_empty());
    }

    #[test]
    fn preview_opens_a_revision_buffer() {
        let (mut app, _fake, rx) = status_app();
        keys(&mut app, "mp");
        answer(&mut app, "topic");
        let ev = recv(&rx);
        assert!(
            matches!(&ev, Event::RevisionReady { title, .. } if title == "merge preview: topic")
        );
        app.update(ev);
        assert_eq!(app.buffers.last().unwrap().title, "merge preview: topic");
    }

    #[test]
    fn in_progress_commit_concludes_the_merge() {
        let (mut app, fake, _rx) = stopped_app(RepoState::Merging);
        keys(&mut app, "mm");
        app.run_editor();
        assert_eq!(
            fake.calls(),
            vec![Call::RunInEditor(Op::Commit(Commit {
                kind: CommitKind::New,
                options: CommitOptions::default(),
            }))]
        );
    }

    #[test]
    fn in_progress_abort_confirms_first() {
        let (mut app, fake, rx) = stopped_app(RepoState::Merging);
        keys(&mut app, "ma");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Abort the merge in progress?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        assert_eq!(fake.ops(), vec![Op::MergeAbort]);
    }
}
