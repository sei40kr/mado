//! The guard (ADR 0002): in a colocated repository jj owns HEAD and the
//! refs, so git operations that would break jj's view of the repository do
//! not run. This module is the policy and its vocabulary; the git app asks
//! it for a verdict before it runs anything.

use std::fmt::Write as _;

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

/// What running an operation does to the repository, as the guard sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Reads, or opens a view.
    Read,
    /// Writes something jj does not track (the index, config, new refs, a
    /// fetch, a plain push).
    Write,
    /// Throws away working-copy changes; jj snapshots them first.
    Discard,
    /// Would break jj's view of the repository.
    Breaks(Guarded),
}

/// Why the guard stepped in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Breaks(Guarded),
    /// `@` or `@-` has conflicts, which git tools misread.
    Conflicts,
}

impl Reason {
    /// "git rebase", or what the conflict lock stops.
    pub fn what(self) -> &'static str {
        match self {
            Reason::Breaks(g) => g.what(),
            Reason::Conflicts => "git (jj has conflicts)",
        }
    }

    pub fn instead(self) -> &'static str {
        match self {
            Reason::Breaks(g) => g.instead(),
            Reason::Conflicts => "jj resolve",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Run,
    /// Runs, with a warning (`guard = "warn"`).
    Warn(Reason),
    Block(Reason),
}

impl Policy {
    /// What the guard says to an operation with `effect`, while `@` or `@-`
    /// is `conflicted` or not.
    pub fn verdict(&self, effect: Effect, conflicted: bool) -> Verdict {
        let reason = match effect {
            Effect::Read => return Verdict::Run,
            _ if conflicted => Reason::Conflicts,
            Effect::Write | Effect::Discard => return Verdict::Run,
            Effect::Breaks(g) if self.allow.contains(&g) => return Verdict::Run,
            Effect::Breaks(g) => Reason::Breaks(g),
        };
        match self.level {
            Level::Strict => Verdict::Block(reason),
            Level::Warn => Verdict::Warn(reason),
            Level::Off => Verdict::Run,
        }
    }
}

/// jj's side of a colocated repository, as the git backend needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JjState {
    /// `@`'s change id, and how many of its characters are its shortest
    /// unique prefix.
    pub change: String,
    pub change_prefix: usize,
    /// `@`'s description's first line.
    pub subject: String,
    /// `@-`'s commit id (the first parent's, after a merge).
    pub parent: String,
    /// `@` or `@-` has conflicts.
    pub conflicted: bool,
}

/// jj, as the git backend reaches it in a colocated repository; the session
/// implements it over the jj port.
pub trait JjSide: Send + Sync {
    fn state(&self) -> Result<JjState, String>;
    /// Record the working copy, so `jj undo` can bring back what a discard
    /// throws away.
    fn snapshot(&self) -> Result<(), String>;
}

/// `mado guard`: the policy as configured, from `config` (the config
/// file's path, for the header).
pub fn report(policy: &Policy, config: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "git backend in a colocated jj repo · policy {} ({config})",
        policy.level.name()
    );
    if policy.level == Level::Off {
        let _ = writeln!(out, "\nThe guard is off: every git operation runs.");
        return out;
    }
    let row = |out: &mut String, name: &str, what: &str, then: &str| {
        let _ = writeln!(out, "  {name:<14}{what:<22}{then}");
    };
    let _ = writeln!(out, "\n✓ allowed: touches nothing jj tracks");
    for (what, why) in [
        ("reading", "status, diff, log, show, refs, process log"),
        ("stage, unstage", "the index is invisible to jj"),
        ("fetch", "remote refs come in as remote bookmarks"),
        ("push", "without --force: publishes what jj exported"),
        ("tag create", "imported as a jj tag"),
        ("branch create", "imported as a jj bookmark"),
    ] {
        row(&mut out, "", what, why);
    }
    for g in &policy.allow {
        row(&mut out, g.name(), g.what(), "allowed by config");
    }
    let _ = writeln!(
        out,
        "\n◐ allowed, snapshot first: jj records the working copy, so jj undo brings it back"
    );
    row(
        &mut out,
        "",
        "discard",
        "hunk, file, untracked, reset worktree",
    );
    let blocked: Vec<Guarded> = Guarded::ALL
        .into_iter()
        .filter(|g| !policy.allow.contains(g))
        .collect();
    let (mark, verb) = match policy.level {
        Level::Strict => ("✗", "blocked"),
        _ => ("⚠", "runs with a warning"),
    };
    let _ = writeln!(
        out,
        "\n{mark} {verb}: moves HEAD, rewrites commits, or edits refs jj owns"
    );
    for g in blocked {
        row(&mut out, g.name(), g.what(), &format!("→ {}", g.instead()));
    }
    let _ = writeln!(
        out,
        "\n{mark} all but reading, {verb}: while @ or @- has conflicts (git tools misread them)"
    );
    let _ = writeln!(
        out,
        "\nOverride in [git.colocated]:\n  guard = \"strict\"   # \"strict\" | \"warn\" (runs it, with a warning toast) | \"off\"\n  allow = [\"commit\"] # opt single operations back in, by the names above"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(level: Level, allow: &[Guarded]) -> Policy {
        Policy {
            level,
            allow: allow.to_vec(),
        }
    }

    #[test]
    fn verdicts() {
        let strict = policy(Level::Strict, &[Guarded::Commit]);
        let rebase = Effect::Breaks(Guarded::Rebase);
        assert_eq!(strict.verdict(Effect::Read, true), Verdict::Run);
        assert_eq!(strict.verdict(Effect::Write, false), Verdict::Run);
        assert_eq!(strict.verdict(Effect::Discard, false), Verdict::Run);
        assert_eq!(
            strict.verdict(rebase, false),
            Verdict::Block(Reason::Breaks(Guarded::Rebase))
        );
        // `allow` opts an operation back in, but not past the conflict lock.
        assert_eq!(
            strict.verdict(Effect::Breaks(Guarded::Commit), false),
            Verdict::Run
        );
        assert_eq!(
            strict.verdict(Effect::Breaks(Guarded::Commit), true),
            Verdict::Block(Reason::Conflicts)
        );
        assert_eq!(
            strict.verdict(Effect::Write, true),
            Verdict::Block(Reason::Conflicts)
        );
        let warn = policy(Level::Warn, &[]);
        assert_eq!(
            warn.verdict(rebase, false),
            Verdict::Warn(Reason::Breaks(Guarded::Rebase))
        );
        assert_eq!(policy(Level::Off, &[]).verdict(rebase, true), Verdict::Run);
    }

    #[test]
    fn report_strict_with_an_allowed_operation() {
        insta::assert_snapshot!(report(
            &policy(Level::Strict, &[Guarded::Commit]),
            "~/.config/mado/config.toml"
        ));
    }

    #[test]
    fn report_off() {
        insta::assert_snapshot!(report(&policy(Level::Off, &[]), "defaults"));
    }
}
