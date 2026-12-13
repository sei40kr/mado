//! The git layer. `op` says *what* the app wants in git's vocabulary, `Git`
//! is the port the app talks to, and `cli` is the one adapter: it spells
//! each operation as `git` command lines and shells out. `parse`, `patch`,
//! `todo` and `types` are the pure data side the adapter and the UI share.
//! `app` is the git backend's buffers, commands and ops on top of the UI
//! kernel.

pub mod app;
pub mod cli;
pub mod guard;
pub mod op;
pub mod parse;
pub mod patch;
pub mod todo;
pub mod types;

#[cfg(test)]
pub mod fake;

use std::path::Path;

use op::{List, LogQuery, Op, Rev, RevQuery, Variable};
use todo::TodoEntry;
use types::{CommitDetails, LogEntry, RefEntry, RevisionView, StatusSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("failed to run git: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("git {cmd} failed ({code}): {stderr}")]
    Failed {
        cmd: String,
        code: i32,
        stderr: String,
    },
}

/// One executed mutation: what ran, how it exited, what it printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub cmd: String,
    pub status: i32,
    pub output: String,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.status == 0
    }
}

/// Everything the app needs from git. Mutations report a non-zero exit via
/// `Outcome::status`, not `Err`; `Err` means git could not be run at all.
/// Reads never write: the adapter passes `--no-optional-locks`.
pub trait Git: Send + Sync {
    fn repo_root(&self) -> &Path;

    // ---- reads ----
    /// Everything the status buffer shows.
    fn snapshot(&self) -> Result<StatusSnapshot, GitError>;
    fn log(&self, query: &LogQuery) -> Result<Vec<LogEntry>, GitError>;
    /// A commit or stash: its header and diff.
    fn revision(&self, rev: &Rev) -> Result<RevisionView, GitError>;
    /// What merging `rev` into HEAD would change, committing nothing.
    fn merge_preview(&self, rev: &Rev) -> Result<RevisionView, GitError>;
    /// Who wrote a commit, when, and the lines it changes in each file.
    fn commit_details(&self, rev: &Rev) -> Result<CommitDetails, GitError>;
    /// Branches, remote-tracking branches and tags.
    fn refs(&self) -> Result<Vec<RefEntry>, GitError>;
    /// A picker's candidates; empty when git cannot list them.
    fn list(&self, list: List) -> Vec<String>;
    fn rev_parse(&self, query: &RevQuery) -> Option<String>;
    fn is_ancestor(&self, ancestor: &Rev, of: &Rev) -> bool;
    fn merge_base(&self, a: &Rev, b: &Rev) -> Option<String>;
    /// A config variable's value; `None` while unset.
    fn variable(&self, var: &Variable) -> Option<String>;
    /// The pick-everything plan for `base..HEAD`, oldest first.
    fn plan(&self, base: &Rev) -> Result<Vec<TodoEntry>, GitError>;
    /// The remaining todo of the rebase in progress, when the in-app
    /// editor can represent it.
    fn rebase_todo(&self) -> Option<Vec<TodoEntry>>;

    /// The command lines `run` would execute for `op`, joined by `&&`, for
    /// display.
    fn command_line(&self, op: &Op) -> String;

    // ---- mutations ----
    fn run(&self, op: &Op) -> Result<Outcome, GitError>;
    /// `run` with the terminal handed to git, which may open `$EDITOR`; the
    /// caller must have released it first.
    fn run_in_editor(&self, op: &Op) -> Result<Outcome, GitError>;
    /// Rewrite the index's stat cache after a mutation. Reads never persist
    /// it, so once it goes stale every refresh re-hashes the same files.
    fn refresh_index(&self);
}
