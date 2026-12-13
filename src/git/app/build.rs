//! Builders that turn git snapshots into styled section trees. Colors come
//! exclusively from `Theme` so the scheme is configurable.

use std::rc::Rc;

use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::section::{Group, Section, SectionValue};
use crate::git::Outcome;
use crate::git::guard::{JjState, Level};
use crate::git::todo::{TodoAction, TodoEntry};
use crate::git::types::{DiffArea, FileDiff, LogEntry, RefEntry, RefKind, StatusSnapshot};
use crate::theme::Theme;
use crate::ui::diff::{self, hunk_header, hunk_lines, path_spans};

fn heading_style() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

fn group_heading(t: &Theme, text: String) -> Line<'static> {
    Line::from(Span::styled(text, heading_style().fg(t.section_heading)))
}

/// `text` padded by a space each side on its own background: a ref or a
/// count.
pub fn chip(text: &str, fg: Color, bg: Color) -> Span<'static> {
    Span::styled(format!(" {text} "), Style::new().fg(fg).bg(bg))
}

fn count_chip(t: &Theme, n: usize) -> Span<'static> {
    chip(&n.to_string(), t.badge_fg, t.badge_bg)
}

/// `↑2`, lit while it counts something.
pub fn arrow(t: &Theme, arrow: &str, n: i64) -> Span<'static> {
    let style = if n == 0 {
        Style::new().dim()
    } else {
        Style::new().fg(t.warning)
    };
    Span::styled(format!("{arrow}{n}"), style)
}

/// A status group's heading: the title, its count as a chip, a fold
/// marker, and its name in the breadcrumbs.
fn group(t: &Theme, group: Group, title: &str, count: Option<usize>, crumb: &str) -> Section {
    let mut spans = vec![Span::styled(
        title.to_string(),
        heading_style().fg(t.section_heading),
    )];
    if let Some(n) = count {
        spans.push(Span::raw(" "));
        spans.push(count_chip(t, n));
        // A line ending on a background would carry it to the edge.
        spans.push(Span::raw(" "));
    }
    let mut g = Section::new(
        0,
        &format!("group:{crumb}"),
        SectionValue::Group(group),
        Line::from(spans),
    );
    g.fold_marker = true;
    g.crumb = Some(crumb.to_string());
    g
}

fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

/// A file row: its status letter and path, indented past the fold marker's
/// column when it has none, so letters line up either way.
fn file_heading(
    letter: &str,
    color: Color,
    path: Vec<Span<'static>>,
    foldable: bool,
) -> Line<'static> {
    let mut spans = vec![
        Span::raw(if foldable { "  " } else { "    " }),
        Span::styled(letter.to_string(), Style::new().fg(color)),
        Span::raw("  "),
    ];
    spans.extend(path);
    Line::from(spans)
}

