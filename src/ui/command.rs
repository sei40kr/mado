//! Commands are data, not closures: keymaps bind keys to a backend's command
//! values, config remaps by name, and the help UI enumerates the table.
//!
//! The kernel owns the commands every backend has (`Shared`: motions, folds,
//! quit, search, help, copy, the process log, the backend switch, diff line
//! wrap) under one
//! name each, so one `[keys.global]` entry binds them in both backends. Each
//! backend's command enum embeds them as `Shared(Shared)` beside its own.

use std::fmt::Debug;

/// Pure cursor motions. Grouped so `dispatch` forwards them wholesale to
/// `Pane::navigate` instead of growing one arm per motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavCmd {
    MoveDown,
    MoveUp,
    HalfPageDown,
    HalfPageUp,
    PageDown,
    PageUp,
    GotoTop,
    GotoBottom,
    NextSection,
    PrevSection,
    ParentSection,
}

/// Fold operations (vim's `z` family). Grouped like `NavCmd` so `dispatch`
/// forwards them wholesale to `Pane::fold` instead of growing one arm per
/// operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldCmd {
    /// `za` — toggle the fold at point.
    Toggle,
    /// `zA` — toggle the fold at point, applying the new state recursively.
    ToggleRec,
    /// `zo` — open the fold at point.
    Open,
    /// `zO` — open the fold at point and all folds inside it.
    OpenRec,
    /// `zc` — close the fold at point (the enclosing one when already closed).
    Close,
    /// `zC` — close the fold at point and all folds inside it.
    CloseRec,
    /// `zR` — open every fold in the buffer.
    OpenAll,
    /// `zM` — close every fold in the buffer.
    CloseAll,
    /// `zr` — open the shallowest closed fold level.
    OpenLevel,
    /// `zm` — close the deepest open fold level.
    CloseLevel,
}

/// The commands every backend has. Their names and descriptions live here,
/// once, so config binds them by the same name in either backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shared {
    Nav(NavCmd),
    Fold(FoldCmd),
    /// Close the buffer in front; quit with the last one.
    Quit,
    Refresh,
    /// Show the thing at point.
    Visit,
    Search,
    Help,
    ProcessLog,
    /// Copy the value at point to the clipboard.
    Copy,
    /// Copy the revision the buffer is about to the clipboard.
    CopyRevision,
    /// Drive the repository through the other backend (`g t`).
    SwitchBackend,
    /// Wrap diff lines wider than the buffer, or cut them at the edge.
    ToggleWrap,
}

pub struct CommandInfo<C> {
    pub cmd: C,
    pub name: &'static str,
    pub desc: &'static str,
}

pub const fn ci<C>(cmd: C, name: &'static str, desc: &'static str) -> CommandInfo<C> {
    CommandInfo { cmd, name, desc }
}

