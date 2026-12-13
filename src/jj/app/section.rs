//! What a jj section *is* — the value commands dispatch on (DWIM). The
//! kernel's `Section<SectionValue>` trees carry it.

use crate::jj::op::{ChangeId, CommitId, OperationId, RepoPath, WorkspaceName};
use crate::jj::types::DiffArea;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SectionValue {
    #[default]
    Root,
    Group(Group),
    File {
        area: DiffArea,
        path: RepoPath,
    },
    Hunk {
        area: DiffArea,
        path: RepoPath,
        /// Index into the owning `FileDiff::hunks`.
        hunk_idx: usize,
    },
    Revision {
        change_id: ChangeId,
        /// What `g t` carries to git: the same commit there.
        commit_id: CommitId,
    },
    Operation {
        op_id: OperationId,
    },
    Workspace {
        name: WorkspaceName,
        target: ChangeId,
    },
    /// Inert content (graph lines, process log entries, headers, ...).
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Conflicts,
    Changes,
    Workspaces,
    Log,
}

/// A jj section tree.
pub type Section = crate::ui::section::Section<SectionValue>;
