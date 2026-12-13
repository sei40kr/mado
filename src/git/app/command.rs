//! The git backend's commands and default keymaps. Commands are data, not
//! closures: keymaps bind keys to `Command` values, config remaps by name,
//! and the help UI enumerates `COMMANDS`.

use std::collections::HashMap;

use crate::git::app::BufferKind;
use crate::ui::command::{CommandInfo, FoldCmd, NavCmd, ci};
use crate::ui::keymap::{Keymap, Keymaps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Quit,
    Refresh,
    Nav(NavCmd),
    Fold(FoldCmd),
    Stage,
    Unstage,
    StageAll,
    UnstageAll,
    Discard,
    Visit,
    Search,
    /// Jump to the next/previous match of the active search.
    SearchNext,
    SearchPrev,
    Transient(Menu),
    /// Rebase-todo editing (only bound in the rebase-todo buffer).
    Todo(TodoCmd),
    Help,
    ProcessLog,
    /// Open the references buffer (branches, remotes, tags).
    ShowRefs,
    /// Copy the value at point (commit/ref/file/stash) to the clipboard.
    Copy,
    /// Copy the revision the current buffer is about to the clipboard.
    CopyRevision,
}

/// Rebase-todo buffer commands. Grouped like `NavCmd` so `dispatch`
/// forwards them wholesale to the todo editor instead of growing one arm
/// per action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TodoCmd {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
    MoveUp,
    MoveDown,
    Confirm,
    Abort,
}

/// Transient menus. `menu::open` maps each to its definition,
/// so opening a new menu never adds a `dispatch` arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Menu {
    Commit,
    Branch,
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Reset,
    Stash,
    Tag,
    Remote,
    Push,
    Pull,
    Fetch,
    Log,
    Submodule,
    Worktree,
}

