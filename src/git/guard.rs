//! The guard (ADR 0002): in a colocated repository jj owns HEAD and the
//! refs, so git operations that would break jj's view of the repository do
//! not run. This module is the policy and its vocabulary; the git app asks
//! it for a verdict before it runs anything.

/// How strictly the guard holds (`[git.colocated] guard`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Level {
    /// Guarded operations do not run.
    #[default]
    Strict,
    /// Guarded operations run, with a warning.
    Warn,
    /// No guard.
    Off,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Strict, Level::Warn, Level::Off];

    pub fn name(self) -> &'static str {
        match self {
            Level::Strict => "strict",
            Level::Warn => "warn",
            Level::Off => "off",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }
}

/// A git operation that moves HEAD, rewrites commits jj tracks or edits
/// refs jj owns; its name is what `allow = [...]` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Guarded {
    Commit,
    Checkout,
    BranchRename,
    BranchDelete,
    BranchReset,
    Rebase,
    Merge,
    Pull,
    CherryPick,
    Revert,
    Reset,
    Stash,
    ForcePush,
    TagDelete,
    Worktree,
    Submodule,
}

impl Guarded {
    pub const ALL: [Guarded; 16] = [
        Guarded::Commit,
        Guarded::Checkout,
        Guarded::BranchRename,
        Guarded::BranchDelete,
        Guarded::BranchReset,
        Guarded::Rebase,
        Guarded::Merge,
        Guarded::Pull,
        Guarded::CherryPick,
        Guarded::Revert,
        Guarded::Reset,
        Guarded::Stash,
        Guarded::ForcePush,
        Guarded::TagDelete,
        Guarded::Worktree,
        Guarded::Submodule,
    ];

    /// The name `allow = [...]` takes.
    pub fn name(self) -> &'static str {
        self.row().0
    }

    /// What the operation is, as git calls it.
    pub fn what(self) -> &'static str {
        self.row().1
    }

    /// The jj operation to use instead.
    pub fn instead(self) -> &'static str {
        self.row().2
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.name() == name)
    }

    fn row(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Guarded::Commit => ("commit", "git commit", "jj commit / squash / describe"),
            Guarded::Checkout => ("checkout", "git checkout", "jj new / jj edit"),
            Guarded::BranchRename => ("branch-rename", "git branch rename", "jj bookmark rename"),
            Guarded::BranchDelete => ("branch-delete", "git branch delete", "jj bookmark delete"),
            Guarded::BranchReset => (
                "branch-reset",
                "git branch reset",
                "jj bookmark set -r <rev>",
            ),
            Guarded::Rebase => ("rebase", "git rebase", "jj rebase"),
            Guarded::Merge => ("merge", "git merge", "jj new A B"),
            Guarded::Pull => ("pull", "git pull", "jj git fetch, then jj rebase"),
            Guarded::CherryPick => ("cherry-pick", "git cherry-pick", "jj duplicate"),
            Guarded::Revert => ("revert", "git revert", "jj revert"),
            Guarded::Reset => ("reset", "git reset", "jj restore / abandon / op restore"),
            Guarded::Stash => ("stash", "git stash", "jj new (park the change)"),
            Guarded::ForcePush => ("force-push", "git push --force", "jj git push"),
            Guarded::TagDelete => ("tag-delete", "git tag delete", "jj tag delete"),
            Guarded::Worktree => ("worktree", "git worktree", "jj workspace"),
            Guarded::Submodule => ("submodule", "git submodule", "not supported by jj"),
        }
    }
}

/// The guard as configured.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub level: Level,
    /// Operations opted back in.
    pub allow: Vec<Guarded>,
}
