//! The jj backend's transient menus, over the kernel's engine
//! (`ui::transient`). Each menu is pure data over a typed set of choices
//! (`S`), the jj-vocabulary options its actions need; an action turns the
//! current `S` into a `TransientAction`. No CLI flag survives past this
//! module — the labels that look like flags are display text, as in Magit.

use std::num::NonZeroUsize;

use crate::jj::app::command::Menu;
use crate::jj::op::{
    Author, Checkout, Deletions, Destination, DiffFormat, DiffTool, EmptiedCommits, EmptiedSource,
    Fetch, Fileset, Invalid, MetaeditOptions, Placement, PushOptions, RebaseKind,
    RestoreDescendants, Revset, RunMode, Signature, SquashDescription, SquashOptions, Whitespace,
};
use crate::ui::transient::{self, OpenMenu, TransientState};

pub type Item<S> = transient::Item<S, TransientAction>;
pub type Group<S> = transient::Group<S, TransientAction>;
pub type MenuDef<S> = transient::MenuDef<S, TransientAction>;
pub type TransientResult = transient::TransientResult<TransientAction>;

/// What an action asks for, minus whatever depends on the cursor (the
/// revision at point, a picked bookmark), which the receiver supplies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransientAction {
    Describe(Author),
    Commit(Author),
    New(Placement, Checkout),
    Squash(SquashChoices),
    /// Squash into the revision at point.
    SquashInto(SquashChoices),
    Rebase(RebaseKind, EmptiedCommits),
    BookmarkCreate,
    BookmarkSet,
    BookmarkDelete,
    BookmarkRename,
    BookmarkTrack,
    BookmarkUntrack,
    BookmarkForget,
    TagCreate,
    TagMove,
    TagDelete,
    TagList,
    WorkspaceAdd,
    WorkspaceForget,
    WorkspaceRename,
    WorkspaceUpdateStale,
    WorkspaceCopyRoot,
    /// Push every tracked bookmark.
    Push(PushOptions),
    /// Push a picked bookmark.
    PushBookmark(PushOptions),
    /// Push the change at point under an auto-created bookmark.
    PushChange(PushOptions),
    Fetch(Fetch),
    LogDefault(Option<NonZeroUsize>),
    LogAll(Option<NonZeroUsize>),
    LogRevset(Option<NonZeroUsize>),
    Restore(RestoreChoices),
    /// Undo the changes in the revision at point.
    RestoreChangesIn(RestoreChoices),
    Diff(DiffChoices),
    Revert(RevertChoices),
    Metaedit(MetaeditChoices),
}

fn flip_author(a: &mut Author) {
    *a = match a {
        Author::Keep => Author::ResetToCurrentUser,
        Author::ResetToCurrentUser => Author::Keep,
    };
}

const RESET_AUTHOR: Item<Author> = Item::Switch {
    key: "-a",
    label: "--reset-author",
    desc: "Reset the author to yourself",
    toggle: flip_author,
    is_on: |a| *a == Author::ResetToCurrentUser,
};

pub static DESCRIBE: MenuDef<Author> = MenuDef {
    title: "Describe",
    groups: &[
        Group {
            title: "Arguments",
            items: &[RESET_AUTHOR],
        },
        Group {
            title: "Actions",
            items: &[Item::Action {
                key: "c",
                desc: "Describe the revision at point",
                build: |a| TransientAction::Describe(*a),
            }],
        },
    ],
};

pub static COMMIT: MenuDef<Author> = MenuDef {
    title: "Commit",
    groups: &[
        Group {
            title: "Arguments",
            items: &[RESET_AUTHOR],
        },
        Group {
            title: "Actions",
            items: &[Item::Action {
                key: "c",
                desc: "Commit the working copy (describe + new)",
                build: |a| TransientAction::Commit(*a),
            }],
        },
    ],
};

