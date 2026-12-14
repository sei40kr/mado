use mado::jj::Jj;
use mado::jj::types::OpLogRow;

use crate::common::Repo;

fn ops(repo: &Repo) -> Vec<mado::jj::types::OpEntry> {
    repo.cli()
        .op_log()
        .unwrap()
        .into_iter()
        .filter_map(|r| match r {
            OpLogRow::Op(o) => Some(o),
            OpLogRow::Graph(_) => None,
        })
        .collect()
}

#[test]
fn op_log_marks_the_current_operation() {
    let repo = Repo::init();
    let ops = ops(&repo);
    assert!(ops.iter().any(|o| o.is_current));
}

#[test]
fn op_log_names_the_root_operation_without_a_time() {
    let repo = Repo::init();
    let root = ops(&repo).pop().unwrap();
    assert_eq!(root.description, "root()");
    assert_eq!(root.time, "");
}

#[test]
fn op_show_describes_an_operation() {
    let repo = Repo::init().describe("first change");
    let current = ops(&repo).into_iter().find(|o| o.is_current).unwrap();

    let text = repo.cli().op_show(&current.id).unwrap();

    assert!(text.contains("describe"), "{text}");
}

#[test]
fn op_summary_lists_the_commits_an_operation_changed() {
    let repo = Repo::init().describe("before");
    let repo = repo.describe("after");
    let current = ops(&repo).into_iter().find(|o| o.is_current).unwrap();

    let summary = repo.cli().op_summary(&current.id).unwrap();

    let args = summary.args.expect("the command line");
    assert!(args.starts_with("jj describe"), "{args}");
    let added: Vec<_> = summary.commits.iter().filter(|c| c.added).collect();
    let hidden: Vec<_> = summary.commits.iter().filter(|c| !c.added).collect();
    assert_eq!(added.len(), 1, "{:?}", summary.commits);
    assert!(added[0].rest.ends_with("after"), "{:?}", added[0]);
    assert_eq!(hidden.len(), 1, "{:?}", summary.commits);
    assert!(hidden[0].rest.starts_with("(hidden)"), "{:?}", hidden[0]);
    assert!(hidden[0].rest.ends_with("before"), "{:?}", hidden[0]);
}

#[test]
fn op_restore_rolls_the_repo_back() {
    let repo = Repo::init().describe("before");
    let target = ops(&repo).into_iter().find(|o| o.is_current).unwrap();
    let repo = repo.describe("after");

    let out = repo.cli().op_restore(&target.id).unwrap();

    assert!(out.ok(), "{}", out.output);
    assert_eq!(repo.show("@", "description.first_line()"), "before");
}
