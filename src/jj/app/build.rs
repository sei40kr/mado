//! Builders that turn jj snapshots into styled section trees. All buffer
//! kinds funnel through the same `Section` machinery in `section.rs`.
//! Colors come exclusively from `Theme` so the scheme is configurable.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::rc::Rc;

use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::jj::Outcome;
use crate::jj::app::section::{Group, Section, SectionValue};
use crate::jj::graph;
use crate::jj::op::{BookmarkRef, CommitId, LogQuery, LogScope, OperationId, Revset};
use crate::jj::types::{
    DiffArea, FileDiff, LogRow, OpEntry, OpLogRow, OpSummary, RevEntry, StatusSnapshot, undo_target,
};
use crate::theme::{self, Theme};
use crate::ui::diff;
use crate::ui::graph::{Row, layout};
use crate::ui::graph_image::{self, Drawing, Node};

/// Log rows sit this far in under their heading.
const INDENT: &str = "  ";

fn heading_style() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// What jj says in parentheses: "(empty)", "(no description set)".
fn label_style() -> Style {
    Style::new().dim().italic()
}

/// ` text ` on a background, as the canvas draws bookmarks and counts.
fn chip(text: &str, style: Style) -> Span<'static> {
    Span::styled(format!(" {text} "), style)
}

fn count_chip(t: &Theme, n: usize) -> Span<'static> {
    chip(&n.to_string(), Style::new().bg(t.badge_bg).fg(t.badge_fg))
}

fn conflict_chip_style(t: &Theme) -> Style {
    Style::new().bg(t.conflict).fg(t.pill_fg).bold()
}

/// A status group: its title (the breadcrumb too) and what follows it on
/// the heading line, foldable with a marker.
fn group_section(
    t: &Theme,
    key: &str,
    group: Group,
    title: &str,
    after: Vec<Span<'static>>,
) -> Section {
    let mut heading = vec![Span::styled(
        title.to_string(),
        heading_style().fg(t.section_heading),
    )];
    if !after.is_empty() {
        heading.push(Span::raw(" "));
        heading.extend(after);
    }
    let mut g = Section::new(0, key, SectionValue::Group(group), Line::from(heading));
    g.fold_marker = true;
    g.crumb = Some(title.to_string());
    g
}

fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// A log heading: "Log Graph", then the log arguments in parentheses when any
/// are set.
pub fn log_title(revset: Option<&Revset>, limit: Option<NonZeroUsize>) -> String {
    let args: Vec<String> = revset
        .map(|r| format!("--revision={r}"))
        .into_iter()
        .chain(limit.map(|n| format!("--limit={n}")))
        .collect();
    if args.is_empty() {
        "Log Graph".to_string()
    } else {
        format!("Log Graph ({})", args.join(" "))
    }
}

pub fn build_status(t: &Theme, s: &StatusSnapshot, log_revset: Option<&Revset>) -> Section {
    let mut root = Section::root();
    root.body = header_lines(t, s).into_iter().map(Rc::new).collect();

    if !s.conflicts.is_empty() {
        let n = s.conflicts.len().to_string();
        let mut g = group_section(
            t,
            "group:conflicts",
            Group::Conflicts,
            "Conflicts",
            vec![chip(&n, conflict_chip_style(t))],
        );
        for (path, kind) in &s.conflicts {
            let mut spans = vec![
                Span::raw("    "),
                Span::styled("×", Style::new().fg(t.conflict).bold()),
                Span::raw("  "),
            ];
            spans.extend(diff::path_spans(path.as_str()));
            let mut row = Section::new(
                g.id,
                &format!("conflict:{path}"),
                SectionValue::Text,
                Line::from(spans),
            );
            row.margin = Some(Line::from(Span::styled(
                kind.clone(),
                Style::new().fg(t.conflict),
            )));
            row.crumb = Some(basename(path.as_str()));
            g.children.push(row);
        }
        root.children.push(g);
    }

    if !s.diff.is_empty() {
        let mut g = group_section(
            t,
            "group:changes",
            Group::Changes,
            "Working copy changes",
            vec![count_chip(t, s.diff.len())],
        );
        g.children = file_sections(t, g.id, DiffArea::WorkingCopy, &s.diff);
        // Files open folded; TAB shows a file's hunks.
        for file in &mut g.children {
            file.collapsed = true;
        }
        root.children.push(g);
    }

    // A lone workspace is the one you are in; listing it says nothing.
    if s.workspaces.len() > 1 {
        let mut g = group_section(
            t,
            "group:workspaces",
            Group::Workspaces,
            "Workspaces",
            vec![count_chip(t, s.workspaces.len())],
        );
        for w in &s.workspaces {
            let marker = if w.current { "@ " } else { "  " };
            let name_style = if w.current {
                Style::new().fg(t.working_copy).bold()
            } else {
                Style::new()
            };
            let mut row = Section::new(
                g.id,
                &format!("workspace:{}", w.name),
                SectionValue::Workspace {
                    name: w.name.clone(),
                    target: w.target.clone(),
                },
                Line::from(vec![
                    Span::raw(INDENT),
                    Span::styled(format!("{marker}{}", w.name), name_style),
                    Span::raw(" "),
                    Span::styled(w.target.to_string(), Style::new().fg(t.change_id)),
                    Span::raw(" "),
                    Span::raw(w.subject.clone()),
                ]),
            );
            row.crumb = Some(w.name.to_string());
            g.children.push(row);
        }
        root.children.push(g);
    }

    if !s.log.is_empty() {
        let after = log_revset
            .map(|r| vec![Span::styled(format!("({r})"), Style::new().dim())])
            .unwrap_or_default();
        let mut g = group_section(t, "group:log", Group::Log, "Log Graph", after);
        push_log_rows(t, &mut g, &s.log, None);
        root.children.push(g);
    }

    if s.diff.is_empty() && s.conflicts.is_empty() && root.children.len() <= 1 {
        root.push_body(Line::default());
        root.push_body(Line::from(Span::styled(
            "The working copy has no changes.",
            Style::new().dim(),
        )));
    }
    root
}

fn header_lines(t: &Theme, s: &StatusSnapshot) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    if let Some(wc) = &s.working_copy {
        out.push(rev_header_line(t, "Working copy", wc));
    }
    for p in &s.parents {
        out.push(rev_header_line(t, "Parent", p));
    }
    out
}

/// `<label> <glyph> <change-id> <commit-id>  <decorations> <subject>`: the
/// status header's revision lines.
fn rev_header_line(t: &Theme, label: &str, rev: &RevEntry) -> Line<'static> {
    let mut spans = vec![
        Span::styled(format!("{label:<14}"), Style::new().dim()),
        Span::styled(node_glyph(rev), node_style(t, rev)),
        Span::raw(" "),
    ];
    spans.extend(rev_ids(t, rev));
    spans.push(Span::raw("  "));
    spans.extend(decoration_spans(t, rev));
    spans.push(subject_span(t, rev));
    Line::from(spans)
}