pub static NEW: MenuDef<Checkout> = MenuDef {
    title: "New change",
    groups: &[
        Group {
            title: "Arguments",
            items: &[Item::Switch {
                key: "-E",
                label: "--no-edit",
                desc: "Do not switch to the new change",
                toggle: |c| {
                    *c = match c {
                        Checkout::MoveWorkingCopy => Checkout::StayPut,
                        Checkout::StayPut => Checkout::MoveWorkingCopy,
                    }
                },
                is_on: |c| *c == Checkout::StayPut,
            }],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "o",
                    desc: "New child of the revision at point",
                    build: |c| TransientAction::New(Placement::ChildOf, *c),
                },
                Item::Action {
                    key: "a",
                    desc: "Insert after the revision at point",
                    build: |c| TransientAction::New(Placement::After, *c),
                },
                Item::Action {
                    key: "b",
                    desc: "Insert before the revision at point",
                    build: |c| TransientAction::New(Placement::Before, *c),
                },
            ],
        },
    ],
};

/// `--onto` / `--insert-after` / `--insert-before`. `onto` excludes
/// `after`/`before`: setting one side clears the other, as jj rejects the
/// combination.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DestinationChoices {
    pub onto: Option<Revset>,
    pub after: Option<Revset>,
    pub before: Option<Revset>,
}

impl DestinationChoices {
    fn set_onto(&mut self, t: &str) -> Result<(), String> {
        self.onto = optional(t, Revset::parse)?;
        if self.onto.is_some() {
            self.after = None;
            self.before = None;
        }
        Ok(())
    }

    fn set_after(&mut self, t: &str) -> Result<(), String> {
        self.after = optional(t, Revset::parse)?;
        if self.after.is_some() {
            self.onto = None;
        }
        Ok(())
    }

    fn set_before(&mut self, t: &str) -> Result<(), String> {
        self.before = optional(t, Revset::parse)?;
        if self.before.is_some() {
            self.onto = None;
        }
        Ok(())
    }

    pub fn get(&self) -> Option<Destination> {
        match (&self.onto, &self.after, &self.before) {
            (_, Some(after), Some(before)) => Some(Destination::Between {
                after: after.clone(),
                before: before.clone(),
            }),
            (_, Some(after), None) => Some(Destination::After(after.clone())),
            (_, None, Some(before)) => Some(Destination::Before(before.clone())),
            (Some(onto), None, None) => Some(Destination::Onto(onto.clone())),
            (None, None, None) => None,
        }
    }
}

macro_rules! destination_items {
    ($f:ident) => {
        [
            Item::Arg {
                key: "-o",
                label: "--onto",
                desc: "Place onto",
                set: |c, t| c.$f.set_onto(t),
                shown: |c| c.$f.onto.as_ref().map(ToString::to_string),
                revision: true,
            },
            Item::Arg {
                key: "-A",
                label: "--insert-after",
                desc: "Insert after",
                set: |c, t| c.$f.set_after(t),
                shown: |c| c.$f.after.as_ref().map(ToString::to_string),
                revision: true,
            },
            Item::Arg {
                key: "-B",
                label: "--insert-before",
                desc: "Insert before",
                set: |c, t| c.$f.set_before(t),
                shown: |c| c.$f.before.as_ref().map(ToString::to_string),
                revision: true,
            },
        ]
    };
}

/// The squash menu's choices. Unset `from`/`into`/destination squash
/// what is at point into its parent (see `app::ops::revise`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SquashChoices {
    pub from: Option<Revset>,
    pub into: Option<Revset>,
    pub destination: DestinationChoices,
    pub fileset: Option<Fileset>,
    pub interactive: bool,
    /// Implies interactive.
    pub tool: Option<DiffTool>,
    pub options: SquashOptions,
}

