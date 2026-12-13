//! Describe / commit / new / squash actions. Anything that may open
//! $EDITOR (describe, commit, squash's message merging) or the diff editor
//! is handed to the main loop as an `EditorRequest`, which suspends the TUI
//! for the duration; the rest runs in the background.

use crate::jj::app::menu::{SquashChoices, TransientAction};
use crate::jj::app::section::SectionValue;
use crate::jj::op::{
    Commit, Describe, Fileset, HunkSelection, NewChange, Placement, Revset, Squash,
    SquashDescription, SquashMessage, SquashSource,
};
use crate::jj::types::DiffArea;

use super::super::App;

/// Squash DWIM: on a working-copy file/hunk squash just that path into the
/// parent (Magit's stage-like gesture); on a revision squash it into its
/// own parent; anywhere else squash @.
fn squash_at(value: SectionValue) -> (Revset, Option<Fileset>) {
    match value {
        SectionValue::File {
            area: DiffArea::WorkingCopy,
            path,
        }
        | SectionValue::Hunk {
            area: DiffArea::WorkingCopy,
            path,
            ..
        } => (Revset::working_copy(), Some(Fileset::from(&path))),
        SectionValue::Revision { change_id, .. } => (change_id.into(), None),
        _ => (Revset::working_copy(), None),
    }
}

impl App {
    pub(super) fn revise_action(&mut self, action: TransientAction) {
        let rev = self.rev_at_point();
        match action {
            TransientAction::Describe(author) => {
                let op = Describe { rev, author };
                self.request_editor(format!("describe {}", op.rev), move |jj| {
                    jj.describe_in_editor(&op)
                });
            }
            TransientAction::Commit(author) => {
                let op = Commit { author };
                self.request_editor("commit", move |jj| jj.commit_in_editor(&op));
            }
            TransientAction::New(placement, checkout) => {
                let desc = match placement {
                    Placement::ChildOf => format!("new child of {rev}"),
                    Placement::After => format!("new after {rev}"),
                    Placement::Before => format!("new before {rev}"),
                };
                let op = NewChange {
                    anchor: rev,
                    placement,
                    checkout,
                };
                self.run_bg(desc, move |jj| jj.new_change(&op));
            }
            TransientAction::Squash(c) => self.squash(c, None),
            TransientAction::SquashInto(c) => self.squash(c, Some(rev)),
            _ => unreachable!("routed by invoke_transient"),
        }
    }

