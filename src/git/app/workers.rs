//! Background plumbing: git mutations and reads on worker threads, refresh
//! generations, and process-log bookkeeping.

use std::thread;
use std::time::{Duration, Instant};

use crate::app::Action;
use crate::git::app::BufferKind;
use crate::git::app::build;
use crate::git::op::{LogQuery, Rev};
use crate::git::types::{CommitDetails, LogEntry, RefEntry, RevisionView, StatusSnapshot};
use crate::git::{Git, GitError, Outcome};
use crate::ui::command::FoldCmd;

use super::section::SectionValue;
use super::{App, Buffer, Event, LogState};
use crate::ui::toast::Toast;

/// Entries kept in the process log. Each keeps its command's full output,
/// so an unbounded log would grow for the whole session.
const PROCESS_LOG_MAX: usize = 200;
/// Message shown while an explicit refresh runs; the completion handlers
/// clear only this literal, so a mutation's "... done" survives.
const REFRESHING: &str = "refreshing";

impl App {
    /// Run a git mutation on a worker thread; completion triggers a refresh.
    pub(super) fn run_bg(
        &mut self,
        desc: impl Into<String>,
        op: impl FnOnce(&dyn Git) -> Result<Outcome, GitError> + Send + 'static,
    ) {
        let desc = desc.into();
        self.busy = Some(desc.clone());
        let git = self.git.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let outcome = op(&*git).unwrap_or_else(failed);
            git.refresh_index();
            let took = started.elapsed();
            let event = Event::GitDone {
                desc,
                outcome,
                took,
            };
            let _ = tx.send(event.into());
        });
    }

    /// Refresh whatever the active buffer shows: re-run a log or refs
    /// buffer's read, otherwise re-read the status snapshot. This is the
    /// explicit (`g r`) refresh, so it announces itself.
    pub(super) fn refresh_current(&mut self) {
        self.message = Some(REFRESHING.into());
        self.reload_current();
    }

    fn reload_current(&mut self) {
        if let Some(buf) = self.buffers.last() {
            match buf.kind {
                BufferKind::Log => {
                    if let Some(query) = buf.log.as_ref().map(|l| l.query.clone()) {
                        let title = buf.title.clone();
                        self.load_log(title, query, true);
                        return;
                    }
                }
                BufferKind::Refs => return self.show_refs(true),
                _ => {}
            }
        }
        self.refresh();
    }

    /// Read a log on a worker thread and open (or, with `replace`, refresh)
    /// a log buffer.
    pub(super) fn load_log(&mut self, title: String, query: LogQuery, replace: bool) {
        self.busy = Some(title.clone());
        let git = self.git.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let entries = git.log(&query).unwrap_or_default();
            let event = Event::LogReady {
                title,
                query,
                entries,
                replace,
            };
            let _ = tx.send(event.into());
        });
    }

    /// Open a revision buffer showing what `read` returns.
    pub(super) fn load_revision(
        &mut self,
        title: String,
        rev: Option<Rev>,
        read: impl FnOnce(&dyn Git) -> Result<RevisionView, GitError> + Send + 'static,
    ) {
        self.busy = Some(format!("loading {title}"));
        let git = self.git.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let view = read(&*git).unwrap_or_else(|e| RevisionView {
                header: e.to_string(),
                files: Vec::new(),
            });
            let event = Event::RevisionReady {
                title,
                rev,
                view,
                replace: false,
            };
            let _ = tx.send(event.into());
        });
    }

    /// Read every branch, remote and tag on a worker thread and open (or
    /// refresh) the references buffer.
    pub(super) fn show_refs(&mut self, replace: bool) {
        self.busy = Some("references".into());
        let git = self.git.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let entries = git.refs().unwrap_or_default();
            let _ = tx.send(Event::RefsReady { entries, replace }.into());
        });
    }

    /// Re-read the status snapshot (single-flight; see `refresh_dirty`).
    pub fn refresh(&mut self) {
        if self.refresh_inflight {
            self.refresh_dirty = true;
            return;
        }
        self.refresh_inflight = true;
        self.refresh_gen += 1;
        let generation = self.refresh_gen;
        let git = self.git.clone();
        let jj = self.colocated.as_ref().map(|c| c.jj.clone());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut result = git.snapshot().map_err(|e| e.to_string());
            if let (Ok(snapshot), Some(jj)) = (&mut result, jj) {
                snapshot.jj = jj.state().ok();
            }
            let _ = tx.send(Event::SnapshotReady { generation, result }.into());
        });
    }

    fn clear_refreshing(&mut self) {
        if self.message.as_deref() == Some(REFRESHING) {
            self.message = None;
        }
    }

    pub(super) fn on_git_done(&mut self, desc: String, outcome: Outcome, took: Duration) {
        self.busy = None;
        self.toast_outcome(&outcome, took);
        self.message = Some(if outcome.ok() {
            format!("{desc} done")
        } else {
            let first = outcome
                .output
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .to_string();
            format!("{desc} failed: {first}")
        });
        self.push_process_entry(outcome);
        self.after_mutation();
    }

    pub fn on_editor_done(
        &mut self,
        desc: String,
        outcome: Result<Outcome, GitError>,
        took: Duration,
    ) {
        let outcome = outcome.unwrap_or_else(failed);
        self.toast_outcome(&outcome, took);
        self.message = Some(if outcome.ok() {
            format!("{desc} done")
        } else {
            format!("{desc} exited with {}", outcome.status)
        });
        self.push_process_entry(outcome);
        self.after_mutation();
    }

    fn toast_outcome(&mut self, outcome: &Outcome, took: Duration) {
        self.send(Action::Toast(Toast::finished(
            &outcome.cmd,
            outcome.status,
            &outcome.output,
            took,
            None,
        )));
    }

    pub(super) fn after_mutation(&mut self) {
        self.refresh_process_log_pane();
        self.on_repo_changed();
    }

    /// The repository changed, by us or another process: the top buffer
    /// reloads what it shows, and the status snapshot is re-read.
    pub fn on_repo_changed(&mut self) {
        if self.buffer_kind() != BufferKind::Status {
            self.reload_current();
        }
        self.refresh();
    }

    pub(super) fn on_log_ready(
        &mut self,
        title: String,
        query: LogQuery,
        entries: Vec<LogEntry>,
        replace: bool,
    ) {
        self.busy = None;
        self.clear_refreshing();
        let current = (self.buffers.last_mut()).filter(|b| replace && b.kind == BufferKind::Log);
        // A hash names the same commit after a refresh, so its details hold.
        let details = match &current {
            Some(buf) => buf.log.as_ref().map(|l| l.details.clone()),
            None => None,
        };
        let log = LogState {
            query,
            entries,
            details: details.unwrap_or_default(),
        };
        let root = build::build_log(&self.theme, &title, &log);
        match current {
            Some(buf) => {
                buf.title = title;
                buf.log = Some(log);
                buf.pane.replace_tree(root);
            }
            None => {
                let mut buf = Buffer::new(BufferKind::Log, title, root);
                buf.log = Some(log);
                self.buffers.push(buf);
            }
        }
        self.try_land(BufferKind::Log);
    }

    /// Fold at point. TAB on a log row whose details are not read yet reads
    /// them, and the row opens when they arrive.
    pub(super) fn fold(&mut self, fold: FoldCmd) {
        self.pane_mut(|p| p.fold(fold));
        if !matches!(fold, FoldCmd::Toggle | FoldCmd::Open) {
            return;
        }
        let Some(log) = self.buffers.last().and_then(|b| b.log.as_ref()) else {
            return;
        };
        let SectionValue::Commit { hash } = self.value_at_point() else {
            return;
        };
        let Ok(rev) = Rev::parse(&hash) else { return };
        if log.details.contains_key(&hash) {
            return;
        }
        let git = self.git.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = git.commit_details(&rev).map_err(|e| e.to_string());
            let _ = tx.send(Event::DetailsReady { hash, result }.into());
        });
    }

    pub(super) fn on_details_ready(&mut self, hash: String, result: Result<CommitDetails, String>) {
        let details = match result {
            Ok(details) => details,
            Err(e) => return self.message = Some(e),
        };
        let theme = &self.theme;
        let Some(buf) = self.buffers.iter_mut().rev().find(|b| b.log.is_some()) else {
            return;
        };
        let Some(log) = buf.log.as_mut() else { return };
        log.details.insert(hash.clone(), details);
        let root = build::build_log(theme, &buf.title, log);
        buf.pane.replace_tree(root);
        if self.value_at_point() == (SectionValue::Commit { hash }) {
            self.pane_mut(|p| p.fold(FoldCmd::Open));
        }
    }

    pub(super) fn on_revision_ready(
        &mut self,
        title: String,
        rev: Option<Rev>,
        view: RevisionView,
        replace: bool,
    ) {
        self.busy = None;
        let root = build::build_revision(&self.theme, &view.header, &view.files);
        if replace && self.buffer_kind() == BufferKind::Revision {
            if let Some(buf) = self.buffers.last_mut() {
                buf.committed = view.files;
                buf.pane.replace_tree(root);
            }
        } else {
            let mut buf = Buffer::new(BufferKind::Revision, title, root);
            buf.rev = rev;
            buf.committed = view.files;
            self.buffers.push(buf);
        }
        self.try_land(BufferKind::Revision);
    }

    pub(super) fn on_refs_ready(&mut self, entries: Vec<RefEntry>, replace: bool) {
        self.busy = None;
        self.clear_refreshing();
        let root = build::build_refs(&self.theme, &entries);
        if replace && self.buffer_kind() == BufferKind::Refs {
            if let Some(buf) = self.buffers.last_mut() {
                buf.pane.replace_tree(root);
            }
        } else if self.buffer_kind() != BufferKind::Refs {
            self.buffers
                .push(Buffer::new(BufferKind::Refs, "References".into(), root));
        }
    }

    pub(super) fn on_snapshot(&mut self, generation: u64, result: Result<StatusSnapshot, String>) {
        self.refresh_inflight = false;
        self.clear_refreshing();
        if generation == self.refresh_gen {
            match result {
                Ok(snapshot) => {
                    let level = self.colocated.as_ref().map(|c| c.policy.level);
                    let root = build::build_status(&self.theme, &snapshot, level);
                    if let Some(buf) = self
                        .buffers
                        .iter_mut()
                        .find(|b| b.kind == BufferKind::Status)
                    {
                        buf.pane.replace_tree(root);
                        buf.unstaged = snapshot.unstaged.clone();
                        buf.staged = snapshot.staged.clone();
                    }
                    self.snapshot = Some(snapshot);
                    self.try_land(BufferKind::Status);
                }
                Err(e) => self.message = Some(format!("refresh failed: {e}")),
            }
        }
        // A refresh was requested while this one ran; run the follow-up now.
        if self.refresh_dirty {
            self.refresh_dirty = false;
            self.refresh();
        }
    }

    pub(super) fn open_process_log(&mut self) {
        if self.buffer_kind() == BufferKind::ProcessLog {
            return;
        }
        let root =
            build::build_process_log(&self.theme, &self.process_log, self.process_log_dropped);
        self.buffers.push(Buffer::new(
            BufferKind::ProcessLog,
            "process log".into(),
            root,
        ));
    }

    fn refresh_process_log_pane(&mut self) {
        if let Some(buf) = self
            .buffers
            .iter_mut()
            .find(|b| b.kind == BufferKind::ProcessLog)
        {
            buf.pane.replace_tree(build::build_process_log(
                &self.theme,
                &self.process_log,
                self.process_log_dropped,
            ));
        }
    }

    pub(super) fn push_process_entry(&mut self, entry: Outcome) {
        self.process_log.push(entry);
        if self.process_log.len() > PROCESS_LOG_MAX {
            let excess = self.process_log.len() - PROCESS_LOG_MAX;
            self.process_log.drain(..excess);
            self.process_log_dropped += excess;
        }
    }
}

/// What the process log records when git could not be run at all.
pub(super) fn failed(e: GitError) -> Outcome {
    Outcome {
        cmd: "git".into(),
        status: -1,
        output: e.to_string(),
    }
}
