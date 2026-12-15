//! The buffer in front, drawn: its lines with the section gutter and the
//! cursor highlight, and the active search's matches.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::Paragraph;

use crate::theme::Theme;
use crate::ui::component::Component;
use crate::ui::graph_image::PLACEHOLDER;
use crate::ui::pane::Pane;
use crate::ui::render::{sanitize_line, spaces, truncate_line};
use crate::ui::{sheet, wrap};

/// The pane of the buffer in front, scrolled to keep point in view.
pub struct PaneView<'a, V> {
    pub pane: &'a mut Pane<V>,
    pub scrolloff: usize,
    /// Diff lines wider than the buffer go on in rows below; otherwise
    /// they are cut at the edge.
    pub wrap: bool,
    /// The active buffer-search query: matches are lit and a scroll track
    /// marks where they are.
    pub query: Option<&'a str>,
}

impl<V> Component for PaneView<'_, V> {
    type Msg = ();

    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        let cursor_bg = Style::new().bg(t.cursor_bg);
        let match_style = Style::new().bg(t.search_match_bg).fg(t.search_match_fg);
        let current_style = Style::new()
            .bg(t.search_current_bg)
            .fg(t.search_current_fg)
            .add_modifier(Modifier::BOLD);
        let query = self.query;
        let pane = &mut *self.pane;
        // Column 0 is the gutter; the content gets the rest.
        let width = area.width.saturating_sub(1);
        let wrap = self.wrap;
        pane.follow(area.height as usize, self.scrolloff, |fl| {
            match &fl.continuation {
                Some(more) if wrap => {
                    wrap::row_count(&sanitize_line(&fl.line), more, width as usize)
                }
                _ => 1,
            }
        });
        let top = pane.top;
        let cursor = pane.cursor;
        let g = t.glyphs;
        let cut = Span::styled("›", Style::new().fg(t.diff_cut).bold());

        let mut lines: Vec<Line> = Vec::new();
        for i in top..pane.flat.len() {
            if lines.len() >= area.height as usize {
                break;
            }
            let fl = &pane.flat[i];
            let mut sanitized = sanitize_line(&fl.line);
            if let Some(collapsed) = fl.fold {
                let marker = if collapsed {
                    g.fold_closed
                } else {
                    g.fold_open
                };
                sanitized = with_marker(sanitized, marker);
            }
            let content = match &fl.margin {
                Some(m) => with_margin(&sanitized, &sanitize_line(m), width),
                None => sanitized,
            };
            let rows = match &fl.continuation {
                Some(more) => wrap::layout(&content, more, width as usize, wrap, cut.clone()),
                None => vec![content],
            };
            // A line with an image graph has its own marker for the commit, so
            // the section gutter stays blank beside it.
            let graph = fl
                .line
                .spans
                .iter()
                .any(|s| s.content.starts_with(PLACEHOLDER));
            let gutter = if in_section_at_point(pane, i) && !graph {
                Span::styled(g.gutter.to_string(), Style::new().fg(t.gutter_section))
            } else {
                Span::raw(" ")
            };
            for mut content in rows {
                // A line styled as a whole (a diff line, a band) extends its
                // background to the edge, like Emacs's `:extend t`; a span's
                // own background, such as a chip's, stays its own.
                let style = fl.line.style;
                for span in &mut content.spans {
                    span.style = style.patch(span.style);
                }
                let fill = fl.fill_bg.or(style.bg);
                if let Some(bg) = fill {
                    content = fill_background(content, bg, width);
                }
                let mut line = Line::from(gutter.clone());
                line.spans.extend(content.spans);
                if i == cursor {
                    line = highlight(&line, cursor_bg, area.width);
                }
                // shortcut: a match that crosses a wrapped row's end is not
                // lit; light the logical line before layout if it matters.
                if let Some(q) = query {
                    let style = if i == cursor {
                        current_style
                    } else {
                        match_style
                    };
                    line = highlight_query(line, q, style);
                }
                lines.push(line);
            }
        }
        f.render_widget(Paragraph::new(Text::from(lines)), area);

        if let Some(q) = query
            && area.width > 1
        {
            let total = pane.flat.len();
            let matches = pane.matches_cached(q).to_vec();
            let track =
                sheet::scroll_track(total, area.height as usize, top, &matches, Some(cursor));
            sheet::draw_track(f, t, area.x + area.width - 1, area.y, &track);
        }
    }
}

/// Whether the flat line at `i` belongs to the section at point: inside
/// it, and not a blank line between sections. Nothing is marked while point
/// is on the buffer's header or a blank line.
fn in_section_at_point<V>(pane: &Pane<V>, i: usize) -> bool {
    let Some(cur) = pane.current() else {
        return false;
    };
    if cur.path.is_empty() || cur.is_spacer() {
        return false;
    }
    let line = &pane.flat[i];
    line.path.starts_with(&cur.path) && !line.is_spacer()
}

