use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Once;

use mado::git::cli::GitCli;
use mado::git::op::{Location, Name, Op, Rev};
use mado::git::{Git, Outcome};
use tempfile::TempDir;

/// A throwaway git repository described by chaining steps, each one a git
/// subcommand or a file write, in the order they happen. Also the oracle:
/// its readers go straight to `git`, independently of the adapter under
/// test. The only place the tests run `git` themselves.
pub struct Repo {
    dir: TempDir,
}

impl Repo {
    /// A repository on an unborn `main`.
    pub fn init() -> Self {
        Self::create(&["init", "-q", "-b", "main"]).configured()
    }

    /// A bare repository to push to and fetch from.
    pub fn bare() -> Self {
        Self::create(&["init", "-q", "--bare", "-b", "main"])
    }

    /// A clone of `remote`, which it knows as `origin`.
    pub fn clone_of(remote: &Repo) -> Self {
        Self::create(&["clone", "-q", remote.url(), "."]).configured()
    }

    fn create(args: &[&str]) -> Self {
        isolate();
        let repo = Repo {
            dir: tempfile::tempdir().unwrap(),
        };
        repo.git(args)
    }

    /// Repo-level config, so the adapter's own processes (which get no env
    /// from here) see it too.
    fn configured(self) -> Self {
        self.git(&["config", "user.name", "Test User"])
            .git(&["config", "user.email", "test@example.com"])
            // An operation that opens an editor fails at once instead of
            // waiting for a terminal it never gets.
            .git(&["config", "core.editor", "false"])
    }

    /// The path a remote or a submodule uses to reach this repository.
    pub fn url(&self) -> &str {
        self.dir.path().to_str().unwrap()
    }

    /// The adapter under test, pointed at this repo.
    pub fn cli(&self) -> GitCli {
        GitCli::discover(self.dir.path()).unwrap()
    }

    /// Run `op` through the adapter under test.
    pub fn run(&self, op: &Op) -> Outcome {
        self.cli().run(op).unwrap()
    }

    /// `run`, which must succeed.
    pub fn run_ok(&self, op: &Op) -> Outcome {
        let out = self.run(op);
        assert!(
            out.ok(),
            "{} failed (exit {}): {}",
            out.cmd,
            out.status,
            out.output
        );
        out
    }

    // ---- steps ----

    /// Write (or overwrite) a file in the worktree.
    pub fn file(self, path: &str, content: &str) -> Self {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        self
    }

    /// Write a file and commit it alone.
    pub fn commit(self, path: &str, content: &str, msg: &str) -> Self {
        self.file(path, content)
            .git(&["add", "--", path])
            .git(&["commit", "-q", "-m", msg])
    }

    /// Answer every editor git opens with `msg` as the whole message.
    pub fn editor_writes(self, msg: &str) -> Self {
        self.git(&["config", "core.editor", &format!("echo '{msg}' >")])
    }

    /// Keep the message git prepared, as saving the editor unchanged does.
    pub fn editor_accepts(self) -> Self {
        self.git(&["config", "core.editor", "true"])
    }

    /// Install an executable hook script.
    pub fn hook(self, name: &str, script: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let path = self.dir.path().join(".git/hooks").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        self
    }

    /// Run any git subcommand; panics if it fails.
    pub fn git(self, args: &[&str]) -> Self {
        self.out(args);
        self
    }

    /// Run a git subcommand that must stop, as on a conflict.
    pub fn stopped(self, args: &[&str]) -> Self {
        let out = self.exec(args);
        assert!(!out.status.success(), "git {args:?} unexpectedly succeeded");
        self
    }

    // ---- oracle ----

