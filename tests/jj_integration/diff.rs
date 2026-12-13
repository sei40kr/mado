use mado::jj::Jj;
use mado::jj::op::{DiffFormat, DiffQuery, DiffRange, Fileset, Revset, Whitespace};

use crate::common::{Repo, rev};

fn query(range: DiffRange, fileset: Option<&str>, format: DiffFormat) -> DiffQuery {
    DiffQuery {
        range,
        fileset: fileset.map(|f| Fileset::parse(f).unwrap()),
        format,
        context: None,
        whitespace: Whitespace::default(),
    }
}

fn two_changes() -> Repo {
    Repo::init()
        .file("a.txt", "one\n")
        .describe("first")
        .new_change("second")
        .file("a.txt", "two\n")
        .file("b.txt", "new\n")
        .new_change("third")
}

#[test]
fn between_two_revisions_restricted_to_a_fileset() {
    let repo = two_changes();
    let range = DiffRange::Between {
        from: Some(rev("root()")),
        to: Some(rev("@-")),
    };

    let view = repo
        .cli()
        .diff(&query(range, Some("a.txt"), DiffFormat::Git))
        .unwrap();

    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path.as_str(), "a.txt");
    assert!(view.files[0].hunks[0].lines.iter().any(|l| l == "+two"));
}

#[test]
fn non_git_formats_come_back_as_text() {
    let repo = two_changes();

    let view = repo
        .cli()
        .diff(&query(
            DiffRange::Revisions(rev("@-")),
            None,
            DiffFormat::Summary,
        ))
        .unwrap();

    assert!(view.files.is_empty());
    assert_eq!(view.header, "M a.txt\nA b.txt\n");
}

fn summary(repo: &Repo, from: Option<Revset>, to: Option<Revset>) -> String {
    let range = DiffRange::Between { from, to };
    repo.cli()
        .diff(&query(range, None, DiffFormat::Summary))
        .unwrap()
        .header
}

#[test]
fn between_from_only_diffs_to_the_working_copy() {
    let repo = two_changes();

    assert_eq!(
        summary(&repo, Some(rev("root()")), None),
        "A a.txt\nA b.txt\n"
    );
}

#[test]
fn between_to_only_diffs_from_the_working_copy() {
    let repo = two_changes();

    assert_eq!(
        summary(&repo, None, Some(rev("root()"))),
        "D a.txt\nD b.txt\n"
    );
}

#[test]
fn between_neither_diffs_the_working_copy() {
    let repo = Repo::init().file("a.txt", "one\n").describe("wip");

    assert_eq!(summary(&repo, None, None), "A a.txt\n");
}