pub const SHARED: &[CommandInfo<Shared>] = &[
    ci(Shared::Quit, "quit", "Close current buffer (quit if last)"),
    ci(Shared::Refresh, "refresh", "Refresh the current buffer"),
    ci(
        Shared::Nav(NavCmd::MoveDown),
        "move-down",
        "Move cursor down",
    ),
    ci(Shared::Nav(NavCmd::MoveUp), "move-up", "Move cursor up"),
    ci(
        Shared::Nav(NavCmd::HalfPageDown),
        "half-page-down",
        "Scroll half a page down",
    ),
    ci(
        Shared::Nav(NavCmd::HalfPageUp),
        "half-page-up",
        "Scroll half a page up",
    ),
    ci(
        Shared::Nav(NavCmd::PageDown),
        "page-down",
        "Scroll a full page down",
    ),
    ci(
        Shared::Nav(NavCmd::PageUp),
        "page-up",
        "Scroll a full page up",
    ),
    ci(
        Shared::Nav(NavCmd::GotoTop),
        "goto-top",
        "Go to the first line",
    ),
    ci(
        Shared::Nav(NavCmd::GotoBottom),
        "goto-bottom",
        "Go to the last line",
    ),
    ci(
        Shared::Nav(NavCmd::NextSection),
        "next-section",
        "Jump to next section heading",
    ),
    ci(
        Shared::Nav(NavCmd::PrevSection),
        "prev-section",
        "Jump to previous section heading",
    ),
    ci(
        Shared::Nav(NavCmd::ParentSection),
        "parent-section",
        "Jump to parent section",
    ),
    ci(
        Shared::Fold(FoldCmd::Toggle),
        "toggle-section",
        "Collapse/expand section at point",
    ),
    ci(
        Shared::Fold(FoldCmd::ToggleRec),
        "fold-toggle-rec",
        "Toggle the fold at point recursively",
    ),
    ci(
        Shared::Fold(FoldCmd::Open),
        "fold-open",
        "Open the fold at point",
    ),
    ci(
        Shared::Fold(FoldCmd::OpenRec),
        "fold-open-rec",
        "Open the fold at point recursively",
    ),
    ci(
        Shared::Fold(FoldCmd::Close),
        "fold-close",
        "Close the fold at point (or its parent)",
    ),
    ci(
        Shared::Fold(FoldCmd::CloseRec),
        "fold-close-rec",
        "Close the fold at point recursively",
    ),
    ci(
        Shared::Fold(FoldCmd::OpenAll),
        "fold-open-all",
        "Open all folds",
    ),
    ci(
        Shared::Fold(FoldCmd::CloseAll),
        "fold-close-all",
        "Close all folds",
    ),
    ci(
        Shared::Fold(FoldCmd::OpenLevel),
        "fold-less",
        "Open one more level of folds",
    ),
    ci(
        Shared::Fold(FoldCmd::CloseLevel),
        "fold-more",
        "Close one more level of folds",
    ),
    ci(Shared::Visit, "visit", "Show the thing at point"),
    ci(Shared::Search, "search", "Incremental search in the buffer"),
    ci(Shared::Help, "help", "Show key bindings"),
    ci(Shared::ProcessLog, "process-log", "Show the process log"),
    ci(
        Shared::Copy,
        "copy",
        "Copy the value at point to the clipboard",
    ),
    ci(
        Shared::CopyRevision,
        "copy-revision",
        "Copy the buffer's revision to the clipboard",
    ),
    ci(
        Shared::SwitchBackend,
        "switch-backend",
        "Switch to the other backend, keeping point",
    ),
    ci(
        Shared::ToggleWrap,
        "wrap",
        "Wrap long diff lines, or cut them at the edge",
    ),
];

impl Shared {
    fn info(self) -> &'static CommandInfo<Shared> {
        SHARED
            .iter()
            .find(|c| c.cmd == self)
            .expect("every shared command has a row in SHARED")
    }

    pub fn by_name(name: &str) -> Option<Self> {
        SHARED.iter().find(|c| c.name == name).map(|c| c.cmd)
    }
}

/// A backend's command enum: the shared commands plus its own, each of
/// which has one row in `OWN` giving the name config binds and the
/// description help shows.
pub trait Command: Copy + PartialEq + Debug + From<Shared> + 'static {
    const OWN: &'static [CommandInfo<Self>];

    fn shared(self) -> Option<Shared>;

    fn name(self) -> &'static str {
        match self.shared() {
            Some(s) => s.info().name,
            None => self.own().name,
        }
    }

    fn desc(self) -> &'static str {
        match self.shared() {
            Some(s) => s.info().desc,
            None => self.own().desc,
        }
    }

    fn own(self) -> &'static CommandInfo<Self> {
        Self::OWN
            .iter()
            .find(|c| c.cmd == self)
            .expect("every command of the backend's own has a row in OWN")
    }

    fn by_name(name: &str) -> Option<Self> {
        Shared::by_name(name)
            .map(Self::from)
            .or_else(|| Self::OWN.iter().find(|c| c.name == name).map(|c| c.cmd))
    }
}
