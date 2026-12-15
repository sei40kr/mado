//! Rebase actions: pick a destination, then rebase the revision at point
//! (alone, with descendants, or as a whole branch) onto it.
//!
//! While the menu is open it shows what each scope would move among the
//! revisions near point, and the command it is assembling.

use std::thread;

use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

use crate::jj::app::build;
use crate::jj::app::menu::TransientAction;
use crate::jj::op::{CommitId, EmptiedCommits, Rebase, RebaseKind, Revset};
use crate::jj::types::{LogRow, RevEntry};
use crate::theme::Theme;
use crate::ui::input::Candidate;
use crate::ui::sheet::SheetGroup;
use crate::ui::transient::MenuExtras;

use super::super::section::SectionValue;
use super::super::{App, BufferKind, Event, Input};

/// Revisions shown above and below point in "What moves".
const NEAR: usize = 2;

/// What the Rebase menu shows moving: the revisions near the one at point,
/// which of them `-b` takes along, and every revision `-s` does (`None`
/// while read).
#[derive(Debug, Default)]
pub struct Moves {
    pub rows: Vec<RevEntry>,
    pub point: usize,
    pub with_descendants: Option<Vec<CommitId>>,
    pub branch: Option<Vec<CommitId>>,
}

impl App {
    pub(super) fn rebase_action(&mut self, kind: RebaseKind, emptied: EmptiedCommits) {
        let rev = self.rev_at_point();
        let scope = match kind {
            RebaseKind::Revision => "revision",
            RebaseKind::WithDescendants => "with descendants",
            RebaseKind::Branch => "whole branch",
        };
        let jj = self.jj.clone();
        let source = rev.clone();
        let preview = move |dest: &str| {
            let onto = Revset::parse(dest).or_else(|_| Revset::parse("‹destination›"));
            Some(jj.rebase_command_line(&Rebase {
                kind,
                rev: source.clone(),
                onto: onto.ok()?,
                emptied,
            }))
        };
        let input = Input::picker("Onto", self.destinations(kind, &rev), move |app, dest| {
            let Some(onto) = app.accept(Revset::parse(&dest)) else {
                return;
            };
            let op = Rebase {
                kind,
                rev,
                onto,
                emptied,
            };
            app.run_bg(format!("rebase {} onto {}", op.rev, op.onto), move |jj| {
                jj.rebase(&op)
            });
        });
        self.prompt.open(
            input
                .crumbs(["Rebase", scope, "destination"])
                .fallback("passes the input as a revset")
                .preview(preview),
        );
    }

    /// Where `source` can go: bookmarks, the revisions in view and tags,
    /// each described by the revision it names when that is in view. Those
    /// jj refuses are left out: `source` itself, and its descendants for
    /// `-s`.
    fn destinations(&self, kind: RebaseKind, source: &Revset) -> Vec<Candidate> {
        let t = &self.theme;
        // shortcut: a scope chosen before the menu's read lands, or a bookmark
        // or tag out of view, still offers descendants; jj then refuses it.
        let descendants = match kind {
            RebaseKind::WithDescendants => self
                .moves
                .as_ref()
                .and_then(|m| m.with_descendants.as_ref()),
            _ => None,
        };
        let refused = |e: &RevEntry| {
            e.change_id.as_str() == source.as_str()
                || descendants.is_some_and(|ids| {
                    ids.iter()
                        .any(|id| id.as_str().starts_with(e.commit_id.as_str()))
                })
        };
        let mut revs = self.revisions_in_view();
        if let Some(s) = &self.snapshot {
            revs.extend(s.working_copy.iter().chain(&s.parents).cloned());
        }
        let (bookmarks, tags) = self
            .snapshot
            .as_ref()
            .map_or((&[][..], &[][..]), |s| (&s.bookmarks[..], &s.tags[..]));
        let mut out = Vec::new();
        for b in bookmarks {
            let at = revs.iter().find(|e| e.bookmarks.contains(b));
            if !at.is_some_and(refused) {
                out.push(destination(t, b.to_string(), "Bookmarks", at, true));
            }
        }
        let mut seen = Vec::new();
        for e in &revs {
            if refused(e) || seen.contains(&&e.commit_id) {
                continue;
            }
            seen.push(&e.commit_id);
            let value = e.change_id.to_string();
            out.push(destination(t, value, "Revisions", Some(e), false));
        }
        for tag in tags {
            let at = revs
                .iter()
                .find(|e| e.tags.split(' ').any(|n| n == tag.as_str()));
            if !at.is_some_and(refused) {
                out.push(destination(t, tag.to_string(), "Tags", at, true));
            }
        }
        out
    }