/// `line` with `marker` and a space after its leading blanks.
fn with_marker(line: Line<'static>, marker: char) -> Line<'static> {
    let mut spans = line.spans;
    let Some(first) = spans.first_mut() else {
        return Line::from(format!("{marker} "));
    };
    let lead = first.content.len() - first.content.trim_start_matches(' ').len();
    let mut text = first.content.to_string();
    text.insert_str(lead, &format!("{marker} "));
    first.content = text.into();
    Line::from(spans)
}

/// One blank column kept at the far right so the margin never touches the edge.
const MARGIN_RIGHT_GAP: usize = 1;

/// Minimum blank columns between the content and the margin block.
const MARGIN_LEFT_GAP: usize = 2;

/// Below this many content columns the margin is dropped rather than squeezing
/// the subject into nothing (narrow terminals).
const MARGIN_MIN_CONTENT: usize = 12;

/// Lay the heading out as two aligned regions: `content` on the left (padded,
/// and truncated when too long so it never eats into the margin) and the
/// fixed-width `margin` block flush to the right with a one-column gap. All
/// arithmetic is in display columns, so full-width glyphs stay aligned.
fn with_margin(content: &Line<'static>, margin: &Line<'static>, width: u16) -> Line<'static> {
    let total = width as usize;
    let mw = margin.width();
    let reserved = mw + MARGIN_LEFT_GAP + MARGIN_RIGHT_GAP;
    // No room for the margin — just show the (possibly truncated) content.
    if total < reserved + MARGIN_MIN_CONTENT {
        return Line::from(truncate_line(content, total).0);
    }
    let content_col = total - reserved;
    let (mut spans, used) = truncate_line(content, content_col);
    spans.push(Span::raw(spaces(content_col - used + MARGIN_LEFT_GAP)));
    spans.extend(margin.spans.iter().cloned());
    spans.push(Span::raw(spaces(MARGIN_RIGHT_GAP)));
    Line::from(spans)
}