/// `guard` is the guard's level in a colocated repository.
pub fn build_status(t: &Theme, s: &StatusSnapshot, guard: Option<Level>) -> Section {
    let mut root = Section::root();
    let mut header = Vec::new();
    if let (Some(level), Some(jj)) = (guard, &s.jj) {
        header.push(guard_band(t, level, jj, s.branch.detached));
    }
    header.extend(header_lines(t, s));
    root.body = header.into_iter().map(Rc::new).collect();

    if !s.untracked.is_empty() {
        let mut g = group(
            t,
            Group::Untracked,
            "Untracked files",
            Some(s.untracked.len()),
            "Untracked",
        );
        for path in &s.untracked {
            let mut f = Section::new(
                g.id,
                &format!("file:{path}"),
                SectionValue::File {
                    area: DiffArea::Untracked,
                    path: path.clone(),
                },
                file_heading("?", t.untracked, path_spans(path), false),
            );
            f.crumb = Some(basename(path));
            g.children.push(f);
        }
        root.children.push(g);
    }

    if !s.unmerged.is_empty() {
        let mut g = group(
            t,
            Group::Unmerged,
            "Unmerged paths",
            Some(s.unmerged.len()),
            "Unmerged",
        );
        for path in &s.unmerged {
            let mut f = Section::new(
                g.id,
                &format!("file:{path}"),
                SectionValue::Text,
                file_heading("U", t.conflict, path_spans(path), false),
            );
            f.crumb = Some(basename(path));
            g.children.push(f);
        }
        root.children.push(g);
    }

    for (group_of, title, crumb, area, files) in [
        (
            Group::Unstaged,
            "Unstaged changes",
            "Unstaged",
            DiffArea::Unstaged,
            &s.unstaged,
        ),
        (
            Group::Staged,
            "Staged changes",
            "Staged",
            DiffArea::Staged,
            &s.staged,
        ),
    ] {
        if files.is_empty() {
            continue;
        }
        let mut g = group(t, group_of, title, Some(files.len()), crumb);
        g.children = file_sections(t, g.id, area, files);
        root.children.push(g);
    }

    if !s.stashes.is_empty() {
        let mut g = group(
            t,
            Group::Stashes,
            "Stashes",
            Some(s.stashes.len()),
            "Stashes",
        );
        for st in &s.stashes {
            let name = format!("stash@{{{}}}", st.index);
            let mut row = Section::new(
                g.id,
                &format!("stash:{}", st.index),
                SectionValue::Stash { index: st.index },
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled(name.clone(), Style::new().fg(t.hash)),
                    Span::raw(format!(" {}", st.message)),
                ]),
            );
            row.crumb = Some(name);
            g.children.push(row);
        }
        root.children.push(g);
    }

    if !s.recent.is_empty() {
        let mut g = group(t, Group::Recent, "Recent commits", None, "Recent");
        g.children = commit_rows(t, g.id, &s.recent);
        root.children.push(g);
    }

    if root.children.is_empty() {
        root.push_body(Line::default());
        root.push_body(Line::from(Span::styled(
            "Nothing to see here — working tree clean.",
            Style::new().dim(),
        )));
    }
    root
}

/// The status buffer's recent commits: hash, ref chips and subject, the
/// author and age in the margin.
fn commit_rows(t: &Theme, parent_id: u64, entries: &[LogEntry]) -> Vec<Section> {
    let ages: Vec<String> = entries.iter().map(|e| short_age(&e.date)).collect();
    let author_col = entries.iter().map(|e| e.author.width()).max().unwrap_or(0);
    let date_col = ages.iter().map(|a| a.width()).max().unwrap_or(0);
    entries
        .iter()
        .zip(ages)
        .map(|(c, age)| {
            let mut spans = vec![
                Span::raw("  "),
                Span::styled(c.hash.clone(), Style::new().fg(t.hash)),
                Span::raw(" "),
            ];
            spans.extend(ref_chips(t, &c.refs));
            spans.push(Span::raw(c.subject.clone()));
            let mut sec = Section::new(
                parent_id,
                &format!("commit:{}", c.hash),
                SectionValue::Commit {
                    hash: c.hash.clone(),
                },
                Line::from(spans),
            );
            sec.margin = log_margin(t, &c.author, author_col, &age, date_col);
            sec.crumb = Some(c.hash.clone());
            sec
        })
        .collect()
}

/// `%ar`'s "3 days ago" as "3d" ("1 year, 2 months ago" as "1y"); anything
/// else unchanged.
pub fn short_age(date: &str) -> String {
    let mut words = date.split([' ', ',']);
    let (Some(n), Some(unit)) = (words.next(), words.next()) else {
        return date.to_string();
    };
    let unit = match unit.trim_end_matches('s') {
        "second" => "s",
        "minute" => "m",
        "hour" => "h",
        "day" => "d",
        "week" => "w",
        "month" => "mo",
        "year" => "y",
        _ => return date.to_string(),
    };
    match n.parse::<u32>() {
        Ok(n) => format!("{n}{unit}"),
        Err(_) => date.to_string(),
    }
}

fn label(text: &str) -> Span<'static> {
    Span::styled(format!("{text:<9}"), Style::new().dim())
}