    /// The revisions the buffer in front lists: its log rows, or the
    /// status buffer's Log Graph.
    fn revisions_in_view(&self) -> Vec<RevEntry> {
        match self.buffers.last() {
            Some(b) if b.kind == BufferKind::Log => b.log_rows.as_slice(),
            _ => self.snapshot.as_ref().map_or(&[][..], |s| s.log.as_slice()),
        }
        .iter()
        .filter_map(|r| match r {
            LogRow::Rev(e) => Some(e.clone()),
            LogRow::Graph(_) => None,
        })
        .collect()
    }

    /// Take the revisions near point and read which of them `-b` would
    /// move, and every revision `-s` would: all of them are destinations it
    /// refuses. `-b` moves the branch relative to its destination, which is
    /// not picked yet: trunk() stands in for it.
    pub(super) fn load_moves(&mut self) {
        let rows = self.revisions_in_view();
        let at_point = match self.buffers.last().map(|b| b.pane.value_at_cursor()) {
            Some(SectionValue::Revision { commit_id, .. }) => Some(commit_id),
            _ => None,
        };
        let Some(point) = rows.iter().position(|e| match &at_point {
            Some(id) => &e.commit_id == id,
            None => e.is_working_copy,
        }) else {
            self.moves = None;
            return;
        };
        let near = rows[point.saturating_sub(NEAR)..rows.len().min(point + NEAR + 1)].to_vec();
        let point = point.min(NEAR);
        let x = near[point].commit_id.clone();
        let ids = near
            .iter()
            .map(|e| e.commit_id.to_string())
            .collect::<Vec<_>>()
            .join(" | ");
        // Only a mutable revision can move, and all its descendants are
        // mutable; the bound keeps an immutable point's read small.
        let s = Revset::parse(&format!("({x}::) & mutable()")).expect("non-blank");
        let b = Revset::parse(&format!("(trunk()..{x}):: & ({ids})")).expect("non-blank");
        self.moves = Some(Box::new(Moves {
            rows: near,
            point,
            ..Moves::default()
        }));
        let jj = self.jj.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let with_descendants = jj.commit_ids(&s).unwrap_or_default();
            let branch = jj.commit_ids(&b).unwrap_or_default();
            let event = Event::MovesReady {
                point: x,
                with_descendants,
                branch,
            };
            let _ = tx.send(event.into());
        });
    }

    pub(in crate::jj::app) fn on_moves_ready(
        &mut self,
        point: CommitId,
        with_descendants: Vec<CommitId>,
        branch: Vec<CommitId>,
    ) {
        if let Some(m) = self
            .moves
            .as_mut()
            .filter(|m| m.rows[m.point].commit_id == point)
        {
            m.with_descendants = Some(with_descendants);
            m.branch = Some(branch);
        }
    }

    /// The Rebase menu's subject, "What moves" and command preview; `None`
    /// when another menu is open.
    pub(in crate::jj::app) fn rebase_extras(&self) -> Option<MenuExtras> {
        let emptied = self
            .transient
            .menu()?
            .actions()
            .iter()
            .find_map(|a| match a {
                TransientAction::Rebase(_, e) => Some(*e),
                _ => None,
            })?;
        let t = &self.theme;
        let rev = self.rev_at_point();
        let onto = Revset::parse("‹destination›").expect("non-blank");
        let lines = [
            RebaseKind::Revision,
            RebaseKind::WithDescendants,
            RebaseKind::Branch,
        ]
        .map(|kind| {
            self.jj.rebase_command_line(&Rebase {
                kind,
                rev: rev.clone(),
                onto: onto.clone(),
                emptied,
            })
        });
        let moves = self.moves.as_ref();
        let subject = match moves {
            Some(m) => Line::from(build::change_id_spans(t, &m.rows[m.point]).to_vec()),
            None => Line::from(rev.to_string()),
        };
        Some(MenuExtras {
            subject: Some(subject),
            aside: moves.map(|m| what_moves(t, m)),
            preview: Some(merge_words(&lines)),
        })
    }
}

