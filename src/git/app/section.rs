//! What a git section *is* — the value commands dispatch on (DWIM). The
//! kernel's `Section<SectionValue>` trees carry it.

use crate::git::types::DiffArea;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SectionValue {
    #[default]
    Root,
    Group(Group),
    File {
        area: DiffArea,
        path: String,
    },
    Hunk {
        area: DiffArea,
        path: String,
        /// Index into the owning `FileDiff::hunks`.
        hunk_idx: usize,
    },
    Commit {
        hash: String,
    },
    Stash {
        index: usize,
    },
    /// Inert content (process log entries, revision headers, ...).
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Untracked,
    Unmerged,
    Unstaged,
    Staged,
    Stashes,
    Recent,
}

/// A git section tree.
pub type Section = crate::ui::section::Section<SectionValue>;