fn header_lines(t: &Theme, s: &StatusSnapshot) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let (hash, subject) = match s.head_summary.as_deref() {
        Some(summary) => summary.split_once(' ').unwrap_or((summary, "")),
        None => ("", "(no commits yet)"),
    };
    let mut head = vec![label("Head")];
    match &s.branch.head {
        Some(name) => head.push(chip(name, t.branch, t.chip_branch_bg).bold()),
        None => {
            let what = if s.branch.detached {
                "(detached)"
            } else {
                "(no branch)"
            };
            head.push(Span::styled(
                format!(" {what} "),
                Style::new().fg(t.repo_state),
            ));
            if !hash.is_empty() {
                head.push(Span::raw(" "));
                head.push(Span::styled(hash.to_string(), Style::new().fg(t.hash)));
            }
        }
    }
    head.push(Span::raw(" "));
    head.push(Span::raw(subject.to_string()));
    out.push(Line::from(head));
    if let Some(upstream) = &s.branch.upstream {
        out.push(Line::from(vec![
            label("Merge"),
            chip(upstream, t.branch_remote, t.chip_remote_bg),
            Span::raw(" "),
            arrow(t, "↑", s.branch.ahead),
            Span::raw(" "),
            arrow(t, "↓", s.branch.behind),
        ]));
    }
    if let Some(push) = &s.push {
        out.push(Line::from(vec![
            label("Push"),
            chip(&push.name, t.branch_remote, t.chip_remote_bg),
            Span::raw(" "),
            arrow(t, "↑", push.ahead.into()),
        ]));
    }
    if let Some(tag) = &s.tag {
        out.push(Line::from(vec![
            label("Tag"),
            chip(&tag.name, t.tag, t.chip_tag_bg),
            Span::styled(format!(" +{}", tag.ahead), Style::new().dim()),
        ]));
    }
    if let Some(state) = &s.state {
        out.push(Line::from(vec![
            label("State"),
            Span::styled(state.word(), Style::new().fg(t.repo_state).bold()),
        ]));
    }
    if let Some(jj) = &s.jj {
        let (prefix, rest) = jj.change.split_at(jj.change_prefix.min(jj.change.len()));
        out.push(Line::from(vec![
            label("jj @"),
            Span::styled(prefix.to_string(), Style::new().fg(t.change_id).bold()),
            Span::styled(rest.to_string(), Style::new().fg(t.id_rest).dim()),
            Span::raw(" "),
            if jj.subject.is_empty() {
                Span::styled("(no description set)", Style::new().fg(t.no_description))
            } else {
                Span::raw(jj.subject.clone())
            },
        ]));
    }
    out
}

/// The warning band over a colocated repository's status: jj manages HEAD,
/// and what the guard does about it.
fn guard_band(t: &Theme, level: Level, jj: &JjState, detached: bool) -> Line<'static> {
    let text = if jj.conflicted && level != Level::Off {
        "⚠ jj has conflicts at @ or @-: git only reads until jj resolves them.".to_string()
    } else {
        let at = if detached { "detached at" } else { "at" };
        let policy = match level {
            Level::Strict => "Operations that break jj are blocked.",
            Level::Warn => "Operations that break jj warn first.",
            Level::Off => "The guard is off.",
        };
        let parent = &jj.parent[..jj.parent.len().min(8)];
        format!("⚠ jj manages HEAD ({at} @- {parent}). {policy}")
    };
    Line::from(text).style(Style::new().bg(t.band_bg).fg(t.warning))
}

/// Lines `fd` adds and removes.
fn added_removed(fd: &FileDiff) -> (usize, usize) {
    fd.hunks.iter().fold((0, 0), |(a, r), h| {
        let (ha, hr) = diff::count(&h.lines);
        (a + ha, r + hr)
    })
}

