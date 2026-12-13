//! Pure parsers for jj output. No I/O here — everything is unit-testable
//! against fixture strings.
//!
//! Log and op-log rows are produced by templates that start each record with
//! a NUL byte (see `client`), so a line containing NUL is a data row — the
//! text before the first NUL is the graph prefix — a line with `BODY_MARK`
//! continues the preceding revision's description, and any other line is a
//! pure graph line ("│", "├─╯", "~").

use super::op::{BookmarkRef, ChangeId, CommitId, OperationId, RepoPath, TagName, WorkspaceName};
use super::types::{
    FileDiff, Hunk, LogRow, OpCommit, OpEntry, OpLogRow, OpSummary, RevEntry, WorkspaceRow,
};

/// Starts a description continuation line in `LOG_TEMPLATE` output; the text
/// before it is the graph prefix.
pub const BODY_MARK: char = '\x1e';

/// Parse the output of `jj log`/`jj evolog` run with `LOG_TEMPLATE`.
pub fn parse_log_rows(text: &str) -> Vec<LogRow> {
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(rev) = parse_rev_line(line) {
            rows.push(LogRow::Rev(rev));
            continue;
        }
        if let (Some((graph, body)), Some(LogRow::Rev(rev))) =
            (line.split_once(BODY_MARK), rows.last_mut())
        {
            rev.body.push((graph.to_string(), body.to_string()));
            continue;
        }
        rows.push(LogRow::Graph(line.to_string()));
    }
    rows
}

/// Like `parse_log_rows` but keeps only the revisions (for `--no-graph`
/// reads such as the working-copy header).
pub fn parse_rev_entries(text: &str) -> Vec<RevEntry> {
    text.lines().filter_map(parse_rev_line).collect()
}

fn parse_rev_line(line: &str) -> Option<RevEntry> {
    let (graph, rest) = line.split_once('\0')?;
    let mut f = rest.split('\0');
    let change_id = ChangeId::parse(f.next()?).ok()?;
    let commit_id = CommitId::parse(f.next()?).ok()?;
    let bookmarks = f
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|b| BookmarkRef::parse(b).ok())
        .collect();
    let tags = f.next().unwrap_or("").to_string();
    let subject = f.next().unwrap_or("").to_string();
    let author = f.next().unwrap_or("").to_string();
    let date = f.next().unwrap_or("").to_string();
    let flags = f.next().unwrap_or("");
    // A missing or bad length colors the whole id as prefix.
    let change_id_prefix_len = f
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(change_id.as_str().len());
    let commit_id_prefix_len = f
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(commit_id.as_str().len());
    let working_copies = f.next().unwrap_or("").to_string();
    Some(RevEntry {
        graph: graph.to_string(),
        change_id,
        commit_id,
        change_id_prefix_len,
        commit_id_prefix_len,
        bookmarks,
        tags,
        subject,
        author,
        date,
        is_working_copy: flags.contains('@'),
        has_conflict: flags.contains('C'),
        is_empty: flags.contains('E'),
        is_immutable: flags.contains('I'),
        is_root: flags.contains('R'),
        is_divergent: flags.contains('D'),
        is_hidden: flags.contains('H'),
        working_copies,
        body: Vec::new(),
    })
}

/// Parse the output of `jj op log` run with `OP_TEMPLATE`.
pub fn parse_op_rows(text: &str) -> Vec<OpLogRow> {
    text.lines()
        .map(|line| match parse_op_line(line) {
            Some(op) => OpLogRow::Op(op),
            None => OpLogRow::Graph(line.to_string()),
        })
        .collect()
}

fn parse_op_line(line: &str) -> Option<OpEntry> {
    let (graph, rest) = line.split_once('\0')?;
    let mut f = rest.split('\0');
    let id = OperationId::parse(f.next()?).ok()?;
    Some(OpEntry {
        graph: graph.to_string(),
        id,
        description: f.next().unwrap_or("").to_string(),
        time: f.next().unwrap_or("").to_string(),
        is_current: f.next().unwrap_or("").contains('@'),
    })
}

/// Parse `jj op show --no-graph`: the `args:` line and the `+` / `-` lines
/// under "Changed commits:". The other sections (working copy, bookmarks)
/// are left out.
pub fn parse_op_show(text: &str) -> OpSummary {
    let mut summary = OpSummary::default();
    let mut in_commits = false;
    for line in text.lines() {
        if let Some(args) = line.strip_prefix("args: ") {
            summary.args.get_or_insert_with(|| args.to_string());
            continue;
        }
        let added = match line.as_bytes().first() {
            Some(b'+') => true,
            Some(b'-') => false,
            _ => {
                in_commits = line == "Changed commits:";
                continue;
            }
        };
        if !in_commits {
            continue;
        }
        let mut words = line[1..].trim_start().splitn(3, ' ');
        if let (Some(change_id), Some(commit_id)) = (words.next(), words.next()) {
            summary.commits.push(OpCommit {
                added,
                change_id: change_id.to_string(),
                commit_id: commit_id.to_string(),
                rest: words.next().unwrap_or("").to_string(),
            });
        }
    }
    summary
}

