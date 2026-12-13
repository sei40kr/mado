//! Integration tests that exercise the `git` CLI adapter (`GitCli`) against
//! a real `git` binary, one module per operation. Each test declares its own
//! repo with `common::Repo`, runs one `Op` or read through `GitCli`, and
//! checks the repo through `Repo`'s own readers. A missing `git` fails the
//! suite.
//!
//! `run_in_editor` is not covered: it hands git the terminal. An operation
//! that stops for a message gets it from the repo's `core.editor`, which is
//! `false` unless the test sets one, so an unexpected editor fails the test.

mod common;

mod apply;
mod branch;
mod cherry_pick;
mod commit;
mod discard;
mod fetch;
mod guard;
mod log;
mod merge;
mod pull;
mod push;
mod rebase;
mod refs;
mod remote;
mod reset;
mod rev_parse;
mod revert;
mod revision;
mod seq;
mod stage;
mod stash;
mod status;
mod submodule;
mod tag;
mod variable;
mod worktree;