pub static SQUASH: MenuDef<SquashChoices> = MenuDef {
    title: "Squash",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-f",
                    label: "--from",
                    desc: "Squash from (default: revision at point)",
                    set: |c, t| {
                        c.from = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.from.as_ref().map(ToString::to_string),
                    revision: true,
                },
                Item::Arg {
                    key: "-t",
                    label: "--into",
                    desc: "Squash into (default: parent of --from)",
                    set: |c, t| {
                        c.into = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.into.as_ref().map(ToString::to_string),
                    revision: true,
                },
                Item::Switch {
                    key: "-i",
                    label: "--interactive",
                    desc: "Choose the changes in the diff editor",
                    toggle: |c| c.interactive = !c.interactive,
                    is_on: |c| c.interactive,
                },
                Item::Arg {
                    key: "=t",
                    label: "--tool",
                    desc: "Diff editor to use (implies --interactive)",
                    set: |c, t| {
                        c.tool = optional(t, DiffTool::parse)?;
                        Ok(())
                    },
                    shown: |c| c.tool.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "--",
                    label: "--",
                    desc: "Squash only these paths (fileset)",
                    set: |c, t| {
                        c.fileset = optional(t, Fileset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.fileset.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Switch {
                    key: "-k",
                    label: "--keep-emptied",
                    desc: "Keep the emptied source revision",
                    toggle: |c| {
                        c.options.emptied = match c.options.emptied {
                            EmptiedSource::Abandon => EmptiedSource::Keep,
                            EmptiedSource::Keep => EmptiedSource::Abandon,
                        }
                    },
                    is_on: |c| c.options.emptied == EmptiedSource::Keep,
                },
                Item::Switch {
                    key: "-u",
                    label: "--use-destination-message",
                    desc: "Keep the destination's description",
                    toggle: |c| {
                        c.options.description = match c.options.description {
                            SquashDescription::Combine => SquashDescription::UseDestination,
                            SquashDescription::UseDestination => SquashDescription::Combine,
                        }
                    },
                    is_on: |c| c.options.description == SquashDescription::UseDestination,
                },
            ],
        },
        Group {
            title: "Into a new revision",
            items: &destination_items!(destination),
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "s",
                    desc: "Squash (default: what is at point into its parent)",
                    build: |c| TransientAction::Squash(c.clone()),
                },
                Item::Action {
                    key: "t",
                    desc: "Squash --from (default: @) into the revision at point",
                    build: |c| TransientAction::SquashInto(c.clone()),
                },
            ],
        },
    ],
};

pub static REBASE: MenuDef<EmptiedCommits> = MenuDef {
    title: "Rebase",
    groups: &[
        Group {
            title: "Arguments",
            items: &[Item::Switch {
                key: "-e",
                label: "--skip-emptied",
                desc: "Abandon revisions that become empty",
                toggle: |e| {
                    *e = match e {
                        EmptiedCommits::Keep => EmptiedCommits::Skip,
                        EmptiedCommits::Skip => EmptiedCommits::Keep,
                    }
                },
                is_on: |e| *e == EmptiedCommits::Skip,
            }],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "r",
                    desc: "Rebase the revision at point",
                    build: |e| TransientAction::Rebase(RebaseKind::Revision, *e),
                },
                Item::Action {
                    key: "s",
                    desc: "Rebase the revision and its descendants",
                    build: |e| TransientAction::Rebase(RebaseKind::WithDescendants, *e),
                },
                Item::Action {
                    key: "b",
                    desc: "Rebase the whole branch",
                    build: |e| TransientAction::Rebase(RebaseKind::Branch, *e),
                },
            ],
        },
    ],
};

pub static BOOKMARK: MenuDef<()> = MenuDef {
    title: "Bookmark",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "c",
                desc: "Create at the revision at point",
                build: |_| TransientAction::BookmarkCreate,
            },
            Item::Action {
                key: "s",
                desc: "Set (move) to the revision at point",
                build: |_| TransientAction::BookmarkSet,
            },
            Item::Action {
                key: "d",
                desc: "Delete",
                build: |_| TransientAction::BookmarkDelete,
            },
            Item::Action {
                key: "r",
                desc: "Rename",
                build: |_| TransientAction::BookmarkRename,
            },
            Item::Action {
                key: "t",
                desc: "Track a remote bookmark",
                build: |_| TransientAction::BookmarkTrack,
            },
            Item::Action {
                key: "u",
                desc: "Untrack a remote bookmark",
                build: |_| TransientAction::BookmarkUntrack,
            },
            Item::Action {
                key: "f",
                desc: "Forget (local and remote refs)",
                build: |_| TransientAction::BookmarkForget,
            },
        ],
    }],
};

