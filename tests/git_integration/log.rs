use std::num::NonZeroUsize;

use mado::git::Git;
use mado::git::op::{LogOptions, LogQuery, LogRevs};
use mado::git::types::LogEntry;

use crate::common::{Repo, forked, linear, rev};

fn log(repo: &Repo, revs: LogRevs, options: LogOptions) -> Vec<LogEntry> {
    repo.cli().log(&LogQuery { revs, options }).unwrap()
}

fn subjects(entries: &[LogEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.subject.as_str()).collect()
}

fn head() -> LogRevs {
    LogRevs::Revs(vec![rev("HEAD")])
}

/// `a.txt` gains `foo`, then `bar` below it; `b.txt` comes in between.
fn edits() -> Repo {
    Repo::init()
        .commit("a.txt", "x\n", "base")
        .commit("a.txt", "x\nfoo\n", "add foo")
        .commit("b.txt", "b\n", "add b")
        .commit("a.txt", "x\nfoo\nbar\n", "add bar")
}

#[test]
fn revs_read_newest_first_with_their_decorations() {
    let repo = linear().git(&["tag", "v1", "HEAD~2"]);

    let entries = log(&repo, head(), LogOptions::default());

    assert_eq!(subjects(&entries), ["add b", "add a", "base"]);
    assert_eq!(entries[0].hash, repo.out(&["rev-parse", "--short", "HEAD"]));
    assert_eq!(entries[0].refs, "HEAD -> refs/heads/main");
    assert_eq!(entries[2].refs, "tag: refs/tags/v1");
    assert_eq!(entries[0].author, "Test User");
    assert!(!entries[0].date.is_empty());
}

#[test]
fn decorations_tell_a_slashed_local_branch_from_a_remote() {
    let repo =
        linear()
            .git(&["branch", "feat/x"])
            .git(&["update-ref", "refs/remotes/origin/x", "HEAD"]);

    let entries = log(&repo, head(), LogOptions::default());

    assert_eq!(
        entries[0].refs,
        "HEAD -> refs/heads/main, refs/remotes/origin/x, refs/heads/feat/x"
    );
}

#[test]
fn entries_carry_their_parents() {
    let repo = forked().git(&["merge", "-q", "--no-ff", "-m", "merge topic", "topic"]);

    let entries = log(&repo, head(), LogOptions::default());

    let short = |rev: &str| repo.out(&["rev-parse", "--short", rev]);
    assert_eq!(entries[0].subject, "merge topic");
    assert_eq!(entries[0].parents, [short("HEAD^1"), short("HEAD^2")]);
    let root = entries.last().unwrap();
    assert_eq!(root.subject, "base");
    assert!(root.parents.is_empty());
}

#[test]
fn no_commit_is_listed_before_its_children() {
    // Every commit at one timestamp: git's default order then lists the
    // topic tip, reached straight from its ref, above the merge that is its
    // child, and the graph's lanes cannot be drawn.
    let repo = Repo::init();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(repo.url())
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    let commit = |msg: &str| git(&["commit", "-q", "--allow-empty", "-m", msg]);
    commit("base");
    git(&["checkout", "-q", "-b", "topic"]);
    commit("topic change");
    git(&["checkout", "-q", "main"]);
    commit("main change");
    git(&["merge", "-q", "--no-ff", "-m", "merge topic", "topic"]);
    commit("after");

    let entries = log(&repo, LogRevs::All, LogOptions::default());

    for (i, entry) in entries.iter().enumerate() {
        let above: Vec<&str> = entries[..i].iter().map(|e| e.hash.as_str()).collect();
        for parent in &entry.parents {
            assert!(
                !above.contains(&parent.as_str()),
                "{parent} is listed above its child {}: {:?}",
                entry.hash,
                subjects(&entries)
            );
        }
    }
}

#[test]
fn a_range_reads_only_its_commits() {
    let repo = forked();

    let entries = log(
        &repo,
        LogRevs::Revs(vec![rev("main..topic")]),
        LogOptions::default(),
    );

    assert_eq!(subjects(&entries), ["topic change"]);
}

#[test]
fn limit_caps_the_count() {
    let repo = linear();

    let entries = log(
        &repo,
        head(),
        LogOptions {
            limit: NonZeroUsize::new(2),
            ..Default::default()
        },
    );

    assert_eq!(subjects(&entries), ["add b", "add a"]);
}

