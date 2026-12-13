//! TAB on a log revision shows the files it changed, and on an operation
//! what it did; each is read through the port the first time it opens, and
//! the tree is rebuilt when the read lands.

use std::thread;

use crate::jj::app::build;
use crate::jj::op::{CommitId, DiffQuery, DiffRange, OperationId, Revset};
use crate::jj::types::{FileDiff, OpSummary};
use crate::ui::command::FoldCmd;

use super::section::SectionValue;
use super::{App, BufferKind, Event};

impl App {
    /// Fold or unfold at point, then read what an opened section shows.
    pub(super) fn fold_at_point(&mut self, fold: FoldCmd) {
        self.pane_mut(|p| p.fold(fold));
        self.load_opened();
    }

    /// Start the read behind the section at point if it is open and has
    /// not been read.
    fn load_opened(&mut self) {
        let Some(buf) = self.buffers.last_mut() else {
            return;
        };
        let opened = buf.pane.section_at_cursor().filter(|s| !s.collapsed);
        match (buf.kind, opened.map(|s| &s.value)) {
            (BufferKind::Log, Some(SectionValue::Revision { commit_id, .. }))
                if !buf.files.contains_key(commit_id) =>
            {
                let commit_id = commit_id.clone();
                buf.files.insert(commit_id.clone(), None);
                self.load_files(commit_id);
            }
            (BufferKind::OpLog, Some(SectionValue::Operation { op_id }))
                if !buf.summaries.contains_key(op_id) =>
            {
                let op = op_id.clone();
                buf.summaries.insert(op.clone(), None);
                self.load_summary(op);
            }
            _ => {}
        }
    }