pub const COMMANDS: &[CommandInfo<Command>] = &[
    ci(Command::Quit, "quit", "Close current buffer (quit if last)"),
    ci(Command::Refresh, "refresh", "Refresh the current buffer"),
    ci(
        Command::Nav(NavCmd::MoveDown),
        "move-down",
        "Move cursor down",
    ),
    ci(Command::Nav(NavCmd::MoveUp), "move-up", "Move cursor up"),
    ci(
        Command::Nav(NavCmd::HalfPageDown),
        "half-page-down",
        "Scroll half a page down",
    ),
    ci(
        Command::Nav(NavCmd::HalfPageUp),
        "half-page-up",
        "Scroll half a page up",
    ),
    ci(
        Command::Nav(NavCmd::PageDown),
        "page-down",
        "Scroll a full page down",
    ),
    ci(
        Command::Nav(NavCmd::PageUp),
        "page-up",
        "Scroll a full page up",
    ),
    ci(
        Command::Nav(NavCmd::GotoTop),
        "goto-top",
        "Go to the first line",
    ),
    ci(
        Command::Nav(NavCmd::GotoBottom),
        "goto-bottom",
        "Go to the last line",
    ),
    ci(
        Command::Nav(NavCmd::NextSection),
        "next-section",
        "Jump to next section heading",
    ),
    ci(
        Command::Nav(NavCmd::PrevSection),
        "prev-section",
        "Jump to previous section heading",
    ),
    ci(
        Command::Nav(NavCmd::ParentSection),
        "parent-section",
        "Jump to parent section",
    ),
    ci(
        Command::Fold(FoldCmd::Toggle),
        "toggle-section",
        "Collapse/expand section at point",
    ),
    ci(
        Command::Fold(FoldCmd::ToggleRec),
        "fold-toggle-rec",
        "Toggle the fold at point recursively",
    ),
    ci(
        Command::Fold(FoldCmd::Open),
        "fold-open",
        "Open the fold at point",
    ),
    ci(
        Command::Fold(FoldCmd::OpenRec),
        "fold-open-rec",
        "Open the fold at point recursively",
    ),
    ci(
        Command::Fold(FoldCmd::Close),
        "fold-close",
        "Close the fold at point (or its parent)",
    ),
    ci(
        Command::Fold(FoldCmd::CloseRec),
        "fold-close-rec",
        "Close the fold at point recursively",
    ),
    ci(
        Command::Fold(FoldCmd::OpenAll),
        "fold-open-all",
        "Open all folds",
    ),
    ci(
        Command::Fold(FoldCmd::CloseAll),
        "fold-close-all",
        "Close all folds",
    ),
    ci(
        Command::Fold(FoldCmd::OpenLevel),
        "fold-less",
        "Open one more level of folds",
    ),
    ci(
        Command::Fold(FoldCmd::CloseLevel),
        "fold-more",
        "Close one more level of folds",
    ),
    ci(
        Command::Stage,
        "stage",
        "Stage the thing at point (file/hunk/line)",
    ),
    ci(Command::Unstage, "unstage", "Unstage the thing at point"),
    ci(Command::StageAll, "stage-all", "Stage all tracked changes"),
    ci(
        Command::UnstageAll,
        "unstage-all",
        "Unstage all staged changes",
    ),
    ci(Command::Discard, "discard", "Discard the change at point"),
    ci(
        Command::Visit,
        "visit",
        "Show the thing at point (commit/stash)",
    ),
    ci(
        Command::Search,
        "search",
        "Incremental search in the buffer",
    ),
    ci(
        Command::SearchNext,
        "search-next",
        "Jump to the next search match",
    ),
    ci(
        Command::SearchPrev,
        "search-prev",
        "Jump to the previous search match",
    ),
    ci(
        Command::Transient(Menu::Commit),
        "commit",
        "Open the commit menu",
    ),
    ci(
        Command::Transient(Menu::Branch),
        "branch",
        "Open the branch menu",
    ),
    ci(
        Command::Transient(Menu::Merge),
        "merge",
        "Open the merge menu",
    ),
    ci(
        Command::Transient(Menu::Rebase),
        "rebase",
        "Open the rebase menu",
    ),
    ci(
        Command::Transient(Menu::CherryPick),
        "cherry-pick",
        "Open the cherry-pick menu",
    ),
    ci(
        Command::Transient(Menu::Revert),
        "revert",
        "Open the revert menu",
    ),
    ci(
        Command::Transient(Menu::Reset),
        "reset",
        "Open the reset menu",
    ),
    ci(
        Command::Transient(Menu::Stash),
        "stash",
        "Open the stash menu",
    ),
    ci(Command::Transient(Menu::Tag), "tag", "Open the tag menu"),
    ci(
        Command::Transient(Menu::Remote),
        "remote",
        "Open the remote menu",
    ),
    ci(Command::Transient(Menu::Push), "push", "Open the push menu"),
    ci(Command::Transient(Menu::Pull), "pull", "Open the pull menu"),
    ci(
        Command::Transient(Menu::Fetch),
        "fetch",
        "Open the fetch menu",
    ),
    ci(Command::Transient(Menu::Log), "log", "Open the log menu"),
    ci(
        Command::Transient(Menu::Submodule),
        "submodule",
        "Open the submodule menu",
    ),
    ci(
        Command::Transient(Menu::Worktree),
        "worktree",
        "Open the worktree menu",
    ),
    ci(
        Command::Todo(TodoCmd::Pick),
        "todo-pick",
        "Rebase todo: use this commit",
    ),
    ci(
        Command::Todo(TodoCmd::Reword),
        "todo-reword",
        "Rebase todo: use commit, edit its message",
    ),
    ci(
        Command::Todo(TodoCmd::Edit),
        "todo-edit",
        "Rebase todo: use commit, stop for amending",
    ),
    ci(
        Command::Todo(TodoCmd::Squash),
        "todo-squash",
        "Rebase todo: meld into previous commit",
    ),
    ci(
        Command::Todo(TodoCmd::Fixup),
        "todo-fixup",
        "Rebase todo: meld into previous, discard message",
    ),
    ci(
        Command::Todo(TodoCmd::Drop),
        "todo-drop",
        "Rebase todo: remove this commit",
    ),
    ci(
        Command::Todo(TodoCmd::MoveUp),
        "todo-move-up",
        "Rebase todo: move commit up",
    ),
    ci(
        Command::Todo(TodoCmd::MoveDown),
        "todo-move-down",
        "Rebase todo: move commit down",
    ),
    ci(
        Command::Todo(TodoCmd::Confirm),
        "todo-confirm",
        "Rebase todo: confirm and run the rebase",
    ),
    ci(
        Command::Todo(TodoCmd::Abort),
        "todo-abort",
        "Rebase todo: close without rebasing",
    ),
    ci(Command::Help, "help", "Show key bindings"),
    ci(
        Command::ProcessLog,
        "process-log",
        "Show the git process log",
    ),
    ci(
        Command::ShowRefs,
        "show-refs",
        "Show branches, remotes and tags",
    ),
    ci(
        Command::Copy,
        "copy",
        "Copy the value at point to the clipboard",
    ),
    ci(
        Command::CopyRevision,
        "copy-revision",
        "Copy the buffer's revision to the clipboard",
    ),
];

impl crate::ui::command::Command for Command {
    const ALL: &'static [CommandInfo<Self>] = COMMANDS;
}