#[test]
fn author_and_grep_filter_commits() {
    let repo = linear().file("c.txt", "c\n").git(&["add", "c.txt"]).git(&[
        "commit",
        "-q",
        "--author=Other Person <other@example.com>",
        "-m",
        "add c",
    ]);

    let by_other = log(
        &repo,
        head(),
        LogOptions {
            author: Some("Other Person <other@example.com>".into()),
            ..Default::default()
        },
    );
    let adding = log(
        &repo,
        head(),
        LogOptions {
            grep: Some("^add [ab]".into()),
            ..Default::default()
        },
    );

    assert_eq!(subjects(&by_other), ["add c"]);
    assert_eq!(subjects(&adding), ["add b", "add a"]);
}

#[test]
fn changes_and_occurrences_search_the_diffs() {
    let repo = edits();

    let changing_bar = log(
        &repo,
        head(),
        LogOptions {
            changes: Some("ba[r]".into()),
            ..Default::default()
        },
    );
    let counting_foo = log(
        &repo,
        head(),
        LogOptions {
            occurrences: Some("foo".into()),
            ..Default::default()
        },
    );

    assert_eq!(subjects(&changing_bar), ["add bar"]);
    assert_eq!(subjects(&counting_foo), ["add foo"]);
}

#[test]
fn lines_trace_a_range_of_a_file() {
    let repo = edits();

    let entries = log(
        &repo,
        head(),
        LogOptions {
            lines: Some("2,2:a.txt".into()),
            ..Default::default()
        },
    );

    assert_eq!(subjects(&entries), ["add foo"]);
}

#[test]
fn simplify_by_decoration_keeps_decorated_commits() {
    let repo = linear().git(&["tag", "v1", "HEAD~2"]);

    let entries = log(
        &repo,
        head(),
        LogOptions {
            simplify_by_decoration: true,
            ..Default::default()
        },
    );

    assert_eq!(subjects(&entries), ["add b", "base"]);
}

/// `forked`, plus `side` reachable only from a remote-tracking branch and
/// `loose` only from a tag.
fn many_refs() -> Repo {
    forked()
        .git(&["checkout", "-q", "--detach", "main"])
        .commit("s.txt", "side\n", "side")
        .git(&["update-ref", "refs/remotes/origin/side", "HEAD"])
        .git(&["checkout", "-q", "--detach", "main"])
        .commit("l.txt", "loose\n", "loose")
        .git(&["tag", "loose"])
        .git(&["checkout", "-q", "main"])
}

fn sorted(entries: &[LogEntry]) -> Vec<&str> {
    let mut s = subjects(entries);
    s.sort_unstable();
    s
}

#[test]
fn local_branches_read_every_local_branch() {
    let entries = log(&many_refs(), LogRevs::LocalBranches, LogOptions::default());

    assert_eq!(sorted(&entries), ["base", "main change", "topic change"]);
}

#[test]
fn all_branches_add_remote_tracking_branches() {
    let entries = log(&many_refs(), LogRevs::AllBranches, LogOptions::default());

    assert_eq!(
        sorted(&entries),
        ["base", "main change", "side", "topic change"]
    );
}

#[test]
fn all_reads_every_ref() {
    let entries = log(&many_refs(), LogRevs::All, LogOptions::default());

    assert_eq!(
        sorted(&entries),
        ["base", "loose", "main change", "side", "topic change"]
    );
}

#[test]
fn reflog_walks_where_the_ref_has_been() {
    let repo = linear().git(&["reset", "-q", "--hard", "HEAD~1"]);

    let entries = log(&repo, LogRevs::Reflog(rev("HEAD")), LogOptions::default());

    assert_eq!(subjects(&entries), ["add a", "add b", "add a", "base"]);
}

#[test]
fn details_name_the_author_and_count_each_file() {
    let repo = edits()
        .file("a.txt", "y\nfoo\nbar\nbaz\n")
        .file("c.txt", "c\n")
        .git(&["add", "a.txt", "c.txt"])
        .git(&["commit", "-q", "-m", "two files"]);

    let details = repo.cli().commit_details(&rev("HEAD")).unwrap();

    assert_eq!(details.author, "Test User <test@example.com>");
    let date = repo.out(&[
        "log",
        "-1",
        "--format=%ad",
        "--date=format:%Y-%m-%d %H:%M %z",
    ]);
    assert_eq!(details.date, date);
    let files: Vec<_> = details
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.added, f.removed))
        .collect();
    assert_eq!(files, [("a.txt", 2, 1), ("c.txt", 1, 0)]);
}

#[test]
fn details_of_a_merge_count_against_its_first_parent() {
    let repo = forked().git(&["merge", "-q", "--no-ff", "-m", "merge topic", "topic"]);

    let details = repo.cli().commit_details(&rev("HEAD")).unwrap();

    let merged = repo.lines(&["diff", "--name-only", "HEAD^1", "HEAD"]);
    let paths: Vec<_> = details.files.iter().map(|f| f.path.clone()).collect();
    assert!(!paths.is_empty());
    assert_eq!(paths, merged);
}
