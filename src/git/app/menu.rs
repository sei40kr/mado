//! The git backend's transient menus, over the kernel's engine
//! (`ui::transient`). Each menu is pure data over a typed set of choices
//! (`S`), the git-vocabulary options its actions need; an action turns the
//! current `S` into a `TransientAction`. No command line exists here: the
//! labels that look like flags are display text, as in Magit.

use crate::git::op::CommitOptions;
use crate::ui::transient;

pub type Item<S> = transient::Item<S, TransientAction>;
pub type Group<S> = transient::Group<S, TransientAction>;
pub type MenuDef<S> = transient::MenuDef<S, TransientAction>;
pub type TransientResult = transient::TransientResult<TransientAction>;

/// What an action asks for, minus whatever depends on the cursor or a
/// picker (the commit at point, a picked branch), which the receiver adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransientAction {
    Commit(CommitAction, CommitOptions),
    /// Edit the variable shown by the item with this key.
    Variable(&'static str, super::ops::variable::VarState),
    Branch(super::ops::branch::BranchAction),
    Remote(super::ops::remote::RemoteAction),
    Push(super::ops::push::PushAction, crate::git::op::PushOptions),
    Pull(super::ops::pull::PullAction, crate::git::op::PullOptions),
    Fetch(super::ops::fetch::FetchAction, crate::git::op::FetchOptions),
    Merge(super::ops::merge::MergeAction, crate::git::op::MergeOptions),
    MergeAbort,
    Rebase(
        super::ops::rebase::RebaseAction,
        super::ops::rebase::RebaseChoices,
    ),
    RebaseEditTodo,
    /// Continue, skip or abort the rebase, cherry-pick or revert git
    /// stopped in.
    Sequencer(crate::git::op::Sequencer, crate::git::op::SequencerStep),
    CherryPick(
        super::ops::cherry_pick::CherryPickAction,
        crate::git::op::CherryPickOptions,
    ),
    Revert(
        super::ops::revert::RevertAction,
        crate::git::op::RevertOptions,
    ),
    Reset(crate::git::op::ResetMode),
    Stash(super::ops::stash::StashAction, crate::git::op::Untracked),
    Tag(super::ops::tag::TagAction, crate::git::op::TagOptions),
    Log(super::ops::log::LogAction, crate::git::op::LogOptions),
    Submodule(
        super::ops::submodule::SubmoduleAction,
        super::ops::submodule::SubmoduleChoices,
    ),
    Worktree(super::ops::worktree::WorktreeAction, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitAction {
    Create,
    Amend,
    /// Amend, keeping the message.
    Extend,
    Fixup,
    InstantFixup,
    Squash,
    InstantSquash,
}

/// A switch over one `bool` field of the choices.
macro_rules! switch {
    ($key:literal, $label:literal, $desc:literal, $S:ty, $field:ident) => {
        Item::Switch {
            key: $key,
            label: $label,
            desc: $desc,
            toggle: |s: &mut $S| s.$field = !s.$field,
            is_on: |s: &$S| s.$field,
        }
    };
}
pub(super) use switch;

pub static COMMIT: MenuDef<CommitOptions> = MenuDef {
    title: "Commit",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                switch!(
                    "-a",
                    "--all",
                    "Stage all modified and deleted files",
                    CommitOptions,
                    all
                ),
                switch!(
                    "-e",
                    "--allow-empty",
                    "Allow empty commit",
                    CommitOptions,
                    allow_empty
                ),
                switch!(
                    "-n",
                    "--no-verify",
                    "Disable hooks",
                    CommitOptions,
                    no_verify
                ),
                switch!(
                    "-s",
                    "--signoff",
                    "Add Signed-off-by line",
                    CommitOptions,
                    signoff
                ),
            ],
        },
        Group {
            title: "Create",
            items: &[commit_action("c", "Commit", CommitAction::Create)],
        },
        Group {
            title: "Edit HEAD",
            items: &[
                commit_action("a", "Amend", CommitAction::Amend),
                commit_action("e", "Extend (keep message)", CommitAction::Extend),
            ],
        },
        Group {
            title: "Fixup",
            items: &[
                commit_action("f", "Fixup", CommitAction::Fixup),
                commit_action("s", "Squash", CommitAction::Squash),
                commit_action("F", "Instant fixup", CommitAction::InstantFixup),
                commit_action("S", "Instant squash", CommitAction::InstantSquash),
            ],
        },
    ],
};

const fn commit_action(
    key: &'static str,
    desc: &'static str,
    action: CommitAction,
) -> Item<CommitOptions> {
    // A `fn` pointer cannot capture `action`, so each one gets its own.
    let build: fn(&CommitOptions) -> TransientAction = match action {
        CommitAction::Create => |o| TransientAction::Commit(CommitAction::Create, *o),
        CommitAction::Amend => |o| TransientAction::Commit(CommitAction::Amend, *o),
        CommitAction::Extend => |o| TransientAction::Commit(CommitAction::Extend, *o),
        CommitAction::Fixup => |o| TransientAction::Commit(CommitAction::Fixup, *o),
        CommitAction::InstantFixup => |o| TransientAction::Commit(CommitAction::InstantFixup, *o),
        CommitAction::Squash => |o| TransientAction::Commit(CommitAction::Squash, *o),
        CommitAction::InstantSquash => |o| TransientAction::Commit(CommitAction::InstantSquash, *o),
    };
    Item::Action { key, desc, build }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;
    use crate::ui::keymap::KeyPress;
    use crate::ui::transient::{OpenMenu, TransientState};

    fn key(c: char) -> KeyPress {
        KeyPress::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn commit_switches_reach_the_action() {
        let mut menu = TransientState::new(&COMMIT);
        for k in ['-', 'a', '-', 's'] {
            menu.on_key(&key(k));
        }
        assert_eq!(
            menu.on_key(&key('F')),
            TransientResult::Invoke(TransientAction::Commit(
                CommitAction::InstantFixup,
                CommitOptions {
                    all: true,
                    signoff: true,
                    ..Default::default()
                }
            ))
        );
    }
}
