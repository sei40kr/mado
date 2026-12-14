//! The `git` command-line adapter: the only place git command lines exist.
//! Reads pass `--no-optional-locks` so they never write the index (a write
//! would wake the repository watcher). Mutations are spelled by `steps`, a
//! pure function the snapshot test pins down.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use super::op::{
    ApplyTo, BranchVar, CherryPick, Commit, CommitKind, FastForward, Fetch, FetchFrom, List,
    LogQuery, LogRevs, Merge, MergeKind, Op, Pathspec, Plan, Pull, PullMode, Push, Rebase,
    RebaseOnto, RemoteOp, ResetMode, Rev, RevQuery, Revert, Sequencer, SequencerStep, StashOp,
    StashWhat, SubmoduleOp, TagOp, Untracked, Variable, WorktreeOp,
};
use super::todo::{self, TodoAction, TodoEntry};
use super::types::{CommitDetails, LogEntry, RefEntry, RepoState, RevisionView, StatusSnapshot};
use super::{Git, GitError, Outcome, parse};

/// The empty tree: what `diff --cached` compares against before the first
/// commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Pretty-format for log rows, parsed by `parse::parse_log_entries`.
const LOG_FORMAT: &str = "--format=%h%x1f%D%x1f%s%x1f%an%x1f%ar%x1f%p";
/// Ref-row fields for `for-each-ref`, parsed by `parse::parse_refs`.
const REF_FORMAT: &str = "--format=%(refname)\x1f%(objectname:short)\x1f%(HEAD)\x1f%(upstream:short)\x1f%(upstream:track)\x1f%(contents:subject)\x1f%(creatordate:relative)";
/// Author and date for `show --numstat`, parsed by `parse::parse_details`.
const DETAILS_FORMAT: &str = "--format=%an <%ae>%x1f%ad";
/// The push target of the branch at HEAD, parsed by `parse::parse_push`.
const PUSH_FORMAT: &str = "--format=%(HEAD)\x1f%(push:short)\x1f%(push:track)";
/// Where a prepared rebase plan waits for `GIT_SEQUENCE_EDITOR` to copy it.
const PLAN_FILE: &str = "mado-rebase-todo";

#[derive(Debug, Clone)]
pub struct GitCli {
    repo_root: PathBuf,
    git_dir: PathBuf,
}

/// One git command line of a mutation, with what it needs around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub stdin: Option<String>,
    /// A rebase plan to write to `PLAN_FILE` before running.
    pub plan: Option<String>,
}

impl Step {
    fn new<S: Into<String>>(args: impl IntoIterator<Item = S>) -> Self {
        Self {
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            stdin: None,
            plan: None,
        }
    }

    fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }

    fn flag(self, on: bool, a: &str) -> Self {
        if on { self.arg(a) } else { self }
    }

    fn extend<S: Into<String>>(mut self, args: impl IntoIterator<Item = S>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    fn opt(self, prefix: &str, value: Option<impl std::fmt::Display>) -> Self {
        match value {
            Some(v) => self.arg(format!("{prefix}{v}")),
            None => self,
        }
    }
}

struct Output {
    status: i32,
    stdout: String,
    stderr: String,
}