/// Extend `line`'s background across the full pane width by appending a
/// `bg`-colored blank tail (the log header bar). The line's own spans keep
/// their styles; only the trailing gap is added.
fn fill_background(line: Line<'static>, bg: Color, width: u16) -> Line<'static> {
    let used = line.width();
    let mut spans = line.spans;
    if (width as usize) > used {
        spans.push(Span::styled(
            spaces(width as usize - used),
            Style::new().bg(bg),
        ));
    }
    Line::from(spans)
}

/// Character mask of query matches in `text` (smart-case, non-overlapping).
/// `None` when nothing matches.
fn match_mask(text: &str, query: &str) -> Option<Vec<bool>> {
    if query.is_empty() {
        return None;
    }
    let sensitive = query.chars().any(char::is_uppercase);
    let norm = |c: char| {
        if sensitive {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let t: Vec<char> = text.chars().map(norm).collect();
    let q: Vec<char> = query.chars().map(norm).collect();
    if t.len() < q.len() {
        return None;
    }
    let mut mask = vec![false; t.len()];
    let mut found = false;
    let mut i = 0;
    while i + q.len() <= t.len() {
        if t[i..i + q.len()] == q[..] {
            mask[i..i + q.len()].fill(true);
            found = true;
            i += q.len();
        } else {
            i += 1;
        }
    }
    found.then_some(mask)
}

/// Restyle the matched substrings of a line, splitting spans at match
/// boundaries so the surrounding styling (diff colors etc.) is preserved.
fn highlight_query(line: Line<'static>, query: &str, hl: Style) -> Line<'static> {
    let text = line.to_string();
    let Some(mask) = match_mask(&text, query) else {
        return line;
    };
    let mut out: Vec<Span> = Vec::new();
    let mut off = 0usize;
    for span in &line.spans {
        let mut seg = String::new();
        let mut seg_matched = None::<bool>;
        for (j, c) in span.content.chars().enumerate() {
            let matched = mask.get(off + j).copied().unwrap_or(false);
            if seg_matched != Some(matched) {
                if let Some(m) = seg_matched.take() {
                    out.push(segment(std::mem::take(&mut seg), span.style, m, hl));
                }
                seg_matched = Some(matched);
            }
            seg.push(c);
        }
        if let Some(m) = seg_matched {
            out.push(segment(seg, span.style, m, hl));
        }
        off += span.content.chars().count();
    }
    Line::from(out)
}

fn segment(s: String, base: Style, matched: bool, hl: Style) -> Span<'static> {
    Span::styled(s, if matched { base.patch(hl) } else { base })
}

/// Apply a background highlight, extended to `width` columns, while keeping
/// per-span foregrounds. An image graph, the marker span after it and
/// everything left of it (the gutter, an indent) keep theirs: only the text
/// after the graph is painted.
fn highlight(line: &Line<'static>, hl: Style, width: u16) -> Line<'static> {
    let graph_end = line
        .spans
        .iter()
        .rposition(|s| s.content.starts_with(PLACEHOLDER))
        .map_or(0, |i| i + 2);
    let mut spans: Vec<Span> = line
        .spans
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i < graph_end {
                s.clone()
            } else {
                Span::styled(s.content.clone(), s.style.patch(hl))
            }
        })
        .collect();
    let pad = (width as usize).saturating_sub(line.width()).max(1);
    spans.push(Span::styled(spaces(pad), hl));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_margin_places_block_at_fixed_right_column_with_gap() {
        let content = Line::from("abc".to_string());
        let margin = Line::from("xy".to_string()); // 2 cols
        let out = with_margin(&content, &margin, 30);
        assert_eq!(out.to_string(), "abc                        xy ");
        assert_eq!(out.width(), 30);
    }

    #[test]
    fn with_margin_truncates_content_to_protect_the_column() {
        let content = Line::from("this subject is definitely far too long to fit".to_string());
        let margin = Line::from("Ada  2 days ago".to_string()); // 15 cols
        let out = with_margin(&content, &margin, 40);
        assert_eq!(out.width(), 40);
        assert!(out.to_string().contains('…'));
        assert!(out.to_string().ends_with("Ada  2 days ago "));
    }

    #[test]
    fn with_margin_full_width_glyphs_do_not_break_alignment() {
        // A CJK subject (each glyph 2 cols) must be truncated on a cell
        // boundary and the total width must stay exactly `width`.
        let content = Line::from("日本語のコミットメッセージ本文".to_string());
        let margin = Line::from("著者  2 日前".to_string());
        let out = with_margin(&content, &margin, 30);
        assert_eq!(out.width(), 30);
    }

    #[test]
    fn fill_background_pads_to_full_width_with_the_bg() {
        let line = Line::from(Span::styled("Revisions".to_string(), Style::new()));
        let out = fill_background(line, Theme::default().pill_git, 30);
        assert_eq!(out.width(), 30);
        // The appended tail carries the fill background.
        assert_eq!(
            out.spans.last().unwrap().style.bg,
            Some(Theme::default().pill_git)
        );
    }

    #[test]
    fn with_margin_drops_margin_on_a_narrow_viewport() {
        let content = Line::from("abcdef".to_string());
        let margin = Line::from("Author  2 days ago".to_string());
        // width 15 leaves no room for content + margin; margin is dropped.
        let out = with_margin(&content, &margin, 15);
        assert_eq!(out.to_string(), "abcdef");
    }

    #[test]
    fn match_mask_smart_case_and_multiple() {
        let mask = match_mask("foo bar foo", "foo").unwrap();
        let on: Vec<usize> = mask
            .iter()
            .enumerate()
            .filter(|(_, m)| **m)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(on, vec![0, 1, 2, 8, 9, 10]);
        assert!(match_mask("FOO", "foo").is_some()); // insensitive
        assert!(match_mask("foo", "FOO").is_none()); // sensitive
        assert!(match_mask("short", "longer-query").is_none());
    }

    #[test]
    fn highlight_query_splits_spans_and_keeps_base_style() {
        let base = Style::new().fg(Theme::default().success);
        let line = Line::from(vec![
            Span::styled("+hello ".to_string(), base),
            Span::styled("world".to_string(), base),
        ]);
        // Match spans the boundary between the two spans.
        let hl = Style::new().bg(Theme::default().warning);
        let out = highlight_query(line, "lo wor", hl);
        assert_eq!(out.to_string(), "+hello world");
        // Split into: "+hel", "lo ", "wor", "ld".
        let bgs: Vec<Option<Color>> = out.spans.iter().map(|s| s.style.bg).collect();
        assert_eq!(
            bgs,
            vec![
                None,
                Some(Theme::default().warning),
                Some(Theme::default().warning),
                None
            ]
        );
        assert!(
            out.spans
                .iter()
                .all(|s| s.style.fg == Some(Theme::default().success))
        );
    }

    #[test]
    fn highlight_query_multibyte_alignment() {
        let line = Line::from("日本語 diff 行".to_string());
        let out = highlight_query(line, "diff", Style::new().bg(Theme::default().warning));
        let hl_text: String = out
            .spans
            .iter()
            .filter(|s| s.style.bg.is_some())
            .map(|s| s.content.clone())
            .collect();
        assert_eq!(hl_text, "diff");
    }

    #[test]
    fn highlight_query_without_match_returns_line_unchanged() {
        let line = Line::from("nothing here".to_string());
        let out = highlight_query(line, "zzz", Style::new().bg(Theme::default().warning));
        assert_eq!(out.spans.len(), 1);
        assert_eq!(out.spans[0].style.bg, None);
    }
}