/// File sections with their hunks as children and a diffstat in the
/// margin, the bars scaled to the largest change in `files` — shared by
/// status and revision buffers.
pub fn file_sections(
    t: &Theme,
    parent_id: u64,
    area: DiffArea,
    files: &[FileDiff],
) -> Vec<Section> {
    let counts: Vec<(usize, usize)> = files.iter().map(added_removed).collect();
    let most = counts.iter().map(|(a, r)| a + r).max().unwrap_or(0);
    let width = diff::stat_width(counts.iter().copied());
    files
        .iter()
        .zip(counts)
        .map(|(fd, (added, removed))| {
            let mut sec = file_section(t, parent_id, area, fd);
            if added + removed > 0 {
                sec.margin = Some(diff::stat(t, added, removed, most, width));
            }
            sec
        })
        .collect()
}

fn file_section(t: &Theme, parent_id: u64, area: DiffArea, fd: &FileDiff) -> Section {
    let (letter, color) = if fd.is_new {
        ("A", t.diff_add)
    } else if fd.is_deleted {
        ("D", t.diff_remove)
    } else if fd.old_path.is_some() {
        ("R", t.file_status)
    } else {
        ("M", t.file_status)
    };
    let mut path = Vec::new();
    if let Some(old) = &fd.old_path {
        path.extend(path_spans(old));
        path.push(Span::styled(" → ", Style::new().dim()));
    }
    path.extend(path_spans(&fd.path));
    let foldable = fd.is_binary || !fd.hunks.is_empty();
    let mut sec = Section::new(
        parent_id,
        &format!("file:{}", fd.path),
        SectionValue::File {
            area,
            path: fd.path.clone(),
        },
        file_heading(letter, color, path, foldable),
    );
    sec.fold_marker = true;
    sec.crumb = Some(basename(&fd.path));
    if fd.is_binary {
        sec.push_body(Line::from(Span::styled(
            "      (binary file)".to_string(),
            Style::new().dim(),
        )));
    }
    for (hunk_idx, hunk) in fd.hunks.iter().enumerate() {
        let mut h = Section::new(
            sec.id,
            &format!("hunk:{}", hunk.old_start),
            SectionValue::Hunk {
                area,
                path: fd.path.clone(),
                hunk_idx,
            },
            indented(hunk_header(t, &hunk.header), 6),
        );
        h.crumb = Some(format!("hunk {}", hunk_idx + 1));
        // One line per hunk line: line staging maps the body index back.
        for line in hunk_lines(t, hunk.old_start, hunk.new_start, &hunk.lines) {
            h.push_body(indented(line, 4));
        }
        sec.children.push(h);
    }
    sec
}

/// `line` after `n` spaces on its first span's background, so a coloured
/// diff line stays one band.
fn indented(line: Line<'static>, n: usize) -> Line<'static> {
    let style = match line.spans.first().and_then(|s| s.style.bg) {
        Some(bg) => Style::new().bg(bg),
        None => Style::new(),
    };
    let mut spans = vec![Span::styled(" ".repeat(n), style)];
    spans.extend(line.spans);
    Line::from(spans)
}

/// Revision buffer (RET on a commit or stash): commit header text followed
/// by the diff as read-only file sections.
pub fn build_revision(t: &Theme, header: &str, files: &[FileDiff]) -> Section {
    let mut root = Section::root();
    root.body = header
        .lines()
        .map(|l| Rc::new(Line::from(l.to_string())))
        .collect();
    root.children = file_sections(t, 0, DiffArea::Committed, files);
    root
}

/// Log buffer: one commit per line, each a `Commit` section so RET (visit)
/// opens it in a revision buffer.
pub fn build_log(t: &Theme, title: &str, entries: &[LogEntry]) -> Section {
    let mut root = Section::root();
    // Commits are top-level sections; render them as one tight list rather
    // than blank-line-separated like status groups.
    root.compact = true;
    // Header naming what is being logged. Mirrors magit's log header-line
    // ("Commits in HEAD"); the caller supplies the whole phrase as the title.
    // Rendered as a full-width bar (see `body_fill`) in the header colors.
    root.body_fill = Some(t.header_bg);
    root.push_body(Line::from(Span::styled(
        title.to_string(),
        heading_style().fg(t.header_fg).bg(t.header_bg),
    )));
    if entries.is_empty() {
        root.push_body(Line::from(Span::styled(
            "No commits.".to_string(),
            Style::new().dim(),
        )));
        return root;
    }
    // The margin is a fixed two-column block (author left-aligned, date
    // right-aligned) sized to the widest of each across the whole buffer, so
    // every row's columns line up. Widths are in display columns, so CJK /
    // full-width names don't skew the alignment.
    let author_col = entries.iter().map(|e| e.author.width()).max().unwrap_or(0);
    let date_col = entries.iter().map(|e| e.date.width()).max().unwrap_or(0);
    for e in entries {
        let mut spans = vec![
            Span::styled(e.hash.clone(), Style::new().fg(t.hash)),
            Span::raw(" "),
        ];
        spans.extend(ref_chips(t, &e.refs));
        spans.push(Span::raw(e.subject.clone()));
        let mut sec = Section::new(
            0,
            &format!("commit:{}", e.hash),
            SectionValue::Commit {
                hash: e.hash.clone(),
            },
            Line::from(spans),
        );
        sec.margin = log_margin(t, &e.author, author_col, &e.date, date_col);
        root.children.push(sec);
    }
    root
}

/// The log's right-margin block: `author` (left-aligned in `author_col`, in the
/// `log_author` role), two spaces, then `date` (right-aligned in `date_col`, in
/// the `log_date` role). `None` when both are empty. Padding is by display
/// width so the columns stay aligned with wide glyphs.
fn log_margin(
    t: &Theme,
    author: &str,
    author_col: usize,
    date: &str,
    date_col: usize,
) -> Option<Line<'static>> {
    if author.is_empty() && date.is_empty() {
        return None;
    }
    Some(Line::from(vec![
        Span::styled(pad_end(author, author_col), Style::new().fg(t.log_author)),
        Span::raw("  "),
        Span::styled(pad_start(date, date_col), Style::new().fg(t.log_date)),
    ]))
}