impl GitCli {
    /// The repository containing `cwd`.
    pub fn discover(cwd: &Path) -> Result<Self, GitError> {
        let probe = |dir: &Path, args: &[&str]| -> Result<PathBuf, GitError> {
            let out = spawn(dir, args, &[], None)?;
            if out.status != 0 {
                return Err(GitError::Failed {
                    cmd: args.join(" "),
                    code: out.status,
                    stderr: out.stderr.trim().to_string(),
                });
            }
            Ok(PathBuf::from(out.stdout.trim_end()))
        };
        let repo_root = probe(
            cwd,
            &["--no-optional-locks", "rev-parse", "--show-toplevel"],
        )?;
        let git_dir = probe(
            &repo_root,
            &["--no-optional-locks", "rev-parse", "--absolute-git-dir"],
        )?;
        Ok(Self { repo_root, git_dir })
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    fn read_any(&self, args: &[&str]) -> Result<Output, GitError> {
        let mut full = vec!["--no-optional-locks"];
        full.extend_from_slice(args);
        spawn(&self.repo_root, &full, &[], None)
    }

    /// A read that must succeed.
    fn read(&self, args: &[&str]) -> Result<String, GitError> {
        let out = self.read_any(args)?;
        if out.status == 0 {
            Ok(out.stdout)
        } else {
            Err(GitError::Failed {
                cmd: args.join(" "),
                code: out.status,
                stderr: out.stderr.trim().to_string(),
            })
        }
    }

    /// A one-line read whose failure only means "no answer".
    fn probe(&self, args: &[&str]) -> Option<String> {
        let out = self.read_any(args).ok().filter(|o| o.status == 0)?;
        Some(out.stdout.trim().to_string()).filter(|s| !s.is_empty())
    }

    fn lines(&self, args: &[&str]) -> Vec<String> {
        self.read_any(args)
            .ok()
            .filter(|o| o.status == 0)
            .map(|o| {
                o.stdout
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// In-progress operation, from the marker files in the git dir.
    fn repo_state(&self) -> Option<RepoState> {
        let gd = &self.git_dir;
        if gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists() {
            Some(RepoState::Rebasing)
        } else if gd.join("MERGE_HEAD").exists() {
            Some(RepoState::Merging)
        } else if gd.join("CHERRY_PICK_HEAD").exists() {
            Some(RepoState::CherryPicking)
        } else if gd.join("REVERT_HEAD").exists() {
            Some(RepoState::Reverting)
        } else if gd.join("BISECT_LOG").exists() {
            Some(RepoState::Bisecting)
        } else {
            None
        }
    }

    fn exec(&self, step: &Step, terminal: bool) -> Result<(i32, String), GitError> {
        let mut env = step.env.clone();
        if let Some(plan) = &step.plan {
            let path = self.git_dir.join(PLAN_FILE);
            std::fs::write(&path, plan)?;
            env.push((
                "GIT_SEQUENCE_EDITOR".into(),
                format!("cp {}", shell_quote(&path.to_string_lossy())),
            ));
        }
        let args: Vec<&str> = step.args.iter().map(String::as_str).collect();
        if terminal {
            let status = Command::new("git")
                .args(&args)
                .envs(env.iter().map(|(k, v)| (k, v)))
                .current_dir(&self.repo_root)
                .status()?;
            return Ok((status.code().unwrap_or(-1), String::new()));
        }
        let out = spawn(&self.repo_root, &args, &env, step.stdin.as_deref())?;
        Ok((out.status, format!("{}{}", out.stdout, out.stderr)))
    }

    /// Run `op`'s steps in order, stopping at the first failure. The outcome
    /// joins the command lines with `&&`, as the process log shows them.
    fn run_steps(&self, op: &Op, terminal: bool) -> Result<Outcome, GitError> {
        let mut cmds = Vec::new();
        let mut output = String::new();
        let mut status = 0;
        for step in steps(op) {
            cmds.push(display_cmd(&step.args));
            let (code, out) = self.exec(&step, terminal)?;
            output.push_str(&out);
            status = code;
            // `config --unset` of a missing key exits 5: already unset.
            if code == 5 && step.args.len() >= 2 && step.args[..2] == ["config", "--unset"] {
                status = 0;
            }
            if status != 0 {
                break;
            }
        }
        Ok(Outcome {
            cmd: cmds.join(" && "),
            status,
            output,
        })
    }
}

impl Git for GitCli {
    fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    /// The reads are independent, and on a large repository `status` and
    /// `diff` each stat the whole worktree, so they run concurrently.
    fn snapshot(&self) -> Result<StatusSnapshot, GitError> {
        let (status, unstaged, staged, log, stashes, push, tag) = std::thread::scope(|s| {
            let status = s.spawn(|| self.read(&["status", "--porcelain=v2", "--branch", "-z"]));
            let unstaged = s.spawn(|| self.read(&["diff", "--no-color", "--no-ext-diff"]));
            let staged =
                s.spawn(|| self.read_any(&["diff", "--no-color", "--no-ext-diff", "--cached"]));
            let log =
                s.spawn(|| self.read_any(&["log", "-n", "10", "--decorate=full", LOG_FORMAT]));
            let stashes = s.spawn(|| self.read_any(&["stash", "list", "--format=%gd%x1f%s"]));
            // Both fail harmlessly: on an unborn branch, without a tag.
            let push = s.spawn(|| {
                self.probe(&[
                    "for-each-ref",
                    "--points-at=HEAD",
                    PUSH_FORMAT,
                    "refs/heads",
                ])
            });
            let tag = s.spawn(|| self.probe(&["describe", "--tags", "--long"]));
            (
                status.join().unwrap(),
                unstaged.join().unwrap(),
                staged.join().unwrap(),
                log.join().unwrap(),
                stashes.join().unwrap(),
                push.join().unwrap(),
                tag.join().unwrap(),
            )
        });
        let st = parse::parse_status_v2(&status?);
        let unstaged = Arc::new(parse::parse_diff(&unstaged?));
        // `--cached` needs HEAD; on an unborn branch compare with the empty
        // tree instead.
        let staged = staged?;
        let staged = Arc::new(if staged.status == 0 {
            parse::parse_diff(&staged.stdout)
        } else {
            parse::parse_diff(&self.read(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--cached",
                EMPTY_TREE,
            ])?)
        });
        // `log` fails on an unborn branch too: no commits, no head summary.
        let log = log?;
        let recent = if log.status == 0 {
            parse::parse_log_entries(&log.stdout)
        } else {
            Vec::new()
        };
        let head_summary = recent.first().map(|e| format!("{} {}", e.hash, e.subject));
        Ok(StatusSnapshot {
            branch: st.branch,
            head_summary,
            state: self.repo_state(),
            untracked: st.untracked,
            unmerged: st.unmerged,
            unstaged,
            staged,
            stashes: parse::parse_stash_list(&stashes?.stdout),
            recent,
            push: push.as_deref().and_then(parse::parse_push),
            tag: tag.as_deref().and_then(parse::parse_describe),
            jj: None,
        })
    }

    fn log(&self, query: &LogQuery) -> Result<Vec<LogEntry>, GitError> {
        let args = log_args(query);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(parse::parse_log_entries(&self.read(&args)?))
    }

    fn revision(&self, rev: &Rev) -> Result<RevisionView, GitError> {
        let header = self.read(&[
            "show",
            "--no-color",
            "--no-patch",
            "--format=medium",
            rev.as_str(),
            "--",
        ])?;
        let diff = self.read(&[
            "show",
            "--no-color",
            "--format=",
            "--patch",
            "--no-ext-diff",
            // A stash or merge would print a combined diff, which
            // `parse_diff` cannot read.
            "--diff-merges=first-parent",
            rev.as_str(),
            "--",
        ])?;
        Ok(RevisionView {
            header,
            files: parse::parse_diff(&diff),
        })
    }

    /// `merge-tree --write-tree` merges in memory and prints the result
    /// tree, which then diffs against HEAD; nothing is committed.
    fn commit_details(&self, rev: &Rev) -> Result<CommitDetails, GitError> {
        let out = self.read(&[
            "show",
            "--no-color",
            "--numstat",
            "--diff-merges=first-parent",
            DETAILS_FORMAT,
            "--date=format:%Y-%m-%d %H:%M %z",
            rev.as_str(),
            "--",
        ])?;
        Ok(parse::parse_details(&out))
    }

    fn merge_preview(&self, rev: &Rev) -> Result<RevisionView, GitError> {
        let out = self.read_any(&[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            "HEAD",
            rev.as_str(),
        ])?;
        // Exit 1 means conflicts; the first line is still the tree.
        let tree = out.stdout.lines().next().unwrap_or("").trim().to_string();
        if out.status > 1 || tree.is_empty() {
            return Err(GitError::Failed {
                cmd: format!("merge-tree --write-tree HEAD {rev}"),
                code: out.status,
                stderr: out.stderr.trim().to_string(),
            });
        }
        let diff = self.read(&["diff", "--no-color", "--no-ext-diff", "HEAD", &tree])?;
        let conflicts = if out.status == 1 {
            " (with conflicts)"
        } else {
            ""
        };
        Ok(RevisionView {
            header: format!("Preview of merging {rev} into HEAD{conflicts}\n"),
            files: parse::parse_diff(&diff),
        })
    }

    fn refs(&self) -> Result<Vec<RefEntry>, GitError> {
        Ok(parse::parse_refs(&self.read(&[
            "for-each-ref",
            REF_FORMAT,
            "--sort=-creatordate",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?))
    }

    fn list(&self, list: List) -> Vec<String> {
        match list {
            List::Branches => {
                let mut seen = std::collections::BTreeSet::new();
                self.lines(&["branch", "--all", "--format=%(refname:lstrip=2)"])
                    .into_iter()
                    .filter(|l| !l.ends_with("HEAD") && !l.contains("HEAD detached"))
                    .filter(|l| seen.insert(l.clone()))
                    .collect()
            }
            List::LocalBranches => self
                .lines(&["branch", "--format=%(refname:short)"])
                .into_iter()
                .filter(|l| !l.contains("HEAD detached"))
                .collect(),
            List::RemoteBranches => self
                .lines(&["branch", "--remotes", "--format=%(refname:lstrip=2)"])
                .into_iter()
                .filter(|l| !l.ends_with("/HEAD"))
                .collect(),
            List::Tags => self.lines(&["tag", "--list", "--sort=-creatordate"]),
            List::Remotes => self.lines(&["remote"]),
            List::Submodules => self
                .lines(&[
                    "config",
                    "--file",
                    ".gitmodules",
                    "--get-regexp",
                    r"^submodule\..*\.path$",
                ])
                .into_iter()
                .filter_map(|l| l.split_once(' ').map(|(_, p)| p.trim().to_string()))
                .collect(),
            List::LinkedWorktrees => self
                .lines(&["worktree", "list", "--porcelain"])
                .into_iter()
                .filter_map(|l| l.strip_prefix("worktree ").map(str::to_string))
                // The main worktree comes first.
                .skip(1)
                .collect(),
            List::RecentAuthors => {
                let mut seen = std::collections::BTreeSet::new();
                self.lines(&["log", "-n300", "--format=%aN <%aE>"])
                    .into_iter()
                    .filter(|l| seen.insert(l.clone()))
                    .collect()
            }
            List::SigningKeys => signing_keys(),
        }
    }

    fn rev_parse(&self, query: &RevQuery) -> Option<String> {
        match query {
            RevQuery::Verify(rev) => {
                self.probe(&["rev-parse", "--verify", "--quiet", rev.as_str()])
            }
            RevQuery::Short(rev) => self.probe(&["rev-parse", "--short", rev.as_str()]),
            RevQuery::Upstream(rev) => {
                self.probe(&["rev-parse", "--abbrev-ref", &format!("{rev}@{{upstream}}")])
            }
            RevQuery::Push => self.probe(&["rev-parse", "--abbrev-ref", "@{push}"]),
        }
    }

    fn is_ancestor(&self, ancestor: &Rev, of: &Rev) -> bool {
        self.read_any(&[
            "merge-base",
            "--is-ancestor",
            ancestor.as_str(),
            of.as_str(),
        ])
        .is_ok_and(|o| o.status == 0)
    }

    fn merge_base(&self, a: &Rev, b: &Rev) -> Option<String> {
        self.probe(&["merge-base", a.as_str(), b.as_str()])
    }

    fn variable(&self, var: &Variable) -> Option<String> {
        match var {
            Variable::Branch(name, BranchVar::Upstream) => {
                self.rev_parse(&RevQuery::Upstream(name.into()))
            }
            _ => self.probe(&["config", "--get", &var.key()]),
        }
    }

    fn plan(&self, base: &Rev) -> Result<Vec<TodoEntry>, GitError> {
        let range = format!("{base}..HEAD");
        let out = self.read(&["log", "--reverse", "--format=%h%x1f%s", &range, "--"])?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let (hash, subject) = l.split_once('\x1f')?;
                Some(TodoEntry {
                    action: TodoAction::Pick,
                    hash: hash.to_string(),
                    subject: subject.to_string(),
                })
            })
            .collect())
    }

    fn rebase_todo(&self) -> Option<Vec<TodoEntry>> {
        let text =
            std::fs::read_to_string(self.git_dir.join("rebase-merge").join("git-rebase-todo"))
                .ok()?;
        todo::parse_todo(&text).ok().filter(|e| !e.is_empty())
    }

    fn command_line(&self, op: &Op) -> String {
        command_line(op)
    }

    fn run(&self, op: &Op) -> Result<Outcome, GitError> {
        self.run_steps(op, false)
    }

    fn run_in_editor(&self, op: &Op) -> Result<Outcome, GitError> {
        self.run_steps(op, true)
    }

    /// Exit 1 only means some paths still differ, so the status is ignored.
    fn refresh_index(&self) {
        let _ = spawn(
            &self.repo_root,
            &["update-index", "-q", "--refresh", "--unmerged"],
            &[],
            None,
        );
    }
}

/// What `git --version` prints, or why git could not be run.
pub fn version() -> Result<String, String> {
    match spawn(Path::new("."), &["--version"], &[], None) {
        Ok(out) if out.status == 0 => Ok(out.stdout.trim().to_string()),
        Ok(out) => Err(out.stderr.trim().to_string()),
        Err(e) => Err(format!("cannot run git: {e}")),
    }
}

fn spawn(
    dir: &Path,
    args: &[&str],
    env: &[(String, String)],
    stdin: Option<&str>,
) -> Result<Output, GitError> {
    let mut cmd = Command::new("git");
    cmd.arg("--no-pager")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    if let Some(input) = stdin {
        // The child may exit without draining stdin; a write error then is fine.
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.as_bytes());
        }
    }
    let out = child.wait_with_output()?;
    Ok(Output {
        status: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// Secret GPG keys as `KEYID uid`. Without gpg the list is empty; the
/// picker still takes a typed key id.
fn signing_keys() -> Vec<String> {
    let Ok(out) = Command::new("gpg")
        .args(["--list-secret-keys", "--with-colons"])
        .stdin(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    let mut pending: Option<String> = None;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let fields: Vec<&str> = line.split(':').collect();
        match fields.first().copied() {
            Some("sec") => {
                keys.extend(pending.take());
                pending = fields.get(4).map(|id| id.to_string());
            }
            Some("uid") => {
                if let (Some(id), Some(uid)) = (pending.take(), fields.get(9)) {
                    keys.push(format!("{id} {uid}"));
                }
            }
            _ => {}
        }
    }
    keys.extend(pending);
    keys
}

/// Every command line of `op`, joined by `&&` as the process log joins them.
pub fn command_line(op: &Op) -> String {
    let cmds: Vec<String> = steps(op).iter().map(|s| display_cmd(&s.args)).collect();
    cmds.join(" && ")
}

/// The command line as the process log shows it.
pub fn display_cmd(args: &[String]) -> String {
    let mut s = String::from("git");
    for a in args {
        s.push(' ');
        if a.contains(' ') {
            s.push('\'');
            s.push_str(a);
            s.push('\'');
        } else {
            s.push_str(a);
        }
    }
    s
}

/// Quote for the POSIX shell git runs `GIT_SEQUENCE_EDITOR` with.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn log_args(query: &LogQuery) -> Vec<String> {
    let o = &query.options;
    let reflog = matches!(query.revs, LogRevs::Reflog(_));
    let mut step = Step::new(["log", "--decorate=full", LOG_FORMAT])
        // The graph's lanes need every child listed above its parents.
        .flag(!reflog, "--date-order")
        .arg("-n")
        .arg(o.limit().to_string())
        .opt("--author=", o.author.as_ref())
        .opt("--grep=", o.grep.as_ref())
        .opt("-G", o.changes.as_ref())
        .opt("-S", o.occurrences.as_ref())
        .opt("-L", o.lines.as_ref())
        // `-L` prints each commit's patch, which would parse as rows.
        .flag(o.lines.is_some(), "--no-patch")
        .flag(o.simplify_by_decoration, "--simplify-by-decoration");
    step = match &query.revs {
        LogRevs::Revs(revs) => step.extend(revs.iter().map(Rev::to_string)),
        LogRevs::LocalBranches => step.arg("--branches"),
        LogRevs::AllBranches => step.extend(["--branches", "--remotes"]),
        LogRevs::All => step.arg("--all"),
        LogRevs::Reflog(rev) => step.arg("--walk-reflogs").arg(rev.to_string()),
    };
    // `-L` names its own file; any other log ends its revisions here.
    if o.lines.is_none() {
        step = step.arg("--");
    }
    step.args
}

fn paths<'a>(step: Step, paths: impl IntoIterator<Item = &'a String>) -> Step {
    step.arg("--").extend(paths.into_iter().cloned())
}

/// Every git command line `op` runs, in order. Pure, so the command lines
/// are tested without running git.
pub fn steps(op: &Op) -> Vec<Step> {
    let one = |s: Step| vec![s];
    match op {
        Op::Stage(p) => one(paths(Step::new(["add"]), p)),
        Op::StageTracked => one(Step::new(["add", "-u"])),
        Op::Unstage { paths: p, unborn } => {
            let base = if *unborn {
                Step::new(["rm", "--cached", "-r", "-q"])
            } else {
                Step::new(["restore", "--staged"])
            };
            one(match p {
                Pathspec::All => base.extend(["--", "."]),
                Pathspec::Paths(p) => paths(base, p),
            })
        }
        Op::Apply { patch, to, reverse } => {
            let mut s = Step::new(["apply"])
                .flag(*to == ApplyTo::Index, "--cached")
                .flag(*reverse, "-R")
                .extend(["--recount", "--whitespace=nowarn"]);
            s.stdin = Some(patch.clone());
            one(s)
        }
        Op::DiscardUnstaged(p) => one(match p {
            Pathspec::All => Step::new(["restore", "--", "."]),
            Pathspec::Paths(p) => paths(Step::new(["restore"]), p),
        }),
        Op::DiscardStaged(p) => one(paths(Step::new(["restore", "--staged", "--worktree"]), p)),
        Op::Clean(p) => one(paths(Step::new(["clean", "-f", "-d"]), p)),
        Op::Commit(c) => one(commit(c)),
        Op::Checkout(rev) => one(Step::new(["checkout"]).arg(rev.to_string())),
        Op::CreateBranch {
            name,
            start,
            checkout,
        } => {
            let s = if *checkout {
                Step::new(["checkout", "-b"])
            } else {
                Step::new(["branch"])
            };
            one(s.arg(name.to_string()).opt("", start.as_ref()))
        }
        Op::RenameBranch { from, to } => one(Step::new(["branch", "--move"])
            .arg(from.to_string())
            .arg(to.to_string())),
        Op::ResetBranch { branch, to } => one(Step::new(["branch", "--force"])
            .arg(branch.to_string())
            .arg(to.to_string())),
        Op::DeleteBranch { name, force } => one(Step::new(["branch", "--delete"])
            .flag(*force, "--force")
            .arg(name.to_string())),
        Op::Merge(m) => one(merge(m)),
        Op::Rebase(r) => one(rebase(r)),
        Op::CherryPick(c) => one(cherry_pick(c)),
        Op::Revert(r) => one(revert(r)),
        Op::Sequencer(seq, step) => {
            let cmd = match seq {
                Sequencer::Rebase => "rebase",
                Sequencer::CherryPick => "cherry-pick",
                Sequencer::Revert => "revert",
            };
            let step = match step {
                SequencerStep::Continue => "--continue",
                SequencerStep::Skip => "--skip",
                SequencerStep::Abort => "--abort",
            };
            one(Step::new([cmd, step]))
        }
        Op::MergeAbort => one(Step::new(["merge", "--abort"])),
        Op::EditTodo(plan) => {
            let mut s = Step::new(["rebase", "--edit-todo"]);
            s.plan = plan.as_ref().map(|p| todo::serialize_todo(p));
            one(s)
        }
        Op::Reset { mode, to } => one(match mode {
            ResetMode::Mixed => Step::new(["reset", "--mixed"]).arg(to.to_string()),
            ResetMode::Soft => Step::new(["reset", "--soft"]).arg(to.to_string()),
            ResetMode::Hard => Step::new(["reset", "--hard"]).arg(to.to_string()),
            ResetMode::Keep => Step::new(["reset", "--keep"]).arg(to.to_string()),
            ResetMode::Index => Step::new(["reset"])
                .arg(to.to_string())
                .extend(["--", ":/"]),
            ResetMode::Worktree => Step::new(["restore", "--source"])
                .arg(to.to_string())
                .extend(["--worktree", "--", ":/"]),
        }),
        Op::Stash(s) => one(stash(s)),
        Op::Tag(t) => one(match t {
            TagOp::Create { name, rev, options } => Step::new(["tag"])
                .flag(options.force, "--force")
                .flag(options.edit, "--edit")
                .flag(options.annotate, "--annotate")
                .flag(options.sign, "--sign")
                .opt("--local-user=", options.local_user.as_ref())
                .arg(name.to_string())
                .arg(rev.to_string()),
            TagOp::Delete(name) => Step::new(["tag", "-d"]).arg(name.to_string()),
        }),
        Op::Remote(r) => one(match r {
            RemoteOp::Add { name, url, fetch } => Step::new(["remote", "add"])
                .flag(*fetch, "-f")
                .arg(name.to_string())
                .arg(url.to_string()),
            RemoteOp::Rename { from, to } => Step::new(["remote", "rename"])
                .arg(from.to_string())
                .arg(to.to_string()),
            RemoteOp::Remove(name) => Step::new(["remote", "remove"]).arg(name.to_string()),
            RemoteOp::Prune(name) => Step::new(["remote", "prune"]).arg(name.to_string()),
        }),
        Op::Push(p) => one(push(p)),
        Op::Pull(p) => one(pull(p)),
        Op::Fetch(f) => one(fetch(f)),
        Op::Submodule(s) => submodule(s),
        Op::Worktree(w) => one(worktree(w)),
        Op::SetVariable(var, value) => set_variable(var, value.as_deref()),
        Op::Seq(ops) => ops.iter().flat_map(steps).collect(),
    }
}

fn commit(c: &Commit) -> Step {
    let s = Step::new(["commit"]);
    let s = match &c.kind {
        CommitKind::New => s,
        CommitKind::Amend => s.arg("--amend"),
        CommitKind::Extend => s.extend(["--amend", "--no-edit"]),
        CommitKind::Fixup(rev) => s.arg(format!("--fixup={rev}")),
        // A plain `--squash` stops in $EDITOR; Magit commits right away.
        CommitKind::Squash(rev) => s.arg(format!("--squash={rev}")).arg("--no-edit"),
    };
    let o = &c.options;
    s.flag(o.all, "--all")
        .flag(o.allow_empty, "--allow-empty")
        .flag(o.no_verify, "--no-verify")
        .flag(o.signoff, "--signoff")
}

fn merge(m: &Merge) -> Step {
    let s = Step::new(["merge"]);
    let s = match m.kind {
        MergeKind::Commit => s.arg("--no-edit"),
        MergeKind::Edit => s.arg("--edit"),
        MergeKind::NoCommit => s.extend(["--no-commit", "--no-ff"]),
        MergeKind::Squash => s.arg("--squash"),
    };
    let o = &m.options;
    let s = match o.ff {
        // `--no-commit` already forces a merge commit.
        _ if m.kind == MergeKind::NoCommit => s,
        FastForward::Allow => s,
        FastForward::Only => s.arg("--ff-only"),
        FastForward::Never => s.arg("--no-ff"),
    };
    s.opt("-Xdiff-algorithm=", o.diff_algorithm.as_ref())
        .opt("--gpg-sign=", o.gpg_sign.as_ref())
        .arg(m.rev.to_string())
}

fn rebase(r: &Rebase) -> Step {
    let o = &r.options;
    let mut s = Step::new(["rebase"])
        .flag(r.plan != Plan::None, "--interactive")
        .flag(o.keep_empty, "--keep-empty")
        .flag(
            o.committer_date_is_author_date,
            "--committer-date-is-author-date",
        )
        .flag(o.ignore_date, "--ignore-date")
        .flag(o.autosquash, "--autosquash")
        .flag(o.autostash, "--autostash")
        .flag(o.no_verify, "--no-verify");
    s = match &r.onto {
        RebaseOnto::Upstream(rev) => s.arg(rev.to_string()),
        RebaseOnto::Subset { onto, after } => {
            s.arg("--onto").arg(onto.to_string()).arg(after.to_string())
        }
        RebaseOnto::Root => s.arg("--root"),
    };
    match &r.plan {
        Plan::None => {}
        Plan::Generated => s.env.push(("GIT_SEQUENCE_EDITOR".into(), "true".into())),
        Plan::Prepared(entries) => s.plan = Some(todo::serialize_todo(entries)),
    }
    s
}

fn cherry_pick(c: &CherryPick) -> Step {
    let o = &c.options;
    Step::new(["cherry-pick"])
        .flag(!c.commit, "--no-commit")
        .opt("--mainline=", o.mainline)
        .opt("--strategy=", o.strategy.as_ref())
        // `--ff` makes no sense without a commit.
        .flag(o.ff && c.commit, "--ff")
        .flag(o.reference, "-x")
        .flag(o.edit, "--edit")
        .arg(c.rev.to_string())
}

fn revert(r: &Revert) -> Step {
    let o = &r.options;
    Step::new(["revert"])
        .flag(!r.commit, "--no-commit")
        .opt("--mainline=", o.mainline)
        .opt("--strategy=", o.strategy.as_ref())
        .flag(r.commit, if o.edit { "--edit" } else { "--no-edit" })
        .arg(r.rev.to_string())
}

fn stash(s: &StashOp) -> Step {
    match s {
        StashOp::Push { what, untracked } => {
            let step = match what {
                StashWhat::Both => Step::new(["stash", "push"]),
                // Untracked files are never staged, so they are left alone.
                StashWhat::Index => return Step::new(["stash", "push", "--staged"]),
                StashWhat::KeepIndex => Step::new(["stash", "push", "--keep-index"]),
            };
            match untracked {
                Untracked::Leave => step,
                Untracked::Include => step.arg("--include-untracked"),
                Untracked::All => step.arg("--all"),
            }
        }
        StashOp::Apply(i) => Step::new(["stash", "apply"]).arg(Rev::stash(*i).to_string()),
        StashOp::Pop(i) => Step::new(["stash", "pop"]).arg(Rev::stash(*i).to_string()),
        StashOp::Drop(i) => Step::new(["stash", "drop"]).arg(Rev::stash(*i).to_string()),
    }
}

fn push(p: &Push) -> Step {
    let o = &p.options;
    Step::new(["push", "-v"])
        .flag(o.force_with_lease, "--force-with-lease")
        .flag(o.force, "--force")
        .flag(o.no_verify, "--no-verify")
        .flag(o.dry_run, "--dry-run")
        .flag(o.tags, "--tags")
        .flag(o.follow_tags, "--follow-tags")
        .arg(p.remote.to_string())
        .extend(p.refspecs.iter().map(ToString::to_string))
}

fn pull(p: &Pull) -> Step {
    let o = &p.options;
    let s = Step::new(["pull"]);
    let s = match o.mode {
        PullMode::Default => s,
        PullMode::FfOnly => s.arg("--ff-only"),
        PullMode::Rebase => s.arg("--rebase"),
    };
    s.flag(o.force, "--force")
        .arg(p.remote.to_string())
        .arg(p.branch.to_string())
}

fn fetch(f: &Fetch) -> Step {
    let o = &f.options;
    let s = Step::new(["fetch"])
        .flag(o.prune, "--prune")
        .flag(o.tags, "--tags")
        .flag(o.force, "--force");
    let s = match &f.from {
        FetchFrom::Remote(name) => s.arg(name.to_string()),
        FetchFrom::All => s.arg("--all"),
    };
    s.opt("", f.refspec.as_ref())
}

fn submodule(s: &SubmoduleOp) -> Vec<Step> {
    let sub = |args: &[&str]| Step::new(["submodule"]).extend(args.iter().copied());
    vec![match s {
        SubmoduleOp::Add { url, path, force } => sub(&["add"])
            .flag(*force, "--force")
            .arg("--")
            .arg(url.to_string())
            .opt("", path.as_ref()),
        SubmoduleOp::Register => sub(&["init"]),
        SubmoduleOp::Populate { recursive, force } => sub(&["update", "--init"])
            .flag(*recursive, "--recursive")
            .flag(*force, "--force"),
        SubmoduleOp::Update {
            recursive,
            no_fetch,
            force,
        } => sub(&["update"])
            .flag(*recursive, "--recursive")
            .flag(*no_fetch, "--no-fetch")
            .flag(*force, "--force"),
        SubmoduleOp::Sync { recursive } => sub(&["sync"]).flag(*recursive, "--recursive"),
        SubmoduleOp::Unpopulate { path, force } => sub(&["deinit"])
            .flag(*force, "--force")
            .arg("--")
            .arg(path.clone()),
        SubmoduleOp::Remove(path) => {
            return vec![
                sub(&["deinit", "--force", "--"]).arg(path.clone()),
                Step::new(["rm", "--force", "--"]).arg(path.clone()),
            ];
        }
    }]
}

fn worktree(w: &WorktreeOp) -> Step {
    let wt = |args: &[&str]| Step::new(["worktree"]).extend(args.iter().copied());
    match w {
        WorktreeOp::Add {
            path,
            branch,
            force,
        } => wt(&["add"])
            .flag(*force, "--force")
            .arg(path.to_string())
            .arg(branch.to_string()),
        WorktreeOp::AddBranch {
            name,
            path,
            start,
            force,
        } => wt(&["add"])
            .flag(*force, "--force")
            .arg("-b")
            .arg(name.to_string())
            .arg(path.to_string())
            .arg(start.to_string()),
        WorktreeOp::Move { from, to, force } => wt(&["move"])
            .flag(*force, "--force")
            .arg(from.clone())
            .arg(to.to_string()),
        WorktreeOp::Remove { path, force } => {
            wt(&["remove"]).flag(*force, "--force").arg(path.clone())
        }
    }
}

fn set_variable(var: &Variable, value: Option<&str>) -> Vec<Step> {
    if let Variable::Branch(name, BranchVar::Upstream) = var {
        return match value {
            Some(v) => vec![
                Step::new(["branch"])
                    .arg(format!("--set-upstream-to={v}"))
                    .arg(name.to_string()),
            ],
            // Through config, so unsetting an unset upstream succeeds as
            // `branch --unset-upstream` would not.
            None => {
                return [BranchVar::Merge, BranchVar::Remote]
                    .map(|v| {
                        Step::new(["config", "--unset"])
                            .arg(Variable::Branch(name.clone(), v).key())
                    })
                    .into();
            }
        };
    }
    vec![match value {
        // `--` keeps a value like `--tags` from reading as an option.
        Some(v) => Step::new(["config", "--"]).arg(var.key()).arg(v),
        None => Step::new(["config", "--unset"]).arg(var.key()),
    }]
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::*;
    use crate::git::op::{
        CherryPickOptions, CommitOptions, LogOptions, MergeOptions, Name, PushOptions,
        RebaseOptions, Refspec, RemoteVar, RevertOptions, TagOptions,
    };

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn render(op: &Op) -> String {
        steps(op)
            .iter()
            .map(|s| {
                let mut line = display_cmd(&s.args);
                for (k, v) in &s.env {
                    line = format!("{k}={v} {line}");
                }
                if s.stdin.is_some() {
                    line.push_str(" <patch");
                }
                if let Some(plan) = &s.plan {
                    line.push_str(&format!(" <<plan {}", plan.trim_end().replace('\n', "; ")));
                }
                line
            })
            .collect::<Vec<_>>()
            .join(" && ")
    }

    #[test]
    fn command_lines() {
        let plan = vec![
            TodoEntry {
                action: TodoAction::Pick,
                hash: "abc1234".into(),
                subject: "one".into(),
            },
            TodoEntry {
                action: TodoAction::Drop,
                hash: "def5678".into(),
                subject: "two".into(),
            },
        ];
        let ops = vec![
            Op::Stage(vec!["a b.txt".into()]),
            Op::StageTracked,
            Op::Unstage {
                paths: Pathspec::All,
                unborn: false,
            },
            Op::Unstage {
                paths: Pathspec::Paths(vec!["x".into()]),
                unborn: true,
            },
            Op::Apply {
                patch: "p".into(),
                to: ApplyTo::Index,
                reverse: true,
            },
            Op::Apply {
                patch: "p".into(),
                to: ApplyTo::Worktree,
                reverse: true,
            },
            Op::DiscardUnstaged(Pathspec::All),
            Op::DiscardStaged(vec!["a".into(), "old".into()]),
            Op::Clean(vec!["junk/".into()]),
            Op::Commit(Commit {
                kind: CommitKind::Squash(rev("HEAD~2")),
                options: CommitOptions {
                    all: true,
                    signoff: true,
                    ..Default::default()
                },
            }),
            Op::Commit(Commit {
                kind: CommitKind::Extend,
                options: CommitOptions::default(),
            }),
            Op::CreateBranch {
                name: name("topic"),
                start: Some(rev("main")),
                checkout: true,
            },
            Op::DeleteBranch {
                name: name("topic"),
                force: true,
            },
            Op::Merge(Merge {
                rev: rev("topic"),
                kind: MergeKind::NoCommit,
                options: MergeOptions {
                    ff: FastForward::Only,
                    diff_algorithm: Some(crate::git::op::DiffAlgorithm::parse("patience").unwrap()),
                    gpg_sign: None,
                },
            }),
            Op::Rebase(Rebase {
                onto: RebaseOnto::Subset {
                    onto: rev("main"),
                    after: rev("abc1234"),
                },
                options: RebaseOptions {
                    autostash: true,
                    ..Default::default()
                },
                plan: Plan::Prepared(plan.clone()),
            }),
            Op::Rebase(Rebase {
                onto: RebaseOnto::Root,
                options: RebaseOptions {
                    autosquash: true,
                    autostash: true,
                    ..Default::default()
                },
                plan: Plan::Generated,
            }),
            Op::Sequencer(Sequencer::CherryPick, SequencerStep::Skip),
            Op::EditTodo(Some(plan)),
            Op::CherryPick(CherryPick {
                rev: rev("abc"),
                commit: false,
                options: CherryPickOptions {
                    ff: true,
                    mainline: NonZeroUsize::new(1),
                    ..Default::default()
                },
            }),
            Op::Revert(Revert {
                rev: rev("abc"),
                commit: true,
                options: RevertOptions::default(),
            }),
            Op::Reset {
                mode: ResetMode::Index,
                to: rev("HEAD~1"),
            },
            Op::Reset {
                mode: ResetMode::Worktree,
                to: rev("HEAD~1"),
            },
            Op::Stash(StashOp::Push {
                what: StashWhat::Index,
                untracked: Untracked::Include,
            }),
            Op::Stash(StashOp::Push {
                what: StashWhat::Both,
                untracked: Untracked::All,
            }),
            Op::Stash(StashOp::Pop(2)),
            Op::Tag(TagOp::Create {
                name: name("v1"),
                rev: rev("HEAD"),
                options: TagOptions {
                    annotate: true,
                    ..Default::default()
                },
            }),
            Op::Push(Push {
                remote: name("origin"),
                refspecs: vec![Refspec::map(&name("main"), "refs/heads/main")],
                options: PushOptions {
                    force_with_lease: true,
                    ..Default::default()
                },
            }),
            Op::Pull(Pull {
                remote: name("origin"),
                branch: name("main"),
                options: crate::git::op::PullOptions {
                    mode: PullMode::Rebase,
                    force: false,
                },
            }),
            Op::Fetch(Fetch {
                from: FetchFrom::All,
                refspec: None,
                options: crate::git::op::FetchOptions {
                    prune: true,
                    ..Default::default()
                },
            }),
            Op::Submodule(SubmoduleOp::Remove("vendor/lib".into())),
            Op::Worktree(WorktreeOp::AddBranch {
                name: name("wip"),
                path: crate::git::op::Location::parse("../wip tree").unwrap(),
                start: rev("main"),
                force: false,
            }),
            Op::SetVariable(Variable::Branch(name("main"), BranchVar::Upstream), None),
            Op::SetVariable(
                Variable::Remote(name("origin"), RemoteVar::TagOpt),
                Some("--no-tags".into()),
            ),
            Op::SetVariable(Variable::PullRebase, None),
            Op::Seq(vec![
                Op::Merge(Merge {
                    rev: rev("topic"),
                    kind: MergeKind::Commit,
                    options: MergeOptions::default(),
                }),
                Op::DeleteBranch {
                    name: name("topic"),
                    force: false,
                },
            ]),
        ];
        let lines = ops.iter().map(render).collect::<Vec<_>>().join("\n");
        insta::assert_snapshot!(lines);
    }

    #[test]
    fn command_line_joins_the_steps_of_an_op() {
        let op = Op::Seq(vec![
            Op::Checkout(rev("main")),
            Op::DeleteBranch {
                name: Name::parse("topic").unwrap(),
                force: false,
            },
        ]);
        let steps: Vec<String> = steps(&op).iter().map(|s| display_cmd(&s.args)).collect();
        assert_eq!(steps.len(), 2);
        assert_eq!(command_line(&op), steps.join(" && "));
        assert!(command_line(&op).starts_with("git checkout main && git branch"));
    }

    #[test]
    fn log_command_lines() {
        let query = LogQuery {
            revs: LogRevs::Revs(vec![rev("HEAD"), rev("origin/main")]),
            options: LogOptions {
                limit: NonZeroUsize::new(20),
                author: Some("A U Thor <a@example.com>".into()),
                changes: Some("fn main".into()),
                ..Default::default()
            },
        };
        insta::assert_snapshot!(display_cmd(&log_args(&query)));
        let reflog = LogQuery {
            revs: LogRevs::Reflog(rev("HEAD")),
            options: LogOptions {
                lines: Some("1,5:src/main.rs".into()),
                ..Default::default()
            },
        };
        insta::assert_snapshot!(display_cmd(&log_args(&reflog)));
    }
}