pub static TAG: MenuDef<()> = MenuDef {
    title: "Tag",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "l",
                desc: "List tagged revisions",
                build: |_| TransientAction::TagList,
            },
            Item::Action {
                key: "c",
                desc: "Create at the revision at point",
                build: |_| TransientAction::TagCreate,
            },
            Item::Action {
                key: "m",
                desc: "Move to the revision at point",
                build: |_| TransientAction::TagMove,
            },
            Item::Action {
                key: "d",
                desc: "Delete",
                build: |_| TransientAction::TagDelete,
            },
        ],
    }],
};

pub static WORKSPACE: MenuDef<()> = MenuDef {
    title: "Workspace",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "a",
                desc: "Add at a path",
                build: |_| TransientAction::WorkspaceAdd,
            },
            Item::Action {
                key: "f",
                desc: "Forget",
                build: |_| TransientAction::WorkspaceForget,
            },
            Item::Action {
                key: "n",
                desc: "Rename the current workspace",
                build: |_| TransientAction::WorkspaceRename,
            },
            Item::Action {
                key: "u",
                desc: "Update a stale working copy",
                build: |_| TransientAction::WorkspaceUpdateStale,
            },
            Item::Action {
                key: "r",
                desc: "Copy the root path",
                build: |_| TransientAction::WorkspaceCopyRoot,
            },
        ],
    }],
};

pub static PUSH: MenuDef<PushOptions> = MenuDef {
    title: "Push",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-d",
                    label: "--deleted",
                    desc: "Push deleted bookmarks",
                    toggle: |o| {
                        o.deletions = match o.deletions {
                            Deletions::Skip => Deletions::Propagate,
                            Deletions::Propagate => Deletions::Skip,
                        }
                    },
                    is_on: |o| o.deletions == Deletions::Propagate,
                },
                Item::Switch {
                    key: "-n",
                    label: "--dry-run",
                    desc: "Only show what would change",
                    toggle: |o| {
                        o.mode = match o.mode {
                            RunMode::Apply => RunMode::DryRun,
                            RunMode::DryRun => RunMode::Apply,
                        }
                    },
                    is_on: |o| o.mode == RunMode::DryRun,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "p",
                    desc: "Push all tracked bookmarks",
                    build: |o| TransientAction::Push(o.clone()),
                },
                Item::Action {
                    key: "b",
                    desc: "Push a bookmark",
                    build: |o| TransientAction::PushBookmark(o.clone()),
                },
                Item::Action {
                    key: "c",
                    desc: "Push the change at point (creates a bookmark)",
                    build: |o| TransientAction::PushChange(o.clone()),
                },
            ],
        },
    ],
};

pub static FETCH: MenuDef<()> = MenuDef {
    title: "Fetch",
    groups: &[Group {
        title: "Actions",
        items: &[
            Item::Action {
                key: "f",
                desc: "Fetch from the default remote",
                build: |_| TransientAction::Fetch(Fetch::DefaultRemote),
            },
            Item::Action {
                key: "a",
                desc: "Fetch from all remotes",
                build: |_| TransientAction::Fetch(Fetch::AllRemotes),
            },
        ],
    }],
};

/// The log menu's choices: an optional row limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogChoices {
    pub limit: Option<NonZeroUsize>,
}

