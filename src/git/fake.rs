//! A `Git` that records what it was asked instead of running anything, so
//! app-level tests can assert on the operation the UI built. Reads answer
//! from what the test set up.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::op::{List, LogQuery, Op, Rev, RevQuery, Variable};
use super::todo::TodoEntry;
use super::types::{CommitDetails, LogEntry, RefEntry, RevisionView, StatusSnapshot};
use super::{Git, GitError, Outcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Log(LogQuery),
    Run(Op),
    RunInEditor(Op),
}

#[derive(Default)]
pub struct FakeGit {
    root: PathBuf,
    calls: Mutex<Vec<Call>>,
    snapshot: Mutex<StatusSnapshot>,
    lists: Mutex<HashMap<String, Vec<String>>>,
    revs: Mutex<HashMap<String, String>>,
    variables: Mutex<HashMap<String, String>>,
    plan: Mutex<Vec<TodoEntry>>,
    merge_base: Mutex<Option<String>>,
    unmerged: Mutex<bool>,
    log: Mutex<Vec<LogEntry>>,
    details: Mutex<CommitDetails>,
    refs: Mutex<Vec<RefEntry>>,
}

impl FakeGit {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The mutations run so far, in or out of the editor.
    pub fn ops(&self) -> Vec<Op> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Run(op) | Call::RunInEditor(op) => Some(op),
                Call::Log(_) => None,
            })
            .collect()
    }

    pub fn set_snapshot(&self, snapshot: StatusSnapshot) {
        *self.snapshot.lock().unwrap() = snapshot;
    }

    pub fn set_list(&self, list: List, items: &[&str]) {
        self.lists.lock().unwrap().insert(
            format!("{list:?}"),
            items.iter().map(|s| s.to_string()).collect(),
        );
    }

    /// Answer `query` with `value`.
    pub fn set_rev(&self, query: RevQuery, value: &str) {
        self.revs
            .lock()
            .unwrap()
            .insert(format!("{query:?}"), value.into());
    }

    pub fn set_variable(&self, var: &Variable, value: &str) {
        self.variables
            .lock()
            .unwrap()
            .insert(var.key(), value.into());
    }

    pub fn set_plan(&self, plan: Vec<TodoEntry>) {
        *self.plan.lock().unwrap() = plan;
    }

    pub fn set_merge_base(&self, base: &str) {
        *self.merge_base.lock().unwrap() = Some(base.into());
    }

    pub fn set_refs(&self, refs: Vec<RefEntry>) {
        *self.refs.lock().unwrap() = refs;
    }

    /// Answer every log query with `entries`.
    pub fn set_log(&self, entries: Vec<LogEntry>) {
        *self.log.lock().unwrap() = entries;
    }

    /// Answer `commit_details` with `details`, whatever the commit.
    pub fn set_details(&self, details: CommitDetails) {
        *self.details.lock().unwrap() = details;
    }

    /// Answer `is_ancestor` with false.
    pub fn set_unmerged(&self) {
        *self.unmerged.lock().unwrap() = true;
    }

    fn record(&self, call: Call) -> Result<Outcome, GitError> {
        self.calls.lock().unwrap().push(call);
        Ok(Outcome {
            cmd: "git (fake)".into(),
            status: 0,
            output: String::new(),
        })
    }
}

impl Git for FakeGit {
    fn repo_root(&self) -> &Path {
        &self.root
    }
    fn snapshot(&self) -> Result<StatusSnapshot, GitError> {
        Ok(self.snapshot.lock().unwrap().clone())
    }
    fn log(&self, query: &LogQuery) -> Result<Vec<LogEntry>, GitError> {
        self.calls.lock().unwrap().push(Call::Log(query.clone()));
        Ok(self.log.lock().unwrap().clone())
    }
    fn commit_details(&self, _: &Rev) -> Result<CommitDetails, GitError> {
        Ok(self.details.lock().unwrap().clone())
    }
    fn revision(&self, _: &Rev) -> Result<RevisionView, GitError> {
        Ok(RevisionView::default())
    }
    fn merge_preview(&self, _: &Rev) -> Result<RevisionView, GitError> {
        Ok(RevisionView::default())
    }
    fn refs(&self) -> Result<Vec<RefEntry>, GitError> {
        Ok(self.refs.lock().unwrap().clone())
    }
    fn list(&self, list: List) -> Vec<String> {
        self.lists
            .lock()
            .unwrap()
            .get(&format!("{list:?}"))
            .cloned()
            .unwrap_or_default()
    }
    fn rev_parse(&self, query: &RevQuery) -> Option<String> {
        self.revs
            .lock()
            .unwrap()
            .get(&format!("{query:?}"))
            .cloned()
    }
    fn is_ancestor(&self, _: &Rev, _: &Rev) -> bool {
        !*self.unmerged.lock().unwrap()
    }
    fn merge_base(&self, _: &Rev, _: &Rev) -> Option<String> {
        self.merge_base.lock().unwrap().clone()
    }
    fn variable(&self, var: &Variable) -> Option<String> {
        self.variables.lock().unwrap().get(&var.key()).cloned()
    }
    fn plan(&self, _: &Rev) -> Result<Vec<TodoEntry>, GitError> {
        Ok(self.plan.lock().unwrap().clone())
    }
    fn rebase_todo(&self) -> Option<Vec<TodoEntry>> {
        None
    }
    /// Spelled by the real adapter's pure half, so previews read as git's.
    fn command_line(&self, op: &Op) -> String {
        super::cli::command_line(op)
    }
    fn run(&self, op: &Op) -> Result<Outcome, GitError> {
        // Config writes stick, so a re-read sees them.
        if let Op::SetVariable(var, value) = op {
            let mut variables = self.variables.lock().unwrap();
            match value {
                Some(v) => variables.insert(var.key(), v.clone()),
                None => variables.remove(&var.key()),
            };
        }
        self.record(Call::Run(op.clone()))
    }
    fn run_in_editor(&self, op: &Op) -> Result<Outcome, GitError> {
        self.record(Call::RunInEditor(op.clone()))
    }
    fn refresh_index(&self) {}
}
