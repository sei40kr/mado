//! The `jj` command-line adapter: the only place that knows how an
//! operation spells itself as argv. Reads run with `--ignore-working-copy`
//! so they never snapshot (which would write an operation and re-trigger the
//! fs watcher); the one exception is the working-copy read at the top of
//! `snapshot`, which deliberately snapshots so external file edits show up.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use super::op::{
    Author, BookmarkOp, Checkout, Commit, CommitId, Deletions, Describe, Destination, DiffFormat,
    DiffQuery, DiffRange, DiffTool, EmptiedCommits, EmptiedSource, Fetch, HunkSelection, LogQuery,
    LogScope, Message, Metaedit, NewChange, OperationId, Placement, Push, PushScope, Rebase,
    RebaseKind, Restore, RestoreDescendants, RestoreSource, Revert, Revset, RunMode, Squash,
    SquashMessage, SquashSource, TagOp, Whitespace, WorkspaceOp,
};
use super::types::{LogRow, OpLogRow, OpSummary, RevisionView, StatusSnapshot};
use super::{Jj, JjError, Outcome, parse};

/// Template for one log/evolog row. Starts each record with NUL so the
/// parser can split the graph prefix from the fields, and NUL-separates the
/// fields (descriptions cannot contain NUL). The flag field packs booleans as
/// single letters; the next two fields are the lengths of the ids' unique
/// prefixes, which jj colors apart from the rest; the last field names the
/// workspaces whose working copy the revision is. The description's remaining lines follow,
/// each on its own line after `parse::BODY_MARK`, so jj's graph prefixes them
/// like any continuation line. Graph mode adds line breaks itself; the
/// `--no-graph` variant appends its own.
pub const LOG_TEMPLATE: &str = concat!(
    "concat(\"\\0\", change_id.shortest(8), \"\\0\", commit_id.shortest(8), \"\\0\", ",
    "bookmarks.join(\" \"), \"\\0\", tags.join(\" \"), \"\\0\", ",
    "if(description, description.first_line(), \"\"), \"\\0\", ",
    "author.name(), \"\\0\", committer.timestamp().ago(), \"\\0\", ",
    "if(current_working_copy, \"@\", \"\"), if(conflict, \"C\", \"\"), ",
    "if(empty, \"E\", \"\"), if(immutable, \"I\", \"\"), if(root, \"R\", \"\"), ",
    "if(divergent, \"D\", \"\"), if(hidden, \"H\", \"\"), \"\\0\", ",
    "change_id.shortest(8).prefix().len(), \"\\0\", commit_id.shortest(8).prefix().len(), \"\\0\", ",
    "working_copies, ",
    "description.lines().skip(1).map(|l| \"\\n\\x1e\" ++ l).join(\"\"))",
);

/// `jj workspace list` rows: name, root, target change id, subject, and "1"
/// for the workspace this repo path is. Parsed by `parse::parse_workspaces`.
const WORKSPACE_TEMPLATE: &str = concat!(
    "concat(name, \"\\0\", root, \"\\0\", target.change_id().shortest(8), \"\\0\", ",
    "target.description().first_line(), \"\\0\", ",
    "if(target.current_working_copy(), \"1\", \"\"), \"\\n\")",
);

/// `LOG_TEMPLATE` with an explicit newline, for `--no-graph` reads.
pub fn log_template_no_graph() -> String {
    format!("{LOG_TEMPLATE} ++ \"\\n\"")
}

/// `LOG_TEMPLATE` for `jj evolog`, whose rows are evolution entries that
/// expose the commit behind a `commit` keyword instead of directly.
pub const EVOLOG_TEMPLATE: &str = concat!(
    "concat(\"\\0\", commit.change_id().shortest(8), \"\\0\", ",
    "commit.commit_id().shortest(8), \"\\0\", ",
    "commit.bookmarks().join(\" \"), \"\\0\", commit.tags().join(\" \"), \"\\0\", ",
    "if(commit.description(), commit.description().first_line(), \"\"), \"\\0\", ",
    "commit.author().name(), \"\\0\", commit.committer().timestamp().ago(), \"\\0\", ",
    "if(commit.current_working_copy(), \"@\", \"\"), if(commit.conflict(), \"C\", \"\"), ",
    "if(commit.empty(), \"E\", \"\"), if(commit.immutable(), \"I\", \"\"), ",
    "if(commit.root(), \"R\", \"\"), ",
    "if(commit.divergent(), \"D\", \"\"), if(commit.hidden(), \"H\", \"\"), \"\\0\", ",
    "commit.change_id().shortest(8).prefix().len(), \"\\0\", ",
    "commit.commit_id().shortest(8).prefix().len())",
);

