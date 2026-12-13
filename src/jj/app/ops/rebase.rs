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
use crate::jj::types::{LogRow, RevEntry, rev_candidates};
use crate::theme::Theme;
use crate::ui::render::MenuExtras;
use crate::ui::sheet::SheetGroup;

use super::super::section::SectionValue;
use super::super::{App, BufferKind, Event, Input};

/// Revisions shown above and below point in "What moves".
const NEAR: usize = 2;

/// What the Rebase menu shows moving: the revisions near the one at point,
/// and which of them `-s` and `-b` take along (`None` while read).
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
        let what = match kind {
            RebaseKind::Revision => format!("{rev}"),
            RebaseKind::WithDescendants => format!("{rev} and descendants"),
            RebaseKind::Branch => format!("branch of {rev}"),
        };
        let candidates: Vec<String> = rev_candidates(self.snapshot.as_ref())
            .iter()
            .map(ToString::to_string)
            .collect();
        self.input = Some(Input::picker(
            format!("Rebase {what} onto"),
            candidates,
            move |app, dest| {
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
            },
        ));
    }

    /// Take the revisions near point and read which of them `-s` and `-b`
    /// would move. `-b` moves the branch relative to its destination, which
    /// is not picked yet: trunk() stands in for it.
    pub(super) fn load_moves(&mut self) {
        let rows: Vec<RevEntry> = match self.buffers.last() {
            Some(b) if b.kind == BufferKind::Log => b.log_rows.as_slice(),
            _ => self.snapshot.as_ref().map_or(&[][..], |s| s.log.as_slice()),
        }
        .iter()
        .filter_map(|r| match r {
            LogRow::Rev(e) => Some(e.clone()),
            LogRow::Graph(_) => None,
        })
        .collect();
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
        let s = Revset::parse(&format!("({x}::) & ({ids})")).expect("non-blank");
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
            .as_ref()?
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
                Call::CommitIds(Revset::parse(&format!("(a7b8c9d0::) & {near}")).unwrap()),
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
