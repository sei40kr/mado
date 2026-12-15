//! Do-what-I-mean commands: stage, unstage, discard, visit and copy act on
//! whatever section is at point; the bottom bar's hints say what they would
//! do there.

use crate::app::Action;
use crate::git::op::{ApplyTo, Op, Pathspec, Rev};
use crate::git::patch::{self, LineOp};
use crate::git::types::{DiffArea, FileDiff};
use crate::ui::command::{FoldCmd, Shared};
use crate::ui::confirm::Confirm;
use crate::ui::diff;

use super::build::added_removed;
use super::command::{Command, Menu};
use super::section::{Group, SectionValue};
use super::{App, BufferKind, PendingAction};

/// Each of `files` with the lines it changes: what discarding them loses.
fn lost_files<'a>(files: impl IntoIterator<Item = &'a FileDiff>) -> Vec<String> {
    files
        .into_iter()
        .map(|fd| diff::file_stat(&fd.path, added_removed(fd)))
        .collect()
}

impl App {
    /// Run `op` in the background under `desc`.
    pub(super) fn run_op(&mut self, desc: impl Into<String>, op: Op) {
        if !self.permit_op(&op) {
            return;
        }
        let run = self.guarded_op(op);
        self.run_bg(desc, run);
    }

    /// Ask before running `op`, naming what it loses.
    pub(super) fn confirm_op(
        &mut self,
        prompt: String,
        lost: Vec<String>,
        desc: impl Into<String>,
        op: Op,
    ) {
        if !self.permit_op(&op) {
            return;
        }
        let run = Box::new(self.guarded_op(op));
        self.confirm = Some(Confirm {
            prompt,
            lost,
            action: PendingAction::Git {
                desc: desc.into(),
                run,
            },
        });
    }

    /// The uncommitted changes, staged then unstaged, each file once: what
    /// a hard reset or an abort loses.
    pub(super) fn lost_uncommitted(&self) -> Vec<String> {
        let Some(s) = &self.snapshot else {
            return Vec::new();
        };
        let staged = s.staged.iter();
        let unstaged = s
            .unstaged
            .iter()
            .filter(|u| s.staged.iter().all(|fd| fd.path != u.path));
        lost_files(staged.chain(unstaged))
    }

    pub(super) fn stage_at_point(&mut self) {
        match self.value_at_point() {
            SectionValue::File {
                area: DiffArea::Untracked | DiffArea::Unstaged,
                path,
            } => self.run_op(format!("stage {path}"), Op::Stage(vec![path])),
            SectionValue::Hunk {
                area: DiffArea::Unstaged,
                path,
                hunk_idx,
            } => {
                if let Some(patch) =
                    self.patch_at_point(DiffArea::Unstaged, &path, hunk_idx, LineOp::Stage)
                {
                    let op = Op::Apply {
                        patch,
                        to: ApplyTo::Index,
                        reverse: false,
                    };
                    self.run_op(format!("stage hunk in {path}"), op);
                }
            }
            SectionValue::Group(Group::Untracked) => {
                let paths = self
                    .snapshot
                    .as_ref()
                    .map(|s| s.untracked.clone())
                    .unwrap_or_default();
                self.run_op("stage untracked files", Op::Stage(paths));
            }
            SectionValue::Group(Group::Unstaged) => self.stage_all(),
            SectionValue::File {
                area: DiffArea::Staged,
                ..
            }
            | SectionValue::Hunk {
                area: DiffArea::Staged,
                ..
            }
            | SectionValue::Group(Group::Staged) => self.message = Some("already staged".into()),
            _ => self.message = Some("nothing to stage here".into()),
        }
    }

    pub(super) fn stage_all(&mut self) {
        self.run_op("stage all tracked", Op::StageTracked);
    }

    pub(super) fn unstage_at_point(&mut self) {
        match self.value_at_point() {
            SectionValue::File {
                area: DiffArea::Staged,
                path,
            } => {
                let op = Op::Unstage {
                    paths: Pathspec::Paths(vec![path.clone()]),
                    unborn: !self.head_exists(),
                };
                self.run_op(format!("unstage {path}"), op);
            }
            SectionValue::Hunk {
                area: DiffArea::Staged,
                path,
                hunk_idx,
            } => {
                if let Some(patch) =
                    self.patch_at_point(DiffArea::Staged, &path, hunk_idx, LineOp::Unstage)
                {
                    let op = Op::Apply {
                        patch,
                        to: ApplyTo::Index,
                        reverse: true,
                    };
                    self.run_op(format!("unstage hunk in {path}"), op);
                }
            }
            SectionValue::Group(Group::Staged) => self.unstage_all(),
            SectionValue::File {
                area: DiffArea::Untracked | DiffArea::Unstaged,
                ..
            }
            | SectionValue::Hunk {
                area: DiffArea::Unstaged,
                ..
            } => self.message = Some("not staged".into()),
            _ => self.message = Some("nothing to unstage here".into()),
        }
    }

