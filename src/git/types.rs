//! Pure domain types shared by the git layer and the UI.

use std::sync::Arc;

/// Which "diff area" a file or hunk belongs to. Commands dispatch on this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffArea {
    Untracked,
    Unstaged,
    Staged,
    /// Read-only diffs (revision buffers). Not a target for stage/unstage.
    Committed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    /// The full `@@ -a,b +c,d @@ ctx` line as emitted by git.
    pub header: String,
    /// Content lines including their `' '`/`'+'`/`'-'`/`'\\'` prefix.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    /// Set for renames: the pre-rename path.
    pub old_path: Option<String>,
    pub is_new: bool,
    pub is_deleted: bool,
    pub is_binary: bool,
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    pub fn status_word(&self) -> &'static str {
        if self.is_new {
            "new file"
        } else if self.is_deleted {
            "deleted "
        } else if self.old_path.is_some() {
            "renamed "
        } else {
            "modified"
        }
    }
}

/// One row of the log buffer and of the status "Recent commits" list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogEntry {
    /// Abbreviated hash.
    pub hash: String,
    /// Ref decorations (`%D`): branch/tag/HEAD names, empty when undecorated.
    pub refs: String,
    pub subject: String,
    pub author: String,
    /// Relative author date (`%ar`), e.g. "3 days ago".
    pub date: String,
    /// Abbreviated parent hashes, first parent first; empty for a root.
    pub parents: Vec<String>,
}

/// What a log row shows when TAB expands it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitDetails {
    /// "Name <email>".
    pub author: String,
    /// The author date, e.g. "2026-12-11 14:02 +0900".
    pub date: String,
    /// The files it changes against its first parent.
    pub files: Vec<FileStat>,
}

/// Lines a commit adds to and removes from one file; both 0 for a binary
/// file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileStat {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

/// What kind of ref a `RefEntry` names, deciding its group and color in the
/// references buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

/// One row of the references buffer: a branch, remote-tracking branch or tag
/// with the commit it points at and (for branches) its upstream tracking
/// state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefEntry {
    pub kind: RefKind,
    /// Short name, e.g. "main", "origin/main", "v1.0".
    pub name: String,
    /// Abbreviated object id.
    pub hash: String,
    /// Commit (or annotated-tag) subject.
    pub subject: String,
    /// `upstream:short` — the tracked branch, empty when none.
    pub upstream: String,
    /// `upstream:track` — e.g. "[ahead 1, behind 2]" or "[gone]", empty when none.
    pub track: String,
    /// The currently checked-out branch (`%(HEAD)` == "*").
    pub is_head: bool,
    /// When the ref's commit or tag was made, relative ("3 days ago").
    pub date: String,
}

/// A ref the status header names, and how many commits HEAD is past it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefDistance {
    /// Short name, e.g. "origin/main", "v0.1.0".
    pub name: String,
    pub ahead: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashInfo {
    pub index: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchInfo {
    /// Branch name, `None` when detached.
    pub head: Option<String>,
    pub detached: bool,
    /// HEAD commit id, `None` on an unborn branch.
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: i64,
    pub behind: i64,
}

/// An operation git stopped in the middle of, per the marker files in the
/// git dir. It picks the in-progress variant of its transient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoState {
    Rebasing,
    Merging,
    CherryPicking,
    Reverting,
    Bisecting,
}

impl RepoState {
    pub fn word(self) -> &'static str {
        match self {
            RepoState::Rebasing => "rebasing",
            RepoState::Merging => "merging",
            RepoState::CherryPicking => "cherry-picking",
            RepoState::Reverting => "reverting",
            RepoState::Bisecting => "bisecting",
        }
    }
}

/// A revision buffer's content: the header text, then the diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionView {
    pub header: String,
    pub files: Vec<FileDiff>,
}

/// Everything the status buffer needs, read in one refresh pass.
#[derive(Debug, Clone, Default)]
pub struct StatusSnapshot {
    pub branch: BranchInfo,
    /// `<short-hash> <subject>` of HEAD, if any.
    pub head_summary: Option<String>,
    pub state: Option<RepoState>,
    pub untracked: Vec<String>,
    pub unmerged: Vec<String>,
    /// `Arc`-shared with the status pane, which needs the same diffs for
    /// dispatch — a large worktree diff must not be deep-copied per refresh.
    pub unstaged: Arc<Vec<FileDiff>>,
    pub staged: Arc<Vec<FileDiff>>,
    pub stashes: Vec<StashInfo>,
    pub recent: Vec<LogEntry>,
    /// Where the branch pushes to; `None` without a push target.
    pub push: Option<RefDistance>,
    /// The latest tag HEAD descends from; `None` without one.
    pub tag: Option<RefDistance>,
    /// jj's side, in a colocated repository.
    pub jj: Option<crate::git::guard::JjState>,
}