/// The glyph jj's graph gives `rev`, for places drawn without the graph.
pub(crate) fn node_glyph(rev: &RevEntry) -> &'static str {
    if rev.is_working_copy {
        "@"
    } else if rev.has_conflict {
        "×"
    } else if rev.is_immutable {
        "◆"
    } else {
        "○"
    }
}

/// The style of `rev`'s graph node: @ working copy, × conflict, ◆
/// immutable, ○ the rest.
pub(crate) fn node_style(t: &Theme, rev: &RevEntry) -> Style {
    if rev.is_working_copy {
        Style::new().fg(t.working_copy).bold()
    } else if rev.has_conflict {
        Style::new().fg(t.conflict).bold()
    } else if rev.is_immutable {
        Style::new().fg(t.immutable)
    } else {
        Style::new().fg(t.graph)
    }
}

/// An id as jj shows it: the unique prefix in `prefix_style`, the rest in the
/// `id_rest` role, dimmed.
pub(crate) fn id_spans(
    t: &Theme,
    id: &str,
    prefix_len: usize,
    prefix_style: Style,
) -> [Span<'static>; 2] {
    let (prefix, rest) = id.split_at(prefix_len.min(id.len()));
    [
        Span::styled(prefix.to_string(), prefix_style),
        Span::styled(rest.to_string(), Style::new().fg(t.id_rest).dim()),
    ]
}

pub(crate) fn change_id_spans(t: &Theme, rev: &RevEntry) -> [Span<'static>; 2] {
    id_spans(
        t,
        rev.change_id.as_str(),
        rev.change_id_prefix_len,
        Style::new().fg(t.change_id).bold(),
    )
}

/// An operation id cut to eight characters, the first four lit: op ids
/// have no unique prefix to show.
pub(crate) fn op_id_spans(t: &Theme, id: &str) -> [Span<'static>; 2] {
    let short: String = id.chars().take(8).collect();
    id_spans(t, &short, 4, Style::new().fg(t.op_id))
}

/// The change id, then the commit id.
pub(crate) fn rev_ids(t: &Theme, rev: &RevEntry) -> Vec<Span<'static>> {
    let mut spans = change_id_spans(t, rev).to_vec();
    spans.push(Span::raw(" "));
    spans.extend(id_spans(
        t,
        rev.commit_id.as_str(),
        rev.commit_id_prefix_len,
        Style::new().fg(t.commit_id).bold(),
    ));
    spans
}

/// A bookmark as a chip: local ones in the bookmark role, remote ones in
/// the remote role.
pub(crate) fn bookmark_chip(t: &Theme, b: &BookmarkRef) -> Span<'static> {
    let style = match b {
        BookmarkRef::Local(_) => Style::new().fg(t.bookmark).bg(t.chip_bookmark_bg),
        BookmarkRef::Remote(_) => Style::new().fg(t.branch_remote).bg(t.chip_remote_bg),
    };
    chip(&b.to_string(), style)
}

pub(crate) fn tag_chip(t: &Theme, tag: &str) -> Span<'static> {
    chip(tag, Style::new().fg(t.tag).bg(t.chip_tag_bg))
}

/// What jj marks a revision with, before its subject: a conflict or
/// divergence as a chip, bookmarks and tags as chips, the workspaces whose
/// working copy it is, and the hidden / empty labels. Each ends in a space.
fn decoration_spans(t: &Theme, rev: &RevEntry) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut push = |span: Span<'static>| {
        out.push(span);
        out.push(Span::raw(" "));
    };
    if rev.has_conflict {
        push(chip("conflict", conflict_chip_style(t)));
    }
    if rev.is_divergent {
        push(chip(
            "divergent",
            Style::new().fg(t.warning).bg(t.chip_tag_bg),
        ));
    }
    for b in &rev.bookmarks {
        push(bookmark_chip(t, b));
    }
    for tag in rev.tags.split_whitespace() {
        push(tag_chip(t, tag));
    }
    for wc in rev.working_copies.split_whitespace() {
        push(Span::styled(
            wc.to_string(),
            Style::new().fg(t.working_copy),
        ));
    }
    if rev.is_hidden {
        push(Span::styled("(hidden)", label_style()));
    }
    if rev.is_empty && !rev.is_root {
        push(Span::styled("(empty)", label_style()));
    }
    out
}

pub(crate) fn subject_span(t: &Theme, rev: &RevEntry) -> Span<'static> {
    if rev.is_root {
        Span::styled("root()".to_string(), Style::new().fg(t.root))
    } else if rev.subject.is_empty() {
        Span::styled("(no description set)".to_string(), label_style())
    } else {
        Span::raw(rev.subject.clone())
    }
}

/// Characters of a graph prefix that are edges rather than a node.
fn is_edge(c: char) -> bool {
    c == ' ' || "│├─╯╮╭╰┤┬┴┼~|/\\".contains(c)
}

/// A graph prefix padded to `width` columns: edges dimmed, the node in
/// `node`.
fn graph_spans(t: &Theme, graph: &str, width: usize, node: Style) -> Vec<Span<'static>> {
    let edge = Style::new().fg(t.graph).dim();
    let pad = width.saturating_sub(graph.chars().count());
    let mut spans: Vec<Span<'static>> = Vec::new();
    for c in graph.chars().chain(std::iter::repeat_n(' ', pad)) {
        let style = if is_edge(c) { edge } else { node };
        match spans.last_mut() {
            Some(s) if s.style == style => s.content.to_mut().push(c),
            _ => spans.push(Span::styled(c.to_string(), style)),
        }
    }
    spans
}

/// The widest graph prefix among `rows`' revisions, so their ids line up.
fn graph_width(rows: &[LogRow]) -> usize {
    rows.iter()
        .filter_map(|r| match r {
            LogRow::Rev(e) => Some(e.graph.chars().count()),
            LogRow::Graph(_) => None,
        })
        .max()
        .unwrap_or(0)
}

/// A pure graph line ("├─╯", "~  (elided revisions)"), its graph padded to
/// `width` and any text after it dimmed.
fn graph_line(t: &Theme, line: &str, width: usize) -> Line<'static> {
    let split = line.find(|c: char| !is_edge(c)).unwrap_or(line.len());
    let (graph, text) = line.split_at(split);
    let mut spans = vec![Span::raw(INDENT)];
    spans.extend(graph_spans(t, graph, width, Style::new()));
    if !text.is_empty() {
        spans.push(Span::styled(text.to_string(), Style::new().dim()));
    }
    Line::from(spans)
}

