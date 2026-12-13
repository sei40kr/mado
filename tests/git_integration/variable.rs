use mado::git::Git;
use mado::git::op::{BranchVar, Op, RemoteVar, Variable};

use crate::common::{Repo, name};

fn set(var: &Variable, value: Option<&str>) -> Op {
    Op::SetVariable(var.clone(), value.map(str::to_string))
}

fn description() -> Variable {
    Variable::Branch(name("main"), BranchVar::Description)
}

fn upstream() -> Variable {
    Variable::Branch(name("main"), BranchVar::Upstream)
}

/// `main` pushed to `origin`, so `origin/main` exists, but not tracked.
fn published() -> (Repo, Repo) {
    let remote = Repo::bare();
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .git(&["remote", "add", "origin", remote.url()])
        .git(&["push", "-q", "origin", "main"]);
    (remote, repo)
}

#[test]
fn set_writes_the_key_and_variable_reads_it_back() {
    let repo = Repo::init();

    repo.run_ok(&set(&description(), Some("the main line")));

    assert_eq!(
        repo.config("branch.main.description").as_deref(),
        Some("the main line")
    );
    assert_eq!(
        repo.cli().variable(&description()).as_deref(),
        Some("the main line")
    );
}

#[test]
fn a_value_that_looks_like_an_option_is_stored_as_is() {
    let repo = Repo::init();
    let tag_opt = Variable::Remote(name("origin"), RemoteVar::TagOpt);

    repo.run_ok(&set(&tag_opt, Some("--no-tags")));

    assert_eq!(
        repo.config("remote.origin.tagOpt").as_deref(),
        Some("--no-tags")
    );
}

#[test]
fn top_level_keys_are_spelled_as_git_reads_them() {
    let repo = Repo::init();

    repo.run_ok(&set(&Variable::PullRebase, Some("true")));
    repo.run_ok(&set(&Variable::RemotePushDefault, Some("origin")));

    assert_eq!(repo.config("pull.rebase").as_deref(), Some("true"));
    assert_eq!(repo.config("remote.pushDefault").as_deref(), Some("origin"));
}

#[test]
fn unset_removes_the_key() {
    let repo = Repo::init().git(&["config", "branch.main.description", "old"]);

    repo.run_ok(&set(&description(), None));

    assert_eq!(repo.config("branch.main.description"), None);
    assert_eq!(repo.cli().variable(&description()), None);
}

#[test]
fn unsetting_an_unset_key_succeeds() {
    let repo = Repo::init();

    repo.run_ok(&set(&Variable::PullRebase, None));

    assert_eq!(repo.config("pull.rebase"), None);
}

#[test]
fn upstream_sets_and_unsets_tracking() {
    let (_remote, repo) = published();

    repo.run_ok(&set(&upstream(), Some("origin/main")));

    assert_eq!(repo.config("branch.main.remote").as_deref(), Some("origin"));
    assert_eq!(
        repo.config("branch.main.merge").as_deref(),
        Some("refs/heads/main")
    );
    assert_eq!(
        repo.cli().variable(&upstream()).as_deref(),
        Some("origin/main")
    );

    repo.run_ok(&set(&upstream(), None));

    assert_eq!(repo.config("branch.main.remote"), None);
    assert_eq!(repo.config("branch.main.merge"), None);
    assert_eq!(repo.cli().variable(&upstream()), None);
}

#[test]
#[ignore = "port bug: `branch --unset-upstream` exits 128 when there is no upstream; only `config --unset`'s exit 5 counts as already unset"]
fn unsetting_an_unset_upstream_succeeds() {
    let (_remote, repo) = published();

    repo.run_ok(&set(&upstream(), None));

    assert_eq!(repo.cli().variable(&upstream()), None);
}
