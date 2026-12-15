//! `g t` in the git backend: what it carries to jj, and landing what jj
//! carried here once the buffer it lands in has been read.

use crate::app::{Action, Anchor, Carry, View, landed};
use crate::git::op::{LogOptions, Rev, RevQuery};

use super::ops::log::LogAction;
use super::section::SectionValue;
use super::{App, BufferKind};

impl App {
    /// The buffer in front and the thing at point, for jj.
    pub fn carry(&self) -> Carry {
        let at = match self.value_at_point() {
            SectionValue::File { path, .. } | SectionValue::Hunk { path, .. } => {
                Some(Anchor::File(path))
            }
            SectionValue::Commit { hash } => Some(Anchor::Commit(hash)),
            _ => None,
        };
        let kind = self.buffer_kind();
        let view = match kind {
            BufferKind::Status => Some(View::Status),
            BufferKind::Log => Some(View::Log),
            BufferKind::ProcessLog => Some(View::ProcessLog),
            BufferKind::Revision => self
                .buffers
                .last()
                .and_then(|b| b.rev.clone())
                .and_then(|rev| self.git.rev_parse(&RevQuery::Verify(rev)))
                .map(View::Revision),
            BufferKind::Refs | BufferKind::RebaseTodo => None,
        };
        Carry {
            unmatched: view.is_none().then(|| kind.mode_name().to_lowercase()),
            view: view.unwrap_or(View::Status),
            at,
        }
    }

    /// Open the buffer jj carried over; point follows once it is read.
    pub fn land(&mut self, carry: Carry) {
        match &carry.view {
            View::Status => {}
            View::Log => self.log_action(LogAction::Current, LogOptions::default()),
            View::Revision(id) => {
                if let Ok(rev) = Rev::parse(id) {
                    let read = rev.clone();
                    self.load_revision(id.clone(), Some(rev), move |git| git.revision(&read));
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
        if kind != wanted || self.buffer_kind() != wanted {
            return;
        }
        let Some(carry) = self.landing.take() else {
            return;
        };
        let found = match (&carry.at, self.buffers.last_mut()) {
            (Some(at), Some(buf)) => buf.pane.seek(|v| match v {
                SectionValue::File { path, .. } => at.is_file(path),
                SectionValue::Commit { hash } => at.is_commit(hash),
                _ => false,
            }),
            _ => false,
        };
        self.send(Action::Toast(landed("git", &carry, found)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::toasts;
    use crate::git::app::tests::{goto, recv, status_app};

    #[test]
    fn carries_the_file_and_the_commit_at_point() {
        let (mut app, _fake, _rx) = status_app();
        goto(&mut app, "a.txt");
        assert_eq!(
            app.carry(),
            Carry {
                view: View::Status,
                at: Some(Anchor::File("a.txt".into())),
                unmatched: None,
            }
        );
        goto(&mut app, "def5678");
        assert_eq!(app.carry().at, Some(Anchor::Commit("def5678".into())));
    }

    #[test]
    fn lands_on_the_carried_file_once_status_is_read() {
        let (mut app, _fake, rx) = status_app();
        app.land(Carry {
            view: View::Status,
            at: Some(Anchor::File("b.txt".into())),
            unmatched: None,
        });
        app.refresh();
        let ev = recv(&rx);
        app.update(ev);
        let line = app.buffers[0].pane.current().unwrap().line.to_string();
        assert!(line.contains("b.txt"), "{line}");
        assert_eq!(
            toasts(&rx).pop().unwrap().lines[0].to_string(),
            "⇄ switched to git · point kept on b.txt"
        );
    }

    #[test]
    fn a_commit_git_does_not_show_lands_at_the_top_and_says_so() {
        let (mut app, _fake, rx) = status_app();
        app.land(Carry {
            view: View::Status,
            at: Some(Anchor::Commit("0123456789ab".into())),
            unmatched: Some("op log".into()),
        });
        app.refresh();
        let ev = recv(&rx);
        app.update(ev);
        assert_eq!(app.buffers[0].pane.cursor, 0);
        assert_eq!(
            toasts(&rx).pop().unwrap().lines[0].to_string(),
            "⇄ switched to git · git has no op log, showing status · 01234567 is not here, point at the top"
        );
    }
}