/// The files TAB has opened under log revisions, by commit; `None` while
/// the read is in flight.
pub type LoadedFiles = HashMap<CommitId, Option<Vec<FileDiff>>>;

/// Append log rows to `parent` as revision sections. Pure graph lines
/// ("│", "├─╯", "~") become body lines of the preceding revision, so n/p
/// stop only on revisions and the graph stays visually attached. A revision
/// with a multi-line description starts folded to its subject.
///
/// With `files` (the log buffer) every revision folds, and opening one
/// shows the files it changed: those loaded, else a note that they are
/// loading.
///
/// When the theme draws the graph as images, each revision's picture is
/// laid out from the parents traced through jj's graph; pure graph lines
/// are dropped, save the "(elided revisions)" text.
pub fn push_log_rows(
    t: &Theme,
    parent: &mut Section,
    rows: &[LogRow],
    files: Option<&LoadedFiles>,
) {
    let parent_id = parent.id;
    let width = graph_width(rows);
    let image = image_graph(t, rows);
    let mut geometry = image.iter().flat_map(|(rows, _)| rows);
    let lane_rgb = |i| theme::to_rgb(t.graph_lane(i));
    // In image mode, what lines under the last revision start with.
    let mut lead_last: Option<Vec<Span<'static>>> = None;
    for row in rows {
        match row {
            LogRow::Rev(e) => {
                // In image mode: the revision's picture, and its lines'.
                let pictures = image.as_ref().map(|(_, lanes)| {
                    let g = geometry.next().expect("a geometry row per revision");
                    let (node, color) = image_node(t, e, g);
                    let rgb = theme::to_rgb(color);
                    let commit = Drawing::commit(*lanes, g, node, rgb, lane_rgb);
                    let under = Drawing::under(*lanes, &g.below(), lane_rgb);
                    let marker = graph_image::marker(t.glyphs.gutter, color);
                    (
                        vec![graph_image::cells(commit), marker.clone(), Span::raw(" ")],
                        vec![
                            Span::raw(INDENT),
                            graph_image::cells(under),
                            marker,
                            Span::raw(" "),
                        ],
                    )
                });
                let graph = match &pictures {
                    Some((commit, _)) => commit.clone(),
                    None => graph_spans(t, &e.graph, width, node_style(t, e)),
                };
                let mut sec = Section::new(
                    parent_id,
                    &format!("rev:{}", e.change_id),
                    SectionValue::Revision {
                        change_id: e.change_id.clone(),
                        commit_id: e.commit_id.clone(),
                    },
                    rev_log_line(t, e, graph),
                );
                sec.margin = log_margin(t, e);
                sec.crumb = Some(e.change_id.to_string());
                for (graph, text) in &e.body {
                    let mut spans = match &pictures {
                        Some((_, lead)) => lead.clone(),
                        None => under(t, graph, width),
                    };
                    spans.push(Span::raw(text.clone()));
                    sec.push_body(Line::from(spans));
                }
                if pictures.is_none() {
                    sec.folded_body = folded_graph(&e.graph, &e.body)
                        .map(|g| Rc::new(graph_line(t, &g, width)))
                        .collect();
                }
                sec.collapsed = !e.body.is_empty();
                if let Some(files) = files {
                    let lead = match &pictures {
                        Some((_, lead)) => lead.clone(),
                        None => under(t, &continuation(e), width),
                    };
                    let loaded = files.get(&e.commit_id).cloned().flatten();
                    for line in changed_files(t, &lead, !e.body.is_empty(), loaded.as_deref()) {
                        sec.push_body(line);
                    }
                    sec.collapsed = true;
                }
                parent.children.push(sec);
                lead_last = pictures.map(|(_, lead)| lead);
            }
            LogRow::Graph(g) => {
                let line = match (&image, &lead_last) {
                    (None, _) => graph_line(t, g, width),
                    // The picture draws the graph: only "(elided
                    // revisions)" is left to say.
                    (Some(_), lead) => {
                        let text = g.trim_start_matches(is_edge);
                        let Some(lead) = lead.as_ref().filter(|_| !text.is_empty()) else {
                            continue;
                        };
                        let mut spans = lead.clone();
                        spans.push(Span::styled(text.to_string(), Style::new().dim()));
                        Line::from(spans)
                    }
                };
                match parent.children.last_mut() {
                    Some(last) => {
                        let line = Rc::new(line);
                        last.folded_body.push(line.clone());
                        last.body.push(line);
                    }
                    None => parent.push_body(line),
                }
            }
        }
    }
}

/// The geometry of `rows`' graph as images, with the lanes it spans, when
/// the theme asks for images, jj drew a graph mado can trace, and
/// placeholders can address it.
fn image_graph(t: &Theme, rows: &[LogRow]) -> Option<(Vec<Row>, usize)> {
    if !t.graph_image {
        return None;
    }
    let geometry = layout(&graph::edges(rows)?);
    let lanes = geometry.iter().map(Row::lanes).max().unwrap_or(0);
    graph_image::fits(lanes).then_some((geometry, lanes))
}

/// A revision's node in the image graph and its colour: the working copy
/// a ring, a conflict a dot in the conflict role, an immutable revision a
/// diamond; the rest a dot in the lane's colour.
fn image_node(t: &Theme, e: &RevEntry, row: &Row) -> (Node, ratatui::style::Color) {
    if e.is_working_copy {
        (Node::Ring, t.working_copy)
    } else if e.has_conflict {
        (Node::Conflict, t.conflict)
    } else if e.is_immutable {
        (Node::Diamond, t.graph_lane(row.color))
    } else {
        (Node::Dot, t.graph_lane(row.color))
    }
}

/// The graph prefix of lines under a revision: jj's own when it drew a
/// description there, else the heading's with its node turned into an edge
/// (nothing under the root).
fn continuation(e: &RevEntry) -> String {
    match e.body.last() {
        Some((graph, _)) => graph.clone(),
        None if e.is_root => " ".repeat(e.graph.chars().count()),
        None => e
            .graph
            .chars()
            .map(|c| if is_edge(c) { c } else { '│' })
            .collect(),
    }
}

/// The start of a line under a revision: the graph, padded, and an indent.
fn under(t: &Theme, graph: &str, width: usize) -> Vec<Span<'static>> {
    let mut spans = vec![Span::raw(INDENT)];
    spans.extend(graph_spans(t, graph, width, Style::new()));
    spans.push(Span::raw("  "));
    spans
}