    fn load_summary(&self, op: OperationId) {
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let summary = jj.op_summary(&op).unwrap_or_default();
            let _ = tx.send(Event::SummaryReady { op, summary }.into());
        });
    }

    /// An operation's summary arrived: show it in the op log.
    pub(super) fn on_summary_ready(&mut self, op: OperationId, summary: OpSummary) {
        let Some(i) = self
            .buffers
            .iter()
            .rposition(|b| b.summaries.contains_key(&op))
        else {
            return;
        };
        self.buffers[i].summaries.insert(op, Some(summary));
        self.rebuild_op_log(i);
    }

    fn load_files(&self, commit_id: CommitId) {
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let query = DiffQuery {
                range: DiffRange::Revisions(Revset::from(&commit_id)),
                fileset: None,
                format: Default::default(),
                context: None,
                whitespace: Default::default(),
            };
            let files = jj.diff(&query).map(|v| v.files).unwrap_or_default();
            let _ = tx.send(Event::FilesReady { commit_id, files }.into());
        });
    }

    /// A revision's files arrived: show them in the log buffer that asked.
    pub(super) fn on_files_ready(&mut self, commit_id: CommitId, files: Vec<FileDiff>) {
        let Some(buf) = self
            .buffers
            .iter_mut()
            .rev()
            .find(|b| b.files.contains_key(&commit_id))
        else {
            return;
        };
        buf.files.insert(commit_id, Some(files));
        if let Some(query) = &buf.log_query {
            let root = build::build_log(&self.theme, query, &buf.log_rows, &buf.files);
            buf.pane.replace_tree(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use crate::jj::app::draw::tests::{canvas_rev, render_at};
    use crate::jj::app::tests::{app, recv};
    use crate::jj::fake::Call;
    use crate::jj::op::{DiffQuery, DiffRange, LogQuery, LogScope, RepoPath, Revset};
    use crate::jj::types::{FileDiff, Hunk, LogRow, OpCommit, OpEntry, OpLogRow};
    use crate::theme::Theme;
    use crate::ui::command::{FoldCmd, Shared};

    use super::super::command::Command;
    use super::super::section::SectionValue;
    use super::*;

    fn op(id: &str, description: &str, time: &str, is_current: bool) -> OpLogRow {
        OpLogRow::Op(OpEntry {
            graph: if is_current { "@  " } else { "○  " }.into(),
            id: OperationId::parse(id).unwrap(),
            description: description.into(),
            time: time.into(),
            is_current,
        })
    }

    #[test]
    fn tab_on_an_operation_reads_and_shows_what_it_did() {
        let (mut app, fake, rx) = app();
        app.theme = Theme::preset("tokyo-night").unwrap();
        let rows = vec![
            op(
                "3f9a1c2b4d5e",
                "snapshot working copy",
                "12 seconds ago",
                true,
            ),
            op(
                "8e7d6c5b4a39",
                "rebase commit a7b8c9d0 and descendants",
                "1 minute ago",
                false,
            ),
            op(
                "c4d5e6f7a8b9",
                "describe commit 1a0b9c8d",
                "4 minutes ago",
                false,
            ),
            op("b3c4d5e6f7a8", "new empty commit", "9 minutes ago", false),
            op("000000000000", "", "2 weeks ago", false),
        ];
        app.on_op_log_ready(rows, false);
        let pane = &mut app.buffers.last_mut().unwrap().pane;
        pane.seek(
            |v| matches!(v, SectionValue::Operation { op_id } if op_id.as_str() == "c4d5e6f7a8b9"),
        );

        app.dispatch(Command::Shared(Shared::Fold(FoldCmd::Toggle)));
        let Event::SummaryReady { op, .. } = recv(&rx) else {
            panic!("expected the summary read");
        };
        assert_eq!(fake.calls(), vec![Call::OpSummary(op.clone())]);
        let summary = OpSummary {
            args: Some(r#"jj describe -m "feat(ui): bottom-sheet transient""#.into()),
            commits: vec![
                OpCommit {
                    added: true,
                    change_id: "wsmtpqzk".into(),
                    commit_id: "6b5c4d3e".into(),
                    rest: "feat(ui): bottom-sheet transient".into(),
                },
                OpCommit {
                    added: false,
                    change_id: "wsmtpqzk/1".into(),
                    commit_id: "1a0b9c8d".into(),
                    rest: "(hidden) (no description set)".into(),
                },
            ],
        };
        app.update(Event::SummaryReady { op, summary });
        insta::assert_snapshot!(render_at(&mut app, 100, 12));
    }

    fn file(path: &str, lines: &[&str], is_new: bool) -> FileDiff {
        let mut f = FileDiff::new(RepoPath::parse(path).unwrap());
        f.is_new = is_new;
        f.hunks.push(Hunk {
            old_start: 1,
            old_count: 0,
            new_start: 1,
            new_count: 0,
            header: "@@ -1 +1 @@".into(),
            lines: lines.iter().map(|l| l.to_string()).collect(),
        });
        f
    }

    #[test]
    fn tab_on_a_log_revision_reads_and_shows_its_files() {
        let (mut app, fake, rx) = app();
        app.theme = Theme::preset("tokyo-night").unwrap();
        let mut wc = canvas_rev("@  ", "kpqxywon", "3f2e1a9b", "", "now");
        wc.is_working_copy = true;
        let mut point = canvas_rev(
            "○  ",
            "ytoqrzxn",
            "a7b8c9d0",
            "feat(ui): mode pill and breadcrumbs",
            "1 hour ago",
        );
        point.body = vec![
            (
                "│  ".into(),
                "Adds a mode pill and the section breadcrumb to the status bar.".into(),
            ),
            (
                "│  ".into(),
                "The pill colour comes from the new mode-pill-* theme roles.".into(),
            ),
        ];
        let mut hidden = canvas_rev("│ ○  ", "nmlkpoqr", "0c1d2e3f", "wip", "3 hours ago");
        hidden.is_hidden = true;
        hidden.is_empty = true;
        let mut divergent = canvas_rev(
            "│ ○  ",
            "ttuvwxyz",
            "778899aa",
            "fix(op): keep op ids short",
            "5 hours ago",
        );
        divergent.is_divergent = true;
        divergent.author = "ada".into();
        let mut main = canvas_rev(
            "◆  ",
            "zzmnrlox",
            "8d7c6b5a",
            "feat: transient menus",
            "1 day ago",
        );
        main.is_immutable = true;
        let rows = vec![
            LogRow::Rev(wc),
            LogRow::Rev(point),
            LogRow::Rev(hidden),
            LogRow::Graph("├─╯".into()),
            LogRow::Rev(divergent),
            LogRow::Graph("├─╯".into()),
            LogRow::Rev(main),
        ];
        let query = LogQuery {
            scope: LogScope::Revset(Revset::parse("trunk()..@ | bookmarks()").unwrap()),
            limit: NonZeroUsize::new(50),
        };
        app.on_log_ready("log".into(), query, rows, false);
        let pane = &mut app.buffers.last_mut().unwrap().pane;
        pane.seek(|v| matches!(v, SectionValue::Revision { change_id, .. } if change_id.as_str() == "ytoqrzxn"));

        app.dispatch(Command::Shared(Shared::Fold(FoldCmd::Toggle)));
        let loading = render_at(&mut app, 100, 14);
        assert!(format!("{loading:?}").contains("loading files…"));
        let Event::FilesReady { commit_id, .. } = recv(&rx) else {
            panic!("expected the files read");
        };
        assert_eq!(
            fake.calls(),
            vec![Call::Diff(DiffQuery {
                range: DiffRange::Revisions(Revset::parse("a7b8c9d0").unwrap()),
                fileset: None,
                format: Default::default(),
                context: None,
                whitespace: Default::default(),
            })]
        );
        let files = vec![
            file("src/ui/render.rs", &["-a", "+b", "+c"], false),
            file("src/ui/chrome.rs", &["+x"; 142], true),
        ];
        app.update(Event::FilesReady { commit_id, files });
        // Opening it again reads nothing more.
        app.dispatch(Command::Shared(Shared::Fold(FoldCmd::Toggle)));
        app.dispatch(Command::Shared(Shared::Fold(FoldCmd::Toggle)));
        assert_eq!(fake.calls().len(), 1);
        insta::assert_snapshot!(render_at(&mut app, 100, 14));
    }
}
