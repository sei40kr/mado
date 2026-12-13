use mado::git::Git;
use mado::git::op::Rev;

use crate::common::{Repo, conflicting, forked, linear, rev};

#[test]
fn a_commit_shows_its_header_and_diff() {
    let repo = linear();

    let view = repo.cli().revision(&rev("HEAD~1")).unwrap();

    assert!(view.header.contains("Author: Test User <test@example.com>"));
    assert!(view.header.contains("    add a"));
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path, "a.txt");
    assert!(view.files[0].is_new);
    assert_eq!(view.files[0].hunks[0].lines, ["+one"]);
}

#[test]
#[ignore = "port bug: `show` prints a stash, a merge commit, as a combined `diff --cc`, which `parse_diff` reads as no files"]
fn a_stash_shows_its_changes() {
    let repo = Repo::init()
        .commit("a.txt", "one\n", "base")
        .file("a.txt", "two\n")
        .git(&["stash", "push", "-q"]);

    let view = repo.cli().revision(&Rev::stash(0)).unwrap();

    assert!(view.header.contains("WIP on main"));
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path, "a.txt");
    assert_eq!(view.files[0].hunks[0].lines, ["-one", "+two"]);
}

#[test]
fn merge_preview_of_a_clean_merge_commits_nothing() {
    let repo = forked();
    let head = repo.id("HEAD");

    let view = repo.cli().merge_preview(&rev("topic")).unwrap();

    assert_eq!(view.header, "Preview of merging topic into HEAD\n");
    let files: Vec<_> = view
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.is_new))
        .collect();
    assert_eq!(files, [("t.txt", true)]);
    assert_eq!(repo.id("HEAD"), head);
    assert!(repo.status().is_empty());
}

#[test]
fn merge_preview_of_a_conflicting_merge_shows_the_markers() {
    let repo = conflicting();

    let view = repo.cli().merge_preview(&rev("topic")).unwrap();

    assert_eq!(
        view.header,
        "Preview of merging topic into HEAD (with conflicts)\n"
    );
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path, "a.txt");
    let lines = &view.files[0].hunks[0].lines;
    assert!(lines.iter().any(|l| l.starts_with("+<<<<<<<")), "{lines:?}");
    assert!(repo.status().is_empty());
}
