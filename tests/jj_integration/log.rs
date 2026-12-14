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

#[test]
fn the_graph_traces_to_each_revisions_parents() {
    let repo = Repo::init()
        .jj(&["config", "set", "--repo", "ui.graph.style", "curved"])
        .describe("root1")
        .new_change("a1")
        .new_change("a2")
        .new_change("a3")
        .new_change_on("description(substring:a1)", "side1")
        .new_change("side2")
        .jj(&[
            "new",
            "description(substring:a3)",
            "description(substring:side2)",
            "-m",
            "merge",
        ])
        .new_change("top")
        .new_change_on("description(substring:a2)", "other")
        .new_change_on("description(substring:root1)", "third")
        .jj(&[
            "new",
            "description(substring:other)",
            "description(substring:third)",
            "description(substring:top)",
            "-m",
            "octo",
        ]);

    let rows = repo
        .cli()
        .log(&LogQuery {
            scope: LogScope::Revset(rev(
                "all() ~ description(substring:a2) ~ description(substring:side1)",
            )),
            limit: None,
        })
        .unwrap();

    let revs = revs(&rows);
    let edges = mado::jj::graph::edges(&rows).expect("a curved graph");
    let parents: Vec<String> = revs
        .iter()
        .zip(&edges)
        .map(|(e, edges)| {
            let to: Vec<String> = edges
                .iter()
                .map(|p| {
                    let dash = if p.dashed { "~" } else { "" };
                    format!("{dash}{}", revs[p.to].subject)
                })
                .collect();
            format!("{}: {}", e.subject, to.join(" "))
        })
        .collect();
    assert_eq!(
        parents,
        [
            "octo: other third top",
            "top: merge",
            "merge: a3 side2",
            "side2: ~a1",
            "a3: ~a1",
            "third: root1",
            "other: ~a1",
            "a1: root1",
            "root1: ",
            ": ",
        ]
    );
}
