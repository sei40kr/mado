//! The jj backend's commands and default keymaps. Commands are data, not
//! closures: keymaps bind keys to `Command` values, config remaps by name,
//! and the help UI enumerates `COMMANDS`.

use std::collections::HashMap;

use crate::jj::app::BufferKind;
use crate::ui;
use crate::ui::command::{CommandInfo, FoldCmd, NavCmd, Shared, ci};
use crate::ui::keymap::{Keymap, Keymaps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    /// The commands every backend has.
    Shared(Shared),
    /// Abandon the revision at point, or restore (discard) the file at point.
    AbandonOrRestore,
    /// `jj edit` the revision at point.
    Edit,
    /// `jj absorb` the working copy into mutable ancestors.
    Absorb,
    /// `jj duplicate` the revision at point.
    Duplicate,
    /// `jj split` the revision at point (interactive diff editor).
    Split,
    /// `jj evolog` of the revision at point.
    Evolog,
    /// `jj undo` / `jj redo`.
    Undo,
    Redo,
    Transient(Menu),
    /// `jj op restore` to the operation at point (op-log buffer only).
    OpRestore,
    OpLog,
}

/// Transient menus. `menu::open` maps each to its definition,
/// so opening a new menu never adds a `dispatch` arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Menu {
    Describe,
    Commit,
    New,
    Squash,
    Rebase,
    Bookmark,
    Push,
    Fetch,
    Log,
    Restore,
    Diff,
    Revert,
    Metaedit,
    Tag,
    Workspace,
}

pub const COMMANDS: &[CommandInfo<Command>] = &[
    ci(
        Command::AbandonOrRestore,
        "abandon-or-restore",
        "Abandon revision or restore file at point",
    ),
    ci(
        Command::Edit,
        "edit",
        "Edit the revision at point (jj edit)",
    ),
    ci(
        Command::Absorb,
        "absorb",
        "Absorb working-copy changes into mutable ancestors",
    ),
    ci(
        Command::Duplicate,
        "duplicate",
        "Duplicate the revision at point",
    ),
    ci(
        Command::Split,
        "split",
        "Split the revision at point interactively",
    ),
    ci(
        Command::Evolog,
        "evolog",
        "Show how the revision at point evolved",
    ),
    ci(Command::Undo, "undo", "Undo the last operation (jj undo)"),
    ci(
        Command::Redo,
        "redo",
        "Redo the most recently undone operation",
    ),
    ci(
        Command::Transient(Menu::Describe),
        "describe",
        "Open the describe menu",
    ),
    ci(
        Command::Transient(Menu::Commit),
        "commit",
        "Open the commit menu",
    ),
    ci(Command::Transient(Menu::New), "new", "Open the new menu"),
    ci(
        Command::Transient(Menu::Squash),
        "squash",
        "Open the squash menu",
    ),
    ci(
        Command::Transient(Menu::Rebase),
        "rebase",
        "Open the rebase menu",
    ),
    ci(
        Command::Transient(Menu::Bookmark),
        "bookmark",
        "Open the bookmark menu",
    ),
    ci(Command::Transient(Menu::Push), "push", "Open the push menu"),
    ci(
        Command::Transient(Menu::Fetch),
        "fetch",
        "Open the fetch menu",
    ),
    ci(Command::Transient(Menu::Log), "log", "Open the log menu"),
    ci(Command::Transient(Menu::Diff), "diff", "Open the diff menu"),
    ci(
        Command::Transient(Menu::Restore),
        "restore",
        "Open the restore menu",
    ),
    ci(
        Command::Transient(Menu::Revert),
        "revert",
        "Open the revert menu",
    ),
    ci(
        Command::Transient(Menu::Metaedit),
        "metaedit",
        "Open the metaedit menu",
    ),
    ci(Command::Transient(Menu::Tag), "tag", "Open the tag menu"),
    ci(
        Command::Transient(Menu::Workspace),
        "workspace",
        "Open the workspace menu",
    ),
    ci(
        Command::OpRestore,
        "op-restore",
        "Restore the repo to the operation at point",
    ),
    ci(Command::OpLog, "op-log", "Show the operation log"),
];

