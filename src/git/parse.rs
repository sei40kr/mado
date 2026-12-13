//! Pure parsers for git plumbing/porcelain output. No I/O here — everything is
//! unit-testable against fixture strings.

use super::types::{
    BranchInfo, CommitDetails, FileDiff, FileStat, Hunk, LogEntry, RefDistance, RefEntry, RefKind,
    StashInfo,
};

/// Result of parsing `git status --porcelain=v2 --branch -z`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StatusV2 {
    pub branch: BranchInfo,
    pub untracked: Vec<String>,
    pub unmerged: Vec<String>,
}

pub fn parse_status_v2(output: &str) -> StatusV2 {
    let mut st = StatusV2::default();
    let mut tokens = output.split('\0').filter(|t| !t.is_empty());
    while let Some(tok) = tokens.next() {
        if let Some(rest) = tok.strip_prefix("# ") {
            parse_branch_header(rest, &mut st.branch);
        } else if let Some(rest) = tok.strip_prefix("? ") {
            st.untracked.push(rest.to_string());
        } else if tok.starts_with("1 ") {
            // Ordinary changed entry: 8 fixed fields, then the path.
            // We build diffs from `git diff`, so nothing to record here.
        } else if tok.starts_with("2 ") {
            // Rename/copy entry: the original path follows as its own
            // NUL-separated token — consume it.
            tokens.next();
        } else if let Some(path) = tok
            .strip_prefix("u ")
            .and_then(|rest| nth_field_rest(rest, 9))
        {
            st.unmerged.push(path.to_string());
        }
        // "! " (ignored entries) are skipped.
    }
    st
}