    pub(super) fn unstage_all(&mut self) {
        let op = Op::Unstage {
            paths: Pathspec::All,
            unborn: !self.head_exists(),
        };
        self.run_op("unstage all", op);
    }

    pub(super) fn discard_at_point(&mut self) {
        match self.value_at_point() {
            SectionValue::File {
                area: DiffArea::Untracked,
                path,
            } => self.confirm_op(
                format!("Delete untracked {path}?"),
                vec![path.clone()],
                format!("delete {path}"),
                Op::Clean(vec![path]),
            ),
            SectionValue::File {
                area: DiffArea::Unstaged,
                path,
            } => {
                let lost = self
                    .buffers
                    .last()
                    .and_then(|b| b.find_file(DiffArea::Unstaged, &path));
                self.confirm_op(
                    format!("Discard changes to {path}?"),
                    lost_files(lost),
                    format!("discard {path}"),
                    Op::DiscardUnstaged(Pathspec::Paths(vec![path])),
                )
            }
            SectionValue::Hunk {
                area: DiffArea::Unstaged,
                path,
                hunk_idx,
            } => {
                // Whole-hunk only: line-level discard is easy to fat-finger.
                let Some((patch, lost)) = self.buffers.last().and_then(|b| {
                    let fd = b.find_file(DiffArea::Unstaged, &path)?;
                    let hunk = fd.hunks.get(hunk_idx)?;
                    let lost = vec![
                        hunk.header.clone(),
                        diff::file_stat(&path, diff::count(&hunk.lines)),
                    ];
                    Some((patch::hunk_patch(fd, hunk), lost))
                }) else {
                    return;
                };
                let op = Op::Apply {
                    patch,
                    to: ApplyTo::Worktree,
                    reverse: true,
                };
                self.confirm_op(
                    format!("Discard this hunk in {path}?"),
                    lost,
                    format!("discard hunk in {path}"),
                    op,
                );
            }
            SectionValue::Group(Group::Untracked) => {
                let paths = self
                    .snapshot
                    .as_ref()
                    .map(|s| s.untracked.clone())
                    .unwrap_or_default();
                if paths.is_empty() {
                    self.message = Some("nothing to discard here".into());
                    return;
                }
                self.confirm_op(
                    format!("Delete {} untracked file(s)?", paths.len()),
                    paths.clone(),
                    "delete untracked files",
                    Op::Clean(paths),
                );
            }
            SectionValue::Group(Group::Unstaged) => {
                let lost = self
                    .snapshot
                    .as_ref()
                    .map(|s| lost_files(s.unstaged.iter()));
                self.confirm_op(
                    "Discard all unstaged changes?".into(),
                    lost.unwrap_or_default(),
                    "discard all unstaged",
                    Op::DiscardUnstaged(Pathspec::All),
                )
            }
            SectionValue::Group(Group::Staged) => self.discard_staged(),
            SectionValue::File {
                area: DiffArea::Staged,
                ..
            }
            | SectionValue::Hunk {
                area: DiffArea::Staged,
                ..
            } => self.message = Some("unstage first, then discard".into()),
            _ => self.message = Some("nothing to discard here".into()),
        }
    }

    /// Restoring to HEAD wipes the index and worktree for the staged paths;
    /// without a HEAD there is nothing to restore to.
    fn discard_staged(&mut self) {
        if !self.head_exists() {
            self.message = Some("nothing committed yet".into());
            return;
        }
        // The pre-rename path too, so a rename reverts cleanly.
        let paths: Vec<String> = self
            .snapshot
            .iter()
            .flat_map(|s| s.staged.iter())
            .flat_map(|fd| std::iter::once(fd.path.clone()).chain(fd.old_path.clone()))
            .collect();
        if paths.is_empty() {
            self.message = Some("nothing to discard here".into());
            return;
        }
        let lost = self.snapshot.as_ref().map(|s| lost_files(s.staged.iter()));
        self.confirm_op(
            "Discard all staged changes?".into(),
            lost.unwrap_or_default(),
            "discard all staged",
            Op::DiscardStaged(paths),
        );
    }

    /// The patch for the hunk at point: one line when the cursor is on a
    /// `+`/`-` body line, the whole hunk otherwise.
    fn patch_at_point(
        &self,
        area: DiffArea,
        path: &str,
        hunk_idx: usize,
        op: LineOp,
    ) -> Option<String> {
        let buf = self.buffers.last()?;
        let fd = buf.find_file(area, path)?;
        let hunk = fd.hunks.get(hunk_idx)?;
        let cur = buf.pane.current()?;
        cur.body_idx
            .filter(|_| !cur.is_heading)
            .and_then(|line| patch::line_patch(fd, hunk, line, op))
            .or_else(|| Some(patch::hunk_patch(fd, hunk)))
    }

    pub(super) fn visit_at_point(&mut self) {
        let Some(rev) = self.rev_at_point() else {
            self.message = Some("nothing to visit here".into());
            return;
        };
        let read = rev.clone();
        self.load_revision(rev.to_string(), Some(rev), move |git| git.revision(&read));
    }