/// A destination in the picker: `rev`, when known, gives its glyph, id
/// (unless `value` is that id), subject and date, and the preview beside the
/// list: ids, chips, author and date, and the subject.
fn destination(
    t: &Theme,
    value: String,
    group: &str,
    rev: Option<&RevEntry>,
    with_id: bool,
) -> Candidate {
    let mut c = Candidate::new(value);
    c.group = Some(group.to_string());
    let Some(e) = rev else {
        return c;
    };
    let glyph = Span::styled(build::node_glyph(e), build::node_style(t, e));
    let mut meta = vec![glyph.clone(), Span::raw(" ")];
    if with_id {
        meta.extend(build::change_id_spans(t, e));
        meta.push(Span::raw("  "));
    }
    meta.push(build::subject_span(t, e));
    c.meta = Line::from(meta);
    if !e.is_root {
        c.date = build::short_age(&e.date);
    }
    let mut ids = vec![glyph, Span::raw(" ")];
    ids.extend(build::rev_ids(t, e));
    let mut chips = vec![Span::raw(" ")];
    for b in &e.bookmarks {
        chips.extend([Span::raw(" "), build::bookmark_chip(t, b)]);
    }
    for tag in e.tags.split_whitespace() {
        chips.extend([Span::raw(" "), build::tag_chip(t, tag)]);
    }
    let byline = Line::from(vec![
        Span::raw("  "),
        Span::styled(e.author.clone(), Style::new().fg(t.log_author)),
        Span::styled(" · ", Style::new().dim()),
        Span::styled(e.date.clone(), Style::new().fg(t.log_date)),
    ]);
    let subject = build::subject_span(t, e);
    c.preview = [
        Some(Line::from(ids)),
        (chips.len() > 1).then(|| Line::from(chips)),
        Some(byline),
        Some(Line::default()),
        Some(Line::from(vec![Span::raw("  "), subject.bold()])),
    ]
    .into_iter()
    .flatten()
    .collect();
    c
}