/// Parse `jj bookmark list -T '...'` output: `name NUL remote` per line.
pub fn parse_bookmarks(text: &str) -> Vec<BookmarkRef> {
    text.lines()
        .filter_map(|l| {
            let (name, remote) = l.split_once('\0')?;
            let text = if remote.is_empty() {
                name.to_string()
            } else {
                format!("{name}@{remote}")
            };
            BookmarkRef::parse(&text).ok()
        })
        .collect()
}

/// Parse `jj tag list -T 'name ++ "\n"'` output.
pub fn parse_tags(text: &str) -> Vec<TagName> {
    text.lines()
        .filter_map(|l| TagName::parse(l).ok())
        .collect()
}

/// Parse `jj workspace list` output under `WORKSPACE_TEMPLATE`: one
/// `name NUL root NUL change id NUL subject NUL current` line per workspace.
pub fn parse_workspaces(text: &str) -> Vec<WorkspaceRow> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\0');
            Some(WorkspaceRow {
                name: WorkspaceName::parse(f.next()?).ok()?,
                root: f.next()?.into(),
                target: ChangeId::parse(f.next()?).ok()?,
                subject: f.next()?.to_string(),
                current: f.next()? == "1",
            })
        })
        .collect()
}

/// Parse `jj resolve --list` output: one `path    description` per line,
/// as the path and jj's description of the conflict ("2-sided conflict").
/// (jj exits non-zero when there are no conflicts; callers pass "" then.)
pub fn parse_conflict_list(text: &str) -> Vec<(RepoPath, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (path, kind) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
            Some((RepoPath::parse(path).ok()?, kind.trim().to_string()))
        })
        .collect()
}

/// Parse `jj diff --git` unified output into per-file diffs with hunks.
pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut cur: Option<FileDiff> = None;
    let mut cur_hunk: Option<Hunk> = None;

    let flush_hunk = |cur: &mut Option<FileDiff>, hunk: &mut Option<Hunk>| {
        if let (Some(f), Some(h)) = (cur.as_mut(), hunk.take()) {
            f.hunks.push(h);
        }
    };

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_hunk(&mut cur, &mut cur_hunk);
            if let Some(f) = cur.take() {
                files.push(f);
            }
            // Fallback path from the `diff --git a/X b/Y` line; the
            // `+++`/`---` header lines below take precedence.
            cur = rest
                .split_once(" b/")
                .and_then(|(_, b)| RepoPath::parse(&unquote(b)).ok())
                .map(FileDiff::new);
            continue;
        }
        let Some(fd) = cur.as_mut() else { continue };

        if let Some(hunk) = cur_hunk
            .as_mut()
            .filter(|_| matches!(line.as_bytes().first(), Some(b' ' | b'+' | b'-' | b'\\')))
        {
            hunk.lines.push(line.to_string());
        } else if line.starts_with("@@") {
            flush_hunk(&mut cur, &mut cur_hunk);
            cur_hunk = parse_hunk_header(line);
        } else if line.starts_with("new file mode") {
            fd.is_new = true;
        } else if line.starts_with("deleted file mode") {
            fd.is_deleted = true;
        } else if let Some(p) = line.strip_prefix("rename from ") {
            fd.old_path = RepoPath::parse(&unquote(p)).ok();
        } else if let Some(p) = line.strip_prefix("rename to ") {
            if let Ok(p) = RepoPath::parse(&unquote(p)) {
                fd.path = p;
            }
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            fd.is_binary = true;
        } else if let Some(p) = line.strip_prefix("--- a/") {
            if fd.old_path.is_none() && !fd.is_new {
                fd.old_path = RepoPath::parse(&unquote(p))
                    .ok()
                    .filter(|op| *op != fd.path);
            }
        } else if let Some(p) = line.strip_prefix("+++ b/")
            && let Ok(p) = RepoPath::parse(&unquote(p))
        {
            fd.path = p;
        }
        // "index ...", "old mode", "similarity index", "--- /dev/null",
        // "+++ /dev/null" need no handling.
    }
    flush_hunk(&mut cur, &mut cur_hunk);
    if let Some(f) = cur.take() {
        files.push(f);
    }
    files
}

