//! The jj backend's commands and default keymaps. Commands are data, not
//! closures: keymaps bind keys to `Command` values, config remaps by name,
//! and the help UI enumerates `COMMANDS`.

use std::collections::HashMap;

use crate::jj::app::BufferKind;
use crate::ui;
use crate::ui::command::{CommandInfo, FoldCmd, NavCmd, ci};
use crate::ui::keymap::{Keymap, Keymaps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Quit,
    Refresh,
    Nav(NavCmd),
    Fold(FoldCmd),
    /// Show the thing at point (revision, operation).
    Visit,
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
    Search,
    Transient(Menu),
    /// `jj op restore` to the operation at point (op-log buffer only).
    OpRestore,
    Help,
    OpLog,
    ProcessLog,
    /// Copy the value at point (revision/operation/file) to the clipboard.
    Copy,
    /// Copy the revision the current buffer is about to the clipboard.
    CopyRevision,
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
        Command::Visit,
        "visit",
        "Show the thing at point (revision/operation)",
    ),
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
        Command::Search,
        "search",
        "Incremental search in the buffer",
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
    ci(Command::Help, "help", "Show key bindings"),
    ci(Command::OpLog, "op-log", "Show the operation log"),
    ci(
        Command::ProcessLog,
        "process-log",
        "Show the jj process log",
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

impl ui::command::Command for Command {
    const ALL: &'static [CommandInfo<Self>] = COMMANDS;
}

/// The built-in bindings. User config is merged on top of these.
pub fn default_keymaps() -> Keymaps<BufferKind, Command> {
    use Command::*;
    use NavCmd::*;
    let mut global = Keymap::default();
    for (spec, cmd) in [
        ("q", Quit),
        ("g r", Refresh),
        ("g g", Nav(GotoTop)),
        ("j", Nav(MoveDown)),
        ("DOWN", Nav(MoveDown)),
        ("k", Nav(MoveUp)),
        ("UP", Nav(MoveUp)),
        ("C-d", Nav(HalfPageDown)),
        ("C-u", Nav(HalfPageUp)),
        ("PGDN", Nav(HalfPageDown)),
        ("PGUP", Nav(HalfPageUp)),
        ("HOME", Nav(GotoTop)),
        ("END", Nav(GotoBottom)),
        ("G", Nav(GotoBottom)),
        ("n", Nav(NextSection)),
        ("p", Nav(PrevSection)),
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
        ("x", AbandonOrRestore),
        ("e", Edit),
        ("a", Absorb),
        ("D", Duplicate),
        ("y s", Copy),
        ("y b", CopyRevision),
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
        ("?", Help),
        ("O", OpLog),
        ("$", ProcessLog),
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
            ("z a", Command::Fold(FoldCmd::Toggle)),
            ("z A", Command::Fold(FoldCmd::ToggleRec)),
            ("z o", Command::Fold(FoldCmd::Open)),
            ("z O", Command::Fold(FoldCmd::OpenRec)),
            ("z c", Command::Fold(FoldCmd::Close)),
            ("z C", Command::Fold(FoldCmd::CloseRec)),
            ("z r", Command::Fold(FoldCmd::OpenLevel)),
            ("z R", Command::Fold(FoldCmd::OpenAll)),
            ("z m", Command::Fold(FoldCmd::CloseLevel)),
            ("z M", Command::Fold(FoldCmd::CloseAll)),
        ] {
            assert_eq!(
                kms.lookup(BufferKind::Status, &parse_keys(spec).unwrap()),
                Lookup::Command(cmd),
                "binding for {spec:?}"
            );
        }
        // z j / z k mirror the fold-motion keys onto section jumps.
        assert_eq!(
            kms.lookup(BufferKind::Status, &parse_keys("z j").unwrap()),
            Lookup::Command(Command::Nav(NavCmd::NextSection))
        );
    }
}