/// The files a revision changed, each after `lead`: `M  src/a.rs  +3 −1`,
/// a blank line first when a description sits above them. `None` while
/// they load.
fn changed_files(
    t: &Theme,
    lead: &[Span<'static>],
    after_description: bool,
    files: Option<&[FileDiff]>,
) -> Vec<Line<'static>> {
    let line = |rest: Vec<Span<'static>>| Line::from([lead.to_vec(), rest].concat());
    let Some(files) = files else {
        return vec![line(vec![Span::styled(
            "loading files…",
            Style::new().dim(),
        )])];
    };
    let mut out = Vec::new();
    if after_description && !files.is_empty() {
        out.push(line(Vec::new()));
    }
    for fd in files {
        let mut spans = file_line(t, "", fd);
        let (added, removed) = file_counts(fd);
        if added > 0 {
            spans.push(Span::styled(
                format!("  +{added}"),
                Style::new().fg(t.diff_add),
            ));
        }
        if removed > 0 {
            let lead = if added > 0 { " " } else { "  " };
            spans.push(Span::styled(
                format!("{lead}−{removed}"),
                Style::new().fg(t.diff_remove),
            ));
        }
        out.push(line(spans));
    }
    out
}

/// The graph prefixes of a folded description that still carry information:
/// straight edges and repeats of the line above add nothing, while junctions
/// and "~" terminations stay.
fn folded_graph<'a>(
    heading_graph: &'a str,
    body: &'a [(String, String)],
) -> impl Iterator<Item = String> + 'a {
    let mut previous = heading_graph.trim_end();
    body.iter().filter_map(move |(graph, _)| {
        let geometry = graph.trim_end();
        let straight =
            !geometry.is_empty() && geometry.chars().all(|c| matches!(c, ' ' | '│' | '|'));
        let keep = geometry != previous && !straight;
        previous = geometry;
        keep.then(|| geometry.to_string())
    })
}

/// One log row: the `graph` prefix, change and commit ids, decorations,
/// subject.
fn rev_log_line(t: &Theme, e: &RevEntry, graph: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::raw(INDENT)];
    spans.extend(graph);
    spans.extend(rev_ids(t, e));
    spans.push(Span::raw("  "));
    spans.extend(decoration_spans(t, e));
    let mut subject = subject_span(t, e);
    if e.is_working_copy && !e.subject.is_empty() {
        subject.style = subject.style.patch(heading_style());
    }
    spans.push(subject);
    Line::from(spans)
}

/// The log's right margin: the author in a fixed column, then the short
/// date right-aligned.
fn log_margin(t: &Theme, e: &RevEntry) -> Option<Line<'static>> {
    let date = log_date(e);
    if e.author.is_empty() && date.is_empty() {
        return None;
    }
    Some(Line::from(vec![
        Span::styled(
            format!("{:<10.10} ", e.author),
            Style::new().fg(t.log_author),
        ),
        Span::styled(format!("{date:>4}"), Style::new().fg(t.log_date)),
    ]))
}

/// The short relative date ("3h"). The root commit's committer timestamp
/// is the Unix epoch, which jj renders as a meaningless "56 years ago" —
/// suppress it.
fn log_date(e: &RevEntry) -> String {
    if e.is_root {
        String::new()
    } else {
        short_age(&e.date)
    }
}

/// jj's relative time ("3 hours ago") in a few columns ("3h"). "now" and
/// anything else unrecognised pass through.
pub(crate) fn short_age(ago: &str) -> String {
    let Some(rest) = ago.strip_suffix(" ago") else {
        return ago.to_string();
    };
    let mut words = rest.split(' ');
    let (Some(n), Some(unit), None) = (words.next(), words.next(), words.next()) else {
        return rest.to_string();
    };
    let unit = match unit.trim_end_matches('s') {
        "second" => "s",
        "minute" => "m",
        "hour" => "h",
        "day" => "d",
        "week" => "w",
        "month" => "mo",
        "year" => "y",
        _ => return rest.to_string(),
    };
    format!("{n}{unit}")
}

/// The letter `jj diff --summary` gives a file, in its colour.
fn status_letter(t: &Theme, fd: &FileDiff) -> Span<'static> {
    let (letter, color) = if fd.is_new {
        ("A", t.diff_add)
    } else if fd.is_deleted {
        ("D", t.diff_remove)
    } else if fd.old_path.is_some() {
        ("R", t.file_status)
    } else {
        ("M", t.file_status)
    };
    Span::styled(letter, Style::new().fg(color))
}

/// How many lines a file adds and removes.
pub(crate) fn file_counts(fd: &FileDiff) -> (usize, usize) {
    fd.hunks.iter().fold((0, 0), |(a, r), h| {
        let (ha, hr) = diff::count(&h.lines);
        (a + ha, r + hr)
    })
}

/// `M  src/ui/render.rs`: a file's status letter and path, after `indent`.
pub(crate) fn file_line(t: &Theme, indent: &str, fd: &FileDiff) -> Vec<Span<'static>> {
    let mut spans = vec![Span::raw(indent.to_string()), status_letter(t, fd)];
    spans.push(Span::raw("  "));
    if let Some(old) = &fd.old_path {
        spans.push(Span::styled(format!("{old} → "), Style::new().dim()));
    }
    spans.extend(diff::path_spans(fd.path.as_str()));
    spans
}

