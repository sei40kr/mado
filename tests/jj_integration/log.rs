use std::num::NonZeroUsize;

use mado::jj::Jj;
use mado::jj::op::{LogQuery, LogScope};
use mado::jj::types::LogRow;

use crate::common::{Repo, rev};

fn revs(rows: &[LogRow]) -> Vec<&mado::jj::types::RevEntry> {
    rows.iter()
        .filter_map(|r| match r {
            LogRow::Rev(e) => Some(e),
            LogRow::Graph(_) => None,
        })
        .collect()
}

#[test]
fn revset_scope_lists_its_changes_with_bookmarks() {
    let repo = Repo::init()
        .describe("first change")
        .bookmark("main")
        .new_change("second change");

    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Revset(rev("::")),
            limit: None,
        })
        .unwrap();

    let revs = revs(&rows);
    assert_eq!(revs.len(), 3); // two changes + root
    assert!(
        revs.iter()
            .any(|e| e.bookmarks.iter().any(|b| b.to_string() == "main"))
    );
}

#[test]
fn limit_caps_the_rows() {
    let repo = Repo::init()
        .describe("first change")
        .new_change("second change");

    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Revset(rev("::")),
            limit: NonZeroUsize::new(1),
        })
        .unwrap();

    assert_eq!(revs(&rows).len(), 1);
}

#[test]
fn default_scope_uses_jjs_own_revset() {
    let repo = Repo::init();
    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Default,
            limit: None,
        })
        .unwrap();
    assert!(revs(&rows).iter().any(|e| e.is_working_copy));
}

#[test]
fn evolution_scope_parses_through_the_log_parser() {
    let repo = Repo::init();
    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Evolution(rev("@")),
            limit: None,
        })
        .unwrap();
    assert!(revs(&rows).iter().any(|e| e.is_working_copy));
}

#[test]
fn description_body_follows_its_revision() {
    let repo = Repo::init().describe("subject\n\nbody line");

    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Revset(rev("@")),
            limit: None,
        })
        .unwrap();

    let revs = revs(&rows);
    assert_eq!(revs[0].subject, "subject");
    let body: Vec<&str> = revs[0].body.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(body, ["", "body line"]);
}
