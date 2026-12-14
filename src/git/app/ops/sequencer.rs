//! What the in-progress menus share: whether git stopped in an operation,
//! and continue, skip or abort for a stopped rebase, cherry-pick or revert.
//! Continuing commits the resolved conflict, which can open `$EDITOR`, so
//! it takes the foreground; abort confirms first.

use crate::git::op::{Op, Sequencer, SequencerStep};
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

    pub(in crate::git::app) fn sequencer_action(&mut self, seq: Sequencer, step: SequencerStep) {
        let (state, word) = match seq {
            Sequencer::Rebase => (RepoState::Rebasing, "rebase"),
            Sequencer::CherryPick => (RepoState::CherryPicking, "cherry-pick"),
            Sequencer::Revert => (RepoState::Reverting, "revert"),
        };
        if !self.require_stopped(state, word) {
            return;
        }
        let op = Op::Sequencer(seq, step);
        match step {
            SequencerStep::Continue => {
                self.request_editor(format!("{word} continue"), move |git| {
                    git.run_in_editor(&op)
                });
            }
            SequencerStep::Skip => self.run_op(format!("{word} skip"), op),
            SequencerStep::Abort => self.confirm_op(
                format!("Abort the {word} in progress?"),
                self.lost_uncommitted(),
                format!("abort {word}"),
                op,
            ),
        }
    }
}