pub static LOG: MenuDef<LogChoices> = MenuDef {
    title: "Log",
    groups: &[
        Group {
            title: "Arguments",
            items: &[Item::Arg {
                key: "-n",
                label: "-n",
                desc: "Limit number of revisions",
                set: |c, text| {
                    if text.is_empty() {
                        c.limit = None;
                        return Ok(());
                    }
                    c.limit = Some(
                        text.parse()
                            .map_err(|_| "limit must be a positive number".to_string())?,
                    );
                    Ok(())
                },
                shown: |c| c.limit.map(|n| n.to_string()),
                revision: false,
            }],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "l",
                    desc: "Log the default revset",
                    build: |c| TransientAction::LogDefault(c.limit),
                },
                Item::Action {
                    key: "a",
                    desc: "Log all revisions",
                    build: |c| TransientAction::LogAll(c.limit),
                },
                Item::Action {
                    key: "o",
                    desc: "Log another revset",
                    build: |c| TransientAction::LogRevset(c.limit),
                },
            ],
        },
    ],
};

/// Parse an `Arg` value into an optional choice; empty clears it.
fn optional<T>(text: &str, parse: fn(&str) -> Result<T, Invalid>) -> Result<Option<T>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    parse(text).map(Some).map_err(|e| e.to_string())
}

/// The restore menu's choices. `--changes-in` is an action, not an
/// argument, since it takes the revision at point.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreChoices {
    pub from: Option<Revset>,
    pub into: Option<Revset>,
    pub fileset: Option<Fileset>,
    pub descendants: RestoreDescendants,
    pub interactive: bool,
    /// Implies interactive.
    pub tool: Option<DiffTool>,
}

