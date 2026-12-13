//! Commands are data, not closures: keymaps bind keys to a backend's command
//! values, config remaps by name, and the help UI enumerates the table.
//!
//! The kernel owns the motions and folds every buffer shares; each backend's
//! command enum embeds them (`Nav(NavCmd)`, `Fold(FoldCmd)`) and forwards
//! them wholesale to `Pane::navigate` / `Pane::fold`.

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

pub struct CommandInfo<C> {
    pub cmd: C,
    pub name: &'static str,
    pub desc: &'static str,
}

pub const fn ci<C>(cmd: C, name: &'static str, desc: &'static str) -> CommandInfo<C> {
    CommandInfo { cmd, name, desc }
}

/// A backend's command enum: every value has one row in `ALL`, which gives
/// it the name config binds and the description help shows.
pub trait Command: Copy + PartialEq + Debug + 'static {
    const ALL: &'static [CommandInfo<Self>];

    fn info(self) -> &'static CommandInfo<Self> {
        Self::ALL
            .iter()
            .find(|c| c.cmd == self)
            .expect("every command has a row in ALL")
    }

    fn by_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|c| c.name == name).map(|c| c.cmd)
    }
}
