use mado::jj::Jj;
use mado::jj::types::undo_target;

use crate::common::Repo;

#[test]
fn undo_then_redo_walk_the_operation_log() {
    let repo = Repo::init().describe("before").describe("after");
    let cli = repo.cli();

    let out = cli.undo().unwrap();
    assert!(out.ok(), "{}", out.output);
    assert_eq!(repo.show("@", "description.first_line()"), "before");

    let out = cli.redo().unwrap();
    assert!(out.ok(), "{}", out.output);
    assert_eq!(repo.show("@", "description.first_line()"), "after");
}

#[test]
fn the_op_log_marks_the_operation_each_undo_restores() {
    let repo = Repo::init()
        .describe("one")
        .describe("two")
        .describe("three");
    let cli = repo.cli();

    for _ in 0..2 {
        let rows = cli.op_log().unwrap();
        let marked = undo_target(&rows).expect("an operation to return to");

        let out = cli.undo().unwrap();

        assert!(out.ok(), "{}", out.output);
        let restored = out
            .output
            .lines()
            .find_map(|l| l.strip_prefix("Restored to operation: "))
            .expect("jj names the operation it restored");
        assert!(
            restored.starts_with(marked.as_str()),
            "{marked}: {restored}"
        );
    }
    // The second undo went past the first one's operation, not back to it.
    assert_eq!(repo.show("@", "description.first_line()"), "one");
}
