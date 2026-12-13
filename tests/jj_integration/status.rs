use mado::jj::Jj;
use mado::jj::op::BookmarkRef;
use mado::jj::types::LogRow;

use crate::common::{Repo, rev};

#[test]
fn snapshot_reads_working_copy_diff_log_and_bookmarks() {
    let repo = Repo::init()
        .file("a.txt", "hello\n")
        .describe("first change")
        .bookmark("main")
        .new_change("second change")
        .file("a.txt", "hello\nline2\n")
        .file("b.txt", "new\n");

    let snapshot = repo.cli().snapshot(None).unwrap();

    let wc = snapshot.working_copy.expect("working copy entry");
    assert!(wc.is_working_copy);
    assert_eq!(wc.subject, "second change");

    assert_eq!(snapshot.parents.len(), 1);
    assert_eq!(snapshot.parents[0].subject, "first change");

    // The snapshot picked up the external file edits.
    let paths: Vec<&str> = snapshot.diff.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, vec!["a.txt", "b.txt"]);
    assert!(snapshot.diff[1].is_new);
    assert!(!snapshot.diff[0].hunks.is_empty());

    // Log contains both changes plus the root; bookmarks list has main.
    let subjects: Vec<String> = snapshot
        .log
        .iter()
        .filter_map(|r| match r {
            LogRow::Rev(e) => Some(e.subject.clone()),
            LogRow::Graph(_) => None,
        })
        .collect();
    assert!(subjects.contains(&"first change".to_string()));
    assert!(subjects.contains(&"second change".to_string()));
    assert!(
        snapshot
            .bookmarks
            .iter()
            .any(|b| matches!(b, BookmarkRef::Local(n) if n.as_str() == "main"))
    );
    assert!(snapshot.conflicts.is_empty());

    // The operation the repository is at, for the top bar.
    let op = snapshot.operation.expect("the current operation");
    assert!(op.is_current);
    assert_eq!(op.description, "snapshot working copy");
}

#[test]
fn snapshot_log_section_follows_the_configured_revset() {
    let repo = Repo::init()
        .describe("first change")
        .new_change("second change");

    let snapshot = repo.cli().snapshot(Some(&rev("@"))).unwrap();

    let revs = snapshot
        .log
        .iter()
        .filter(|r| matches!(r, LogRow::Rev(_)))
        .count();
    assert_eq!(revs, 1);
}

#[test]
fn snapshot_lists_conflicts_with_their_kind() {
    let repo = Repo::init()
        .file("a.txt", "base\n")
        .describe("base")
        .new_change("left")
        .file("a.txt", "left\n")
        .new_change_on("@--", "right")
        .file("a.txt", "right\n")
        .jj(&[
            "new",
            "-m",
            "merge",
            "description(substring:left)",
            "description(substring:right)",
        ]);

    let snapshot = repo.cli().snapshot(None).unwrap();

    let conflicts: Vec<(String, String)> = snapshot
        .conflicts
        .into_iter()
        .map(|(path, kind)| (path.to_string(), kind))
        .collect();
    assert_eq!(conflicts, [("a.txt".into(), "2-sided conflict".into())]);
}