    /// `into_point` is the `t` action's destination, which keeps `--from`
    /// defaulting to `@`.
    fn squash(&mut self, c: SquashChoices, into_point: Option<Revset>) {
        let to_point = into_point.is_some();
        let into = into_point.or(c.into);
        let destination = c.destination.get();
        if into.is_some() && destination.is_some() {
            self.message = Some("--into cannot be combined with --onto/-A/-B".into());
            return;
        }
        let mut fileset = c.fileset;
        let source = match (c.from, into, destination) {
            (from, None, Some(at)) => SquashSource::IntoNew {
                from: from.unwrap_or_else(|| self.rev_at_point()),
                at,
            },
            (from, into, None) if to_point => SquashSource::Between { from, into },
            (None, None, None) => {
                let value = self
                    .buffers
                    .last()
                    .map(|b| b.pane.value_at_cursor())
                    .unwrap_or(SectionValue::Root);
                let (rev, path) = squash_at(value);
                fileset = fileset.or(path);
                SquashSource::Revision(rev)
            }
            (Some(from), None, None) => SquashSource::Between {
                into: Some(from.parents()),
                from: Some(from),
            },
            (from, Some(into), None) => SquashSource::Between {
                from: Some(from.unwrap_or_else(|| self.rev_at_point())),
                into: Some(into),
            },
            (_, Some(_), Some(_)) => unreachable!("refused above"),
        };
        let at = |r: &Option<Revset>| r.as_ref().map_or("@".into(), ToString::to_string);
        let mut desc = match &source {
            SquashSource::Revision(r) => format!("squash {r}"),
            SquashSource::Between { from, into } => {
                format!("squash {} into {}", at(from), at(into))
            }
            SquashSource::IntoNew { from, .. } => format!("squash {from} into a new revision"),
        };
        if let Some(f) = &fileset {
            desc.push_str(&format!(" -- {f}"));
        }
        let op = Squash {
            source,
            fileset,
            hunks: HunkSelection::new(c.interactive, c.tool),
            emptied: c.options.emptied,
        };
        // Keeping the destination's description and taking every hunk needs
        // no editor, so only that variant runs in the background.
        let msg = (c.options.description == SquashDescription::UseDestination)
            .then_some(SquashMessage::UseDestination);
        match msg {
            Some(m) if op.hunks == HunkSelection::All => {
                self.run_bg(desc, move |jj| jj.squash(&op, &m))
            }
            m => self.request_editor(desc, move |jj| jj.squash_in_editor(&op, m.as_ref())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jj::app::menu::DestinationChoices;
    use crate::jj::app::section::Group;
    use crate::jj::app::tests::{app, point_at, settle};
    use crate::jj::fake::Call;
    use crate::jj::op::SquashOptions;
    use crate::jj::op::{ChangeId, Destination, DiffTool, EmptiedSource, RepoPath};

    fn file(area: DiffArea) -> SectionValue {
        SectionValue::File {
            area,
            path: RepoPath::parse("a.txt").unwrap(),
        }
    }

    fn r(s: &str) -> Revset {
        Revset::parse(s).unwrap()
    }

    fn keep_destination_message() -> SquashOptions {
        SquashOptions {
            description: SquashDescription::UseDestination,
            ..SquashOptions::default()
        }
    }

    fn squash(source: SquashSource, fileset: Option<Fileset>, hunks: HunkSelection) -> Squash {
        Squash {
            source,
            fileset,
            hunks,
            emptied: EmptiedSource::Abandon,
        }
    }

    #[test]
    fn squash_at_a_working_copy_file_takes_that_path() {
        assert_eq!(
            squash_at(file(DiffArea::WorkingCopy)),
            (Revset::working_copy(), Fileset::parse("a.txt").ok())
        );
    }

    #[test]
    fn squash_at_a_revision_takes_that_revision() {
        let rev = SectionValue::Revision {
            change_id: ChangeId::parse("xyz").unwrap(),
            commit_id: crate::jj::op::CommitId::parse("abcd1234").unwrap(),
        };
        assert_eq!(squash_at(rev), (r("xyz"), None));
    }

    #[test]
    fn squash_at_a_committed_file_falls_back_to_the_working_copy() {
        assert_eq!(
            squash_at(file(DiffArea::Committed)),
            (Revset::working_copy(), None)
        );
    }

    #[test]
    fn squash_at_anything_else_takes_the_working_copy() {
        assert_eq!(
            squash_at(SectionValue::Group(Group::Changes)),
            (Revset::working_copy(), None)
        );
    }

    #[test]
    fn a_new_revision_destination_squashes_the_revision_at_point() {
        let (mut app, fake, rx) = app();
        point_at(
            &mut app,
            SectionValue::Revision {
                change_id: ChangeId::parse("xyz").unwrap(),
                commit_id: crate::jj::op::CommitId::parse("abcd1234").unwrap(),
            },
        );
        app.invoke_transient(TransientAction::Squash(SquashChoices {
            destination: DestinationChoices {
                onto: Some(r("main")),
                ..DestinationChoices::default()
            },
            options: keep_destination_message(),
            ..SquashChoices::default()
        }));
        settle(&mut app, &rx);
        let source = SquashSource::IntoNew {
            from: r("xyz"),
            at: Destination::Onto(r("main")),
        };
        assert_eq!(
            fake.calls(),
            vec![Call::Squash(
                squash(source, None, HunkSelection::All),
                SquashMessage::UseDestination
            )]
        );
    }

    #[test]
    fn into_alone_squashes_the_revision_at_point() {
        let (mut app, fake, rx) = app();
        point_at(
            &mut app,
            SectionValue::Revision {
                change_id: ChangeId::parse("xyz").unwrap(),
                commit_id: crate::jj::op::CommitId::parse("abcd1234").unwrap(),
            },
        );
        app.invoke_transient(TransientAction::Squash(SquashChoices {
            into: Some(r("main")),
            options: keep_destination_message(),
            ..SquashChoices::default()
        }));
        settle(&mut app, &rx);
        let source = SquashSource::Between {
            from: Some(r("xyz")),
            into: Some(r("main")),
        };
        assert_eq!(
            fake.calls(),
            vec![Call::Squash(
                squash(source, None, HunkSelection::All),
                SquashMessage::UseDestination
            )]
        );
    }

    #[test]
    fn a_fileset_from_the_menu_wins_over_the_file_at_point() {
        let (mut app, fake, rx) = app();
        point_at(&mut app, file(DiffArea::WorkingCopy));
        let fileset = Fileset::parse("b.txt").ok();
        app.invoke_transient(TransientAction::Squash(SquashChoices {
            fileset: fileset.clone(),
            options: keep_destination_message(),
            ..SquashChoices::default()
        }));
        settle(&mut app, &rx);
        let source = SquashSource::Revision(Revset::working_copy());
        assert_eq!(
            fake.calls(),
            vec![Call::Squash(
                squash(source, fileset, HunkSelection::All),
                SquashMessage::UseDestination
            )]
        );
    }

    #[test]
    fn squash_into_point_runs_in_the_background() {
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::SquashInto(SquashChoices {
            options: keep_destination_message(),
            ..SquashChoices::default()
        }));
        assert!(app.take_editor_request().is_none());
        settle(&mut app, &rx);
        let source = SquashSource::Between {
            from: None,
            into: Some(Revset::working_copy()),
        };
        assert_eq!(
            fake.calls(),
            vec![Call::Squash(
                squash(source, None, HunkSelection::All),
                SquashMessage::UseDestination
            )]
        );
    }

    #[test]
    fn a_diff_tool_hands_over_the_terminal() {
        let (mut app, fake, _rx) = app();
        let tool = DiffTool::parse("meld").unwrap();
        app.invoke_transient(TransientAction::Squash(SquashChoices {
            tool: Some(tool.clone()),
            options: keep_destination_message(),
            ..SquashChoices::default()
        }));
        let req = app.take_editor_request().expect("editor handoff");
        (req.run)(&*fake).unwrap();
        let source = SquashSource::Revision(Revset::working_copy());
        assert_eq!(
            fake.calls(),
            vec![Call::SquashInEditor(
                squash(source, None, HunkSelection::Tool(tool)),
                Some(SquashMessage::UseDestination)
            )]
        );
    }
}
