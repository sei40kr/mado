//! What the git backend asks git to do, in git's vocabulary. The app builds
//! these from what is at point and what the menus chose; only `cli` spells
//! them as command lines.
//!
//! Free text from the minibuffer becomes a value object here (`Rev`, `Name`,
//! ...), which rejects what git would read as an option. Repository paths
//! read from git's own output stay `String`s: they always follow `--`.

use std::fmt;
use std::num::NonZeroUsize;

use super::todo::TodoEntry;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(String);

/// Trim `s` and refuse what git cannot take as one positional argument:
/// nothing at all, a leading `-` (an option), and, unless `spaces`, blanks.
fn checked(what: &str, s: &str, spaces: bool) -> Result<String, Invalid> {
    let s = s.trim();
    if s.is_empty() {
        return Err(Invalid(format!("{what} must not be empty")));
    }
    if s.starts_with('-') {
        return Err(Invalid(format!("{what} must not start with '-'")));
    }
    if s.chars()
        .any(|c| c.is_control() || (!spaces && c.is_whitespace()))
    {
        return Err(Invalid(format!("{what} must be one word")));
    }
    Ok(s.to_string())
}

macro_rules! value {
    ($(#[$doc:meta])* $name:ident, $what:literal, spaces: $spaces:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn parse(s: &str) -> Result<Self, Invalid> {
                checked($what, s, $spaces).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

value!(
    /// Any revision git resolves: a branch, tag, hash, `stash@{0}`, `HEAD~2`.
    Rev, "revision", spaces: false
);
value!(
    /// A branch, tag or remote name.
    Name, "name", spaces: false
);
value!(
    /// A push or fetch refspec (`src:dst`, `:`).
    Refspec, "refspec", spaces: false
);
value!(
    /// A filesystem path or URL the user typed (a new worktree, a submodule).
    Location, "path", spaces: true
);
value!(
    /// A merge strategy (`ort`, `ours`, ...).
    Strategy, "strategy", spaces: false
);
value!(
    /// A diff algorithm for `-Xdiff-algorithm`.
    DiffAlgorithm, "diff algorithm", spaces: false
);
value!(
    /// A GPG key id to sign with.
    KeyId, "key id", spaces: false
);

/// A new branch's name, refused where `git check-ref-format --branch`
/// would refuse it, so a bad name is caught as it is typed.
pub fn branch_name(s: &str) -> Result<Name, Invalid> {
    let name = Name::parse(s)?;
    let s = name.as_str();
    let cannot = |what: &str| Err(Invalid(format!("a branch name cannot {what}")));
    if let Some(c) = s.chars().find(|c| "~^:?*[\\".contains(*c)) {
        return cannot(&format!("contain '{c}'"));
    }
    for bad in ["..", "@{", "//"] {
        if s.contains(bad) {
            return cannot(&format!("contain '{bad}'"));
        }
    }
    if s == "HEAD" {
        return cannot("be 'HEAD'");
    }
    if s.starts_with('/') || s.ends_with('/') {
        return cannot("start or end with '/'");
    }
    if s.ends_with('.') {
        return cannot("end with '.'");
    }
    for part in s.split('/') {
        if part.starts_with('.') {
            return cannot("have a part starting with '.'");
        }
        if part.ends_with(".lock") {
            return cannot("have a part ending with '.lock'");
        }
    }
    Ok(name)
}

impl Rev {
    pub fn head() -> Self {
        Self("HEAD".into())
    }

    /// The first parent of this revision.
    pub fn parent(&self) -> Self {
        Self(format!("{}^", self.0))
    }

    pub fn stash(index: usize) -> Self {
        Self(format!("stash@{{{index}}}"))
    }
}

impl From<&Name> for Rev {
    fn from(name: &Name) -> Self {
        Self(name.0.clone())
    }
}

impl Refspec {
    /// `src:dst`; a valid `Name` never starts with `-`.
    pub fn map(src: &Name, dst: &str) -> Self {
        Self(format!("{src}:{dst}"))
    }

    pub fn name(name: &Name) -> Self {
        Self(name.0.clone())
    }

    /// `:`, git's "matching branches".
    pub fn matching() -> Self {
        Self(":".into())
    }

    /// A leading `+` makes git push it with `--force`.
    pub fn forces(&self) -> bool {
        self.0.starts_with('+')
    }
}

/// Paths to act on: all of them, or the listed ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pathspec {
    All,
    Paths(Vec<String>),
}

/// One mutation. `cli` turns each into one or more git command lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Stage(Vec<String>),
    /// Stage every change to a tracked file.
    StageTracked,
    /// `unborn` (no commit yet) drops the paths from the index instead of
    /// restoring them from HEAD.
    Unstage {
        paths: Pathspec,
        unborn: bool,
    },
    /// Apply a patch built from the diff at point.
    Apply {
        patch: String,
        to: ApplyTo,
        reverse: bool,
    },
    /// Throw away unstaged changes.
    DiscardUnstaged(Pathspec),
    /// Throw away staged and unstaged changes to these paths.
    DiscardStaged(Vec<String>),
    /// Delete untracked files and directories.
    Clean(Vec<String>),
    Commit(Commit),
    /// Check out a branch, or detach at a revision.
    Checkout(Rev),
    CreateBranch {
        name: Name,
        start: Option<Rev>,
        checkout: bool,
    },
    RenameBranch {
        from: Name,
        to: Name,
    },
    /// Point a branch that is not checked out at `to`.
    ResetBranch {
        branch: Name,
        to: Rev,
    },
    DeleteBranch {
        name: Name,
        force: bool,
    },
    Merge(Merge),
    Rebase(Rebase),
    CherryPick(CherryPick),
    Revert(Revert),
    /// Continue, skip or abort the operation git stopped in.
    Sequencer(Sequencer, SequencerStep),
    /// Abandon the merge in progress; committing concludes it.
    MergeAbort,
    /// Rewrite the todo of the rebase in progress: with a prepared plan, or
    /// in `$EDITOR`.
    EditTodo(Option<Vec<TodoEntry>>),
    Reset {
        mode: ResetMode,
        to: Rev,
    },
    Stash(StashOp),
    Tag(TagOp),
    Remote(RemoteOp),
    Push(Push),
    Pull(Pull),
    Fetch(Fetch),
    Submodule(SubmoduleOp),
    Worktree(WorktreeOp),
    /// Set a config variable; `None` unsets it.
    SetVariable(Variable, Option<String>),
    /// Run in order, stopping at the first failure.
    Seq(Vec<Op>),
}

impl Op {
    /// Whether it throws away working-copy changes no commit holds.
    pub fn discards(&self) -> bool {
        matches!(
            self,
            Op::DiscardUnstaged(_)
                | Op::DiscardStaged(_)
                | Op::Clean(_)
                | Op::Apply {
                    to: ApplyTo::Worktree,
                    reverse: true,
                    ..
                }
                | Op::Reset {
                    mode: ResetMode::Hard | ResetMode::Worktree,
                    ..
                }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyTo {
    Index,
    Worktree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub kind: CommitKind,
    pub options: CommitOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitKind {
    New,
    Amend,
    /// Amend, keeping the message.
    Extend,
    /// A `fixup!` commit for the target.
    Fixup(Rev),
    /// A `squash!` commit for the target, committed without a message edit.
    Squash(Rev),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommitOptions {
    pub all: bool,
    pub allow_empty: bool,
    pub no_verify: bool,
    pub signoff: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub rev: Rev,
    pub kind: MergeKind,
    pub options: MergeOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeKind {
    /// Commit with the generated message.
    Commit,
    /// Commit after editing the message.
    Edit,
    /// Stop before committing; forces a real merge so HEAD stays.
    NoCommit,
    /// Squash the changes onto the worktree and index, no merge commit.
    Squash,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeOptions {
    pub ff: FastForward,
    pub diff_algorithm: Option<DiffAlgorithm>,
    pub gpg_sign: Option<KeyId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FastForward {
    #[default]
    Allow,
    Only,
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebase {
    pub onto: RebaseOnto,
    pub options: RebaseOptions,
    pub plan: Plan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseOnto {
    /// Replay the commits not on `upstream` onto it.
    Upstream(Rev),
    /// Replay the commits after `after` onto `onto`.
    Subset { onto: Rev, after: Rev },
    /// Replay every commit, the root included.
    Root,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RebaseOptions {
    pub keep_empty: bool,
    pub committer_date_is_author_date: bool,
    pub ignore_date: bool,
    pub autosquash: bool,
    pub autostash: bool,
    pub no_verify: bool,
}

/// How an interactive rebase gets its todo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Not interactive.
    None,
    /// Interactive, accepting the todo git generates.
    Generated,
    /// Interactive, replacing the todo with this plan.
    Prepared(Vec<TodoEntry>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sequencer {
    Rebase,
    CherryPick,
    Revert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequencerStep {
    Continue,
    Skip,
    Abort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CherryPick {
    pub rev: Rev,
    /// `false` applies the changes without committing.
    pub commit: bool,
    pub options: CherryPickOptions,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CherryPickOptions {
    pub mainline: Option<NonZeroUsize>,
    pub strategy: Option<Strategy>,
    pub ff: bool,
    /// Reference the picked commit in the message (`-x`).
    pub reference: bool,
    pub edit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revert {
    pub rev: Rev,
    /// `false` reverts onto the worktree and index without committing.
    pub commit: bool,
    pub options: RevertOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevertOptions {
    pub mainline: Option<NonZeroUsize>,
    pub strategy: Option<Strategy>,
    /// Edit the message; otherwise commit git's.
    pub edit: bool,
}

impl Default for RevertOptions {
    fn default() -> Self {
        Self {
            mainline: None,
            strategy: None,
            edit: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    /// HEAD and index.
    Mixed,
    /// HEAD only.
    Soft,
    /// HEAD, index and worktree.
    Hard,
    /// HEAD and index, keeping uncommitted changes.
    Keep,
    /// The index only.
    Index,
    /// The worktree only.
    Worktree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashOp {
    Push {
        what: StashWhat,
        untracked: Untracked,
    },
    Apply(usize),
    Pop(usize),
    Drop(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashWhat {
    /// Index and worktree.
    Both,
    /// Staged changes only; untracked files are never staged.
    Index,
    /// Everything, leaving the index applied.
    KeepIndex,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Untracked {
    #[default]
    Leave,
    Include,
    /// Untracked and ignored files.
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagOp {
    Create {
        name: Name,
        rev: Rev,
        options: TagOptions,
    },
    Delete(Name),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagOptions {
    pub force: bool,
    pub edit: bool,
    pub annotate: bool,
    pub sign: bool,
    pub local_user: Option<KeyId>,
}

impl TagOptions {
    /// Whether git stops in `$EDITOR` for a tag message.
    pub fn needs_message(&self) -> bool {
        self.edit || self.annotate || self.sign || self.local_user.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteOp {
    Add {
        name: Name,
        url: Location,
        fetch: bool,
    },
    Rename {
        from: Name,
        to: Name,
    },
    Remove(Name),
    /// Delete its stale remote-tracking branches.
    Prune(Name),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub remote: Name,
    pub refspecs: Vec<Refspec>,
    pub options: PushOptions,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PushOptions {
    pub force_with_lease: bool,
    pub force: bool,
    pub no_verify: bool,
    pub dry_run: bool,
    pub tags: bool,
    pub follow_tags: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub remote: Name,
    pub branch: Name,
    pub options: PullOptions,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PullOptions {
    pub mode: PullMode,
    pub force: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PullMode {
    #[default]
    Default,
    FfOnly,
    Rebase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub from: FetchFrom,
    pub refspec: Option<Refspec>,
    pub options: FetchOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchFrom {
    Remote(Name),
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchOptions {
    pub prune: bool,
    pub tags: bool,
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmoduleOp {
    Add {
        url: Location,
        path: Option<Location>,
        force: bool,
    },
    /// Register the submodules in `.git/config`.
    Register,
    /// Register and clone the missing ones.
    Populate {
        recursive: bool,
        force: bool,
    },
    /// Check out the recorded commits.
    Update {
        recursive: bool,
        no_fetch: bool,
        force: bool,
    },
    /// Copy the recorded URLs into `.git/config`.
    Sync {
        recursive: bool,
    },
    Unpopulate {
        path: String,
        force: bool,
    },
    /// Unpopulate, then remove it from the index and `.gitmodules`.
    Remove(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeOp {
    Add {
        path: Location,
        branch: Rev,
        force: bool,
    },
    /// Create `name` at `start` and check it out in a new worktree.
    AddBranch {
        name: Name,
        path: Location,
        start: Rev,
        force: bool,
    },
    Move {
        from: String,
        to: Location,
        force: bool,
    },
    Remove {
        path: String,
        force: bool,
    },
}

/// A git config variable the menus show and edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Variable {
    Branch(Name, BranchVar),
    Remote(Name, RemoteVar),
    PullRebase,
    RemotePushDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BranchVar {
    Description,
    /// Stands for `.remote` and `.merge` together, set through
    /// `branch --set-upstream-to`.
    Upstream,
    Rebase,
    PushRemote,
    Remote,
    Merge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RemoteVar {
    Url,
    Fetch,
    PushUrl,
    Push,
    TagOpt,
    FollowRemoteHead,
}

impl BranchVar {
    fn word(self) -> &'static str {
        match self {
            BranchVar::Description => "description",
            BranchVar::Upstream => "upstream",
            BranchVar::Rebase => "rebase",
            BranchVar::PushRemote => "pushRemote",
            BranchVar::Remote => "remote",
            BranchVar::Merge => "merge",
        }
    }
}

impl RemoteVar {
    fn word(self) -> &'static str {
        match self {
            RemoteVar::Url => "url",
            RemoteVar::Fetch => "fetch",
            RemoteVar::PushUrl => "pushurl",
            RemoteVar::Push => "push",
            RemoteVar::TagOpt => "tagOpt",
            RemoteVar::FollowRemoteHead => "followRemoteHEAD",
        }
    }
}

impl Variable {
    /// The config key, as git and the menus name it.
    pub fn key(&self) -> String {
        match self {
            Variable::Branch(name, var) => format!("branch.{name}.{}", var.word()),
            Variable::Remote(name, var) => format!("remote.{name}.{}", var.word()),
            Variable::PullRebase => "pull.rebase".into(),
            Variable::RemotePushDefault => "remote.pushDefault".into(),
        }
    }
}

/// What a log buffer shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogQuery {
    pub revs: LogRevs,
    pub options: LogOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogRevs {
    Revs(Vec<Rev>),
    LocalBranches,
    AllBranches,
    All,
    Reflog(Rev),
}

/// How many commits a log buffer reads unless told otherwise (Magit's).
pub const LOG_LIMIT: usize = 256;

/// Log filters. The free-text ones go to git as one `--opt=value` argument
/// each, so they need no checking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogOptions {
    /// `None` reads `LOG_LIMIT`.
    pub limit: Option<NonZeroUsize>,
    pub author: Option<String>,
    pub grep: Option<String>,
    /// Commits whose diff matches this regex (`-G`).
    pub changes: Option<String>,
    /// Commits that change the number of occurrences (`-S`).
    pub occurrences: Option<String>,
    /// Trace the evolution of a line range (`-L`).
    pub lines: Option<String>,
    pub simplify_by_decoration: bool,
}

impl LogOptions {
    /// How many commits the log reads.
    pub fn limit(&self) -> usize {
        self.limit.map_or(LOG_LIMIT, NonZeroUsize::get)
    }
}

/// A name list the pickers offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// Local and remote-tracking branches.
    Branches,
    LocalBranches,
    RemoteBranches,
    Tags,
    Remotes,
    Submodules,
    /// Linked worktrees, the main one excluded.
    LinkedWorktrees,
    /// Recent commit authors, `Name <email>`.
    RecentAuthors,
    /// Secret GPG keys, `KEYID uid`.
    SigningKeys,
}

/// A one-line question for `rev-parse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevQuery {
    /// The full id `rev` resolves to, if it resolves.
    Verify(Rev),
    Short(Rev),
    /// The upstream of a branch (`HEAD` for the current one).
    Upstream(Rev),
    /// Where the current branch pushes to.
    Push,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_refuse_options_and_blanks() {
        assert_eq!(Rev::parse(" main ").unwrap().as_str(), "main");
        assert!(Rev::parse("").is_err());
        assert!(Rev::parse("--all").is_err());
        assert!(Name::parse("a b").is_err());
        assert_eq!(Location::parse("../a dir").unwrap().as_str(), "../a dir");
        assert!(Location::parse("-x").is_err());
    }

    #[test]
    fn branch_names_follow_check_ref_format() {
        // `@` alone is only refused as a whole refname, not after refs/heads/.
        for ok in ["feat/x", "fix-1.2", "a.b/c", "Ünïcode", "x@y", "v1", "@"] {
            assert_eq!(branch_name(ok).map(|n| n.to_string()), Ok(ok.to_string()));
        }
        for (bad, why) in [
            ("a..b", "contain '..'"),
            ("a~1", "contain '~'"),
            ("a^", "contain '^'"),
            ("a:b", "contain ':'"),
            ("a?", "contain '?'"),
            ("a*", "contain '*'"),
            ("a[b", "contain '['"),
            ("a\\b", "contain '\\'"),
            ("a@{1}", "contain '@{'"),
            ("a//b", "contain '//'"),
            ("HEAD", "be 'HEAD'"),
            ("/a", "start or end with '/'"),
            ("a/", "start or end with '/'"),
            ("a.", "end with '.'"),
            (".a", "have a part starting with '.'"),
            ("a/.b", "have a part starting with '.'"),
            ("a.lock", "have a part ending with '.lock'"),
            ("a.lock/b", "have a part ending with '.lock'"),
        ] {
            let err = branch_name(bad).unwrap_err().to_string();
            assert_eq!(err, format!("a branch name cannot {why}"), "{bad}");
        }
        // What `Name` already refuses.
        assert!(branch_name("-x").is_err());
        assert!(branch_name("a b").is_err());
        assert!(branch_name("").is_err());
    }

    #[test]
    fn variable_keys() {
        let main = Name::parse("main").unwrap();
        assert_eq!(
            Variable::Branch(main.clone(), BranchVar::PushRemote).key(),
            "branch.main.pushRemote"
        );
        assert_eq!(
            Variable::Remote(main, RemoteVar::FollowRemoteHead).key(),
            "remote.main.followRemoteHEAD"
        );
        assert_eq!(Variable::PullRebase.key(), "pull.rebase");
    }
}
