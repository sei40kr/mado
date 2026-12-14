//! Pure domain types shared by the jj layer and the UI. Ids, names and
//! paths are the `op` value objects, so what the parser hands out can go
//! straight back into an operation.

use std::sync::Arc;

use super::op::{
    BookmarkRef, ChangeId, CommitId, OperationId, RepoPath, Revset, TagName, WorkspaceName,
};
use std::path::PathBuf;

/// Which diff a file or hunk belongs to. Commands dispatch on this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffArea {
    /// The working-copy commit's diff (status buffer) — restorable.
    WorkingCopy,
    /// Read-only diffs (revision buffers).
    Committed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    /// The full `@@ -a,b +c,d @@ ctx` line as emitted by `jj diff --git`.
    pub header: String,
    /// Content lines including their `' '`/`'+'`/`'-'`/`'\\'` prefix.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: RepoPath,
    /// Set for renames: the pre-rename path.
    pub old_path: Option<RepoPath>,
    pub is_new: bool,
    pub is_deleted: bool,
    pub is_binary: bool,
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    /// An unchanged-looking entry for `path`; the parser fills in the rest.
    pub fn new(path: RepoPath) -> Self {
        Self {
            path,
            old_path: None,
            is_new: false,
            is_deleted: false,
            is_binary: false,
            hunks: Vec::new(),
        }
    }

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

/// One revision parsed from the log template (see `cli::LOG_TEMPLATE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevEntry {
    /// Graph prefix preceding the template output ("@  ", "○  ", ""), kept
    /// verbatim for display.
    pub graph: String,
    /// Shortest-unique prefix (8 chars).
    pub change_id: ChangeId,
    pub commit_id: CommitId,
    /// Length of the unique prefix of `change_id` / `commit_id`.
    pub change_id_prefix_len: usize,
    pub commit_id_prefix_len: usize,
    pub bookmarks: Vec<BookmarkRef>,
    /// Space-separated tag names, possibly empty.
    pub tags: String,
    /// First line of the description; empty when undescribed.
    pub subject: String,
    pub author: String,
    /// Relative committer timestamp, e.g. "3 days ago".
    pub date: String,
    pub is_working_copy: bool,
    pub has_conflict: bool,
    pub is_empty: bool,
    pub is_immutable: bool,
    pub is_root: bool,
    pub is_divergent: bool,
    pub is_hidden: bool,
    /// Space-separated `<workspace>@` names, possibly empty.
    pub working_copies: String,
    /// Description lines after the first, each with its graph prefix.
    pub body: Vec<(String, String)>,
}

/// One line of `jj log` graph output: either a revision row or a pure
/// graph line ("│", "├─╯", "~" for elided revisions).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // nearly every row is a `Rev`; boxing saves nothing
pub enum LogRow {
    Rev(RevEntry),
    Graph(String),
}

/// One operation parsed from the op-log template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpEntry {
    pub graph: String,
    pub id: OperationId,
    pub description: String,
    pub time: String,
    pub is_current: bool,
}

/// What `jj op show` says an operation did, in brief.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpSummary {
    /// The command line that ran it, when jj recorded one.
    pub args: Option<String>,
    /// The commits it added and hid, in jj's order.
    pub commits: Vec<OpCommit>,
}

/// One line of an operation's "Changed commits".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpCommit {
    /// `+` (the commit appeared) rather than `-` (it went hidden).
    pub added: bool,
    /// As jj prints it: a hidden change carries a `/n` suffix.
    pub change_id: String,
    pub commit_id: String,
    /// Its labels and subject: "(hidden) (empty) third".
    pub rest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpLogRow {
    Op(OpEntry),
    Graph(String),
}

/// How `jj undo` describes the operation it creates, before the full id of
/// the operation it restored.
const UNDO_PREFIX: &str = "undo: restore to operation ";

/// The operation `jj undo` would restore, as jj 0.48 picks it: the parent of
/// the current operation or, when that is an undo, of the operation it
/// restored; a parent that is an undo stands for the operation it restored.
/// `None` at the root, or when the operation it needs is not in `rows`.
pub fn undo_target(rows: &[OpLogRow]) -> Option<&OperationId> {
    let ops: Vec<&OpEntry> = rows
        .iter()
        .filter_map(|r| match r {
            OpLogRow::Op(op) => Some(op),
            OpLogRow::Graph(_) => None,
        })
        .collect();
    let restored = |i: usize| match ops[i].description.strip_prefix(UNDO_PREFIX) {
        Some(hex) => ops.iter().position(|op| hex.starts_with(op.id.as_str())),
        None => Some(i),
    };
    let undone = restored(ops.iter().position(|op| op.is_current)?)?;
    // shortcut: the next row stands for the parent, which holds while the log
    // is linear; read parent ids if concurrent operations need it.
    let parent = undone + 1;
    if parent == ops.len() {
        return None;
    }
    Some(&ops[restored(parent)?].id)
}

