//! The log menu: each action picks which revisions to walk and opens a log
//! buffer with the menu's filters; the reflogs walk a ref's reflog instead.

use crate::git::op::{List, LogOptions, LogQuery, LogRevs, Rev, RevQuery};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::args;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogAction {
    Current,
    Other,
    /// The current branch with its upstream and push target.
    Related,
    LocalBranches,
    AllBranches,
    All,
    ReflogCurrent,
    ReflogOther,
    ReflogHead,
}

pub static LOG: MenuDef<LogOptions> = MenuDef {
    title: "Log",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-n",
                    label: "--max-count",
                    desc: "Limit number of commits",
                    set: |o, t| {
                        o.limit = args::count(t)?;
                        Ok(())
                    },
                    shown: |o| o.limit.map(|n| n.to_string()),
                    picker: true,
                },
                Item::Arg {
                    key: "-A",
                    label: "--author",
                    desc: "Limit to author",
                    set: |o, t| {
                        o.author = args::text(t);
                        Ok(())
                    },
                    shown: |o| o.author.clone(),
                    picker: true,
                },
                Item::Arg {
                    key: "-F",
                    label: "--grep",
                    desc: "Search messages",
                    set: |o, t| {
                        o.grep = args::text(t);
                        Ok(())
                    },
                    shown: |o| o.grep.clone(),
                    picker: true,
                },
                Item::Arg {
                    key: "-G",
                    label: "-G",
                    desc: "Search changes",
                    set: |o, t| {
                        o.changes = args::text(t);
                        Ok(())
                    },
                    shown: |o| o.changes.clone(),
                    picker: true,
                },
                Item::Arg {
                    key: "-S",
                    label: "-S",
                    desc: "Search occurrences",
                    set: |o, t| {
                        o.occurrences = args::text(t);
                        Ok(())
                    },
                    shown: |o| o.occurrences.clone(),
                    picker: true,
                },
                Item::Arg {
                    key: "-L",
                    label: "-L",
                    desc: "Trace line evolution",
                    set: |o, t| {
                        o.lines = args::text(t);
                        Ok(())
                    },
                    shown: |o| o.lines.clone(),
                    picker: true,
                },
                Item::Switch {
                    key: "-D",
                    label: "--simplify-by-decoration",
                    desc: "Simplify by decoration",
                    toggle: |o| o.simplify_by_decoration = !o.simplify_by_decoration,
                    is_on: |o| o.simplify_by_decoration,
                },
            ],
        },
        Group {
            title: "Log",
            items: &[
                Item::Action {
                    key: "l",
                    desc: "current",
                    build: |o| TransientAction::Log(LogAction::Current, o.clone()),
                },
                Item::Action {
                    key: "o",
                    desc: "other",
                    build: |o| TransientAction::Log(LogAction::Other, o.clone()),
                },
                Item::Action {
                    key: "u",
                    desc: "related",
                    build: |o| TransientAction::Log(LogAction::Related, o.clone()),
                },
                Item::Action {
                    key: "L",
                    desc: "local branches",
                    build: |o| TransientAction::Log(LogAction::LocalBranches, o.clone()),
                },
                Item::Action {
                    key: "b",
                    desc: "all branches",
                    build: |o| TransientAction::Log(LogAction::AllBranches, o.clone()),
                },
                Item::Action {
                    key: "a",
                    desc: "all references",
                    build: |o| TransientAction::Log(LogAction::All, o.clone()),
                },
            ],
        },
        Group {
            title: "Reflog",
            items: &[
                Item::Action {
                    key: "r",
                    desc: "current",
                    build: |o| TransientAction::Log(LogAction::ReflogCurrent, o.clone()),
                },
                Item::Action {
                    key: "O",
                    desc: "other",
                    build: |o| TransientAction::Log(LogAction::ReflogOther, o.clone()),
                },
                Item::Action {
                    key: "H",
                    desc: "HEAD",
                    build: |o| TransientAction::Log(LogAction::ReflogHead, o.clone()),
                },
            ],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn log_action(&mut self, action: LogAction, options: LogOptions) {
        // Titles name the current branch, or HEAD when detached or unborn.
        let head = self.current_branch().unwrap_or_else(|| "HEAD".into());
        let (title, revs) = match action {
            LogAction::Current => (
                format!("Commits in {head}"),
                LogRevs::Revs(vec![Rev::head()]),
            ),
            LogAction::Related => {
                let revs = LogRevs::Revs(self.related_revs());
                (format!("Commits related to {head}"), revs)
            }
            LogAction::LocalBranches => {
                ("Commits in local branches".into(), LogRevs::LocalBranches)
            }
            LogAction::AllBranches => ("Commits in all branches".into(), LogRevs::AllBranches),
            LogAction::All => ("Commits in all references".into(), LogRevs::All),
            LogAction::ReflogCurrent => {
                let Some(rev) = self.accept(Rev::parse(&head)) else {
                    return;
                };
                (format!("Reflog for {head}"), LogRevs::Reflog(rev))
            }
            LogAction::ReflogHead => ("Reflog for HEAD".into(), LogRevs::Reflog(Rev::head())),
            LogAction::Other => {
                let revs = self.revs_at_point();
                self.pick("Log", revs, move |app, rev| {
                    if let Some(rev) = app.accept(Rev::parse(&rev)) {
                        let query = LogQuery {
                            revs: LogRevs::Revs(vec![rev.clone()]),
                            options,
                        };
                        app.load_log(format!("Commits in {rev}"), query, false);
                    }
                });
                return;
            }
            LogAction::ReflogOther => {
                let branches = self.git.list(List::Branches);
                self.pick("Show reflog for", branches, move |app, rev| {
                    if let Some(rev) = app.accept(Rev::parse(&rev)) {
                        let title = format!("Reflog for {rev}");
                        let query = LogQuery {
                            revs: LogRevs::Reflog(rev),
                            options,
                        };
                        app.load_log(title, query, false);
                    }
                });
                return;
            }
        };
        self.load_log(title, LogQuery { revs, options }, false);
    }

    /// HEAD, then its upstream and push target when they resolve.
    fn related_revs(&self) -> Vec<Rev> {
        let mut revs = vec![Rev::head()];
        let upstream = self.git.rev_parse(&RevQuery::Upstream(Rev::head()));
        let push = self.git.rev_parse(&RevQuery::Push);
        for rev in [upstream, push].into_iter().flatten() {
            if let Ok(rev) = Rev::parse(&rev)
                && !revs.contains(&rev)
            {
                revs.push(rev);
            }
        }
        revs
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use crossbeam_channel::Receiver;

    use crate::app::AppEvent;
    use crate::git::app::Event;
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, recv, status_app};
    use crate::git::op::{List, LogOptions, LogQuery, LogRevs, Rev, RevQuery};

    use super::super::testing::{answer, render_menu};

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    /// The title and query of the log the worker read.
    fn logged(rx: &Receiver<AppEvent>) -> (String, LogQuery) {
        match recv(rx) {
            Event::LogReady { title, query, .. } => (title, query),
            other => panic!("expected a log, got {other:?}"),
        }
    }

    fn plain(revs: LogRevs) -> LogQuery {
        LogQuery {
            revs,
            options: LogOptions::default(),
        }
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Log));
    }

    #[test]
    fn current_logs_head_with_the_chosen_filters() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::RecentAuthors, &["A U Thor <a@example.com>"]);
        keys(&mut app, "l-n");
        answer(&mut app, "20");
        keys(&mut app, "-A");
        answer(&mut app, "thor");
        for (key, text) in [
            ("-F", "fix bug"),
            ("-G", "fn main"),
            ("-S", "TODO"),
            ("-L", "1,5:src/main.rs"),
        ] {
            keys(&mut app, key);
            answer(&mut app, text);
        }
        keys(&mut app, "-Dl");
        let options = LogOptions {
            limit: NonZeroUsize::new(20),
            author: Some("A U Thor <a@example.com>".into()),
            grep: Some("fix bug".into()),
            changes: Some("fn main".into()),
            occurrences: Some("TODO".into()),
            lines: Some("1,5:src/main.rs".into()),
            simplify_by_decoration: true,
        };
        let query = LogQuery {
            revs: LogRevs::Revs(vec![Rev::head()]),
            options,
        };
        assert_eq!(logged(&rx), ("Commits in main".into(), query));
    }

    #[test]
    fn related_adds_the_upstream_and_push_target_once() {
        let (mut app, fake, rx) = status_app();
        fake.set_rev(RevQuery::Upstream(Rev::head()), "origin/main");
        fake.set_rev(RevQuery::Push, "origin/main");
        keys(&mut app, "lu");
        let revs = LogRevs::Revs(vec![Rev::head(), rev("origin/main")]);
        assert_eq!(logged(&rx), ("Commits related to main".into(), plain(revs)));
    }

    #[test]
    fn branch_and_reference_logs() {
        let (mut app, _fake, rx) = status_app();
        for (key, title, revs) in [
            ("L", "Commits in local branches", LogRevs::LocalBranches),
            ("b", "Commits in all branches", LogRevs::AllBranches),
            ("a", "Commits in all references", LogRevs::All),
            ("r", "Reflog for main", LogRevs::Reflog(rev("main"))),
            ("H", "Reflog for HEAD", LogRevs::Reflog(Rev::head())),
        ] {
            keys(&mut app, &format!("l{key}"));
            assert_eq!(logged(&rx), (title.into(), plain(revs)));
        }
    }

    #[test]
    fn other_and_reflog_other_pick_the_revision() {
        let (mut app, _fake, rx) = status_app();
        keys(&mut app, "lo");
        answer(&mut app, "topic");
        assert_eq!(
            logged(&rx),
            (
                "Commits in topic".into(),
                plain(LogRevs::Revs(vec![rev("topic")]))
            )
        );
        keys(&mut app, "lO");
        assert_eq!(app.input.as_ref().unwrap().state.prompt, "Show reflog for");
        answer(&mut app, "topic");
        assert_eq!(
            logged(&rx),
            (
                "Reflog for topic".into(),
                plain(LogRevs::Reflog(rev("topic")))
            )
        );
    }

    #[test]
    fn a_detached_head_is_named_head() {
        let (mut app, _fake, rx) = status_app();
        app.snapshot.as_mut().unwrap().branch.head = None;
        keys(&mut app, "lr");
        assert_eq!(
            logged(&rx),
            (
                "Reflog for HEAD".into(),
                plain(LogRevs::Reflog(Rev::head()))
            )
        );
    }
}
