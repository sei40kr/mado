//! The in-app rebase-todo editor (Magit's git-rebase-mode). The plan is
//! edited with p/r/e/s/f/d and M-j/M-k, then confirmed with C-c C-c: the
//! adapter installs it through `GIT_SEQUENCE_EDITOR`, so git's own
//! sequencer runs it, and message edits still open `$EDITOR` through the
//! foreground handoff.

use crate::git::op::{Op, Plan};
use crate::git::todo::{TodoAction, TodoEntry};

use super::command::TodoCmd;
use super::section::SectionValue;
use super::{App, Buffer, BufferKind, TodoState, TodoTarget, build};

impl App {
    /// Open the editor on `entries`; confirming runs `target`.
    #[expect(dead_code, reason = "the rebase menu opens it once ported")]
    pub(super) fn open_todo_editor(
        &mut self,
        title: String,
        entries: Vec<TodoEntry>,
        target: TodoTarget,
    ) {
        let root = build::build_rebase_todo(&self.theme, &title, &entries);
        let mut buf = Buffer::new(BufferKind::RebaseTodo, title, root);
        buf.todo = Some(TodoState { entries, target });
        self.buffers.push(buf);
    }

    /// Edit the remaining todo of the rebase in progress. A plan the editor
    /// cannot represent (exec, break, ...) goes to `$EDITOR` instead.
    #[expect(dead_code, reason = "the rebase menu opens it once ported")]
    pub(super) fn edit_todo_in_progress(&mut self) {
        match self.git.rebase_todo() {
            Some(entries) => self.open_todo_editor(
                "Editing the rebase in progress".into(),
                entries,
                TodoTarget::InProgress,
            ),
            None => self.request_editor("rebase edit-todo", |git| {
                git.run_in_editor(&Op::EditTodo(None))
            }),
        }
    }

    /// Route a `TodoCmd` (bound only in the rebase-todo buffer).
    pub(super) fn todo_command(&mut self, cmd: TodoCmd) {
        match cmd {
            TodoCmd::Pick => self.todo_set_action(TodoAction::Pick),
            TodoCmd::Reword => self.todo_set_action(TodoAction::Reword),
            TodoCmd::Edit => self.todo_set_action(TodoAction::Edit),
            TodoCmd::Squash => self.todo_set_action(TodoAction::Squash),
            TodoCmd::Fixup => self.todo_set_action(TodoAction::Fixup),
            TodoCmd::Drop => self.todo_set_action(TodoAction::Drop),
            TodoCmd::MoveUp => self.todo_move(-1),
            TodoCmd::MoveDown => self.todo_move(1),
            TodoCmd::Confirm => self.todo_confirm(),
            TodoCmd::Abort => self.todo_abort(),
        }
    }

    fn todo_mut(&mut self) -> Option<&mut TodoState> {
        self.buffers.last_mut()?.todo.as_mut()
    }

    /// Index into the plan of the entry under the cursor.
    fn todo_index_at_point(&self) -> Option<usize> {
        let SectionValue::Commit { hash } = self.value_at_point() else {
            return None;
        };
        let todo = self.buffers.last()?.todo.as_ref()?;
        todo.entries.iter().position(|e| e.hash == hash)
    }

    fn todo_set_action(&mut self, action: TodoAction) {
        let Some(i) = self.todo_index_at_point() else {
            self.message = Some("not on a commit".into());
            return;
        };
        // Melding into the previous commit needs a previous commit.
        if matches!(action, TodoAction::Squash | TodoAction::Fixup) && i == 0 {
            self.message = Some("cannot meld into the commit before the rebase".into());
            return;
        }
        if let Some(todo) = self.todo_mut() {
            todo.entries[i].action = action;
        }
        self.rebuild_todo_buffer();
        // Move on to the next line, like git-rebase-mode.
        self.pane_mut(|p| p.move_cursor(1));
    }

    fn todo_move(&mut self, delta: isize) {
        let Some(i) = self.todo_index_at_point() else {
            self.message = Some("not on a commit".into());
            return;
        };
        let Some(todo) = self.todo_mut() else {
            return;
        };
        let Some(j) = i
            .checked_add_signed(delta)
            .filter(|j| *j < todo.entries.len())
        else {
            return;
        };
        todo.entries.swap(i, j);
        // The cursor follows the moved commit through section identity.
        self.rebuild_todo_buffer();
    }

    fn rebuild_todo_buffer(&mut self) {
        let theme = &self.theme;
        if let Some(buf) = self.buffers.last_mut()
            && let Some(todo) = &buf.todo
        {
            let root = build::build_rebase_todo(theme, &buf.title, &todo.entries);
            buf.pane.replace_tree(root);
        }
    }

    /// C-c C-c: run the plan in the foreground, so a reword or squash can
    /// open `$EDITOR`.
    fn todo_confirm(&mut self) {
        let Some(TodoState { entries, target }) = self.buffers.last().and_then(|b| b.todo.clone())
        else {
            return;
        };
        if entries.iter().all(|e| e.action == TodoAction::Drop) {
            self.message = Some("every commit is dropped — C-c C-k to abort instead".into());
            return;
        }
        let (desc, op) = match target {
            TodoTarget::Start(mut rebase) => {
                rebase.plan = Plan::Prepared(entries);
                ("interactive rebase".to_string(), Op::Rebase(rebase))
            }
            TodoTarget::InProgress => ("rebase edit-todo".into(), Op::EditTodo(Some(entries))),
        };
        self.request_editor(desc, move |git| git.run_in_editor(&op));
        self.buffers.pop();
    }

    fn todo_abort(&mut self) {
        self.buffers.pop();
        self.message = Some("rebase todo discarded".into());
    }
}