    /// What the keys would do at point, each beside the key the keymaps bind
    /// it to, for the bottom bar.
    pub(super) fn hints_at_point(&self) -> Vec<(String, String)> {
        use Command::{Discard, Stage, Unstage};
        let shared = Command::Shared;
        let hints: Vec<(Command, &str)> = match self.value_at_point() {
            SectionValue::Group(Group::Untracked) => {
                vec![(Stage, "stage all"), (Discard, "delete all")]
            }
            SectionValue::Group(Group::Unstaged) => {
                vec![(Stage, "stage all"), (Discard, "discard all")]
            }
            SectionValue::Group(Group::Staged) => {
                vec![(Unstage, "unstage all"), (Discard, "discard all")]
            }
            SectionValue::File { area, .. } => match area {
                DiffArea::Untracked => vec![(Stage, "stage"), (Discard, "delete")],
                DiffArea::Unstaged => vec![(Stage, "stage"), (Discard, "discard")],
                DiffArea::Staged => vec![(Unstage, "unstage")],
                DiffArea::Committed => vec![],
            },
            SectionValue::Hunk {
                area,
                path,
                hunk_idx,
            } => {
                let line = self.on_changed_line(area, &path, hunk_idx);
                match area {
                    DiffArea::Unstaged if line => {
                        vec![(Stage, "stage line"), (Discard, "discard hunk")]
                    }
                    DiffArea::Unstaged => vec![(Stage, "stage hunk"), (Discard, "discard hunk")],
                    DiffArea::Staged if line => vec![(Unstage, "unstage line")],
                    DiffArea::Staged => vec![(Unstage, "unstage hunk")],
                    _ => vec![],
                }
            }
            SectionValue::Commit { .. } => {
                let mut hints = vec![(shared(Shared::Visit), "show")];
                if self.buffer_kind() == BufferKind::Log {
                    let open = (self.buffers.last())
                        .and_then(|b| b.pane.section_at_cursor())
                        .is_some_and(|s| !s.collapsed);
                    let what = if open { "collapse" } else { "expand" };
                    hints.push((shared(Shared::Fold(FoldCmd::Toggle)), what));
                }
                hints.push((Command::Transient(Menu::CherryPick), "cherry-pick"));
                hints.push((shared(Shared::Copy), "copy"));
                hints
            }
            SectionValue::Stash { .. } => {
                vec![
                    (shared(Shared::Visit), "show"),
                    (shared(Shared::Copy), "copy"),
                ]
            }
            _ => vec![],
        };
        hints
            .into_iter()
            .chain([(shared(Shared::Help), "help")])
            .filter_map(|(cmd, what)| Some((self.key_for(cmd)?, what.to_string())))
            .collect()
    }

    /// The shortest key bound to `cmd` in the buffer in front.
    pub(super) fn key_for(&self, cmd: Command) -> Option<String> {
        self.keys
            .keymaps()
            .local
            .get(&self.buffer_kind())
            .and_then(|m| m.keys_for(cmd))
            .or_else(|| self.keys.keymaps().global.keys_for(cmd))
    }

    /// Whether point is on an added or removed line of the hunk, which the
    /// line-level commands act on.
    fn on_changed_line(&self, area: DiffArea, path: &str, hunk_idx: usize) -> bool {
        let Some(buf) = self.buffers.last() else {
            return false;
        };
        let line = buf.pane.current().and_then(|c| c.body_idx);
        line.and_then(|i| buf.find_file(area, path)?.hunks.get(hunk_idx)?.lines.get(i))
            .is_some_and(|l| l.starts_with(['+', '-']))
    }

    /// Copy the revision the current buffer is about (`y b`): the commit a
    /// revision buffer shows, else the commit at point, falling back to the
    /// current branch.
    pub(super) fn copy_buffer_revision(&mut self) {
        let shown = self
            .buffers
            .last()
            .filter(|b| b.kind == BufferKind::Revision)
            .and_then(|b| b.rev.clone());
        let rev = shown
            .or_else(|| match self.value_at_point() {
                SectionValue::Commit { hash } => Rev::parse(&hash).ok(),
                _ => None,
            })
            .map(|r| r.to_string())
            .or_else(|| self.current_branch())
            .unwrap_or_else(|| "HEAD".into());
        self.copy(rev);
    }

    /// Copy the value at point (`y s`): a commit hash, a stash, or a path.
    pub(super) fn copy_at_point(&mut self) {
        let value = match self.value_at_point() {
            SectionValue::Commit { hash } => hash,
            SectionValue::Stash { index } => Rev::stash(index).to_string(),
            SectionValue::File { path, .. } | SectionValue::Hunk { path, .. } => path,
            _ => {
                self.message = Some("nothing to copy here".into());
                return;
            }
        };
        self.copy(value);
    }

    fn copy(&mut self, value: String) {
        self.message = Some(format!("copied: {value}"));
        self.send(Action::Copy(value));
    }
}