/// Template for one op-log row; same NUL-framing as `LOG_TEMPLATE`. The
/// root operation reads as `root()`, as jj prints it, with no time.
pub const OP_TEMPLATE: &str = concat!(
    "concat(\"\\0\", self.id().short(12), \"\\0\", ",
    "if(self.root(), \"root()\", self.description()), \"\\0\", ",
    "if(self.root(), \"\", self.time().start().ago()), \"\\0\", ",
    "if(current_operation, \"@\", \"\"))",
);

/// Multi-line header template for the revision buffer.
pub const SHOW_TEMPLATE: &str = concat!(
    "concat(",
    "\"Change ID: \", change_id, \"\\n\", ",
    "\"Commit ID: \", commit_id, \"\\n\", ",
    "if(bookmarks, concat(\"Bookmarks: \", bookmarks.join(\" \"), \"\\n\"), \"\"), ",
    "if(tags, concat(\"Tags:      \", tags.join(\" \"), \"\\n\"), \"\"), ",
    "if(root, \"\", concat(",
    "\"Author:    \", author.name(), \" <\", author.email(), \"> (\", ",
    "author.timestamp().ago(), \")\\n\", ",
    "\"Committer: \", committer.name(), \" <\", committer.email(), \"> (\", ",
    "committer.timestamp().ago(), \")\\n\")), ",
    "\"\\n\", ",
    "if(description, description, \"(no description set)\\n\"))",
);

#[derive(Debug, Clone)]
struct Captured {
    status: i32,
    stdout: String,
    stderr: String,
}

impl Captured {
    fn ok(&self) -> bool {
        self.status == 0
    }
}

#[derive(Debug, Clone)]
pub struct JjCli {
    workspace_root: PathBuf,
    /// The workspace's `.jj` directory.
    pub jj_dir: PathBuf,
}

impl JjCli {
    /// Discover the workspace containing `cwd`.
    pub fn discover(cwd: &Path) -> Result<Self, JjError> {
        let root = run_in(cwd, &["workspace", "root"], false)?;
        if !root.ok() {
            return Err(JjError::Failed {
                cmd: "workspace root".into(),
                code: root.status,
                stderr: root.stderr.trim().to_string(),
            });
        }
        let workspace_root = PathBuf::from(root.stdout.trim_end());
        let jj_dir = workspace_root.join(".jj");
        Ok(Self {
            workspace_root,
            jj_dir,
        })
    }

    /// Run a mutation with captured output. Mutations snapshot the working
    /// copy themselves.
    fn run(&self, args: &[&str]) -> Result<Outcome, JjError> {
        let out = run_in(&self.workspace_root, args, false)?;
        Ok(Outcome {
            cmd: display_cmd(args),
            status: out.status,
            output: format!("{}{}", out.stdout, out.stderr),
        })
    }

    /// Run a mutation with inherited stdio, so jj can drive `$EDITOR`.
    fn run_fg(&self, args: &[&str]) -> Result<Outcome, JjError> {
        let status = Command::new("jj")
            .args(args)
            .current_dir(&self.workspace_root)
            .status()?;
        Ok(Outcome {
            cmd: display_cmd(args),
            status: status.code().unwrap_or(-1),
            output: String::new(), // stdio went to the terminal
        })
    }

    /// jj moved author resets out of describe/commit into `metaedit`, so a
    /// reset runs first as its own step; `then` runs only if it succeeded.
    fn then_reset_author(
        &self,
        author: Author,
        rev: &Revset,
        then: impl FnOnce() -> Result<Outcome, JjError>,
    ) -> Result<Outcome, JjError> {
        if author == Author::Keep {
            return then();
        }
        let reset = self.run(&["metaedit", "--update-author", "-r", rev.as_str()])?;
        if !reset.ok() {
            return Ok(reset);
        }
        let main = then()?;
        Ok(Outcome {
            cmd: format!("{}; {}", reset.cmd, main.cmd),
            status: main.status,
            output: format!("{}{}", reset.output, main.output),
        })
    }