/// Right-pad `s` with spaces to `cols` display columns (no-op if already wider).
fn pad_end(s: &str, cols: usize) -> String {
    let w = s.width();
    if w >= cols {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(cols - w))
    }
}

/// Left-pad `s` with spaces to `cols` display columns (no-op if already wider).
fn pad_start(s: &str, cols: usize) -> String {
    let w = s.width();
    if w >= cols {
        s.to_string()
    } else {
        format!("{}{s}", " ".repeat(cols - w))
    }
}

/// Turn git's `%D` decorations, read with full refnames ("HEAD ->
/// refs/heads/main, refs/remotes/origin/x, tag: refs/tags/v1"), into chips,
/// each followed by a space: local branches, remote-tracking branches and
/// tags in their own roles, the current branch bold. Following magit, the
/// bare `HEAD` pointer, symbolic `*/HEAD` refs and other refs (the stash)
/// are not shown.
pub fn ref_chips(t: &Theme, refs: &str) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for raw in refs.split(", ") {
        let (raw, current) = match raw.trim().strip_prefix("HEAD -> ") {
            Some(branch) => (branch, true),
            None => (raw.trim(), false),
        };
        let chip = if let Some(name) = raw.strip_prefix("refs/heads/") {
            chip(name, t.branch, t.chip_branch_bg)
        } else if let Some(name) = raw.strip_prefix("tag: refs/tags/") {
            chip(name, t.tag, t.chip_tag_bg)
        } else if let Some(name) = raw.strip_prefix("refs/remotes/")
            && !name.ends_with("/HEAD")
        {
            chip(name, t.branch_remote, t.chip_remote_bg)
        } else {
            continue;
        };
        out.push(if current { chip.bold() } else { chip });
        out.push(Span::raw(" "));
    }
    out
}