impl ui::command::Command for Command {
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

/// The built-in bindings. User config is merged on top of these.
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

/// Buffer kinds by the name config uses for them (`[jj.keys.<name>]`).
pub const BUFFERS: &[(&str, BufferKind)] = &[
    ("status", BufferKind::Status),
    ("log", BufferKind::Log),
    ("revision", BufferKind::Revision),
    ("diff", BufferKind::Diff),
    ("op-log", BufferKind::OpLog),
    ("op-show", BufferKind::OpShow),
    ("process-log", BufferKind::ProcessLog),
];

pub fn default_keymaps() -> Keymaps<BufferKind, Command> {
    use Command::{AbandonOrRestore, Absorb, Duplicate, Edit, Evolog, OpLog, OpRestore, Redo};
    use Command::{Split, Transient, Undo};
    use NavCmd::*;
    use Shared::{Copy, CopyRevision, Fold, Help, Nav, ProcessLog, Quit, Refresh};
    use Shared::{Search, SwitchBackend, Visit};
    let s = Command::Shared;
    let mut global = Keymap::default();
    for (spec, cmd) in [
        ("q", s(Quit)),
        ("g r", s(Refresh)),
        ("g g", s(Nav(GotoTop))),
        ("j", s(Nav(MoveDown))),
        ("DOWN", s(Nav(MoveDown))),
        ("k", s(Nav(MoveUp))),
        ("UP", s(Nav(MoveUp))),
        ("C-d", s(Nav(HalfPageDown))),
        ("C-u", s(Nav(HalfPageUp))),
        ("PGDN", s(Nav(HalfPageDown))),
        ("PGUP", s(Nav(HalfPageUp))),
        ("HOME", s(Nav(GotoTop))),
        ("END", s(Nav(GotoBottom))),
        ("G", s(Nav(GotoBottom))),
        ("n", s(Nav(NextSection))),
        ("p", s(Nav(PrevSection))),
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
        ("x", AbandonOrRestore),
        ("e", Edit),
        ("a", Absorb),
        ("D", Duplicate),
        ("y s", s(Copy)),
        ("y b", s(CopyRevision)),
        ("S", Split),
        ("v", Evolog),
        ("u", Undo),
        ("C-r", Redo),
        ("c", Transient(Menu::Describe)),
        ("C", Transient(Menu::Commit)),
        ("o", Transient(Menu::New)),
        ("s", Transient(Menu::Squash)),
        ("r", Transient(Menu::Rebase)),
        ("b", Transient(Menu::Bookmark)),
        ("P", Transient(Menu::Push)),
        ("f", Transient(Menu::Fetch)),
        ("l", Transient(Menu::Log)),
        ("R", Transient(Menu::Restore)),
        ("d", Transient(Menu::Diff)),
        ("V", Transient(Menu::Revert)),
        ("m", Transient(Menu::Metaedit)),
        ("t", Transient(Menu::Tag)),
        ("Z", Transient(Menu::Workspace)),
        ("?", s(Help)),
        ("O", OpLog),
        ("$", s(ProcessLog)),
        ("g t", s(SwitchBackend)),
    ] {
        global.bind(spec, cmd);
    }

    // In the op-log buffer `r` restores instead of opening the rebase menu
    // (rebasing from the op log makes no sense).
    let mut oplog = Keymap::default();
    oplog.bind("r", OpRestore);

    let mut local = HashMap::new();
    local.insert(BufferKind::OpLog, oplog);
    Keymaps { global, local }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::keymap::{Lookup, parse_keys};

    #[test]
    fn oplog_restore_shadows_rebase_menu_only_there() {
        let kms = default_keymaps();
        let r = parse_keys("r").unwrap();
        assert_eq!(
            kms.lookup(BufferKind::OpLog, &r),
            Lookup::Command(Command::OpRestore)
        );
        assert_eq!(
            kms.lookup(BufferKind::Status, &r),
            Lookup::Command(Command::Transient(Menu::Rebase))
        );
    }

    #[test]
    fn vim_fold_keys_resolve() {
        let kms = default_keymaps();
        for (spec, cmd) in [
            ("z a", Shared::Fold(FoldCmd::Toggle)),
            ("z A", Shared::Fold(FoldCmd::ToggleRec)),
            ("z o", Shared::Fold(FoldCmd::Open)),
            ("z O", Shared::Fold(FoldCmd::OpenRec)),
            ("z c", Shared::Fold(FoldCmd::Close)),
            ("z C", Shared::Fold(FoldCmd::CloseRec)),
            ("z r", Shared::Fold(FoldCmd::OpenLevel)),
            ("z R", Shared::Fold(FoldCmd::OpenAll)),
            ("z m", Shared::Fold(FoldCmd::CloseLevel)),
            ("z M", Shared::Fold(FoldCmd::CloseAll)),
        ] {
            assert_eq!(
                kms.lookup(BufferKind::Status, &parse_keys(spec).unwrap()),
                Lookup::Command(Command::Shared(cmd)),
                "binding for {spec:?}"
            );
        }
        // z j / z k mirror the fold-motion keys onto section jumps.
        assert_eq!(
            kms.lookup(BufferKind::Status, &parse_keys("z j").unwrap()),
            Lookup::Command(Command::Shared(Shared::Nav(NavCmd::NextSection)))
        );
    }
}
