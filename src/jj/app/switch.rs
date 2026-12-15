//! `g t` in the jj backend: what it carries to git, and landing what git
//! carried here once the buffer it lands in has been read.

use crate::app::{Action, Anchor, Carry, View, landed};
use crate::jj::app::menu::TransientAction;
use crate::jj::op::{LogQuery, LogScope, Revset};
use crate::jj::types::LogRow;

use super::section::SectionValue;
use super::{App, BufferKind};

impl App {
    /// The buffer in front and the thing at point, for git.
    pub fn carry(&self) -> Carry {
        let top = self.buffers.last();
        let at = match top.map(|b| b.pane.value_at_cursor()) {
            Some(SectionValue::File { path, .. } | SectionValue::Hunk { path, .. }) => {
                Some(Anchor::File(path.to_string()))
            }
            Some(SectionValue::Revision { commit_id, .. }) => {
                Some(Anchor::Commit(commit_id.to_string()))
            }
            _ => None,
        };
        let kind = top.map_or(BufferKind::Status, |b| b.kind);
        let view = match kind {
            BufferKind::Status => Some(View::Status),
            BufferKind::Log => Some(View::Log),
            BufferKind::ProcessLog => Some(View::ProcessLog),
            BufferKind::Revision => top
                .and_then(|b| b.rev.as_ref())
                .and_then(|rev| self.commit_id(rev))
                .map(View::Revision),
            BufferKind::Diff | BufferKind::OpLog | BufferKind::OpShow => None,
        };
        Carry {
            unmatched: view.is_none().then(|| kind.mode_name().to_lowercase()),
            view: view.unwrap_or(View::Status),
            at,
        }
    }

    /// The commit `rev` names now.
    fn commit_id(&self, rev: &Revset) -> Option<String> {
        let query = LogQuery {
            scope: LogScope::Revset(rev.clone()),
            limit: std::num::NonZeroUsize::new(1),
        };
        self.jj
            .log(&query)
            .ok()?
            .into_iter()
            .find_map(|row| match row {
                LogRow::Rev(entry) => Some(entry.commit_id.to_string()),
                LogRow::Graph(_) => None,
            })
    }

    /// Open the buffer git carried over; point follows once it is read.
    pub fn land(&mut self, carry: Carry) {
        match &carry.view {
            View::Status => {}
            View::Log => self.log_action(TransientAction::LogDefault(None)),
            View::Revision(id) => {
                if let Ok(rev) = Revset::parse(id) {
                    self.load_revision(rev, false);
                }
            }
            View::ProcessLog => self.open_process_log(),
        }
        self.landing = Some(carry);
        self.try_land(BufferKind::ProcessLog);
    }

    /// A buffer of `kind` was just read: if it is the one `g t` lands in,
    /// put point on what was carried and say where it went.
    pub(super) fn try_land(&mut self, kind: BufferKind) {
        let wanted = match self.landing.as_ref().map(|c| &c.view) {
            Some(View::Status) => BufferKind::Status,
            Some(View::Log) => BufferKind::Log,
            Some(View::Revision(_)) => BufferKind::Revision,
            Some(View::ProcessLog) => BufferKind::ProcessLog,
            None => return,
        };
        if kind != wanted || self.buffers.last().map(|b| b.kind) != Some(wanted) {
            return;
        }
        let Some(carry) = self.landing.take() else {
            return;
        };
        let found = match (&carry.at, self.buffers.last_mut()) {
            (Some(at), Some(buf)) => buf.pane.seek(|v| match v {
                SectionValue::File { path, .. } => at.is_file(path.as_str()),
                SectionValue::Revision { commit_id, .. } => at.is_commit(commit_id.as_str()),
                _ => false,
            }),
            _ => false,
        };
        self.send(Action::Toast(landed("jj", &carry, found)));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crossbeam_channel::Receiver;

    use crate::app::AppEvent;
    use crate::app::tests::toasts;
    use crate::jj::app::build::tests::rev;
    use crate::jj::app::tests::app;
    use crate::jj::op::{CommitId, RepoPath};
    use crate::jj::types::{FileDiff, StatusSnapshot};

    fn snapshot() -> StatusSnapshot {
        let mut wc = rev("wcchange", "wip");
        wc.is_working_copy = true;
        let mut parent = rev("parent", "feat: transient menus");
        parent.commit_id = CommitId::parse("8d7c6b5a").unwrap();
        StatusSnapshot {
            working_copy: Some(wc.clone()),
            diff: Arc::new(vec![FileDiff::new(
                RepoPath::parse("src/ui/render.rs").unwrap(),
            )]),
            log: vec![LogRow::Rev(wc), LogRow::Rev(parent)],
            ..StatusSnapshot::default()
        }
    }

    fn landed_on(carry: Carry) -> (App, Receiver<AppEvent>) {
        let (mut app, _fake, rx) = app();
        app.land(carry);
        app.refresh();
        let AppEvent::Jj(super::super::Event::SnapshotReady { generation, .. }) =
            rx.recv().unwrap()
        else {
            panic!("expected the snapshot read");
        };
        app.on_snapshot(generation, Ok(snapshot()));
        (app, rx)
    }

    #[test]
    fn a_git_commit_lands_on_its_jj_change() {
        let (app, rx) = landed_on(Carry {
            view: View::Status,
            at: Some(Anchor::Commit("8d7c6b5".into())),
            unmatched: None,
        });
        let line = app.buffers[0].pane.current().unwrap().line.to_string();
        assert!(line.contains("feat: transient menus"), "{line}");
        assert_eq!(
            toasts(&rx).pop().unwrap().lines[0].to_string(),
            "⇄ switched to jj · point kept on 8d7c6b5"
        );
        // And back: the change at point carries its commit id.
        assert_eq!(app.carry().at, Some(Anchor::Commit("8d7c6b5a".into())));
    }

    #[test]
    fn a_git_file_lands_on_the_same_file() {
        let (app, _rx) = landed_on(Carry {
            view: View::Status,
            at: Some(Anchor::File("src/ui/render.rs".into())),
            unmatched: None,
        });
        let line = app.buffers[0].pane.current().unwrap().line.to_string();
        assert!(line.contains("src/ui/render.rs"), "{line}");
        assert_eq!(
            app.carry().at,
            Some(Anchor::File("src/ui/render.rs".into()))
        );
    }
}
