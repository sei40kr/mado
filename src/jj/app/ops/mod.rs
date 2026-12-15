//! One module per transient menu family, mirroring how Magit splits into
//! magit-commit.el / magit-branch.el / magit-push.el. Adding a menu means:
//! a `MenuDef` + `open` arm in `menu.rs`, a `Menu` variant in
//! `command.rs`, a new file here, and one routing arm in `invoke_transient`
//! below. `App::dispatch` never grows.
//!
//! Each module completes a `TransientAction` into a `jj::op` value — adding
//! the revision at point, a picked bookmark, a typed name — and hands it to
//! the port. Nothing here spells a command line.

mod bookmark;
mod diff;
mod log;
mod metaedit;
mod rebase;
mod remote;
mod restore;
mod revert;
mod revise;
mod tag;
mod workspace;

use crate::jj::app::command::Menu;
use crate::jj::app::menu::{self, TransientAction};

use super::App;
pub use rebase::Moves;

impl App {
    pub(super) fn open_transient(&mut self, menu: Menu) {
        if menu == Menu::Rebase {
            self.load_moves();
        }
        self.transient.open((), menu::open(menu));
    }

    /// Route a transient action to the module that owns its menu.
    pub(super) fn invoke_transient(&mut self, action: TransientAction) {
        use TransientAction::*;
        match action {
            Describe(..) | Commit(..) | New(..) | Squash(..) | SquashInto(..) => {
                self.revise_action(action)
            }
            Rebase(kind, emptied) => self.rebase_action(kind, emptied),
            BookmarkCreate | BookmarkSet | BookmarkDelete | BookmarkRename | BookmarkTrack
            | BookmarkUntrack | BookmarkForget => self.bookmark_action(action),
            Push(..) | PushBookmark(..) | PushChange(..) | Fetch(..) => self.remote_action(action),
            LogDefault(..) | LogAll(..) | LogRevset(..) => self.log_action(action),
            Restore(..) | RestoreChangesIn(..) => self.restore_action(action),
            Diff(choices) => self.diff_action(choices),
            Revert(choices) => self.revert_action(choices),
            Metaedit(choices) => self.metaedit_action(choices),
            TagCreate | TagMove | TagDelete | TagList => self.tag_action(action),
            WorkspaceAdd | WorkspaceForget | WorkspaceRename | WorkspaceUpdateStale
            | WorkspaceCopyRoot => self.workspace_action(action),
        }
    }
}