fn parse_branch_header(rest: &str, branch: &mut BranchInfo) {
    if let Some(v) = rest.strip_prefix("branch.oid ") {
        if v != "(initial)" {
            branch.oid = Some(v.to_string());
        }
    } else if let Some(v) = rest.strip_prefix("branch.head ") {
        if v == "(detached)" {
            branch.detached = true;
        } else {
            branch.head = Some(v.to_string());
        }
    } else if let Some(v) = rest.strip_prefix("branch.upstream ") {
        branch.upstream = Some(v.to_string());
    } else if let Some(v) = rest.strip_prefix("branch.ab ") {
        for part in v.split_whitespace() {
            if let Some(n) = part.strip_prefix('+') {
                branch.ahead = n.parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix('-') {
                branch.behind = n.parse().unwrap_or(0);
            }
        }
    }
}

/// Skip `n` space-separated fields and return the remainder of the line.
fn nth_field_rest(s: &str, n: usize) -> Option<&str> {
    let mut rest = s;
    for _ in 0..n {
        rest = rest.split_once(' ')?.1;
    }
    Some(rest)
}

/// Parse `git diff` unified output into per-file diffs with hunks.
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
            let mut fd = FileDiff::default();
            // Fallback path from the `diff --git a/X b/Y` line; the
            // `+++`/`---` header lines below take precedence.
            if let Some((_, b)) = rest.split_once(" b/") {
                fd.path = unquote(b);
            }
            cur = Some(fd);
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
            fd.old_path = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("rename to ") {
            fd.path = unquote(p);
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            fd.is_binary = true;
        } else if let Some(p) = line.strip_prefix("--- a/") {
            if fd.old_path.is_none() && !fd.is_new {
                fd.old_path = Some(unquote(p)).filter(|op| *op != fd.path);
            }
        } else if let Some(p) = line.strip_prefix("+++ b/") {
            fd.path = unquote(p);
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

/// Minimal unquoting of git-quoted paths (`"path with \"quotes\""`).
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

/// Parse `git log --format=%h%x1f%D%x1f%s%x1f%an%x1f%ar%x1f%p` (one commit
/// per line, fields separated by US, 0x1f; `%p` space-separated). Missing
/// trailing fields are empty, so shorter formats read too.
pub fn parse_log_entries(text: &str) -> Vec<LogEntry> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\x1f');
            let hash = f.next()?.to_string();
            if hash.is_empty() {
                return None;
            }
            Some(LogEntry {
                hash,
                refs: f.next().unwrap_or("").to_string(),
                subject: f.next().unwrap_or("").to_string(),
                author: f.next().unwrap_or("").to_string(),
                date: f.next().unwrap_or("").to_string(),
                parents: f
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect()
}

/// Parse `git show --numstat` with the format `%an <%ae>` US `%ad`: the
/// author line, then one `added<TAB>removed<TAB>path` line per file (`-`
/// for a binary file's counts).
pub fn parse_details(text: &str) -> CommitDetails {
    let mut lines = text.lines();
    let (author, date) = lines
        .next()
        .and_then(|l| l.split_once('\x1f'))
        .unwrap_or_default();
    let files = lines
        .filter_map(|l| {
            let mut f = l.splitn(3, '\t');
            let (added, removed, path) = (f.next()?, f.next()?, f.next()?);
            Some(FileStat {
                path: path.to_string(),
                added: added.parse().unwrap_or(0),
                removed: removed.parse().unwrap_or(0),
            })
        })
        .collect();
    CommitDetails {
        author: author.to_string(),
        date: date.to_string(),
        files,
    }
}

/// Parse `git for-each-ref` with fields (US, 0x1f separated):
/// `%(refname)`, `%(objectname:short)`, `%(HEAD)`, `%(upstream:short)`,
/// `%(upstream:track)`, `%(contents:subject)`, `%(creatordate:relative)`.
/// The full refname decides the kind and short name; `refs/remotes/*/HEAD` symbolic pointers are skipped.
pub fn parse_refs(text: &str) -> Vec<RefEntry> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\x1f');
            let refname = f.next()?;
            let hash = f.next().unwrap_or("").to_string();
            let head = f.next().unwrap_or("");
            let upstream = f.next().unwrap_or("").to_string();
            let track = f.next().unwrap_or("").to_string();
            let subject = f.next().unwrap_or("").to_string();
            let date = f.next().unwrap_or("").to_string();
            let (kind, name) = if let Some(n) = refname.strip_prefix("refs/heads/") {
                (RefKind::LocalBranch, n)
            } else if let Some(n) = refname.strip_prefix("refs/remotes/") {
                if n.ends_with("/HEAD") {
                    return None;
                }
                (RefKind::RemoteBranch, n)
            } else {
                let n = refname.strip_prefix("refs/tags/")?;
                (RefKind::Tag, n)
            };
            Some(RefEntry {
                kind,
                name: name.to_string(),
                hash,
                subject,
                upstream,
                track,
                is_head: head == "*",
                date,
            })
        })
        .collect()
}

/// How far a branch is `(ahead, behind)` its upstream, from `%(upstream:track)`
/// or `%(push:track)`: "[ahead 1, behind 2]", "[gone]", "".
pub fn ahead_behind(track: &str) -> (u32, u32) {
    let count = |word: &str| {
        track
            .split(['[', ']', ','])
            .find_map(|part| part.trim().strip_prefix(word)?.trim().parse().ok())
            .unwrap_or(0)
    };
    (count("ahead"), count("behind"))
}

/// Parse `git for-each-ref --points-at=HEAD
/// --format=%(HEAD)%x1f%(push:short)%x1f%(push:track) refs/heads`: the
/// checked-out branch's push target and how far HEAD is ahead of it.
pub fn parse_push(text: &str) -> Option<RefDistance> {
    let mut f = text.lines().find(|l| l.starts_with('*'))?.split('\x1f');
    f.next();
    let name = f.next().filter(|n| !n.is_empty())?.to_string();
    let (ahead, _) = ahead_behind(f.next().unwrap_or(""));
    Some(RefDistance { name, ahead })
}