/// References buffer (`y`): branches, remote-tracking branches and tags in
/// three foldable groups. Each row is a `Commit` section keyed on the ref
/// name, so RET (visit) shows what the ref points at and the cursor sticks to
/// it across refreshes.
pub fn build_refs(t: &Theme, entries: &[RefEntry]) -> Section {
    let mut root = Section::root();
    // Not compact: the groups (Branches/Remotes/Tags) render blank-line
    // separated like the status buffer, rather than as one tight list.
    root.body_fill = Some(t.header_bg);
    root.push_body(Line::from(Span::styled(
        "References".to_string(),
        heading_style().fg(t.header_fg).bg(t.header_bg),
    )));
    for (kind, title) in [
        (RefKind::LocalBranch, "Branches"),
        (RefKind::RemoteBranch, "Remotes"),
        (RefKind::Tag, "Tags"),
    ] {
        let group: Vec<&RefEntry> = entries.iter().filter(|e| e.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        let mut g = Section::new(
            0,
            &format!("refgroup:{title}"),
            SectionValue::Text,
            group_heading(t, format!("{title} ({})", group.len())),
        );
        // Align the ref names into a column sized to the widest in the group.
        let name_col = group.iter().map(|e| e.name.width()).max().unwrap_or(0);
        for e in group {
            g.children.push(ref_row(t, g.id, e, name_col));
        }
        root.children.push(g);
    }
    if root.children.is_empty() {
        root.push_body(Line::from(Span::styled(
            "No references.".to_string(),
            Style::new().dim(),
        )));
    }
    root
}

/// One ref row: a "*" marker for the current branch, the short hash, the ref
/// name (colored by kind), the upstream and its tracking state for branches,
/// then the commit subject.
fn ref_row(t: &Theme, parent_id: u64, e: &RefEntry, name_col: usize) -> Section {
    let base = match e.kind {
        RefKind::LocalBranch => Style::new().fg(t.branch),
        RefKind::RemoteBranch => Style::new().fg(t.branch_remote),
        RefKind::Tag => Style::new().fg(t.tag),
    };
    let name_style = if e.is_head { base.bold() } else { base };
    let mut spans = vec![
        Span::styled(
            if e.is_head { "* " } else { "  " }.to_string(),
            Style::new().fg(t.branch).bold(),
        ),
        Span::styled(e.hash.clone(), Style::new().fg(t.hash)),
        Span::raw(" "),
        Span::styled(pad_end(&e.name, name_col), name_style),
    ];
    if !e.upstream.is_empty() {
        spans.push(Span::styled(
            format!(" {}", e.upstream),
            Style::new().fg(t.upstream),
        ));
    }
    if !e.track.is_empty() {
        spans.push(Span::styled(format!(" {}", e.track), Style::new().dim()));
    }
    if !e.subject.is_empty() {
        spans.push(Span::raw(format!("  {}", e.subject)));
    }
    Section::new(
        parent_id,
        &format!("ref:{}", e.name),
        SectionValue::Commit {
            hash: e.name.clone(),
        },
        Line::from(spans),
    )
}

/// The rebase-todo editor buffer: one commit per line, `<action> <hash>
/// <subject>`, oldest first (the order git applies them). Each row is a
/// `Commit` section, so RET (visit) shows the commit and the cursor sticks
/// to its commit across reorders. A dim key-hint block sits at the bottom,
/// like the comment block git appends to the todo file.
pub fn build_rebase_todo(t: &Theme, title: &str, entries: &[TodoEntry]) -> Section {
    let mut root = Section::root();
    root.compact = true;
    root.body_fill = Some(t.header_bg);
    root.push_body(Line::from(Span::styled(
        title.to_string(),
        heading_style().fg(t.header_fg).bg(t.header_bg),
    )));
    for e in entries {
        let dropped = e.action == TodoAction::Drop;
        let action_style = if dropped {
            Style::new().fg(t.error).add_modifier(Modifier::CROSSED_OUT)
        } else {
            Style::new().fg(t.todo_action)
        };
        let rest_style = if dropped {
            Style::new().dim().add_modifier(Modifier::CROSSED_OUT)
        } else {
            Style::new()
        };
        root.children.push(Section::new(
            0,
            &format!("commit:{}", e.hash),
            SectionValue::Commit {
                hash: e.hash.clone(),
            },
            Line::from(vec![
                // Widest action word is "reword"/"squash" (6); pad to align.
                Span::styled(format!("{:<7}", e.action.word()), action_style),
                Span::styled(e.hash.clone(), rest_style.patch(Style::new().fg(t.hash))),
                Span::styled(format!(" {}", e.subject), rest_style),
            ]),
        ));
    }
    let mut hints = Section::new(0, "hints", SectionValue::Text, Line::default());
    for l in [
        "p pick  r reword  e edit  s squash  f fixup  d drop",
        "M-j/M-k move commit  RET show commit  C-c C-c rebase  C-c C-k abort",
    ] {
        hints.push_body(Line::from(Span::styled(l.to_string(), Style::new().dim())));
    }
    root.children.push(hints);
    root
}

/// The `$` buffer: every git command run by the app, newest last.
/// `first_index` numbers the section keys when old entries have been
/// trimmed, so surviving entries keep their identity (fold state, cursor).
pub fn build_process_log(t: &Theme, entries: &[Outcome], first_index: usize) -> Section {
    let mut root = Section::root();
    if entries.is_empty() {
        root.push_body(Line::from(Span::styled(
            "No git commands run yet.".to_string(),
            Style::new().dim(),
        )));
        return root;
    }
    for (i, e) in entries.iter().enumerate() {
        let status_style = if e.status == 0 {
            Style::new().fg(t.success)
        } else {
            Style::new().fg(t.error)
        };
        let mut sec = Section::new(
            0,
            &format!("proc:{}", first_index + i),
            SectionValue::Text,
            Line::from(vec![
                Span::styled(format!("[{}] ", e.status), status_style),
                Span::styled(e.cmd.clone(), heading_style()),
            ]),
        );
        for l in e.output.lines() {
            sec.push_body(Line::from(Span::styled(l.to_string(), Style::new().dim())));
        }
        root.children.push(sec);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(hash: &str, refs: &str, subject: &str) -> LogEntry {
        LogEntry {
            hash: hash.into(),
            refs: refs.into(),
            subject: subject.into(),
            author: "Ada".into(),
            date: "2 days ago".into(),
            parents: Vec::new(),
        }
    }

    #[test]
    fn ref_chips_drop_head_pointers_and_other_refs() {
        let t = Theme::default();
        let chips = ref_chips(
            &t,
            "HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD, \
             tag: refs/tags/v1.0, refs/stash",
        );
        let text: String = chips.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(text, " main   origin/main   v1.0  ");
    }

    #[test]
    fn ref_chips_tell_a_slashed_local_branch_from_a_remote() {
        let t = Theme::preset("tokyo-night").unwrap();
        let chips = ref_chips(
            &t,
            "refs/heads/feat/x, refs/remotes/origin/x, tag: refs/tags/v1",
        );
        let styles: Vec<_> = chips
            .iter()
            .filter(|s| s.content != " ")
            .map(|s| (s.content.to_string(), s.style.fg, s.style.bg))
            .collect();
        assert_eq!(
            styles,
            [
                (" feat/x ".into(), Some(t.branch), Some(t.chip_branch_bg)),
                (
                    " origin/x ".into(),
                    Some(t.branch_remote),
                    Some(t.chip_remote_bg)
                ),
                (" v1 ".into(), Some(t.tag), Some(t.chip_tag_bg)),
            ]
        );
    }

    #[test]
    fn log_author_and_date_are_colored_columns_in_the_margin() {
        let t = Theme::default();
        let root = build_log(&t, "Log HEAD", &[entry("abc", "", "subject")]);
        let sec = &root.children[0];
        // Author/date are not in the heading — they live in the right margin.
        assert_eq!(sec.heading.to_string(), "abc subject");
        let margin = sec.margin.as_ref().unwrap();
        assert_eq!(margin.to_string(), "Ada  2 days ago");
        let fgs: Vec<_> = margin.spans.iter().map(|s| s.style.fg).collect();
        assert!(fgs.contains(&Some(t.log_author)));
        assert!(fgs.contains(&Some(t.log_date)));
    }

    #[test]
    fn log_header_names_the_range_magit_style() {
        let t = Theme::default();
        let root = build_log(
            &t,
            "Commits in HEAD",
            &[entry("a", "", "s1"), entry("b", "", "s2")],
        );
        // First body line is the header verbatim; commits are children.
        assert_eq!(root.body[0].to_string(), "Commits in HEAD");
        assert_eq!(root.children.len(), 2);
    }

    #[test]
    fn log_header_is_a_colored_full_width_bar() {
        let t = Theme::default();
        let root = build_log(&t, "Commits in HEAD", &[entry("a", "", "s")]);
        // The header carries the header colors, and the root requests a
        // full-width fill in the header background so it renders as a bar.
        let style = root.body[0].spans[0].style;
        assert_eq!(style.fg, Some(t.header_fg));
        assert_eq!(style.bg, Some(t.header_bg));
        assert_eq!(root.body_fill, Some(t.header_bg));
    }

    #[test]
    fn log_has_no_blank_line_under_the_header() {
        use crate::ui::section::flatten;
        let t = Theme::default();
        let root = build_log(&t, "Commits in HEAD", &[entry("a", "", "s1")]);
        let texts: Vec<String> = flatten(&root).iter().map(|f| f.line.to_string()).collect();
        // Header immediately followed by the first commit — no spacer.
        assert_eq!(texts, vec!["Commits in HEAD", "a s1"]);
    }

    #[test]
    fn rebase_todo_rows_are_commit_sections_with_action_words() {
        let t = Theme::default();
        let entries = vec![
            TodoEntry {
                action: TodoAction::Pick,
                hash: "abc".into(),
                subject: "one".into(),
            },
            TodoEntry {
                action: TodoAction::Drop,
                hash: "def".into(),
                subject: "two".into(),
            },
        ];
        let root = build_rebase_todo(&t, "Interactive rebase onto main", &entries);
        assert_eq!(root.body[0].to_string(), "Interactive rebase onto main");
        assert_eq!(root.children[0].heading.to_string(), "pick   abc one");
        assert_eq!(
            root.children[0].value,
            SectionValue::Commit { hash: "abc".into() }
        );
        // Dropped rows are struck through in the error color.
        let drop_span = &root.children[1].heading.spans[0];
        assert_eq!(drop_span.style.fg, Some(t.error));
        assert!(drop_span.style.add_modifier.contains(Modifier::CROSSED_OUT));
        // The trailing child is the dim key-hint block, not a commit.
        assert_eq!(root.children.last().unwrap().value, SectionValue::Text);
    }

    #[test]
    fn refs_group_by_kind_and_mark_head() {
        use crate::git::types::{RefEntry, RefKind};
        let t = Theme::default();
        let refs = vec![
            RefEntry {
                kind: RefKind::LocalBranch,
                name: "main".into(),
                hash: "abc".into(),
                subject: "fix".into(),
                upstream: "origin/main".into(),
                track: "[ahead 1]".into(),
                is_head: true,
                date: String::new(),
            },
            RefEntry {
                kind: RefKind::Tag,
                name: "v1.0".into(),
                hash: "def".into(),
                subject: "release".into(),
                upstream: String::new(),
                track: String::new(),
                is_head: false,
                date: String::new(),
            },
        ];
        let root = build_refs(&t, &refs);
        // Two non-empty groups (Branches, Tags); Remotes is dropped.
        assert_eq!(root.children.len(), 2);
        assert!(
            root.children[0]
                .heading
                .to_string()
                .starts_with("Branches (1)")
        );
        let branch_row = &root.children[0].children[0];
        assert_eq!(
            branch_row.value,
            SectionValue::Commit {
                hash: "main".into()
            }
        );
        // The current branch is marked and its upstream/track shown.
        let text = branch_row.heading.to_string();
        assert!(text.contains("* "), "got {text:?}");
        assert!(text.contains("origin/main"), "got {text:?}");
        assert!(text.contains("[ahead 1]"), "got {text:?}");
        assert!(root.children[1].heading.to_string().starts_with("Tags (1)"));
    }

    #[test]
    fn log_root_is_compact() {
        let t = Theme::default();
        let root = build_log(&t, "Log HEAD", &[entry("abc", "", "subject")]);
        assert!(root.compact);
    }
}
