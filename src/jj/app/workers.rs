//! Background plumbing: jj mutations and reads on worker threads, refresh
//! generations, and process-log bookkeeping.

use std::thread;
use std::time::{Duration, Instant};

use crate::app::Action;
use crate::jj::app::BufferKind;
use crate::jj::app::build;
use crate::jj::app::command::Command;
use crate::jj::op::{DiffQuery, LogQuery, OperationId, Revset};
use crate::jj::types::{LogRow, OpLogRow, RevisionView, StatusSnapshot};
use crate::jj::{Jj, JjError, Outcome};

use super::section::Section;
use super::{App, Buffer, Event};
use crate::ui::toast::Toast;

/// Entries kept in the `$` process log. Each keeps its command's full
/// output, so an unbounded log would grow for the whole session.
const PROCESS_LOG_MAX: usize = 200;

impl App {
    /// Run a jj mutation on a worker thread; completion triggers a refresh.
    pub(super) fn run_bg(
        &mut self,
        desc: impl Into<String>,
        op: impl FnOnce(&dyn Jj) -> Result<Outcome, JjError> + Send + 'static,
    ) {
        let desc = desc.into();
        self.busy = Some(desc.clone());
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let outcome = op(&*jj).unwrap_or_else(|e| Outcome {
                cmd: "jj".into(),
                status: -1,
                output: e.to_string(),
            });
            let took = started.elapsed();
            let event = Event::JjDone {
                desc,
                outcome,
                took,
            };
            let _ = tx.send(event.into());
        });
    }

    /// Refresh whatever the active buffer shows: re-run the query behind a
    /// log/revision/op-log buffer, otherwise re-read the status snapshot.
    pub(super) fn refresh_current(&mut self) {
        if let Some(buf) = self.buffers.last() {
            match buf.kind {
                BufferKind::Log => {
                    if let Some(query) = buf.log_query.clone() {
                        let title = buf.title.clone();
                        self.load_log(title, query, true);
                        return;
                    }
                }
                BufferKind::Revision => {
                    if let Some(rev) = buf.rev.clone() {
                        self.load_revision(rev, true);
                        return;
                    }
                }
                BufferKind::Diff => {
                    if let Some(query) = buf.diff_query.clone() {
                        let title = buf.title.clone();
                        self.load_diff(title, query, true);
                        return;
                    }
                }
                BufferKind::OpLog => {
                    self.load_op_log(true);
                    return;
                }
                _ => {}
            }
        }
        self.refresh();
    }

    /// Read a log-like buffer on a worker thread. The query is stored on the
    /// buffer so `g` reproduces it. `replace` refreshes the current log buffer
    /// instead of opening a new one.
    pub(super) fn load_log(&mut self, title: String, query: LogQuery, replace: bool) {
        self.busy = Some(title.clone());
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let rows = jj.log(&query).unwrap_or_default();
            let _ = tx.send(
                Event::LogReady {
                    title,
                    query,
                    rows,
                    replace,
                }
                .into(),
            );
        });
    }

    /// Read one revision's header and diff for a revision buffer.
    pub(super) fn load_revision(&mut self, rev: Revset, replace: bool) {
        self.busy = Some(format!("loading {rev}"));
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let view = jj.revision(&rev).unwrap_or_default();
            let _ = tx.send(Event::RevisionReady { rev, view, replace }.into());
        });
    }

    pub(super) fn load_diff(&mut self, title: String, query: DiffQuery, replace: bool) {
        self.busy = Some(format!("loading {title}"));
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let view = jj.diff(&query).unwrap_or_else(|e| RevisionView {
                header: e.to_string(),
                files: Vec::new(),
            });
            let _ = tx.send(
                Event::DiffReady {
                    title,
                    query,
                    view,
                    replace,
                }
                .into(),
            );
        });
    }

    pub(super) fn load_op_log(&mut self, replace: bool) {
        self.busy = Some("loading op log".into());
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let rows = jj.op_log().unwrap_or_default();
            let _ = tx.send(Event::OpLogReady { rows, replace }.into());
        });
    }

    pub(super) fn load_op_show(&mut self, op: OperationId) {
        self.busy = Some(format!("loading op {op}"));
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let text = jj.op_show(&op).unwrap_or_default();
            let _ = tx.send(Event::OpShowReady { op, text }.into());
        });
    }

    /// Kick off a background status snapshot read.
    ///
    /// Single-flight: while a read is in flight, further requests only mark
    /// the state dirty and one follow-up read runs when it completes.
    /// Without this, watcher events arriving faster than a scan completes
    /// pile up concurrent scans that contend on the repo lock.
    pub fn refresh(&mut self) {
        if self.refresh_inflight {
            self.refresh_dirty = true;
            return;
        }
        self.refresh_inflight = true;
        self.refresh_gen += 1;
        let generation = self.refresh_gen;
        let jj = self.jj.clone();
        let log_revset = self.log_revset.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = jj.snapshot(log_revset.as_ref()).map_err(|e| e.to_string());
            let _ = tx.send(Event::SnapshotReady { generation, result }.into());
        });
    }

    /// A background jj mutation finished: record it and refresh.
    pub(super) fn on_jj_done(&mut self, desc: String, outcome: Outcome, took: Duration) {
        self.busy = None;
        self.toast_outcome(&outcome, took);
        if outcome.status != 0 {
            let first = outcome
                .output
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .to_string();
            self.message = Some(format!("{desc} failed: {first}"));
        } else {
            self.message = Some(format!("{desc} done"));
        }
        self.push_process_entry(outcome);
        self.refresh_process_log_pane();
        self.on_repo_changed();
    }

    /// A toast for a finished mutation; a success names the key that
    /// undoes it.
    fn toast_outcome(&mut self, outcome: &Outcome, took: Duration) {
        let undo = self.keys.keymaps().global.keys_for(Command::Undo);
        self.send(Action::Toast(Toast::finished(
            &outcome.cmd,
            outcome.status,
            &outcome.output,
            took,
            undo.as_deref(),
        )));
    }

    /// An operation landed, ours or another process's: refresh the status
    /// snapshot and — when a query buffer is on top — its query too, so
    /// log/revision buffers don't go stale.
    pub fn on_repo_changed(&mut self) {
        let top_is_query = self
            .buffers
            .last()
            .is_some_and(|p| p.kind != BufferKind::Status);
        if top_is_query {
            self.refresh_current();
        }
        self.refresh();
    }

    /// `jj log` data arrived: open a log buffer, or refresh the current one.
    pub(super) fn on_log_ready(
        &mut self,
        title: String,
        query: LogQuery,
        rows: Vec<LogRow>,
        replace: bool,
    ) {
        self.busy = None;
        let top_is_log = self.buffers.last().map(|p| p.kind) == Some(BufferKind::Log);
        if replace && top_is_log {
            if let Some(buf) = self.buffers.last_mut() {
                let root = build::build_log(&self.theme, &query, &rows, &buf.files);
                buf.title = title;
                buf.log_query = Some(query);
                buf.log_rows = rows;
                buf.pane.replace_tree(root);
            }
        } else {
            let root = build::build_log(&self.theme, &query, &rows, &Default::default());
            let mut buf = Buffer::new(BufferKind::Log, title, root);
            buf.log_query = Some(query);
            buf.log_rows = rows;
            self.buffers.push(buf);
        }
        self.try_land(BufferKind::Log);
    }

    /// Revision data arrived: open a revision buffer, or refresh the top one.
    pub(super) fn on_revision_ready(&mut self, rev: Revset, view: RevisionView, replace: bool) {
        self.busy = None;
        let root = build::build_revision(&self.theme, &view.header, &view.files);
        let top_is_rev = self.buffers.last().map(|p| p.kind) == Some(BufferKind::Revision);
        if replace && top_is_rev {
            if let Some(buf) = self.buffers.last_mut() {
                buf.title = rev.to_string();
                buf.rev = Some(rev);
                buf.committed = view.files;
                buf.pane.replace_tree(root);
            }
        } else {
            let mut buf = Buffer::new(BufferKind::Revision, rev.to_string(), root);
            buf.rev = Some(rev);
            buf.committed = view.files;
            self.buffers.push(buf);
        }
        self.try_land(BufferKind::Revision);
    }

    pub(super) fn on_diff_ready(
        &mut self,
        title: String,
        query: DiffQuery,
        view: RevisionView,
        replace: bool,
    ) {
        self.busy = None;
        let root = build::build_revision(&self.theme, &view.header, &view.files);
        let top_is_diff = self.buffers.last().map(|p| p.kind) == Some(BufferKind::Diff);
        if replace && top_is_diff {
            if let Some(buf) = self.buffers.last_mut() {
                buf.committed = view.files;
                buf.pane.replace_tree(root);
            }
        } else {
            let mut buf = Buffer::new(BufferKind::Diff, title, root);
            buf.diff_query = Some(query);
            buf.committed = view.files;
            self.buffers.push(buf);
        }
    }

    pub(super) fn on_op_log_ready(&mut self, rows: Vec<OpLogRow>, replace: bool) {
        self.busy = None;
        let top_is_oplog = self.buffers.last().map(|p| p.kind) == Some(BufferKind::OpLog);
        if replace && top_is_oplog {
            let top = self.buffers.len() - 1;
            self.buffers[top].op_rows = rows;
            self.rebuild_op_log(top);
        } else {
            let root = self.op_log_tree(&rows, &Default::default());
            let mut buf = Buffer::new(BufferKind::OpLog, "operation log".into(), root);
            buf.op_rows = rows;
            self.buffers.push(buf);
        }
    }

    /// The op log's tree for `rows`, with the summaries opened so far.
    fn op_log_tree(&self, rows: &[OpLogRow], summaries: &build::OpSummaries) -> Section {
        let undo = self.key_in(BufferKind::OpLog, Command::Undo);
        build::build_op_log(&self.theme, rows, summaries, undo.as_deref())
    }

    /// Rebuild op log buffer `i` from its rows and summaries.
    pub(super) fn rebuild_op_log(&mut self, i: usize) {
        let buf = &self.buffers[i];
        let root = self.op_log_tree(&buf.op_rows, &buf.summaries);
        self.buffers[i].pane.replace_tree(root);
    }

    pub(super) fn on_op_show_ready(&mut self, op: OperationId, text: String) {
        self.busy = None;
        let title = format!("operation {op}");
        let root = build::build_text(&title, &self.theme, &text);
        self.buffers
            .push(Buffer::new(BufferKind::OpShow, title, root));
    }

    pub(super) fn on_snapshot(&mut self, generation: u64, result: Result<StatusSnapshot, String>) {
        self.refresh_inflight = false;
        // The generation guard stays as a safety net, though single-flight means a
        // stale snapshot can no longer arrive.
        if generation == self.refresh_gen {
            match result {
                Ok(snapshot) => {
                    let root =
                        build::build_status(&self.theme, &snapshot, self.log_revset.as_ref());
                    if let Some(buf) = self
                        .buffers
                        .iter_mut()
                        .find(|p| p.kind == BufferKind::Status)
                    {
                        buf.pane.replace_tree(root);
                        buf.wc_diff = snapshot.diff.clone();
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

    /// The editor ran in the foreground; record the result and refresh.
    pub fn on_editor_done(
        &mut self,
        desc: String,
        outcome: Result<Outcome, JjError>,
        took: Duration,
    ) {
        let outcome = outcome.unwrap_or_else(|e| Outcome {
            cmd: "jj".into(),
            status: -1,
            output: e.to_string(),
        });
        self.toast_outcome(&outcome, took);
        self.message = Some(if outcome.ok() {
            format!("{desc} done")
        } else {
            format!("{desc} exited with {}", outcome.status)
        });
        self.push_process_entry(outcome);
        self.refresh_process_log_pane();
        self.on_repo_changed();
    }

    pub(super) fn open_op_log(&mut self) {
        if self.buffers.last().map(|p| p.kind) == Some(BufferKind::OpLog) {
            return;
        }
        self.load_op_log(false);
    }

    pub(super) fn open_process_log(&mut self) {
        if self.buffers.last().map(|p| p.kind) == Some(BufferKind::ProcessLog) {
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

    pub(super) fn refresh_process_log_pane(&mut self) {
        if let Some(buf) = self
            .buffers
            .iter_mut()
            .find(|p| p.kind == BufferKind::ProcessLog)
        {
            buf.pane.replace_tree(build::build_process_log(
                &self.theme,
                &self.process_log,
                self.process_log_dropped,
            ));
        }
    }

    fn push_process_entry(&mut self, entry: Outcome) {
        self.process_log.push(entry);
        if self.process_log.len() > PROCESS_LOG_MAX {
            let excess = self.process_log.len() - PROCESS_LOG_MAX;
            self.process_log.drain(..excess);
            self.process_log_dropped += excess;
        }
    }
}