/// Parse `git describe --tags --long` ("v0.1.0-14-ga1b2c3d"): the tag and
/// how many commits HEAD is past it. A tag may contain `-`, so the count
/// and hash are split off the end.
pub fn parse_describe(text: &str) -> Option<RefDistance> {
    let mut parts = text.trim().rsplitn(3, '-');
    parts.next()?.strip_prefix('g')?;
    let ahead = parts.next()?.parse().ok()?;
    let name = parts.next().filter(|n| !n.is_empty())?.to_string();
    Some(RefDistance { name, ahead })
}

/// Parse `git stash list --format=%gd%x1f%s`.
pub fn parse_stash_list(text: &str) -> Vec<StashInfo> {
    text.lines()
        .filter_map(|l| {
            let (gd, msg) = l.split_once('\x1f')?;
            let index = gd
                .strip_prefix("stash@{")?
                .strip_suffix('}')?
                .parse()
                .ok()?;
            Some(StashInfo {
                index,
                message: msg.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_v2_branch_and_untracked() {
        let raw = "# branch.oid 1234abcd\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\x001 .M N... 100644 100644 100644 aaa bbb src/main.rs\0? newfile.txt\0";
        let st = parse_status_v2(raw);
        assert_eq!(st.branch.head.as_deref(), Some("main"));
        assert_eq!(st.branch.oid.as_deref(), Some("1234abcd"));
        assert_eq!(st.branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!((st.branch.ahead, st.branch.behind), (2, 1));
        assert_eq!(st.untracked, vec!["newfile.txt"]);
    }

    #[test]
    fn status_v2_initial_and_rename() {
        let raw = "# branch.oid (initial)\0# branch.head main\x002 R. N... 100644 100644 100644 aaa bbb R100 new.rs\0old.rs\0? x\0";
        let st = parse_status_v2(raw);
        assert_eq!(st.branch.oid, None);
        // The rename's second token must not be mistaken for an entry.
        assert_eq!(st.untracked, vec!["x"]);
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
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].hunks.len(), 2);
        assert_eq!(files[0].hunks[0].old_start, 1);
        assert_eq!(files[0].hunks[0].new_count, 4);
        assert_eq!(files[0].hunks[0].lines.len(), 4);
        assert_eq!(files[0].hunks[1].lines, vec!["-old", "+new", " ctx"]);
        assert!(files[1].is_new);
        assert_eq!(files[1].path, "b.txt");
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
        assert_eq!(files[0].old_path.as_deref(), Some("old.rs"));
        assert_eq!(files[0].path, "new.rs");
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

    #[test]
    fn stash_list() {
        assert_eq!(
            parse_stash_list("stash@{0}\x1fWIP on main\n"),
            vec![StashInfo {
                index: 0,
                message: "WIP on main".into()
            }]
        );
    }

    #[test]
    fn log_entries_with_and_without_decorations() {
        let raw = "abc123\x1fHEAD -> main, origin/main\x1ffix: thing\x1fAda\x1f2 days ago\n\
                   def456\x1f\x1fplain commit\x1fGrace\x1f3 weeks ago\n";
        let entries = parse_log_entries(raw);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].hash, "abc123");
        assert_eq!(entries[0].refs, "HEAD -> main, origin/main");
        assert_eq!(entries[0].subject, "fix: thing");
        assert_eq!(entries[0].author, "Ada");
        assert_eq!(entries[0].date, "2 days ago");
        assert_eq!(entries[1].refs, "");
        assert_eq!(entries[1].subject, "plain commit");
        assert!(entries[0].parents.is_empty(), "no %p field, no parents");
    }

    #[test]
    fn details_read_the_author_and_each_file() {
        let text = "ada <ada@example.com>\x1f2026-12-11 14:02 +0900\n\n48\t12\tsrc/ui/input.rs\n-\t-\tlogo.png\n1\t0\tdocs/{a => b}.md\n";
        let d = parse_details(text);
        assert_eq!(d.author, "ada <ada@example.com>");
        assert_eq!(d.date, "2026-12-11 14:02 +0900");
        let stat = |path: &str, added, removed| FileStat {
            path: path.into(),
            added,
            removed,
        };
        assert_eq!(
            d.files,
            [
                stat("src/ui/input.rs", 48, 12),
                stat("logo.png", 0, 0),
                stat("docs/{a => b}.md", 1, 0),
            ]
        );
    }

    #[test]
    fn log_entries_read_their_parents() {
        let raw = "m1\x1f\x1fMerge topic\x1fAda\x1f1 day ago\x1fa1 b2\n\
                   a1\x1f\x1fbase\x1fAda\x1f2 days ago\x1fr0\n\
                   r0\x1f\x1froot\x1fAda\x1f3 days ago\x1f\n";
        let entries = parse_log_entries(raw);
        assert_eq!(entries[0].parents, ["a1", "b2"]);
        assert_eq!(entries[0].date, "1 day ago");
        assert_eq!(entries[1].parents, ["r0"]);
        assert!(entries[2].parents.is_empty());
    }

    #[test]
    fn ahead_behind_reads_both_counts() {
        assert_eq!(ahead_behind("[ahead 1, behind 2]"), (1, 2));
        assert_eq!(ahead_behind("[behind 3]"), (0, 3));
        assert_eq!(ahead_behind("ahead 4"), (4, 0));
        assert_eq!(ahead_behind("[gone]"), (0, 0));
        assert_eq!(ahead_behind(""), (0, 0));
    }

    #[test]
    fn push_target_of_the_checked_out_branch() {
        let raw = " \x1forigin/other\x1f\n*\x1forigin/main\x1f[ahead 2]\n";
        assert_eq!(
            parse_push(raw),
            Some(RefDistance {
                name: "origin/main".into(),
                ahead: 2
            })
        );
        assert_eq!(parse_push("*\x1f\x1f\n"), None, "no push target");
        assert_eq!(parse_push(" \x1forigin/x\x1f\n"), None, "detached");
    }

    #[test]
    fn describe_splits_a_dashed_tag_from_its_distance() {
        assert_eq!(
            parse_describe("v0.1.0-rc-1-14-ga1b2c3d\n"),
            Some(RefDistance {
                name: "v0.1.0-rc-1".into(),
                ahead: 14
            })
        );
        assert_eq!(parse_describe("v1-0-gabc").map(|d| d.ahead), Some(0));
        assert_eq!(parse_describe(""), None);
    }

    #[test]
    fn refs_split_by_kind_and_skip_remote_head() {
        let raw = "refs/heads/main\x1fabc123\x1f*\x1forigin/main\x1f[ahead 1]\x1ffix: thing\n\
                   refs/remotes/origin/main\x1fabc123\x1f\x1f\x1f\x1ffix: thing\n\
                   refs/remotes/origin/HEAD\x1fabc123\x1f\x1f\x1f\x1f\n\
                   refs/tags/v1.0\x1fdef456\x1f\x1f\x1f\x1frelease\x1f2 weeks ago\n";
        let refs = parse_refs(raw);
        assert_eq!(refs.len(), 3, "origin/HEAD is skipped");
        assert_eq!(refs[0].kind, RefKind::LocalBranch);
        assert_eq!(refs[0].name, "main");
        assert!(refs[0].is_head);
        assert_eq!(refs[0].upstream, "origin/main");
        assert_eq!(refs[0].track, "[ahead 1]");
        assert_eq!(refs[1].kind, RefKind::RemoteBranch);
        assert_eq!(refs[1].name, "origin/main");
        assert!(!refs[1].is_head);
        assert_eq!(refs[2].kind, RefKind::Tag);
        assert_eq!(refs[2].name, "v1.0");
        assert_eq!(refs[2].subject, "release");
        assert_eq!(refs[2].date, "2 weeks ago");
    }
}