/// File sections with their hunks as children, each with a diffstat bar in
/// the margin scaled to the largest change among `files` — shared by status
/// and revision buffers.
pub fn file_sections(
    t: &Theme,
    parent_id: u64,
    area: DiffArea,
    files: &[FileDiff],
) -> Vec<Section> {
    let counts: Vec<(usize, usize)> = files.iter().map(file_counts).collect();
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

/// A file section with its hunks as children.
fn file_section(t: &Theme, parent_id: u64, area: DiffArea, fd: &FileDiff) -> Section {
    let mut sec = Section::new(
        parent_id,
        &format!("file:{}", fd.path),
        SectionValue::File {
            area,
            path: fd.path.clone(),
        },
        Line::from(file_line(t, INDENT, fd)),
    );
    sec.fold_marker = true;
    sec.crumb = Some(basename(fd.path.as_str()));
    if fd.is_binary {
        sec.push_body(Line::from(Span::styled(
            "      (binary file)".to_string(),
            Style::new().dim(),
        )));
    }
    for (hunk_idx, hunk) in fd.hunks.iter().enumerate() {
        let mut header = diff::hunk_header(t, &hunk.header);
        header
            .spans
            .insert(0, Span::styled("      ", Style::new().bg(t.hunk_header_bg)));
        let mut h = Section::new(
            sec.id,
            &format!("hunk:{}", hunk.old_start),
            SectionValue::Hunk {
                area,
                path: fd.path.clone(),
                hunk_idx,
            },
            header,
        );
        h.crumb = Some(format!("hunk {}", hunk_idx + 1));
        for mut line in diff::hunk_lines(t, hunk.old_start, hunk.new_start, &hunk.lines) {
            // The indent keeps the line's background, so a changed line
            // stays one band.
            let bg = line.spans.first().and_then(|s| s.style.bg);
            let mut indent = Style::new();
            indent.bg = bg;
            line.spans.insert(0, Span::styled("    ", indent));
            h.push_body(line);
        }
        let mut more = diff::continuation(t, hunk.old_start, hunk.new_start, &hunk.lines);
        more.spans.insert(0, Span::raw("    "));
        h.continuation = Some(Rc::new(more));
        sec.children.push(h);
    }
    sec
}

/// Revision buffer (RET on a revision): header text followed by the diff as
/// read-only file sections.
pub fn build_revision(t: &Theme, header: &str, files: &[FileDiff]) -> Section {
    let mut root = Section::root();
    root.body = header
        .lines()
        .map(|l| Rc::new(Line::from(l.to_string())))
        .collect();
    root.children = file_sections(t, 0, DiffArea::Committed, files);
    root
}

/// Log buffer: revisions as top-level sections under a full-width header bar.
pub fn build_log(t: &Theme, query: &LogQuery, rows: &[LogRow], files: &LoadedFiles) -> Section {
    let mut root = Section::root();
    // Revisions are top-level sections; render them as one tight list rather
    // than blank-line-separated like status groups.
    root.compact = true;
    root.body_fill = Some(t.header_bg);
    root.push_body(log_header(t, query));
    if rows.is_empty() {
        root.push_body(Line::from(Span::styled(
            "No revisions.".to_string(),
            Style::new().dim(),
        )));
        return root;
    }
    push_log_rows(t, &mut root, rows, Some(files));
    root
}

/// The log's header band: "Log  revset <revset>  -n <limit>".
fn log_header(t: &Theme, query: &LogQuery) -> Line<'static> {
    let band = Style::new().fg(t.header_fg).bg(t.header_bg);
    let (title, scope) = match &query.scope {
        LogScope::Default => ("Log", None),
        LogScope::Revset(r) => ("Log", Some(("revset", r))),
        LogScope::Evolution(r) => ("Evolution log", Some(("of", r))),
    };
    let mut spans = vec![Span::styled(title, band.bold())];
    if let Some((label, revset)) = scope {
        spans.push(Span::styled(format!("  {label} "), band.dim()));
        spans.push(Span::styled(revset.to_string(), band));
    }
    if let Some(n) = query.limit {
        spans.push(Span::styled(format!("  -n {n}"), band.dim()));
    }
    Line::from(spans)
}

/// What TAB has opened in the op log, by operation; `None` while the read
/// is in flight.
pub type OpSummaries = HashMap<OperationId, Option<OpSummary>>;

/// Operation log buffer: operations as top-level sections, each folded to
/// its line. Opening one shows its summary: those loaded, else a note that
/// it is loading. The operation `undo_key` returns to carries a chip.
pub fn build_op_log(
    t: &Theme,
    rows: &[OpLogRow],
    summaries: &OpSummaries,
    undo_key: Option<&str>,
) -> Section {
    let mut root = Section::root();
    root.compact = true;
    root.body_fill = Some(t.header_bg);
    root.push_body(Line::from(Span::styled(
        "Operation log".to_string(),
        heading_style().fg(t.header_fg).bg(t.header_bg),
    )));
    let width = rows
        .iter()
        .map(|r| match r {
            OpLogRow::Op(op) => op.graph.chars().count(),
            OpLogRow::Graph(g) => g.chars().count(),
        })
        .max()
        .unwrap_or(0);
    let returns_to = undo_target(rows);
    for row in rows {
        match row {
            OpLogRow::Op(op) => {
                let chip = undo_key.filter(|_| returns_to == Some(&op.id));
                let mut sec = Section::new(
                    0,
                    &format!("op:{}", op.id),
                    SectionValue::Operation {
                        op_id: op.id.clone(),
                    },
                    op_line(t, op, width, chip),
                );
                sec.margin = Some(Line::from(Span::styled(
                    op.time.clone(),
                    Style::new().fg(t.log_date),
                )));
                sec.crumb = Some(op.id.as_str().chars().take(8).collect());
                let graph: String = op
                    .graph
                    .chars()
                    .map(|c| if is_edge(c) { c } else { '│' })
                    .collect();
                let lead = under(t, &graph, width);
                let summary = summaries.get(&op.id).cloned().flatten();
                for line in summary_lines(t, &lead, summary.as_ref()) {
                    sec.push_body(line);
                }
                sec.collapsed = true;
                root.children.push(sec);
            }
            OpLogRow::Graph(g) => {
                let line = graph_line(t, g, width);
                match root.children.last_mut() {
                    Some(last) => {
                        let line = Rc::new(line);
                        last.folded_body.push(line.clone());
                        last.body.push(line);
                    }
                    None => root.push_body(line),
                }
            }
        }
    }
    root
}

/// An operation's line: the graph with the current one's node lit, its id,
/// what it did, and the chip when `undo` returns to it.
fn op_line(t: &Theme, op: &OpEntry, width: usize, undo_key: Option<&str>) -> Line<'static> {
    let node = if op.is_current {
        Style::new().fg(t.working_copy).bold()
    } else {
        Style::new().fg(t.graph).dim()
    };
    let mut spans = vec![Span::raw(INDENT)];
    spans.extend(graph_spans(t, &op.graph, width, node));
    spans.extend(op_id_spans(t, op.id.as_str()));
    spans.push(Span::raw("  "));
    let description = if op.is_current {
        Style::new().bold()
    } else if op.id.as_str().bytes().all(|b| b == b'0') {
        Style::new().dim()
    } else {
        Style::new()
    };
    spans.push(Span::styled(op.description.clone(), description));
    if let Some(key) = undo_key {
        spans.push(Span::raw("  "));
        spans.push(chip(
            &format!("↶ {key} returns here"),
            Style::new().fg(t.badge_fg).bg(t.badge_bg),
        ));
    }
    Line::from(spans)
}

