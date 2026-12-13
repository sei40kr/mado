//! Revert action: apply the reverse of the picked revisions (default: the
//! revision at point) at the picked destination (default: onto `@`).

use crate::jj::app::menu::RevertChoices;
use crate::jj::op::{Destination, Revert, Revset};

use super::super::App;

impl App {
    pub(super) fn revert_action(&mut self, c: RevertChoices) {
        let destination = c
            .destination
            .get()
            .unwrap_or_else(|| Destination::Onto(Revset::working_copy()));
        let op = Revert {
            revisions: c.revisions.unwrap_or_else(|| self.rev_at_point()),
            destination,
        };
        self.run_bg(format!("revert {}", op.revisions), move |jj| jj.revert(&op));
    }
}