/// The built-in bindings: rugit's keymap.
pub fn default_keymaps() -> Keymaps<BufferKind, Command> {
    use Command::*;
    use NavCmd::*;
    // The mnemonic keys are adapted to vim-style bindings: j/k/n/N,
    // g and z prefixes, and V (line selection) keep their vim roles, so
    // revert sits on "_", discard on "x", reset on "O" and stash on "Z".
    let mut global = Keymap::default();
    for (spec, cmd) in [
        ("q", Quit),
        ("g r", Refresh),
        ("j", Nav(MoveDown)),
        ("DOWN", Nav(MoveDown)),
        ("k", Nav(MoveUp)),
        ("UP", Nav(MoveUp)),
        ("C-d", Nav(HalfPageDown)),
        ("C-u", Nav(HalfPageUp)),
        ("C-f", Nav(PageDown)),
        ("C-b", Nav(PageUp)),
        ("PGDN", Nav(HalfPageDown)),
        ("PGUP", Nav(HalfPageUp)),
        ("HOME", Nav(GotoTop)),
        ("g g", Nav(GotoTop)),
        ("END", Nav(GotoBottom)),
        ("G", Nav(GotoBottom)),
        ("C-j", Nav(NextSection)),
        ("g j", Nav(NextSection)),
        ("C-k", Nav(PrevSection)),
        ("g k", Nav(PrevSection)),
        ("g h", Nav(ParentSection)),
        ("^", Nav(ParentSection)),
        ("TAB", Fold(FoldCmd::Toggle)),
        ("z a", Fold(FoldCmd::Toggle)),
        ("z A", Fold(FoldCmd::ToggleRec)),
        ("z o", Fold(FoldCmd::Open)),
        ("z O", Fold(FoldCmd::OpenRec)),
        ("z c", Fold(FoldCmd::Close)),
        ("z C", Fold(FoldCmd::CloseRec)),
        ("z r", Fold(FoldCmd::OpenLevel)),
        ("z R", Fold(FoldCmd::OpenAll)),
        ("z m", Fold(FoldCmd::CloseLevel)),
        ("z M", Fold(FoldCmd::CloseAll)),
        ("z j", Nav(NextSection)),
        ("z k", Nav(PrevSection)),
        ("RET", Visit),
        ("/", Search),
        ("n", SearchNext),
        ("N", SearchPrev),
        ("c", Transient(Menu::Commit)),
        ("b", Transient(Menu::Branch)),
        ("m", Transient(Menu::Merge)),
        ("r", Transient(Menu::Rebase)),
        ("A", Transient(Menu::CherryPick)),
        ("_", Transient(Menu::Revert)),
        ("O", Transient(Menu::Reset)),
        ("Z", Transient(Menu::Stash)),
        ("t", Transient(Menu::Tag)),
        ("M", Transient(Menu::Remote)),
        ("p", Transient(Menu::Push)),
        ("P", Transient(Menu::Push)),
        ("F", Transient(Menu::Pull)),
        ("f", Transient(Menu::Fetch)),
        ("l", Transient(Menu::Log)),
        ("o", Transient(Menu::Submodule)),
        ("W", Transient(Menu::Worktree)),
        ("y s", Copy),
        ("y r", ShowRefs),
        ("y b", CopyRevision),
        ("?", Help),
        ("`", ProcessLog),
    ] {
        global.bind(spec, cmd);
    }

    let mut status = Keymap::default();
    for (spec, cmd) in [
        ("s", Stage),
        ("u", Unstage),
        ("S", StageAll),
        ("U", UnstageAll),
        ("x", Discard),
    ] {
        status.bind(spec, cmd);
    }

    // git-rebase-mode-style keys, adapted to vim-ish movement: j/k stay
    // navigation, so drop is on "d" (not Magit's "k") and commits move with
    // M-j/M-k.
    let mut todo = Keymap::default();
    for (spec, cmd) in [
        ("p", Todo(TodoCmd::Pick)),
        ("r", Todo(TodoCmd::Reword)),
        ("e", Todo(TodoCmd::Edit)),
        ("s", Todo(TodoCmd::Squash)),
        ("f", Todo(TodoCmd::Fixup)),
        ("d", Todo(TodoCmd::Drop)),
        ("M-k", Todo(TodoCmd::MoveUp)),
        ("M-j", Todo(TodoCmd::MoveDown)),
        ("C-c C-c", Todo(TodoCmd::Confirm)),
        ("C-c C-k", Todo(TodoCmd::Abort)),
    ] {
        todo.bind(spec, cmd);
    }

    let mut local = HashMap::new();
    local.insert(BufferKind::Status, status);
    local.insert(BufferKind::RebaseTodo, todo);
    Keymaps { global, local }
}
