//! What the in-progress menus share: whether git stopped in an operation.

use crate::git::types::RepoState;

use super::super::App;

impl App {
    /// Whether git stopped in `state`, per the latest snapshot. It picks the
    /// in-progress variant of a menu.
    pub(in crate::git::app) fn stopped(&self, state: RepoState) -> bool {
        self.snapshot.as_ref().and_then(|s| s.state) == Some(state)
    }

    /// `stopped`, saying so when not. The snapshot can change while an
    /// in-progress menu is open, so its actions check again.
    pub(in crate::git::app) fn require_stopped(&mut self, state: RepoState, word: &str) -> bool {
        let stopped = self.stopped(state);
        if !stopped {
            self.message = Some(format!("no {word} in progress"));
        }
        stopped
    }
}