    /// Run a read with `--ignore-working-copy` (no snapshot, no op).
    fn run_read(&self, args: &[&str]) -> Result<Captured, JjError> {
        run_in(&self.workspace_root, args, true)
    }

    /// Like `run_read` but turns a non-zero exit into `Err` — for reads that
    /// must succeed.
    fn read(&self, args: &[&str]) -> Result<Captured, JjError> {
        let out = self.run_read(args)?;
        if out.ok() {
            Ok(out)
        } else {
            Err(JjError::Failed {
                cmd: args.join(" "),
                code: out.status,
                stderr: out.stderr.trim().to_string(),
            })
        }
    }
}

fn describe_args<'a>(op: &'a Describe, msg: Option<&'a Message>) -> Vec<&'a str> {
    let mut a = vec!["describe", op.rev.as_str()];
    if let Some(m) = msg {
        a.extend(["-m", m.as_str()]);
    }
    a
}

fn commit_args(msg: Option<&Message>) -> Vec<&str> {
    let mut a = vec!["commit"];
    if let Some(m) = msg {
        a.extend(["-m", m.as_str()]);
    }
    a
}

fn squash_args<'a>(op: &'a Squash, msg: Option<&'a SquashMessage>) -> Vec<&'a str> {
    let mut a = vec!["squash"];
    match msg {
        Some(SquashMessage::Given(m)) => a.extend(["-m", m.as_str()]),
        Some(SquashMessage::UseDestination) => a.push("--use-destination-message"),
        None => {} // jj opens $EDITOR to combine the descriptions
    }
    if op.emptied == EmptiedSource::Keep {
        a.push("--keep-emptied");
    }
    match &op.source {
        SquashSource::Revision(r) => a.extend(["-r", r.as_str()]),
        SquashSource::Between { from, into } => {
            if let Some(r) = from {
                a.extend(["--from", r.as_str()]);
            }
            if let Some(r) = into {
                a.extend(["--into", r.as_str()]);
            }
        }
        SquashSource::IntoNew { from, at } => {
            a.extend(["--from", from.as_str()]);
            destination_args(&mut a, at);
        }
    }
    hunk_args(&mut a, &op.hunks);
    // Filesets are positional and must come last.
    if let Some(f) = &op.fileset {
        a.extend(["--", f.as_str()]);
    }
    a
}

fn destination_args<'a>(a: &mut Vec<&'a str>, d: &'a Destination) {
    match d {
        Destination::Onto(r) => a.extend(["-o", r.as_str()]),
        Destination::After(r) => a.extend(["-A", r.as_str()]),
        Destination::Before(r) => a.extend(["-B", r.as_str()]),
        Destination::Between { after, before } => {
            a.extend(["-A", after.as_str(), "-B", before.as_str()])
        }
    }
}

fn hunk_args<'a>(a: &mut Vec<&'a str>, h: &'a HunkSelection) {
    match h {
        HunkSelection::All => {}
        HunkSelection::Interactive => a.push("--interactive"),
        HunkSelection::Tool(t) => a.extend(["--tool", t.as_str()]),
    }
}