/// What an opened operation shows, each line after `lead`: the command that
/// ran it, then the commits it added (+) and hid (−). `None` while it loads.
fn summary_lines(
    t: &Theme,
    lead: &[Span<'static>],
    summary: Option<&OpSummary>,
) -> Vec<Line<'static>> {
    let line = |rest: Vec<Span<'static>>| Line::from([lead.to_vec(), rest].concat());
    let dim = Style::new().dim();
    let Some(summary) = summary else {
        return vec![line(vec![Span::styled("loading…", dim)])];
    };
    let mut out = Vec::new();
    if let Some(args) = &summary.args {
        out.push(line(vec![
            Span::styled("args  ", dim),
            Span::raw(args.clone()),
        ]));
    }
    if summary.commits.is_empty() {
        out.push(line(vec![Span::styled("no commits changed", dim)]));
        return out;
    }
    if summary.args.is_some() {
        out.push(line(Vec::new()));
    }
    for c in &summary.commits {
        let (sign, style) = if c.added {
            ("+", Style::new().fg(t.diff_add))
        } else {
            ("−", Style::new().fg(t.diff_remove))
        };
        let mut spans = vec![
            Span::styled(sign, style),
            Span::raw(" "),
            Span::styled("○ ", Style::new().fg(t.graph)),
            Span::styled(c.change_id.clone(), Style::new().fg(t.change_id)),
            Span::raw(" "),
            Span::styled(c.commit_id.clone(), Style::new().fg(t.commit_id)),
            Span::raw("  "),
        ];
        // jj puts its labels first: "(hidden) (empty) subject".
        let mut rest = c.rest.as_str();
        while let Some(end) = rest.strip_prefix('(').and_then(|r| r.find(')')) {
            let (label, tail) = rest.split_at(end + 2);
            spans.push(Span::styled(format!("{label} "), dim.italic()));
            rest = tail.trim_start();
        }
        spans.push(Span::raw(rest.to_string()));
        out.push(line(spans));
    }
    out
}

/// Plain-text buffer (`jj op show` output).
pub fn build_text(title: &str, t: &Theme, text: &str) -> Section {
    let mut root = Section::root();
    root.compact = true;
    // `body_fill` paints the whole root body as a full-width bar, so only the
    // title lives there. The output goes in child sections, which render on
    // the normal background — otherwise every line looks highlighted.
    root.body_fill = Some(t.header_bg);
    root.push_body(Line::from(Span::styled(
        title.to_string(),
        heading_style().fg(t.header_fg).bg(t.header_bg),
    )));
    for (i, l) in text.lines().enumerate() {
        root.children.push(Section::new(
            root.id,
            &format!("line:{i}"),
            SectionValue::Text,
            Line::from(l.to_string()),
        ));
    }
    root
}