pub static RESTORE: MenuDef<RestoreChoices> = MenuDef {
    title: "Restore",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-f",
                    label: "--from",
                    desc: "Revision to restore from",
                    set: |c, t| {
                        c.from = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.from.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "-t",
                    label: "--into",
                    desc: "Revision to restore into",
                    set: |c, t| {
                        c.into = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.into.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Switch {
                    key: "-d",
                    label: "--restore-descendants",
                    desc: "Keep descendants' content, not their diffs",
                    toggle: |c| {
                        c.descendants = match c.descendants {
                            RestoreDescendants::KeepDiffs => RestoreDescendants::KeepContents,
                            RestoreDescendants::KeepContents => RestoreDescendants::KeepDiffs,
                        }
                    },
                    is_on: |c| c.descendants == RestoreDescendants::KeepContents,
                },
                Item::Switch {
                    key: "-i",
                    label: "--interactive",
                    desc: "Choose the changes in the diff editor",
                    toggle: |c| c.interactive = !c.interactive,
                    is_on: |c| c.interactive,
                },
                Item::Arg {
                    key: "=t",
                    label: "--tool",
                    desc: "Diff editor to use (implies --interactive)",
                    set: |c, t| {
                        c.tool = optional(t, DiffTool::parse)?;
                        Ok(())
                    },
                    shown: |c| c.tool.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "--",
                    label: "--",
                    desc: "Restore only these paths (fileset)",
                    set: |c, t| {
                        c.fileset = optional(t, Fileset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.fileset.as_ref().map(ToString::to_string),
                    revision: false,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "r",
                    desc: "Restore (default: @ from its parent)",
                    build: |c| TransientAction::Restore(c.clone()),
                },
                Item::Action {
                    key: "c",
                    desc: "Undo the changes in the revision at point",
                    build: |c| TransientAction::RestoreChangesIn(c.clone()),
                },
            ],
        },
    ],
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffChoices {
    pub revisions: Option<Revset>,
    pub from: Option<Revset>,
    pub to: Option<Revset>,
    pub fileset: Option<Fileset>,
    pub format: DiffFormat,
    pub context: Option<usize>,
    pub whitespace: Whitespace,
}

fn pick<T: Copy + Default + PartialEq>(field: &mut T, v: T) {
    *field = if *field == v { T::default() } else { v };
}

pub static DIFF: MenuDef<DiffChoices> = MenuDef {
    title: "Diff",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-r",
                    label: "--revisions",
                    desc: "Revisions to diff (default: revision at point)",
                    set: |c, t| {
                        c.revisions = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.revisions.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "-f",
                    label: "--from",
                    desc: "Show changes from this revision",
                    set: |c, t| {
                        c.from = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.from.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "-t",
                    label: "--to",
                    desc: "Show changes to this revision",
                    set: |c, t| {
                        c.to = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.to.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Arg {
                    key: "--",
                    label: "--",
                    desc: "Diff only these paths (fileset)",
                    set: |c, t| {
                        c.fileset = optional(t, Fileset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.fileset.as_ref().map(ToString::to_string),
                    revision: false,
                },
            ],
        },
        Group {
            title: "Format",
            items: &[
                Item::Switch {
                    key: "-g",
                    label: "--git",
                    desc: "Git format, one section per file",
                    toggle: |c| c.format = DiffFormat::Git,
                    is_on: |c| c.format == DiffFormat::Git,
                },
                Item::Switch {
                    key: "-W",
                    label: "--color-words",
                    desc: "Word-level diff",
                    toggle: |c| pick(&mut c.format, DiffFormat::ColorWords),
                    is_on: |c| c.format == DiffFormat::ColorWords,
                },
                Item::Switch {
                    key: "-S",
                    label: "--stat",
                    desc: "Histogram of changes",
                    toggle: |c| pick(&mut c.format, DiffFormat::Stat),
                    is_on: |c| c.format == DiffFormat::Stat,
                },
                Item::Switch {
                    key: "-s",
                    label: "--summary",
                    desc: "Changed paths only",
                    toggle: |c| pick(&mut c.format, DiffFormat::Summary),
                    is_on: |c| c.format == DiffFormat::Summary,
                },
                Item::Arg {
                    key: "-c",
                    label: "--context",
                    desc: "Lines of context",
                    set: |c, t| {
                        c.context = if t.is_empty() {
                            None
                        } else {
                            Some(t.parse().map_err(|_| format!("not a line count: {t}"))?)
                        };
                        Ok(())
                    },
                    shown: |c| c.context.map(|n| n.to_string()),
                    revision: false,
                },
                Item::Switch {
                    key: "-b",
                    label: "--ignore-space-change",
                    desc: "Ignore changes in amount of whitespace",
                    toggle: |c| pick(&mut c.whitespace, Whitespace::IgnoreChange),
                    is_on: |c| c.whitespace == Whitespace::IgnoreChange,
                },
                Item::Switch {
                    key: "-w",
                    label: "--ignore-all-space",
                    desc: "Ignore all whitespace",
                    toggle: |c| pick(&mut c.whitespace, Whitespace::IgnoreAll),
                    is_on: |c| c.whitespace == Whitespace::IgnoreAll,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[Item::Action {
                key: "d",
                desc: "Diff",
                build: |c| TransientAction::Diff(c.clone()),
            }],
        },
    ],
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevertChoices {
    pub revisions: Option<Revset>,
    pub destination: DestinationChoices,
}

pub static REVERT: MenuDef<RevertChoices> = MenuDef {
    title: "Revert",
    groups: &[
        Group {
            title: "Arguments",
            items: &[Item::Arg {
                key: "-r",
                label: "--revision",
                desc: "Revisions to revert (default: revision at point)",
                set: |c, t| {
                    c.revisions = optional(t, Revset::parse)?;
                    Ok(())
                },
                shown: |c| c.revisions.as_ref().map(ToString::to_string),
                revision: true,
            }],
        },
        Group {
            title: "Destination (default: onto @)",
            items: &destination_items!(destination),
        },
        Group {
            title: "Actions",
            items: &[Item::Action {
                key: "V",
                desc: "Revert",
                build: |c| TransientAction::Revert(c.clone()),
            }],
        },
    ],
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetaeditChoices {
    pub revisions: Option<Revset>,
    pub options: MetaeditOptions,
}

pub static METAEDIT: MenuDef<MetaeditChoices> = MenuDef {
    title: "Metaedit",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Arg {
                    key: "-r",
                    label: "--revisions",
                    desc: "Revisions to edit (default: revision at point)",
                    set: |c, t| {
                        c.revisions = optional(t, Revset::parse)?;
                        Ok(())
                    },
                    shown: |c| c.revisions.as_ref().map(ToString::to_string),
                    revision: true,
                },
                Item::Arg {
                    key: "-a",
                    label: "--author",
                    desc: "Set the author (Name <email>)",
                    set: |c, t| {
                        c.options.author = optional(t, Signature::parse)?;
                        Ok(())
                    },
                    shown: |c| c.options.author.as_ref().map(ToString::to_string),
                    revision: false,
                },
                Item::Switch {
                    key: "-u",
                    label: "--update-author",
                    desc: "Reset the author to yourself",
                    toggle: |c| c.options.update_author = !c.options.update_author,
                    is_on: |c| c.options.update_author,
                },
                Item::Switch {
                    key: "-t",
                    label: "--update-author-timestamp",
                    desc: "Set the author date to now",
                    toggle: |c| {
                        c.options.update_author_timestamp = !c.options.update_author_timestamp
                    },
                    is_on: |c| c.options.update_author_timestamp,
                },
                Item::Switch {
                    key: "-c",
                    label: "--update-change-id",
                    desc: "Generate a new change id",
                    toggle: |c| c.options.update_change_id = !c.options.update_change_id,
                    is_on: |c| c.options.update_change_id,
                },
                Item::Switch {
                    key: "-f",
                    label: "--force-rewrite",
                    desc: "Rewrite anyway, refreshing the committer",
                    toggle: |c| c.options.force_rewrite = !c.options.force_rewrite,
                    is_on: |c| c.options.force_rewrite,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[Item::Action {
                key: "m",
                desc: "Edit metadata",
                build: |c| TransientAction::Metaedit(c.clone()),
            }],
        },
    ],
};

/// Open a `Command::Transient(menu)`. A new menu adds one arm here and
/// nothing in `App::dispatch`.
pub fn open(menu: Menu) -> Box<dyn OpenMenu<TransientAction>> {
    match menu {
        Menu::Describe => Box::new(TransientState::new(&DESCRIBE)),
        Menu::Commit => Box::new(TransientState::new(&COMMIT)),
        Menu::New => Box::new(TransientState::new(&NEW)),
        Menu::Squash => Box::new(TransientState::new(&SQUASH)),
        Menu::Rebase => Box::new(TransientState::new(&REBASE)),
        Menu::Bookmark => Box::new(TransientState::new(&BOOKMARK)),
        Menu::Push => Box::new(TransientState::new(&PUSH)),
        Menu::Fetch => Box::new(TransientState::new(&FETCH)),
        Menu::Log => Box::new(TransientState::new(&LOG)),
        Menu::Restore => Box::new(TransientState::new(&RESTORE)),
        Menu::Diff => Box::new(TransientState::new(&DIFF)),
        Menu::Revert => Box::new(TransientState::new(&REVERT)),
        Menu::Metaedit => Box::new(TransientState::new(&METAEDIT)),
        Menu::Tag => Box::new(TransientState::new(&TAG)),
        Menu::Workspace => Box::new(TransientState::new(&WORKSPACE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::keymap::KeyPress;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn key(c: char) -> KeyPress {
        KeyPress::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn switch_key_is_a_two_key_sequence() {
        let mut st = TransientState::new(&SQUASH);
        assert_eq!(st.on_key(&key('-')), TransientResult::Consumed);
        assert_eq!(st.on_key(&key('k')), TransientResult::Consumed);
        assert_eq!(st.choices.options.emptied, EmptiedSource::Keep);
        // Toggling off again.
        st.on_key(&key('-'));
        st.on_key(&key('k'));
        assert_eq!(st.choices, SquashChoices::default());
    }

    #[test]
    fn action_carries_the_choices_made() {
        let mut st = TransientState::new(&SQUASH);
        st.on_key(&key('-'));
        st.on_key(&key('u'));
        assert_eq!(
            st.on_key(&key('s')),
            TransientResult::Invoke(TransientAction::Squash(SquashChoices {
                options: SquashOptions {
                    emptied: EmptiedSource::Abandon,
                    description: SquashDescription::UseDestination,
                },
                ..SquashChoices::default()
            }))
        );
    }

    #[test]
    fn diff_formats_are_exclusive() {
        let mut st = TransientState::new(&DIFF);
        for c in ['-', 'W', '-', 'S'] {
            st.on_key(&key(c));
        }
        assert_eq!(st.choices.format, DiffFormat::Stat);
        st.on_key(&key('-'));
        st.on_key(&key('S'));
        assert_eq!(st.choices.format, DiffFormat::Git);
    }

    #[test]
    fn value_arg_prompts_then_parses_into_the_choice() {
        let mut st = TransientState::new(&LOG);
        assert_eq!(st.on_key(&key('-')), TransientResult::Consumed);
        assert_eq!(
            st.on_key(&key('n')),
            TransientResult::Prompt {
                key: "-n",
                desc: "Limit number of revisions",
                revision: false,
            }
        );
        st.set_value("-n", "50").unwrap();
        assert_eq!(
            st.on_key(&key('l')),
            TransientResult::Invoke(TransientAction::LogDefault(NonZeroUsize::new(50)))
        );
    }

    #[test]
    fn bad_value_is_rejected_and_empty_clears() {
        let mut st = TransientState::new(&LOG);
        st.set_value("-n", "50").unwrap();
        assert!(st.set_value("-n", "lots").is_err());
        assert!(st.set_value("-n", "0").is_err());
        assert_eq!(st.choices.limit, NonZeroUsize::new(50));
        st.set_value("-n", "").unwrap();
        assert_eq!(st.choices.limit, None);
    }

    #[test]
    fn switch_and_action_sharing_a_letter_stay_distinct() {
        // NEW has both the "-E" switch prefix "-" and actions; the pending
        // prefix must keep two-key sequences separate from actions.
        let mut st = TransientState::new(&NEW);
        st.on_key(&key('-'));
        st.on_key(&key('E'));
        assert_eq!(st.choices, Checkout::StayPut);
        assert_eq!(
            st.on_key(&key('b')),
            TransientResult::Invoke(TransientAction::New(Placement::Before, Checkout::StayPut))
        );
    }

    #[test]
    fn onto_clears_insert_after_and_before() {
        let mut st = TransientState::new(&REVERT);
        st.set_value("-A", "a").unwrap();
        st.set_value("-B", "b").unwrap();
        st.set_value("-o", "main").unwrap();
        let d = &st.choices.destination;
        assert_eq!((&d.after, &d.before), (&None, &None));
    }

    #[test]
    fn insert_before_clears_onto() {
        let mut st = TransientState::new(&REVERT);
        st.set_value("-o", "main").unwrap();
        st.set_value("-B", "b").unwrap();
        assert_eq!(st.choices.destination.onto, None);
    }

    #[test]
    fn insert_after_and_before_make_between() {
        let mut st = TransientState::new(&REVERT);
        st.set_value("-B", "b").unwrap();
        st.set_value("-A", "a").unwrap();
        let r = |s| Revset::parse(s).unwrap();
        assert_eq!(
            st.choices.destination.get(),
            Some(Destination::Between {
                after: r("a"),
                before: r("b"),
            })
        );
    }

    #[test]
    fn selecting_a_set_revision_arg_clears_it() {
        let mut st = TransientState::new(&REVERT);
        st.set_value("-r", "main").unwrap();
        st.on_key(&key('-'));
        assert_eq!(st.on_key(&key('r')), TransientResult::Consumed);
        assert_eq!(st.choices.revisions, None);
        st.on_key(&key('-'));
        assert!(matches!(
            st.on_key(&key('r')),
            TransientResult::Prompt { revision: true, .. }
        ));
    }
}