/// What a revision buffer shows: jj's header text and the parsed diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionView {
    pub header: String,
    pub files: Vec<FileDiff>,
}

/// One workspace of the repo, as `jj workspace list` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub name: WorkspaceName,
    /// The workspace's working-copy commit.
    pub target: ChangeId,
    pub subject: String,
    pub root: PathBuf,
    /// Whether this is the workspace mado runs in.
    pub current: bool,
}

/// Everything the status buffer needs, read in one refresh pass.
#[derive(Debug, Clone, Default)]
pub struct StatusSnapshot {
    /// The working-copy commit (@). `None` only if the read failed oddly.
    pub working_copy: Option<RevEntry>,
    /// Parents of @.
    pub parents: Vec<RevEntry>,
    /// Paths with unresolved conflicts in @, each with jj's description of
    /// the conflict ("2-sided conflict").
    pub conflicts: Vec<(RepoPath, String)>,
    /// Diff of @ against its parents. `Arc`-shared with the status pane,
    /// which needs the same diffs for dispatch — a large diff must not be
    /// deep-copied per refresh.
    pub diff: Arc<Vec<FileDiff>>,
    /// The log section (default revset), graph rows included.
    pub log: Vec<LogRow>,
    /// All bookmarks, for pickers.
    pub bookmarks: Vec<BookmarkRef>,
    /// All local tags, for pickers.
    pub tags: Vec<TagName>,
    pub workspaces: Vec<WorkspaceRow>,
    /// The operation the repository is at: what `undo` would undo.
    pub operation: Option<OpEntry>,
}

/// Bookmarks plus a few revset symbols worth offering for completion.
pub fn rev_candidates(snapshot: Option<&StatusSnapshot>) -> Vec<Revset> {
    let mut out = vec![
        Revset::working_copy(),
        Revset::working_copy().parents(),
        Revset::parse("trunk()").expect("literal revset"),
    ];
    if let Some(s) = snapshot {
        for b in &s.bookmarks {
            let r = Revset::parse(&b.to_string()).expect("bookmark refs are non-empty");
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Op log rows, newest first, current marked `*`; ids are the first
    /// four hex digits, undo targets spelled out to 128.
    fn rows(ops: &[&str]) -> Vec<OpLogRow> {
        ops.iter()
            .map(|op| {
                let (id, description) = op.split_once(' ').unwrap();
                let description = match description.strip_prefix("undo ") {
                    Some(to) => format!("{UNDO_PREFIX}{}", to.repeat(32)),
                    None => description.to_string(),
                };
                OpLogRow::Op(OpEntry {
                    graph: String::new(),
                    id: OperationId::parse(id.trim_end_matches('*')).unwrap(),
                    description,
                    time: String::new(),
                    is_current: id.ends_with('*'),
                })
            })
            .collect()
    }

    #[test]
    fn undo_follows_jjs_undo_stack() {
        let target = |ops: &[&str]| undo_target(&rows(ops)).map(|id| id.to_string());
        let log = [
            "79a6 commit",
            "ae2a snapshot",
            "fcca commit",
            "671f snapshot",
        ];
        // A plain operation: its parent.
        let plain = [&["79a6* commit"][..], &log[1..]].concat();
        assert_eq!(target(&plain).as_deref(), Some("ae2a"));
        // An undo: the parent of what it restored.
        let undone = [&["9edc* undo ae2a"][..], &log].concat();
        assert_eq!(target(&undone).as_deref(), Some("fcca"));
        // A parent that is an undo: what it restored.
        let after = [&["feef* describe", "7c7d undo fcca"][..], &log].concat();
        assert_eq!(target(&after).as_deref(), Some("fcca"));
        // The root, or an undo of something not loaded: none.
        assert_eq!(target(&["0000* root()"]), None);
        assert_eq!(target(&["9edc* undo beef", "79a6 commit"]), None);
    }
}