    /// Stdout of a git subcommand that must succeed, trimmed.
    pub fn out(&self, args: &[&str]) -> String {
        let out = self.exec(args);
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    pub fn lines(&self, args: &[&str]) -> Vec<String> {
        self.out(args).lines().map(str::to_string).collect()
    }

    /// Commit subjects reachable from `rev`, newest first.
    pub fn subjects(&self, rev: &str) -> Vec<String> {
        self.lines(&["log", "--format=%s", rev, "--"])
    }

    /// The full commit message of `rev`.
    pub fn message(&self, rev: &str) -> String {
        self.out(&["log", "-1", "--format=%B", rev, "--"])
    }

    /// The full object id `rev` names.
    pub fn id(&self, rev: &str) -> String {
        self.out(&["rev-parse", "--verify", rev])
    }

    pub fn resolves(&self, rev: &str) -> bool {
        self.exec(&["rev-parse", "--verify", "--quiet", rev])
            .status
            .success()
    }

    /// The parents of `rev`, as full ids.
    pub fn parents(&self, rev: &str) -> Vec<String> {
        self.out(&["log", "-1", "--format=%P", rev, "--"])
            .split_whitespace()
            .map(str::to_string)
            .collect()
    }

    /// The checked-out branch; `None` when detached.
    pub fn current(&self) -> Option<String> {
        let out = self.exec(&["symbolic-ref", "--short", "-q", "HEAD"]);
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// `status --porcelain` rows (`XY path`), untracked files one by one.
    pub fn status(&self) -> Vec<String> {
        let out = self.exec(&["status", "--porcelain", "--untracked-files=all"]);
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn config(&self, key: &str) -> Option<String> {
        let out = self.exec(&["config", "--get", key]);
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// How many entries the stash holds.
    pub fn stash_count(&self) -> usize {
        self.lines(&["stash", "list"]).len()
    }

    /// A file's content in the worktree.
    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap()
    }

    /// A file's content at `rev`, or in the index for `rev` `""`.
    pub fn show(&self, rev: &str, path: &str) -> String {
        let out = self.exec(&["show", &format!("{rev}:{path}")]);
        assert!(out.status.success(), "no {path} at {rev:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub fn exists(&self, path: &str) -> bool {
        self.dir.path().join(path).exists()
    }

    fn exec(&self, args: &[&str]) -> Output {
        Command::new("git")
            .args(args)
            .current_dir(self.dir.path())
            .output()
            .expect("failed to run git")
    }
}

/// Keep the developer's own git setup away from every git this process
/// starts, `GitCli`'s included, as the flake's test check does with a fresh
/// HOME: their config may sign commits or autosquash, and `GIT_EDITOR` would
/// beat a repository's `core.editor`. Panics when `git` is not installed: a
/// missing binary must fail the suite, not quietly turn it into a no-op.
fn isolate() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("git-integration-home");
        fs::create_dir_all(&home).unwrap();
        let inherited: Vec<_> = std::env::vars_os()
            .map(|(key, _)| key)
            .filter(|key| key.to_string_lossy().starts_with("GIT_"))
            .collect();
        // SAFETY: every test calls this before it starts any thread or
        // process, and `Once` holds the other tests back until it returns.
        unsafe {
            for key in inherited {
                std::env::remove_var(key);
            }
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_CONFIG_HOME", &home);
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        }
        let installed = Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(
            installed,
            "the integration tests need a `git` binary on PATH"
        );
    });
}

// ---- shared histories ----

/// `base`, `add a`, `add b` on `main`, each adding its own file.
pub fn linear() -> Repo {
    Repo::init()
        .commit("base.txt", "base\n", "base")
        .commit("a.txt", "one\n", "add a")
        .commit("b.txt", "two\n", "add b")
}

/// From `base`, `main` adds `m.txt` and `topic` adds `t.txt`: they combine
/// cleanly. Checked out on `main`.
pub fn forked() -> Repo {
    Repo::init()
        .commit("base.txt", "base\n", "base")
        .git(&["checkout", "-q", "-b", "topic"])
        .commit("t.txt", "topic\n", "topic change")
        .git(&["checkout", "-q", "main"])
        .commit("m.txt", "main\n", "main change")
}

/// From `base`, `main` and `topic` each rewrite the one line of `a.txt`, so
/// combining them conflicts. Checked out on `main`.
pub fn conflicting() -> Repo {
    Repo::init()
        .commit("a.txt", "base\n", "base")
        .git(&["checkout", "-q", "-b", "topic"])
        .commit("a.txt", "topic\n", "topic change")
        .git(&["checkout", "-q", "main"])
        .commit("a.txt", "main\n", "main change")
}

// ---- value objects for literals the tests know are valid ----

pub fn rev(s: &str) -> Rev {
    Rev::parse(s).unwrap()
}

pub fn name(s: &str) -> Name {
    Name::parse(s).unwrap()
}

pub fn location(s: &str) -> Location {
    Location::parse(s).unwrap()
}