/// The `$` buffer: every jj command run by the app, newest last.
/// `first_index` numbers the section keys when old entries have been
/// trimmed, so surviving entries keep their identity (fold state, cursor).
pub fn build_process_log(t: &Theme, entries: &[Outcome], first_index: usize) -> Section {
    let mut root = Section::root();
    if entries.is_empty() {
        root.push_body(Line::from(Span::styled(
            "No jj commands run yet.".to_string(),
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
pub(super) mod tests {
    use super::*;
    use crate::jj::op::{ChangeId, CommitId, OperationId, RepoPath};
    use crate::jj::types::OpEntry;

    /// The log buffer of `rows` over jj's default revset, nothing opened.
    fn log_tree(t: &Theme, rows: &[LogRow]) -> Section {
        let query = LogQuery {
            scope: LogScope::Default,
            limit: None,
        };
        build_log(t, &query, rows, &LoadedFiles::new())
    }

    #[test]
    fn image_nodes_mark_the_working_copy_conflicts_and_immutable_revisions() {
        use crate::ui::graph_image::PLACEHOLDER;
        use ratatui::style::Color;
        let mut t = Theme::preset("tokyo-night").unwrap();
        t.graph_image = true;
        // @, ○, ×, the side ○, "├─╯", ◆ ◆ ◆, "~  (elided revisions)".
        let rows = crate::jj::app::draw::tests::canvas_snapshot().log;
        let root = log_tree(&t, &rows);

        let geometry = layout(&graph::edges(&rows).unwrap());
        let lanes = geometry.iter().map(Row::lanes).max().unwrap();
        let lane_rgb = |i| theme::to_rgb(t.graph_lane(i));
        let drawn = |i: usize| {
            let heading = &root.children[i].heading;
            let span = heading
                .spans
                .iter()
                .find(|s| s.content.starts_with(PLACEHOLDER));
            let Some(Color::Rgb(r, g, b)) = span.unwrap().style.fg else {
                panic!("no image id in {heading:?}");
            };
            graph_image::drawing(u32::from_be_bytes([0, r, g, b])).unwrap()
        };
        let lane = |i: usize| t.graph_lane(geometry[i].color);
        let expect = |i: usize, node, color| {
            Drawing::commit(lanes, &geometry[i], node, theme::to_rgb(color), lane_rgb)
        };
        assert_eq!(drawn(0), expect(0, Node::Ring, t.working_copy));
        assert_eq!(drawn(1), expect(1, Node::Dot, lane(1)));
        assert_eq!(drawn(2), expect(2, Node::Conflict, t.conflict));
        assert_eq!(drawn(4), expect(4, Node::Diamond, lane(4)));
        // The pictures join the side branch: "├─╯" is gone. Only the elided
        // revisions' text stays, under the last revision.
        assert!(root.children[3].folded_body.is_empty());
        let elided: Vec<String> = root.children[6]
            .folded_body
            .iter()
            .map(|l| l.to_string())
            .collect();
        assert_eq!(elided.len(), 1);
        assert!(elided[0].ends_with(" (elided revisions)"), "{elided:?}");
    }

    pub(crate) fn rev(change_id: &str, subject: &str) -> RevEntry {
        RevEntry {
            graph: "○  ".into(),
            change_id: ChangeId::parse(change_id).unwrap(),
            commit_id: CommitId::parse("abcd1234").unwrap(),
            change_id_prefix_len: 1,
            commit_id_prefix_len: 2,
            bookmarks: Vec::new(),
            tags: String::new(),
            subject: subject.into(),
            author: "Ada".into(),
            date: "2 days ago".into(),
            is_working_copy: false,
            has_conflict: false,
            is_empty: false,
            is_immutable: false,
            is_root: false,
            is_divergent: false,
            is_hidden: false,
            working_copies: String::new(),
            body: Vec::new(),
        }
    }

    #[test]
    fn a_full_width_author_stays_apart_from_the_date() {
        let mut e = rev("abc", "s");
        e.author = "Robin Hale".into();
        e.date = "11 months ago".into();
        let line = log_margin(&Theme::default(), &e).unwrap();
        assert_eq!(line.to_string(), "Robin Hale 11mo");
    }

    #[test]
    fn ids_split_into_prefix_and_rest() {
        let t = Theme::default();
        let line = rev_header_line(&t, "Parent", &rev("abc", "s"));
        let text: Vec<&str> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            text[..8],
            ["Parent        ", "○", " ", "a", "bc", " ", "ab", "cd1234"]
        );
        assert_eq!(line.spans[3].style.fg, Some(t.change_id));
        assert_eq!(line.spans[4].style, Style::new().fg(t.id_rest).dim());
        assert_eq!(line.spans[6].style.fg, Some(t.commit_id));
    }

    #[test]
    fn log_rows_become_revision_sections_with_margins() {
        let t = Theme::default();
        let rows = vec![
            LogRow::Rev(rev("abc", "first")),
            LogRow::Graph("│".into()),
            LogRow::Rev(rev("def", "second")),
        ];
        let root = log_tree(&t, &rows);
        assert_eq!(root.children.len(), 2);
        assert_eq!(
            root.children[0].value,
            SectionValue::Revision {
                change_id: ChangeId::parse("abc").unwrap(),
                commit_id: CommitId::parse("abcd1234").unwrap(),
            }
        );
        // The graph line attaches to the preceding revision's body.
        assert_eq!(
            root.children[0].body.last().unwrap().to_string().trim(),
            "│"
        );
        let margin = root.children[0].margin.as_ref().unwrap();
        assert_eq!(margin.to_string(), "Ada          2d");
        assert_eq!(root.children[0].crumb.as_deref(), Some("abc"));
    }

    #[test]
    fn log_row_shows_working_copies_and_description_body() {
        let t = Theme::default();
        let mut e = rev("abc", "first");
        e.working_copies = "ws@".into();
        e.body = vec![("│  ".into(), String::new()), ("│  ".into(), "more".into())];
        let root = log_tree(&t, &[LogRow::Rev(e)]);
        let sec = &root.children[0];
        assert!(sec.heading.to_string().ends_with("ws@ first"));
        let body: Vec<String> = sec.body.iter().map(|l| l.to_string()).collect();
        assert_eq!(body, ["  │    ", "  │    more", "  │    loading files…"]);
        assert!(sec.collapsed);
    }

    #[test]
    fn folded_description_keeps_graph_junctions() {
        let t = Theme::default();
        let mut e = rev("abc", "first");
        e.graph = "◆  ".into();
        e.body = ["│  ", "~  ", "   ", "   "]
            .iter()
            .map(|g| (g.to_string(), "text".into()))
            .collect();
        let rows = [LogRow::Rev(e), LogRow::Graph("├─╯".into())];
        let root = log_tree(&t, &rows);
        let folded: Vec<String> = root.children[0]
            .folded_body
            .iter()
            .map(|l| l.to_string().trim().to_string())
            .collect();
        assert_eq!(folded, ["~", "", "├─╯"]);
    }

    #[test]
    fn graphs_pad_to_the_widest_so_ids_line_up() {
        let t = Theme::default();
        let mut side = rev("def", "side");
        side.graph = "│ ○  ".into();
        let rows = [
            LogRow::Rev(rev("abc", "main")),
            LogRow::Rev(side),
            LogRow::Graph("~  (elided revisions)".into()),
        ];
        let root = log_tree(&t, &rows);
        let lines: Vec<String> = root
            .children
            .iter()
            .map(|c| c.heading.to_string())
            .collect();
        assert_eq!(lines[0], "  ○    abc abcd1234  main");
        assert_eq!(lines[1], "  │ ○  def abcd1234  side");
        assert_eq!(
            root.children[1].body.last().unwrap().to_string(),
            "  ~    (elided revisions)"
        );
        // The node is drawn apart from the dimmed edges.
        let node = root.children[1]
            .heading
            .spans
            .iter()
            .find(|s| s.content == "○")
            .unwrap();
        assert_eq!(node.style, Style::new().fg(t.graph));
    }

    #[test]
    fn decorations_become_chips_and_labels() {
        let t = Theme::default();
        let mut e = rev("abc", "");
        e.has_conflict = true;
        e.is_divergent = true;
        e.is_hidden = true;
        e.is_empty = true;
        e.tags = "v0.1.0".into();
        e.bookmarks = vec![
            BookmarkRef::parse("main").unwrap(),
            BookmarkRef::parse("main@origin").unwrap(),
        ];
        let line = rev_log_line(&t, &e, Vec::new());
        assert!(line.to_string().ends_with(
            "  conflict   divergent   main   main@origin   v0.1.0  (hidden) (empty) (no description set)"
        ));
        let span = |text: &str| line.spans.iter().find(|s| s.content == text).unwrap();
        assert_eq!(span(" main ").style.bg, Some(t.chip_bookmark_bg));
        assert_eq!(span(" main@origin ").style.bg, Some(t.chip_remote_bg));
        assert_eq!(span(" v0.1.0 ").style.bg, Some(t.chip_tag_bg));
        assert_eq!(span(" conflict ").style.bg, Some(t.conflict));
        assert_eq!(span("(empty)").style, Style::new().dim().italic());
    }

    #[test]
    fn short_age_keeps_a_number_and_a_unit() {
        assert_eq!(short_age("3 seconds ago"), "3s");
        assert_eq!(short_age("1 minute ago"), "1m");
        assert_eq!(short_age("2 hours ago"), "2h");
        assert_eq!(short_age("1 day ago"), "1d");
        assert_eq!(short_age("2 weeks ago"), "2w");
        assert_eq!(short_age("3 months ago"), "3mo");
        assert_eq!(short_age("56 years ago"), "56y");
        assert_eq!(short_age("now"), "now");
    }

    #[test]
    fn log_title_lists_set_arguments() {
        let r = Revset::parse("::").unwrap();
        assert_eq!(log_title(None, None), "Log Graph");
        assert_eq!(
            log_title(Some(&r), NonZeroUsize::new(5)),
            "Log Graph (--revision=:: --limit=5)"
        );
    }

    #[test]
    fn working_copy_row_is_bold_and_marked() {
        let t = Theme::default();
        let mut e = rev("abc", "wip");
        e.graph = "@  ".into();
        e.is_working_copy = true;
        let root = log_tree(&t, &[LogRow::Rev(e)]);
        let heading = &root.children[0].heading;
        assert_eq!(heading.spans[1].content, "@");
        assert_eq!(heading.spans[1].style.fg, Some(t.working_copy));
    }

    #[test]
    fn empty_and_undescribed_markers() {
        let t = Theme::default();
        let mut e = rev("abc", "");
        e.is_empty = true;
        let root = log_tree(&t, &[LogRow::Rev(e)]);
        let text = root.children[0].heading.to_string();
        assert!(text.contains("(empty)"));
        assert!(text.contains("(no description set)"));
    }

    #[test]
    fn root_rev_shows_root_marker_without_noise() {
        let t = Theme::default();
        let mut e = rev("zzz", "");
        e.is_root = true;
        e.is_empty = true;
        e.is_immutable = true;
        e.author = String::new();
        e.date = "56 years ago".into();
        let root = log_tree(&t, &[LogRow::Rev(e)]);
        let text = root.children[0].heading.to_string();
        assert!(text.contains("root()"));
        assert!(!text.contains("(empty)"));
        assert!(!text.contains("(no description set)"));
        // The root's bogus committer timestamp must not leak into the margin.
        assert!(root.children[0].margin.is_none());
    }

    #[test]
    fn status_header_names_working_copy_and_parents() {
        let t = Theme::default();
        let mut wc = rev("sym", "wip");
        wc.is_working_copy = true;
        let mut parent = rev("twm", "first");
        parent.is_immutable = true;
        let snapshot = StatusSnapshot {
            working_copy: Some(wc),
            parents: vec![parent],
            ..StatusSnapshot::default()
        };
        let root = build_status(&t, &snapshot, None);
        assert!(root.body[0].to_string().starts_with("Working copy  @ sym"));
        assert!(root.body[1].to_string().starts_with("Parent        ◆ twm"));
    }

    #[test]
    fn status_groups_conflicts_changes_and_log() {
        let t = Theme::default();
        let snapshot = StatusSnapshot {
            working_copy: Some(rev("sym", "wip")),
            conflicts: vec![(
                RepoPath::parse("src/main.rs").unwrap(),
                "2-sided conflict".into(),
            )],
            diff: std::sync::Arc::new(vec![FileDiff::new(RepoPath::parse("a.txt").unwrap())]),
            log: vec![LogRow::Rev(rev("abc", "first"))],
            ..StatusSnapshot::default()
        };
        let root = build_status(&t, &snapshot, None);
        let headings: Vec<String> = root
            .children
            .iter()
            .map(|c| c.heading.to_string())
            .collect();
        assert_eq!(
            headings,
            vec!["Conflicts  1 ", "Working copy changes  1 ", "Log Graph"]
        );
        assert!(root.children.iter().all(|g| g.fold_marker));
        let conflict = &root.children[0].children[0];
        assert_eq!(conflict.heading.to_string(), "    ×  src/main.rs");
        assert_eq!(
            conflict.margin.as_ref().unwrap().to_string(),
            "2-sided conflict"
        );
    }

    #[test]
    fn working_copy_files_fold_with_a_diffstat_in_the_margin() {
        use crate::jj::types::Hunk;
        let t = Theme::default();
        let mut file = FileDiff::new(RepoPath::parse("src/ui/render.rs").unwrap());
        file.hunks.push(Hunk {
            old_start: 3,
            old_count: 1,
            new_start: 3,
            new_count: 2,
            header: "@@ -3,1 +3,2 @@ fn draw".into(),
            lines: vec!["-old".into(), "+new".into(), "+more".into()],
        });
        let snapshot = StatusSnapshot {
            diff: std::sync::Arc::new(vec![file]),
            ..StatusSnapshot::default()
        };
        let root = build_status(&t, &snapshot, None);
        let file = &root.children[0].children[0];
        assert!(file.collapsed && file.fold_marker);
        assert_eq!(file.heading.to_string(), "  M  src/ui/render.rs");
        assert_eq!(file.crumb.as_deref(), Some("render.rs"));
        assert_eq!(file.margin.as_ref().unwrap().to_string(), "+2 −1  ▰▰▰▰▰▰▰▰");
        let hunk = &file.children[0];
        assert_eq!(hunk.crumb.as_deref(), Some("hunk 1"));
        let body: Vec<String> = hunk.body.iter().map(|l| l.to_string()).collect();
        assert_eq!(
            body,
            [
                "       3     │ -old",
                "           3 │ +new",
                "           4 │ +more",
            ]
        );
    }

    #[test]
    fn status_lists_workspaces_only_when_there_are_several() {
        use crate::jj::op::{ChangeId, WorkspaceName};
        use crate::jj::types::WorkspaceRow;
        let t = Theme::default();
        let row = |n: &str, current| WorkspaceRow {
            name: WorkspaceName::parse(n).unwrap(),
            target: ChangeId::parse("abc").unwrap(),
            subject: "wip".into(),
            root: "/r".into(),
            current,
        };
        let mut snapshot = StatusSnapshot {
            workspaces: vec![row("default", true)],
            ..StatusSnapshot::default()
        };
        assert!(build_status(&t, &snapshot, None).children.is_empty());

        snapshot.workspaces.push(row("ws2", false));
        let root = build_status(&t, &snapshot, None);
        let group = &root.children[0];
        assert_eq!(group.heading.to_string(), "Workspaces  2 ");
        assert_eq!(group.children[0].heading.to_string(), "  @ default abc wip");
        assert_eq!(group.children[1].heading.to_string(), "    ws2 abc wip");
    }
    #[test]
    fn op_log_rows_become_operation_sections() {
        let t = Theme::default();
        let rows = vec![
            OpLogRow::Op(OpEntry {
                graph: "@  ".into(),
                id: OperationId::parse("abc123").unwrap(),
                description: "snapshot working copy".into(),
                time: "5 minutes ago".into(),
                is_current: true,
            }),
            OpLogRow::Graph("│".into()),
        ];
        let root = build_op_log(&t, &rows, &OpSummaries::new(), Some("u"));
        assert_eq!(
            root.children[0].value,
            SectionValue::Operation {
                op_id: OperationId::parse("abc123").unwrap()
            }
        );
        // Folded, the graph line still shows; opened, the summary is loading.
        assert_eq!(root.children[0].folded_body[0].to_string().trim(), "│");
        let body: Vec<String> = root.children[0]
            .body
            .iter()
            .map(|l| l.to_string())
            .collect();
        assert_eq!(body, ["  │    loading…", "  │  "]);
    }

    #[test]
    fn op_show_fills_only_the_title_not_the_body() {
        let t = Theme::default();
        let root = build_text("operation abc123", &t, "line one\nline two");
        // Content is children, so the header bar covers only the title.
        assert_eq!(root.body.len(), 1);
        assert_eq!(root.children.len(), 2);

        let flat = crate::ui::section::flatten(&root);
        let filled: Vec<String> = flat
            .iter()
            .filter(|f| f.fill_bg.is_some())
            .map(|f| f.line.to_string())
            .collect();
        assert_eq!(filled, vec!["operation abc123"]);
        // The output lines render, unfilled.
        let texts: Vec<String> = flat.iter().map(|f| f.line.to_string()).collect();
        assert_eq!(texts, vec!["operation abc123", "line one", "line two"]);
    }
}
