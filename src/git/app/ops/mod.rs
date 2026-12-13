//! Transient plumbing: opening menus, the candidates of their pickers, and
//! routing each action to the module that owns its menu family.

mod args;
pub(super) mod branch;
pub(super) mod cherry_pick;
mod commit;
pub(super) mod fetch;
pub(super) mod log;
pub(super) mod merge;
pub(super) mod pull;
pub(super) mod push;
pub(super) mod rebase;
pub(super) mod remote;
mod reset;
pub(super) mod revert;
mod sequencer;
pub(super) mod stash;
pub(super) mod submodule;
pub(super) mod tag;
#[cfg(test)]
mod testing;
pub(super) mod variable;
pub(super) mod worktree;

use crate::git::op::List;
use crate::git::types::RepoState;
use crate::ui::transient::TransientState;

use super::command::Menu;
use super::menu::{self, TransientAction};
use super::section::SectionValue;
use super::{App, Input};

impl App {
    pub(super) fn open_transient(&mut self, menu: Menu) {
        let opened: Box<dyn crate::ui::transient::OpenMenu<TransientAction>> = match menu {
            Menu::Commit => Box::new(TransientState::new(&menu::COMMIT)),
            Menu::Branch => self.branch_menu(),
            Menu::Remote => self.remote_menu(),
            Menu::Push => Box::new(TransientState::new(&push::PUSH)),
            Menu::Pull => self.pull_menu(),
            Menu::Fetch => Box::new(TransientState::new(&fetch::FETCH)),
            Menu::Merge if self.stopped(RepoState::Merging) => {
                Box::new(TransientState::new(&merge::MERGE_IN_PROGRESS))
            }
            Menu::Merge => Box::new(TransientState::new(&merge::MERGE)),
            Menu::Rebase if self.stopped(RepoState::Rebasing) => {
                Box::new(TransientState::new(&rebase::REBASE_IN_PROGRESS))
            }
            Menu::Rebase => Box::new(TransientState::new(&rebase::REBASE)),
            Menu::CherryPick if self.stopped(RepoState::CherryPicking) => {
                Box::new(TransientState::new(&cherry_pick::CHERRY_PICK_IN_PROGRESS))
            }
            Menu::CherryPick => Box::new(TransientState::new(&cherry_pick::CHERRY_PICK)),
            Menu::Revert if self.stopped(RepoState::Reverting) => {
                Box::new(TransientState::new(&revert::REVERT_IN_PROGRESS))
            }
            Menu::Revert => Box::new(TransientState::new(&revert::REVERT)),
            Menu::Reset => Box::new(TransientState::new(&reset::RESET)),
            Menu::Stash => Box::new(TransientState::new(&stash::STASH)),
            Menu::Tag => Box::new(TransientState::new(&tag::TAG)),
            Menu::Log => Box::new(TransientState::new(&log::LOG)),
            Menu::Submodule => Box::new(TransientState::new(&submodule::SUBMODULE)),
            Menu::Worktree => Box::new(TransientState::new(&worktree::WORKTREE)),
            other => {
                self.message = Some(format!("the {other:?} menu is not ported yet"));
                return;
            }
        };
        self.transient = Some(opened);
        self.menu = Some(menu);
    }

    pub(super) fn close_transient(&mut self) {
        self.transient = None;
        self.menu = None;
    }

    /// Candidates for the picker of the open menu's argument `key`. A
    /// free-text argument gets none; the picker still takes typed text.
    pub(super) fn arg_candidates(&self, key: &str) -> Vec<String> {
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
        match (self.menu, key) {
            (Some(Menu::Merge), "-A") => list(&["histogram", "minimal", "patience", "myers"]),
            (Some(Menu::Merge), "-S") => self.git.list(List::SigningKeys),
            (Some(Menu::CherryPick), "-m") => list(args::MAINLINES),
            (Some(Menu::CherryPick), "=s") => list(args::STRATEGIES),
            (Some(Menu::Revert), "-m") => list(args::MAINLINES),
            (Some(Menu::Revert), "=s") => list(args::STRATEGIES),
            (Some(Menu::Tag), "-u") => self.git.list(List::SigningKeys),
            (Some(Menu::Log), "-A") => self.git.list(List::RecentAuthors),
            _ => Vec::new(),
        }
    }

    /// Route a transient action to the module that owns its menu.
    pub(super) fn invoke_transient(&mut self, action: TransientAction) {
        match action {
            TransientAction::Commit(action, options) => self.commit_action(action, options),
            TransientAction::Variable(key, var) => self.edit_variable(key, var),
            TransientAction::Branch(action) => self.branch_action(action),
            TransientAction::Remote(action) => self.remote_action(action),
            TransientAction::Push(action, options) => self.push_action(action, options),
            TransientAction::Pull(action, options) => self.pull_action(action, options),
            TransientAction::Fetch(action, options) => self.fetch_action(action, options),
            TransientAction::Merge(action, options) => self.merge_action(action, options),
            TransientAction::MergeAbort => self.merge_abort(),
            TransientAction::Rebase(action, choices) => self.rebase_action(action, choices),
            TransientAction::RebaseEditTodo => self.rebase_edit_todo(),
            TransientAction::Sequencer(seq, step) => self.sequencer_action(seq, step),
            TransientAction::CherryPick(action, options) => {
                self.cherry_pick_action(action, options)
            }
            TransientAction::Revert(action, options) => self.revert_action(action, options),
            TransientAction::Reset(mode) => self.reset_action(mode),
            TransientAction::Stash(action, untracked) => self.stash_action(action, untracked),
            TransientAction::Tag(action, options) => self.tag_action(action, options),
            TransientAction::Log(action, options) => self.log_action(action, options),
            TransientAction::Submodule(action, choices) => self.submodule_action(action, choices),
            TransientAction::Worktree(action, force) => self.worktree_action(action, force),
        }
    }

    // ---- pickers shared by the menu families --------------------------------

    /// Prompt over `candidates`; typed text is accepted too.
    pub(super) fn pick(
        &mut self,
        prompt: impl Into<String>,
        candidates: Vec<String>,
        on_submit: impl FnOnce(&mut App, String) + 'static,
    ) {
        self.input = Some(Input::picker(prompt, candidates, on_submit));
    }

    /// Prompt over a closed set: only a listed candidate submits, and an
    /// empty set says `empty` instead of opening.
    pub(super) fn pick_strict(
        &mut self,
        prompt: impl Into<String>,
        candidates: Vec<String>,
        empty: &str,
        on_submit: impl FnOnce(&mut App, String) + 'static,
    ) {
        if candidates.is_empty() {
            self.message = Some(empty.into());
            return;
        }
        self.input = Some(Input::strict_picker(prompt, candidates, on_submit));
    }

    /// Branches, with the commit at point first: pickers default to what
    /// is under the cursor, like Magit's at-point defaults.
    pub(super) fn revs_at_point(&self) -> Vec<String> {
        let mut out = self.git.list(List::Branches);
        if let SectionValue::Commit { hash } = self.value_at_point() {
            out.retain(|b| *b != hash);
            out.insert(0, hash);
        }
        out
    }
}