/// Parse `@@ -a,b +c,d @@ ctx` (counts default to 1 when omitted).
fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let parse_pair = |s: &str| -> Option<(u32, u32)> {
        match s.split_once(',') {
            Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (old_start, old_count) = parse_pair(old)?;
    let (new_start, new_count) = parse_pair(new)?;
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
        header: line.to_string(),
        lines: Vec::new(),
    })
}

/// Minimal unquoting of quoted paths (`"path with \"quotes\""`).
fn unquote(s: &str) -> String {
    if !(s.starts_with('"') && s.ends_with('"') && s.len() >= 2) {
        return s.to_string();
    }
    let mut out = String::new();
    let mut chars = s[1..s.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_split_on_nul() {
        let rows = parse_workspaces("default\0/r\0abc\0wip\x001\nws2\0/r2\0def\0\0\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name.as_str(), "default");
        assert_eq!(rows[0].root, std::path::Path::new("/r"));
        assert_eq!(rows[0].target.as_str(), "abc");
        assert_eq!(rows[0].subject, "wip");
        assert!(rows[0].current);
        assert!(!rows[1].current);
        assert_eq!(rows[1].subject, "");
    }

    #[test]
    fn tags_are_one_per_line() {
        let names = |v: &[&str]| {
            v.iter()
                .map(|t| TagName::parse(t).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(parse_tags("v1\nv2\n"), names(&["v1", "v2"]));
        assert_eq!(parse_tags(""), names(&[]));
    }

    #[test]
    fn log_rows_split_graph_and_fields() {
        let raw = "@\u{0}sym\u{0}4c39\u{0}\u{0}\u{0}wip\u{0}Ada\u{0}1 hour ago\u{0}@\u{0}1\u{0}2\n\
                   │ ○  \u{0}abc\u{0}1111\u{0}main\u{0}v1\u{0}first\u{0}Ada\u{0}2 days ago\u{0}\u{0}1\u{0}1\u{0}ws@\n\
                   │ │  \u{1e}\n\
                   │ │  \u{1e}body\n\
                   ├─╯\n\
                   ◆  \u{0}zzz\u{0}0000\u{0}\u{0}\u{0}\u{0}\u{0}56 years ago\u{0}EIR\n";
        let rows = parse_log_rows(raw);
        assert_eq!(rows.len(), 4);
        let LogRow::Rev(wc) = &rows[0] else {
            panic!("expected rev")
        };
        assert_eq!(wc.graph, "@");
        assert_eq!(wc.change_id.as_str(), "sym");
        assert_eq!((wc.change_id_prefix_len, wc.commit_id_prefix_len), (1, 2));
        assert!(wc.is_working_copy);
        assert_eq!(wc.subject, "wip");
        let LogRow::Rev(main) = &rows[1] else {
            panic!("expected rev")
        };
        assert_eq!(main.graph, "│ ○  ");
        assert_eq!(main.bookmarks, vec![BookmarkRef::parse("main").unwrap()]);
        assert_eq!(main.tags, "v1");
        assert_eq!(main.working_copies, "ws@");
        assert_eq!(
            main.body,
            vec![
                ("│ │  ".to_string(), String::new()),
                ("│ │  ".to_string(), "body".to_string()),
            ]
        );
        assert_eq!(rows[2], LogRow::Graph("├─╯".to_string()));
        let LogRow::Rev(root) = &rows[3] else {
            panic!("expected rev")
        };
        assert!(root.is_empty && root.is_immutable && root.is_root);
        assert!(!root.is_working_copy);
    }

    #[test]
    fn rev_entries_skip_graph_lines() {
        let raw = "~\n\u{0}abc\u{0}111\u{0}\u{0}\u{0}s\u{0}A\u{0}now\u{0}\n";
        let entries = parse_rev_entries(raw);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].change_id.as_str(), "abc");
        assert_eq!(entries[0].graph, "");
        // Without the length fields the whole id counts as prefix.
        assert_eq!(entries[0].change_id_prefix_len, 3);
    }

    #[test]
    fn op_rows_parse_fields_and_current_marker() {
        let raw = "@  \u{0}63130065\u{0}snapshot working copy\u{0}5 minutes ago\u{0}@\n\
                   ○  \u{0}7694ef02\u{0}new empty commit\u{0}6 minutes ago\u{0}\n";
        let rows = parse_op_rows(raw);
        let OpLogRow::Op(cur) = &rows[0] else {
            panic!("expected op")
        };
        assert!(cur.is_current);
        assert_eq!(cur.id.as_str(), "63130065");
        assert_eq!(cur.description, "snapshot working copy");
        let OpLogRow::Op(prev) = &rows[1] else {
            panic!("expected op")
        };
        assert!(!prev.is_current);
    }

    #[test]
    fn bookmarks_local_and_remote() {
        let raw = "main\u{0}\nmain\u{0}origin\nfeature\u{0}\n";
        let bms = parse_bookmarks(raw);
        let shown: Vec<String> = bms.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["main", "main@origin", "feature"]);
        assert!(matches!(bms[0], BookmarkRef::Local(_)));
        assert!(matches!(bms[1], BookmarkRef::Remote(_)));
    }

    #[test]
    fn op_show_keeps_the_args_and_the_changed_commits() {
        let raw = "\
aadb51388bf1 ada@host default@ now, lasted 9 milliseconds
rebase commit cce51fcbe54f84a33b3a4668ad3e455801136b8b
args: jj rebase -r 'description(third)' -d main

Changed commits:
+ qxqwvvkp ab443e5c (empty) third
- qxqwvvkp/1 cce51fcb (hidden) (empty) third

Changed working copy default@:
+ qxqwvvkp ab443e5c (empty) third
- lnvrtuln 3e7ef082 feat | second

Changed local bookmarks:
feat:
+ lnvrtuln 3e7ef082 feat | second
- (absent)
";
        let summary = parse_op_show(raw);
        assert_eq!(
            summary.args.as_deref(),
            Some("jj rebase -r 'description(third)' -d main")
        );
        assert_eq!(
            summary.commits,
            [
                OpCommit {
                    added: true,
                    change_id: "qxqwvvkp".into(),
                    commit_id: "ab443e5c".into(),
                    rest: "(empty) third".into(),
                },
                OpCommit {
                    added: false,
                    change_id: "qxqwvvkp/1".into(),
                    commit_id: "cce51fcb".into(),
                    rest: "(hidden) (empty) third".into(),
                },
            ]
        );
    }

    #[test]
    fn op_show_without_changes_has_no_commits() {
        let raw = "000000000000 root()\n\n";
        assert_eq!(parse_op_show(raw), OpSummary::default());
    }

    #[test]
    fn conflict_list_splits_path_and_kind() {
        let raw = "src/main.rs    2-sided conflict\nREADME.md    3-sided conflict\n";
        let rows: Vec<(String, String)> = parse_conflict_list(raw)
            .into_iter()
            .map(|(p, kind)| (p.to_string(), kind))
            .collect();
        assert_eq!(
            rows,
            [
                ("src/main.rs".to_string(), "2-sided conflict".to_string()),
                ("README.md".to_string(), "3-sided conflict".to_string()),
            ]
        );
    }

    #[test]
    fn diff_two_files_with_hunks() {
        let raw = "\
diff --git a/src/a.rs b/src/a.rs
index 111..222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,4 @@ fn main
 line1
+added
 line2
 line3
@@ -10,2 +11,2 @@
-old
+new
 ctx
diff --git a/b.txt b/b.txt
new file mode 100644
--- /dev/null
+++ b/b.txt
@@ -0,0 +1 @@
+hello
";
        let files = parse_diff(raw);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path.as_str(), "src/a.rs");
        assert_eq!(files[0].hunks.len(), 2);
        assert_eq!(files[0].hunks[0].old_start, 1);
        assert_eq!(files[0].hunks[0].new_count, 4);
        assert_eq!(files[0].hunks[0].lines.len(), 4);
        assert_eq!(files[0].hunks[1].lines, vec!["-old", "+new", " ctx"]);
        assert!(files[1].is_new);
        assert_eq!(files[1].path.as_str(), "b.txt");
        assert_eq!(files[1].hunks[0].lines, vec!["+hello"]);
    }

    #[test]
    fn diff_rename_and_binary() {
        let raw = "\
diff --git a/old.rs b/new.rs
similarity index 90%
rename from old.rs
rename to new.rs
diff --git a/img.png b/img.png
index 111..222 100644
Binary files a/img.png and b/img.png differ
";
        let files = parse_diff(raw);
        assert_eq!(files[0].old_path.as_ref().unwrap().as_str(), "old.rs");
        assert_eq!(files[0].path.as_str(), "new.rs");
        assert!(files[1].is_binary);
    }

    #[test]
    fn hunk_header_without_counts() {
        let h = parse_hunk_header("@@ -5 +7 @@").unwrap();
        assert_eq!(
            (h.old_start, h.old_count, h.new_start, h.new_count),
            (5, 1, 7, 1)
        );
    }
}