/// `extra` goes before the positional paths, which must come last.
fn restore_args<'a>(op: &'a Restore, extra: &[&'a str]) -> Vec<&'a str> {
    let mut a = vec!["restore"];
    a.extend(extra);
    match op {
        Restore::Path(p) => a.extend(["--", p.as_str()]),
        Restore::WorkingCopy => {}
        Restore::Spec(s) => {
            match &s.source {
                RestoreSource::Between { from, into } => {
                    if let Some(r) = from {
                        a.extend(["--from", r.as_str()]);
                    }
                    if let Some(r) = into {
                        a.extend(["--into", r.as_str()]);
                    }
                }
                RestoreSource::ChangesIn(r) => a.extend(["--changes-in", r.as_str()]),
            }
            if s.descendants == RestoreDescendants::KeepContents {
                a.push("--restore-descendants");
            }
            if let Some(f) = &s.fileset {
                a.extend(["--", f.as_str()]);
            }
        }
    }
    a
}

impl Jj for JjCli {
    fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// The working-copy read goes first *without* `--ignore-working-copy` so
    /// it snapshots external file edits; the remaining reads then see the
    /// fresh operation and run concurrently with `--ignore-working-copy`
    /// (snapshotting concurrently would contend on the repo lock).
    fn snapshot(&self, log_revset: Option<&Revset>) -> Result<StatusSnapshot, JjError> {
        let tmpl = log_template_no_graph();
        let wc_out = run_in(
            &self.workspace_root,
            &["log", "--no-graph", "-r", "@", "-T", &tmpl],
            false,
        )?;
        if !wc_out.ok() {
            return Err(JjError::Failed {
                cmd: "log -r @".into(),
                code: wc_out.status,
                stderr: wc_out.stderr.trim().to_string(),
            });
        }
        let working_copy = parse::parse_rev_entries(&wc_out.stdout).into_iter().next();

        let (parents, diff, log, conflicts, bookmarks, tags, workspaces, operation) =
            std::thread::scope(|s| {
                let parents =
                    s.spawn(|| self.read(&["log", "--no-graph", "-r", "parents(@)", "-T", &tmpl]));
                let diff = s.spawn(|| self.read(&["diff", "-r", "@", "--git"]));
                let log = s.spawn(|| {
                    let mut args = vec!["log", "-T", LOG_TEMPLATE];
                    if let Some(revset) = log_revset {
                        args.extend(["-r", revset.as_str()]);
                    }
                    self.read(&args)
                });
                // Exits non-zero when there are no conflicts; treated as empty.
                let conflicts = s.spawn(|| self.run_read(&["resolve", "--list"]));
                let bookmarks = s.spawn(|| {
                    self.read(&[
                        "bookmark",
                        "list",
                        "-T",
                        "concat(name, \"\\0\", if(remote, remote, \"\"), \"\\n\")",
                    ])
                });
                let tags = s.spawn(|| self.read(&["tag", "list", "-T", "name ++ \"\\n\""]));
                let workspaces =
                    s.spawn(|| self.read(&["workspace", "list", "-T", WORKSPACE_TEMPLATE]));
                let operation = s.spawn(|| {
                    self.read(&["op", "log", "--no-graph", "-n", "1", "-T", OP_TEMPLATE])
                });
                (
                    parents.join().unwrap(),
                    diff.join().unwrap(),
                    log.join().unwrap(),
                    conflicts.join().unwrap(),
                    bookmarks.join().unwrap(),
                    tags.join().unwrap(),
                    workspaces.join().unwrap(),
                    operation.join().unwrap(),
                )
            });
        let operation = parse::parse_op_rows(&operation?.stdout)
            .into_iter()
            .find_map(|row| match row {
                OpLogRow::Op(op) => Some(op),
                OpLogRow::Graph(_) => None,
            });

        let conflicts = match conflicts? {
            out if out.ok() => parse::parse_conflict_list(&out.stdout),
            _ => Vec::new(),
        };

        Ok(StatusSnapshot {
            working_copy,
            parents: parse::parse_rev_entries(&parents?.stdout),
            conflicts,
            diff: Arc::new(parse::parse_diff(&diff?.stdout)),
            log: parse::parse_log_rows(&log?.stdout),
            bookmarks: parse::parse_bookmarks(&bookmarks?.stdout),
            tags: parse::parse_tags(&tags?.stdout),
            workspaces: parse::parse_workspaces(&workspaces?.stdout),
            operation,
        })
    }

    fn log(&self, query: &LogQuery) -> Result<Vec<LogRow>, JjError> {
        // Evolog rows are evolution entries, not commits — they need the
        // `commit.`-prefixed template.
        let mut args = match &query.scope {
            LogScope::Default => vec!["log", "-T", LOG_TEMPLATE],
            LogScope::Revset(r) => vec!["log", "-r", r.as_str(), "-T", LOG_TEMPLATE],
            LogScope::Evolution(r) => vec!["evolog", "-r", r.as_str(), "-T", EVOLOG_TEMPLATE],
        };
        let limit = query.limit.map(|n| n.to_string());
        if let Some(n) = &limit {
            args.extend(["-n", n.as_str()]);
        }
        Ok(parse::parse_log_rows(&self.read(&args)?.stdout))
    }

    fn revision(&self, rev: &Revset) -> Result<RevisionView, JjError> {
        let header = self
            .read(&["log", "--no-graph", "-r", rev.as_str(), "-T", SHOW_TEMPLATE])?
            .stdout;
        let diff = self.read(&["diff", "-r", rev.as_str(), "--git"])?.stdout;
        Ok(RevisionView {
            header,
            files: parse::parse_diff(&diff),
        })
    }

    fn diff(&self, q: &DiffQuery) -> Result<RevisionView, JjError> {
        let mut a = vec!["diff"];
        match &q.range {
            DiffRange::Revisions(r) => a.extend(["-r", r.as_str()]),
            DiffRange::Between { from, to } => {
                if let Some(r) = from {
                    a.extend(["--from", r.as_str()]);
                }
                if let Some(r) = to {
                    a.extend(["--to", r.as_str()]);
                }
            }
        }
        a.push(match q.format {
            DiffFormat::Git => "--git",
            DiffFormat::ColorWords => "--color-words",
            DiffFormat::Stat => "--stat",
            DiffFormat::Summary => "--summary",
        });
        match q.whitespace {
            Whitespace::Exact => {}
            Whitespace::IgnoreChange => a.push("--ignore-space-change"),
            Whitespace::IgnoreAll => a.push("--ignore-all-space"),
        }
        let context = q.context.map(|n| n.to_string());
        if let Some(n) = &context {
            a.extend(["--context", n.as_str()]);
        }
        if let Some(f) = &q.fileset {
            a.extend(["--", f.as_str()]);
        }
        let out = self.read(&a)?.stdout;
        Ok(match q.format {
            DiffFormat::Git => RevisionView {
                header: String::new(),
                files: parse::parse_diff(&out),
            },
            _ => RevisionView {
                header: out,
                files: Vec::new(),
            },
        })
    }

    fn op_log(&self) -> Result<Vec<OpLogRow>, JjError> {
        let out = self.read(&["op", "log", "-T", OP_TEMPLATE])?;
        Ok(parse::parse_op_rows(&out.stdout))
    }

    fn op_show(&self, op: &OperationId) -> Result<String, JjError> {
        Ok(self.read(&["op", "show", op.as_str()])?.stdout)
    }

    fn op_summary(&self, op: &OperationId) -> Result<OpSummary, JjError> {
        let out = self.read(&["op", "show", "--no-graph", op.as_str()])?;
        Ok(parse::parse_op_show(&out.stdout))
    }

    fn commit_ids(&self, revset: &Revset) -> Result<Vec<CommitId>, JjError> {
        let template = r#"commit_id ++ "\n""#;
        let out = self.read(&["log", "--no-graph", "-r", revset.as_str(), "-T", template])?;
        Ok(out
            .stdout
            .lines()
            .filter_map(|l| CommitId::parse(l).ok())
            .collect())
    }

    fn describe(&self, op: &Describe, msg: &Message) -> Result<Outcome, JjError> {
        self.then_reset_author(op.author, &op.rev, || {
            self.run(&describe_args(op, Some(msg)))
        })
    }

    fn commit(&self, op: &Commit, msg: &Message) -> Result<Outcome, JjError> {
        let wc = Revset::working_copy();
        self.then_reset_author(op.author, &wc, || self.run(&commit_args(Some(msg))))
    }

    fn new_change(&self, op: &NewChange) -> Result<Outcome, JjError> {
        let mut a = vec!["new"];
        match op.placement {
            Placement::ChildOf => {}
            Placement::After => a.push("--insert-after"),
            Placement::Before => a.push("--insert-before"),
        }
        a.push(op.anchor.as_str());
        if op.checkout == Checkout::StayPut {
            a.push("--no-edit");
        }
        self.run(&a)
    }

    fn squash(&self, op: &Squash, msg: &SquashMessage) -> Result<Outcome, JjError> {
        self.run(&squash_args(op, Some(msg)))
    }

    fn rebase(&self, op: &Rebase) -> Result<Outcome, JjError> {
        self.run(&rebase_args(op))
    }

    fn rebase_command_line(&self, op: &Rebase) -> String {
        rebase_command_line(op)
    }

    fn metaedit(&self, op: &Metaedit) -> Result<Outcome, JjError> {
        let o = &op.options;
        let mut a = vec!["metaedit", op.revisions.as_str()];
        if let Some(s) = &o.author {
            a.extend(["--author", s.as_str()]);
        }
        for (on, flag) in [
            (o.update_author, "--update-author"),
            (o.update_author_timestamp, "--update-author-timestamp"),
            (o.update_change_id, "--update-change-id"),
            (o.force_rewrite, "--force-rewrite"),
        ] {
            if on {
                a.push(flag);
            }
        }
        self.run(&a)
    }

    fn revert(&self, op: &Revert) -> Result<Outcome, JjError> {
        let mut a = vec!["revert", "-r", op.revisions.as_str()];
        destination_args(&mut a, &op.destination);
        self.run(&a)
    }

    fn bookmark(&self, op: &BookmarkOp) -> Result<Outcome, JjError> {
        let remote;
        let a: Vec<&str> = match op {
            BookmarkOp::Create { name, at } => {
                vec!["bookmark", "create", name.as_str(), "-r", at.as_str()]
            }
            BookmarkOp::Set { name, at } => {
                vec!["bookmark", "set", name.as_str(), "-r", at.as_str()]
            }
            BookmarkOp::Delete(name) => vec!["bookmark", "delete", name.as_str()],
            BookmarkOp::Rename { from, to } => {
                vec!["bookmark", "rename", from.as_str(), to.as_str()]
            }
            BookmarkOp::Forget(name) => vec!["bookmark", "forget", name.as_str()],
            BookmarkOp::Track(b) => {
                remote = b.to_string();
                vec!["bookmark", "track", &remote]
            }
            BookmarkOp::Untrack(b) => {
                remote = b.to_string();
                vec!["bookmark", "untrack", &remote]
            }
        };
        self.run(&a)
    }

    fn tag(&self, op: &TagOp) -> Result<Outcome, JjError> {
        self.run(&match op {
            TagOp::Create { name, at } => vec!["tag", "set", name.as_str(), "-r", at.as_str()],
            TagOp::Move { name, at } => vec![
                "tag",
                "set",
                name.as_str(),
                "-r",
                at.as_str(),
                "--allow-move",
            ],
            TagOp::Delete(name) => vec!["tag", "delete", name.as_str()],
        })
    }

    fn workspace(&self, op: &WorkspaceOp) -> Result<Outcome, JjError> {
        let dest;
        self.run(&match op {
            WorkspaceOp::Add { destination } => {
                dest = destination.to_string_lossy();
                vec!["workspace", "add", &dest]
            }
            WorkspaceOp::Forget(name) => vec!["workspace", "forget", name.as_str()],
            WorkspaceOp::Rename(name) => vec!["workspace", "rename", name.as_str()],
            WorkspaceOp::UpdateStale => vec!["workspace", "update-stale"],
        })
    }

    fn push(&self, op: &Push) -> Result<Outcome, JjError> {
        let mut a = vec!["git", "push"];
        match &op.scope {
            PushScope::Tracked => a.push("--tracked"),
            PushScope::Bookmark(b) => a.extend(["--bookmark", b.as_str()]),
            PushScope::Change(r) => a.extend(["--change", r.as_str()]),
        }
        if op.options.deletions == Deletions::Propagate {
            a.push("--deleted");
        }
        if op.options.mode == RunMode::DryRun {
            a.push("--dry-run");
        }
        self.run(&a)
    }

    fn fetch(&self, op: &Fetch) -> Result<Outcome, JjError> {
        match op {
            Fetch::DefaultRemote => self.run(&["git", "fetch"]),
            Fetch::AllRemotes => self.run(&["git", "fetch", "--all-remotes"]),
        }
    }

    fn abandon(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.run(&["abandon", "-r", rev.as_str()])
    }

    fn restore(&self, op: &Restore) -> Result<Outcome, JjError> {
        self.run(&restore_args(op, &[]))
    }

    fn edit(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.run(&["edit", "-r", rev.as_str()])
    }

    fn duplicate(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.run(&["duplicate", rev.as_str()])
    }

    fn absorb(&self) -> Result<Outcome, JjError> {
        self.run(&["absorb"])
    }

    fn snapshot_working_copy(&self) -> Result<Outcome, JjError> {
        self.run(&["util", "snapshot"])
    }

    fn undo(&self) -> Result<Outcome, JjError> {
        self.run(&["undo"])
    }

    fn redo(&self) -> Result<Outcome, JjError> {
        self.run(&["redo"])
    }

    fn op_restore(&self, op: &OperationId) -> Result<Outcome, JjError> {
        self.run(&["op", "restore", op.as_str()])
    }

    fn describe_in_editor(&self, op: &Describe) -> Result<Outcome, JjError> {
        self.then_reset_author(op.author, &op.rev, || self.run_fg(&describe_args(op, None)))
    }

    fn commit_in_editor(&self, op: &Commit) -> Result<Outcome, JjError> {
        let wc = Revset::working_copy();
        self.then_reset_author(op.author, &wc, || self.run_fg(&commit_args(None)))
    }

    fn squash_in_editor(
        &self,
        op: &Squash,
        msg: Option<&SquashMessage>,
    ) -> Result<Outcome, JjError> {
        self.run_fg(&squash_args(op, msg))
    }

    fn split_in_editor(&self, rev: &Revset) -> Result<Outcome, JjError> {
        self.run_fg(&["split", "-r", rev.as_str()])
    }

    fn restore_in_editor(&self, op: &Restore, tool: Option<&DiffTool>) -> Result<Outcome, JjError> {
        match tool {
            Some(t) => self.run_fg(&restore_args(op, &["--tool", t.as_str()])),
            None => self.run_fg(&restore_args(op, &["--interactive"])),
        }
    }
}

/// What `jj --version` prints, or why jj could not be run.
pub fn version() -> Result<String, String> {
    match run_in(Path::new("."), &["--version"], false) {
        Ok(out) if out.ok() => Ok(out.stdout.trim().to_string()),
        Ok(out) => Err(out.stderr.trim().to_string()),
        Err(e) => Err(format!("cannot run jj: {e}")),
    }
}

fn run_in(dir: &Path, args: &[&str], ignore_working_copy: bool) -> Result<Captured, JjError> {
    let mut cmd = Command::new("jj");
    cmd.arg("--no-pager").arg("--color=never");
    if ignore_working_copy {
        cmd.arg("--ignore-working-copy");
    }
    let out = cmd
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    Ok(Captured {
        status: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// Human-readable command line for messages and the process log.
fn rebase_args(op: &Rebase) -> Vec<&str> {
    let kind = match op.kind {
        RebaseKind::Revision => "-r",
        RebaseKind::WithDescendants => "-s",
        RebaseKind::Branch => "-b",
    };
    let mut a = vec!["rebase", kind, op.rev.as_str(), "-d", op.onto.as_str()];
    if op.emptied == EmptiedCommits::Skip {
        a.push("--skip-emptied");
    }
    a
}

/// The command line `rebase` runs. The fake renders through it too, so
/// previews in app tests show the real command.
pub(crate) fn rebase_command_line(op: &Rebase) -> String {
    display_cmd(&rebase_args(op))
}

fn display_cmd(args: &[&str]) -> String {
    let mut s = String::from("jj");
    for a in args {
        s.push(' ');
        if a.contains(' ') || a.is_empty() {
            s.push('\'');
            s.push_str(a);
            s.push('\'');
        } else {
            s.push_str(a);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jj::op::{DiffTool, EmptiedSource, HunkSelection, Squash, SquashSource};

    fn squash(hunks: HunkSelection) -> Squash {
        Squash {
            source: SquashSource::Revision(Revset::working_copy()),
            fileset: None,
            hunks,
            emptied: EmptiedSource::Abandon,
        }
    }

    #[test]
    fn interactive_squash_passes_interactive() {
        let op = squash(HunkSelection::Interactive);
        assert!(squash_args(&op, None).contains(&"--interactive"));
    }

    #[test]
    fn a_diff_tool_squash_passes_the_tool() {
        let op = squash(HunkSelection::Tool(DiffTool::parse("meld").unwrap()));
        let a = squash_args(&op, None);
        assert!(a.windows(2).any(|w| w == ["--tool", "meld"]));
        assert!(!a.contains(&"--interactive"));
    }
}
