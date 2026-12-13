//! A `Jj` that records what it was asked instead of running anything, so
//! app-level tests can assert on the operation the UI built.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::op::{
    BookmarkOp, Commit, CommitId, Describe, DiffQuery, DiffTool, Fetch, LogQuery, Message,
    Metaedit, NewChange, OperationId, Push, Rebase, Restore, Revert, Revset, Squash, SquashMessage,
    TagOp, WorkspaceOp,
};
use super::types::{LogRow, OpLogRow, OpSummary, RevisionView, StatusSnapshot};
use super::{Jj, JjError, Outcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Log(LogQuery),
    Diff(DiffQuery),
    Describe(Describe, Option<Message>),
    Commit(Commit, Option<Message>),
    NewChange(NewChange),
    Squash(Squash, SquashMessage),
    SquashInEditor(Squash, Option<SquashMessage>),
    Rebase(Rebase),
    Metaedit(Metaedit),
    Revert(Revert),
    Bookmark(BookmarkOp),
    Tag(TagOp),
    Workspace(WorkspaceOp),
    Push(Push),
    Fetch(Fetch),
    Abandon(Revset),
    Restore(Restore),
    Edit(Revset),
    Duplicate(Revset),
    Absorb,
    SnapshotWorkingCopy,
    Undo,
    Redo,
    OpRestore(OperationId),
    Split(Revset),
    RestoreInEditor(Restore, Option<DiffTool>),
    OpSummary(OperationId),
    CommitIds(Revset),
}

#[derive(Default)]
pub struct FakeJj {
    root: PathBuf,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl FakeJj {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, call: Call) -> Result<Outcome, JjError> {
        self.calls.lock().unwrap().push(call);
        Ok(Outcome {
            cmd: "jj (fake)".into(),
            status: 0,
            output: String::new(),
        })
    }
}

impl Jj for FakeJj {
    fn workspace_root(&self) -> &Path {
        &self.root
    }
    fn snapshot(&self, _: Option<&Revset>) -> Result<StatusSnapshot, JjError> {
        Ok(StatusSnapshot::default())
    }
    fn log(&self, query: &LogQuery) -> Result<Vec<LogRow>, JjError> {
        self.calls.lock().unwrap().push(Call::Log(query.clone()));
        Ok(Vec::new())
    }
    fn revision(&self, _: &Revset) -> Result<RevisionView, JjError> {
        Ok(RevisionView::default())
    }
    fn diff(&self, query: &DiffQuery) -> Result<RevisionView, JjError> {
        self.calls.lock().unwrap().push(Call::Diff(query.clone()));
        Ok(RevisionView::default())
    }
    fn op_log(&self) -> Result<Vec<OpLogRow>, JjError> {
        Ok(Vec::new())
    }
    fn op_show(&self, _: &OperationId) -> Result<String, JjError> {
        Ok(String::new())
    }
    fn op_summary(&self, op: &OperationId) -> Result<OpSummary, JjError> {
        self.calls.lock().unwrap().push(Call::OpSummary(op.clone()));
        Ok(OpSummary::default())
    }
    fn commit_ids(&self, revset: &Revset) -> Result<Vec<CommitId>, JjError> {
        self.calls
            .lock()
            .unwrap()
            .push(Call::CommitIds(revset.clone()));
        Ok(Vec::new())
    }
    fn rebase_command_line(&self, op: &Rebase) -> String {
        super::cli::rebase_command_line(op)
    }
    fn describe(&self, op: &Describe, msg: &Message) -> Result<Outcome, JjError> {
        self.record(Call::Describe(op.clone(), Some(msg.clone())))
    }
    fn commit(&self, op: &Commit, msg: &Message) -> Result<Outcome, JjError> {
        self.record(Call::Commit(op.clone(), Some(msg.clone())))
    }
    fn new_change(&self, op: &NewChange) -> Result<Outcome, JjError> {
        self.record(Call::NewChange(op.clone()))
    }
    fn squash(&self, op: &Squash, msg: &SquashMessage) -> Result<Outcome, JjError> {
        self.record(Call::Squash(op.clone(), msg.clone()))
    }
    fn rebase(&self, op: &Rebase) -> Result<Outcome, JjError> {
        self.record(Call::Rebase(op.clone()))
    }
    fn metaedit(&self, op: &Metaedit) -> Result<Outcome, JjError> {
        self.record(Call::Metaedit(op.clone()))
    }
    fn revert(&self, op: &Revert) -> Result<Outcome, JjError> {
        self.record(Call::Revert(op.clone()))
    }
    fn bookmark(&self, op: &BookmarkOp) -> Result<Outcome, JjError> {
        self.record(Call::Bookmark(op.clone()))
    }
    fn tag(&self, op: &TagOp) -> Result<Outcome, JjError> {
        self.record(Call::Tag(op.clone()))
    }
    fn workspace(&self, op: &WorkspaceOp) -> Result<Outcome, JjError> {
        self.record(Call::Workspace(op.clone()))
    }
    fn push(&self, op: &Push) -> Result<Outcome, JjError> {
        self.record(Call::Push(op.clone()))
    }
    fn fetch(&self, op: &Fetch) -> Result<Outcome, JjError> {
        self.record(Call::Fetch(*op))
    }
    fn abandon(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.record(Call::Abandon(rev.clone()))
    }
    fn restore(&self, op: &Restore) -> Result<Outcome, JjError> {
        self.record(Call::Restore(op.clone()))
    }
    fn edit(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.record(Call::Edit(rev.clone()))
    }
    fn duplicate(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.record(Call::Duplicate(rev.clone()))
    }
    fn absorb(&self) -> Result<Outcome, JjError> {
        self.record(Call::Absorb)
    }
    fn snapshot_working_copy(&self) -> Result<Outcome, JjError> {
        self.record(Call::SnapshotWorkingCopy)
    }
    fn undo(&self) -> Result<Outcome, JjError> {
        self.record(Call::Undo)
    }
    fn redo(&self) -> Result<Outcome, JjError> {
        self.record(Call::Redo)
    }
    fn op_restore(&self, op: &OperationId) -> Result<Outcome, JjError> {
        self.record(Call::OpRestore(op.clone()))
    }
    fn describe_in_editor(&self, op: &Describe) -> Result<Outcome, JjError> {
        self.record(Call::Describe(op.clone(), None))
    }
    fn commit_in_editor(&self, op: &Commit) -> Result<Outcome, JjError> {
        self.record(Call::Commit(op.clone(), None))
    }
    fn squash_in_editor(
        &self,
        op: &Squash,
        msg: Option<&SquashMessage>,
    ) -> Result<Outcome, JjError> {
        self.record(Call::SquashInEditor(op.clone(), msg.cloned()))
    }
    fn split_in_editor(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.record(Call::Split(rev.clone()))
    }
    fn restore_in_editor(&self, op: &Restore, tool: Option<&DiffTool>) -> Result<Outcome, JjError> {
        self.record(Call::RestoreInEditor(op.clone(), tool.cloned()))
    }
}
