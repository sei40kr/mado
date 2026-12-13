//! The git backend's commands and default keymaps. Commands are data, not
//! closures: keymaps bind keys to `Command` values, config remaps by name,
//! and the help UI enumerates `COMMANDS`.

use std::collections::HashMap;

use crate::git::app::BufferKind;
use crate::ui::command::{CommandInfo, FoldCmd, NavCmd, Shared, ci};
use crate::ui::keymap::{Keymap, Keymaps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    /// The commands every backend has.
    Shared(Shared),
    Stage,
    Unstage,
    StageAll,
    UnstageAll,
    Discard,
    /// Jump to the next/previous match of the active search.
    SearchNext,
    SearchPrev,
    Transient(Menu),
    /// Rebase-todo editing (only bound in the rebase-todo buffer).
    Todo(TodoCmd),
    /// Open the references buffer (branches, remotes, tags).
    ShowRefs,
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
    ci(
        Command::ShowRefs,
        "show-refs",
        "Show branches, remotes and tags",
    ),
];

impl crate::ui::command::Command for Command {
    const OWN: &'static [CommandInfo<Self>] = COMMANDS;

    fn shared(self) -> Option<Shared> {
        match self {
            Command::Shared(cmd) => Some(cmd),
            _ => None,
        }
    }
}

impl From<Shared> for Command {
    fn from(cmd: Shared) -> Self {
        Command::Shared(cmd)
    }
}

impl BufferKind {
    /// The name the bottom bar's pill shows ("PROCESS LOG").
    pub fn mode_name(self) -> String {
        let (name, _) = BUFFERS
            .iter()
            .find(|(_, k)| *k == self)
            .expect("every buffer kind has a name");
        name.replace('-', " ").to_uppercase()
    }
}

/// Buffer kinds by the name config uses for them (`[git.keys.<name>]`).
pub const BUFFERS: &[(&str, BufferKind)] = &[
    ("status", BufferKind::Status),
    ("log", BufferKind::Log),
    ("revision", BufferKind::Revision),
    ("refs", BufferKind::Refs),
    ("process-log", BufferKind::ProcessLog),
    ("rebase-todo", BufferKind::RebaseTodo),
];

/// The built-in bindings: rugit's keymap.
pub fn default_keymaps() -> Keymaps<BufferKind, Command> {
    use Command::{Discard, SearchNext, SearchPrev, ShowRefs, Stage, StageAll, Todo, Transient};
    use Command::{Unstage, UnstageAll};
    use NavCmd::*;
    use Shared::{Copy, CopyRevision, Fold, Help, Nav, ProcessLog, Quit, Refresh};
    use Shared::{Search, SwitchBackend, Visit};
    let s = Command::Shared;
    // The mnemonic keys are adapted to vim-style bindings: j/k/n/N,
    // g and z prefixes, and V (line selection) keep their vim roles, so
    // revert sits on "_", discard on "x", reset on "O" and stash on "Z".
    let mut global = Keymap::default();
    for (spec, cmd) in [
        ("q", s(Quit)),
        ("g r", s(Refresh)),
        ("j", s(Nav(MoveDown))),
        ("DOWN", s(Nav(MoveDown))),
        ("k", s(Nav(MoveUp))),
        ("UP", s(Nav(MoveUp))),
        ("C-d", s(Nav(HalfPageDown))),
        ("C-u", s(Nav(HalfPageUp))),
        ("C-f", s(Nav(PageDown))),
        ("C-b", s(Nav(PageUp))),
        ("PGDN", s(Nav(HalfPageDown))),
        ("PGUP", s(Nav(HalfPageUp))),
        ("HOME", s(Nav(GotoTop))),
        ("g g", s(Nav(GotoTop))),
        ("END", s(Nav(GotoBottom))),
        ("G", s(Nav(GotoBottom))),
        ("C-j", s(Nav(NextSection))),
        ("g j", s(Nav(NextSection))),
        ("C-k", s(Nav(PrevSection))),
        ("g k", s(Nav(PrevSection))),
        ("g h", s(Nav(ParentSection))),
        ("^", s(Nav(ParentSection))),
        ("TAB", s(Fold(FoldCmd::Toggle))),
        ("z a", s(Fold(FoldCmd::Toggle))),
        ("z A", s(Fold(FoldCmd::ToggleRec))),
        ("z o", s(Fold(FoldCmd::Open))),
        ("z O", s(Fold(FoldCmd::OpenRec))),
        ("z c", s(Fold(FoldCmd::Close))),
        ("z C", s(Fold(FoldCmd::CloseRec))),
        ("z r", s(Fold(FoldCmd::OpenLevel))),
        ("z R", s(Fold(FoldCmd::OpenAll))),
        ("z m", s(Fold(FoldCmd::CloseLevel))),
        ("z M", s(Fold(FoldCmd::CloseAll))),
        ("z j", s(Nav(NextSection))),
        ("z k", s(Nav(PrevSection))),
        ("RET", s(Visit)),
        ("/", s(Search)),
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
        ("y s", s(Copy)),
        ("y r", ShowRefs),
        ("y b", s(CopyRevision)),
        ("?", s(Help)),
        ("$", s(ProcessLog)),
        ("g t", s(SwitchBackend)),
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