/// Command lines that differ only in some words, as one: `-r|-s|-b`.
fn merge_words(lines: &[String]) -> String {
    let split: Vec<Vec<&str>> = lines.iter().map(|l| l.split(' ').collect()).collect();
    if split.iter().any(|w| w.len() != split[0].len()) {
        return lines[0].clone();
    }
    (0..split[0].len())
        .map(|i| {
            let mut alts: Vec<&str> = split.iter().map(|w| w[i]).collect();
            alts.dedup();
            alts.join("|")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "What moves": each nearby revision with a mark under r, s and b.
fn what_moves(t: &Theme, m: &Moves) -> SheetGroup {
    let labels: Vec<Line<'static>> = m
        .rows
        .iter()
        .map(|e| {
            let mut spans = vec![Span::styled(
                format!("{}  ", build::node_glyph(e)),
                build::node_style(t, e),
            )];
            spans.extend(build::change_id_spans(t, e));
            if let Some(b) = e.bookmarks.first() {
                spans.extend([Span::raw(" "), build::bookmark_chip(t, b)]);
            }
            Line::from(spans)
        })
        .collect();
    let width = labels
        .iter()
        .map(Line::width)
        .chain(["What moves".len()])
        .max()
        .unwrap_or(0);
    let pad = |line: &mut Line<'static>| {
        let gap = width - line.width();
        line.spans.push(Span::raw(" ".repeat(gap)));
    };
    let mut title = Line::from(Span::styled(
        "What moves",
        Style::new().fg(t.section_heading).bold(),
    ));
    pad(&mut title);
    for key in ["r", "s", "b"] {
        title.spans.push(Span::raw("  "));
        title.spans.push(Span::styled(key, Style::new().fg(t.key)));
    }
    let mark = |moves: Option<bool>| match moves {
        Some(true) => Span::styled(t.glyphs.on.to_string(), Style::new().fg(t.pill_jj)),
        Some(false) => Span::styled("·", Style::new().dim()),
        None => Span::styled("…", Style::new().dim()),
    };
    let among = |ids: &Option<Vec<CommitId>>, e: &RevEntry| {
        ids.as_ref().map(|ids| {
            ids.iter()
                .any(|id| id.as_str().starts_with(e.commit_id.as_str()))
        })
    };
    let lines = labels
        .into_iter()
        .zip(&m.rows)
        .enumerate()
        .map(|(i, (mut line, e))| {
            pad(&mut line);
            for moves in [
                Some(i == m.point),
                among(&m.with_descendants, e),
                among(&m.branch, e),
            ] {
                line.spans.push(Span::raw("  "));
                line.spans.push(mark(moves));
            }
            line
        })
        .collect();
    SheetGroup {
        title,
        lines,
        wide: false,
    }
}

#[cfg(test)]
mod tests {
    use crate::app::AppEvent;
    use crate::jj::app::command::Menu;
    use crate::jj::app::draw::tests::{canvas_parts, render_at};
    use crate::jj::fake::Call;
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;

    use super::*;

    fn ids(ids: &[&str]) -> Vec<CommitId> {
        ids.iter()
            .map(|id| CommitId::parse(&format!("{id}00000000")).unwrap())
            .collect()
    }

    #[test]
    fn the_rebase_menu_shows_what_each_scope_moves() {
        let (mut app, fake, rx) = canvas_parts();
        app.open_transient(Menu::Rebase);
        let AppEvent::Jj(Event::MovesReady { point, .. }) = rx.recv().unwrap() else {
            panic!("expected the moves read");
        };
        let near = "(3f2e1a9b | a7b8c9d0 | e1f2a3b4 | 6b5c4d3e)";
        assert_eq!(
            fake.calls(),
            [
                Call::CommitIds(Revset::parse("(a7b8c9d0::) & mutable()").unwrap()),
                Call::CommitIds(Revset::parse(&format!("(trunk()..a7b8c9d0):: & {near}")).unwrap()),
            ]
        );
        app.update(Event::MovesReady {
            point,
            with_descendants: ids(&["3f2e1a9b", "a7b8c9d0"]),
            branch: ids(&["3f2e1a9b", "a7b8c9d0", "e1f2a3b4"]),
        });
        insta::assert_snapshot!(render_at(&mut app, 100, 30));
    }

    #[test]
    fn destinations_leave_out_what_the_scope_refuses() {
        let (mut app, _fake, rx) = canvas_parts();
        app.open_transient(Menu::Rebase);
        let AppEvent::Jj(Event::MovesReady { point, .. }) = rx.recv().unwrap() else {
            panic!("expected the moves read");
        };
        // ytoqrzxn at point; kpqxywon (@) is its child.
        app.update(Event::MovesReady {
            point,
            with_descendants: ids(&["a7b8c9d0", "3f2e1a9b"]),
            branch: Vec::new(),
        });
        let offered = |app: &mut App, kind| {
            app.rebase_action(kind, EmptiedCommits::Keep);
            let input = app.prompt.take().unwrap();
            input
                .state
                .candidates
                .iter()
                .filter(|c| c.group.as_deref() == Some("Revisions"))
                .map(|c| c.value.clone())
                .collect::<Vec<_>>()
        };
        let all_but_point = [
            "kpqxywon", "vruxwmqv", "wsmtpqzk", "zzmnrlox", "qlnswmto", "rrkuyxpv",
        ];
        assert_eq!(offered(&mut app, RebaseKind::Revision), all_but_point);
        assert_eq!(offered(&mut app, RebaseKind::Branch), all_but_point);
        assert_eq!(
            offered(&mut app, RebaseKind::WithDescendants),
            all_but_point[1..]
        );
    }

    /// The canvas's status buffer with the destination picker open for
    /// `-s` at point, `typed` in its prompt.
    fn picking(typed: &str) -> App {
        use ratatui::crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _fake, _rx) = canvas_parts();
        app.rebase_action(RebaseKind::WithDescendants, EmptiedCommits::Keep);
        for c in typed.chars() {
            app.handle_key(&KeyPress::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app
    }

    #[test]
    fn the_destination_picker_groups_bookmarks_revisions_and_tags() {
        let mut app = picking("");
        let input = app.prompt.input().unwrap();
        assert_eq!(
            input.state.filtered(),
            [
                "main",
                "main@origin",
                "sheet-ui",
                "kpqxywon",
                "vruxwmqv",
                "wsmtpqzk",
                "zzmnrlox",
                "qlnswmto",
                "rrkuyxpv",
                "v0.1.0",
            ]
        );
        insta::assert_snapshot!(render_at(&mut app, 80, 30));
    }

    #[test]
    fn the_destination_picker_previews_the_selection_when_wide() {
        let mut app = picking("ma");
        insta::assert_snapshot!(render_at(&mut app, 160, 30));
    }

    #[test]
    fn command_lines_merge_where_they_differ() {
        let lines = [
            "jj rebase -r yt -d ‹destination›".to_string(),
            "jj rebase -s yt -d ‹destination›".to_string(),
            "jj rebase -b yt -d ‹destination›".to_string(),
        ];
        assert_eq!(
            merge_words(&lines),
            "jj rebase -r|-s|-b yt -d ‹destination›"
        );
    }
}
