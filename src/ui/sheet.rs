//! Bottom sheets: the panel a transient, a picker, a prompt or the search
//! line opens over the bottom of the buffer. A sheet has a rule on top
//! only (no frame), a title row, and a body laid out from the data the
//! backend hands over; the buffer above it is dimmed.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::theme::Theme;
use crate::ui::input::{InputMode, InputState, highlight_spans};
use crate::ui::render::{sanitize_line, spaces, truncate_line};

/// One block of a sheet: a heading and its lines.
#[derive(Debug, Clone, Default)]
pub struct SheetGroup {
    pub title: Line<'static>,
    pub lines: Vec<Line<'static>>,
    /// Takes the sheet's whole width (switches with their descriptions);
    /// the others sit side by side as columns while they fit.
    pub wide: bool,
}

/// Columns between groups that sit side by side.
const GAP: usize = 4;

/// Lay `groups` out in `width` columns: a wide group alone across the
/// width, consecutive narrow ones side by side while they fit, a blank line
/// between blocks.
pub fn layout_groups(groups: &[SheetGroup], width: usize) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut band: Vec<&SheetGroup> = Vec::new();
    let mut band_width = 0usize;
    let flush = |band: &mut Vec<&SheetGroup>, out: &mut Vec<Line<'static>>| {
        if band.is_empty() {
            return;
        }
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.extend(columns(band));
        band.clear();
    };
    for g in groups {
        if g.wide {
            flush(&mut band, &mut out);
            band_width = 0;
            if !out.is_empty() {
                out.push(Line::default());
            }
            out.push(g.title.clone());
            out.extend(g.lines.iter().cloned());
            continue;
        }
        let w = group_width(g);
        if !band.is_empty() && band_width + GAP + w > width {
            flush(&mut band, &mut out);
            band_width = 0;
        }
        band_width += if band.is_empty() { w } else { GAP + w };
        band.push(g);
    }
    flush(&mut band, &mut out);
    out
}

fn group_width(g: &SheetGroup) -> usize {
    std::iter::once(&g.title)
        .chain(&g.lines)
        .map(Line::width)
        .max()
        .unwrap_or(0)
}

/// Groups side by side, each padded to its own width.
fn columns(band: &[&SheetGroup]) -> Vec<Line<'static>> {
    let widths: Vec<usize> = band.iter().map(|g| group_width(g)).collect();
    let rows = band.iter().map(|g| g.lines.len() + 1).max().unwrap_or(0);
    (0..rows)
        .map(|r| {
            let mut spans = Vec::new();
            for (i, g) in band.iter().enumerate() {
                let line = if r == 0 {
                    Some(&g.title)
                } else {
                    g.lines.get(r - 1)
                };
                let last = i + 1 == band.len();
                let empty = Line::default();
                let line = line.unwrap_or(&empty);
                let (mut cell, used) = truncate_line(line, widths[i]);
                if !last {
                    cell.push(Span::raw(spaces(widths[i] - used + GAP)));
                }
                spans.extend(cell);
            }
            Line::from(spans)
        })
        .collect()
}

/// A sheet ready to draw.
#[derive(Clone)]
pub struct Sheet {
    pub rule: Color,
    pub title: Line<'static>,
    /// The title row's right end: a count, the keys that close it.
    pub aside: Line<'static>,
    pub body: Vec<Line<'static>>,
    /// Body lines scrolled past when the body is taller than the room;
    /// `None` for a sheet that does not scroll, which shows its top.
    pub scroll: Option<usize>,
}

impl Sheet {
    /// Rows it takes when nothing is cut: the rule, the title, the body.
    pub fn height(&self) -> u16 {
        self.body.len() as u16 + 2
    }
}

/// The rows at the bottom of `region` a sheet `height` rows tall takes:
/// as many as it needs and the region has, none in fewer than two.
pub fn rows(region: Rect, height: u16) -> Rect {
    let height = if region.height < 2 {
        0
    } else {
        height.min(region.height)
    };
    Rect::new(
        region.x,
        region.y + region.height - height,
        region.width,
        height,
    )
}

/// Draw `sheet` at the bottom of `region`, in the rows `rows` gives it. A
/// body too tall for the region shows the part `scroll` reaches, over a
/// line saying how much is cut and, when it scrolls, how to see the rest.
pub fn draw(f: &mut Frame, t: &Theme, region: Rect, sheet: Sheet) {
    let area = rows(region, sheet.height());
    if area.height == 0 {
        return;
    }
    let room = region.height as usize - 2;
    let mut body: Vec<Line<'static>> = sheet.body.iter().map(sanitize_line).collect();
    if body.len() > room {
        let visible = room.saturating_sub(1);
        let off = sheet.scroll.unwrap_or(0).min(body.len() - visible);
        let below = body.len() - off - visible;
        body = body.into_iter().skip(off).take(visible).collect();
        let hint = match sheet.scroll {
            None => format!("… {below} more lines"),
            Some(_) if below > 0 => format!("↓ {below} more lines · ↑↓ scroll"),
            Some(_) => "↑ scroll back".to_string(),
        };
        body.push(Line::from(Span::styled(hint, Style::new().dim())));
    }
    let bg = Style::new().bg(t.sheet_bg);
    f.render_widget(Clear, area);
    let rule = Line::from(Span::styled(
        "─".repeat(area.width as usize),
        Style::new().fg(sheet.rule),
    ));
    let mut lines = vec![rule, title_row(&sheet.title, &sheet.aside, area.width)];
    lines.extend(body.into_iter().map(|l| indent(l, area.width)));
    f.render_widget(Paragraph::new(Text::from(lines)).style(bg), area);
}

/// One column of margin on the left, cut to the width.
fn indent(line: Line<'static>, width: u16) -> Line<'static> {
    let (mut spans, _) = truncate_line(&line, (width as usize).saturating_sub(2));
    spans.insert(0, Span::raw(" "));
    Line::from(spans)
}

/// `title` on the left, `aside` flush right.
fn title_row(title: &Line<'static>, aside: &Line<'static>, width: u16) -> Line<'static> {
    let total = (width as usize).saturating_sub(2);
    let aw = aside.width().min(total);
    let (mut spans, used) = truncate_line(title, total.saturating_sub(aw + 1));
    spans.insert(0, Span::raw(" "));
    spans.push(Span::raw(spaces(total - used - aw)));
    spans.extend(aside.spans.iter().cloned());
    Line::from(spans)
}

/// A key in the key colour, then what it does, dimmed.
pub fn key_hint(t: &Theme, key: &str, what: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(key.to_string(), Style::new().fg(t.key)),
        Span::styled(format!(" {what}"), Style::new().dim()),
    ]
}

/// `a › b › c`: the crumbs dimmed, the first in the menu colour and the
/// last emphasised.
pub fn crumbs(t: &Theme, crumbs: &[String]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, c) in crumbs.iter().enumerate() {
        let style = if i == 0 {
            Style::new().fg(t.menu_title).bold()
        } else if i + 1 == crumbs.len() {
            Style::new().bold()
        } else {
            Style::new().dim()
        };
        if i > 0 {
            spans.push(Span::styled(" › ", Style::new().dim()));
        }
        spans.push(Span::styled(c.clone(), style));
    }
    Line::from(spans)
}

/// `$ git commit --all`, its options in the argument colour.
pub fn command_line(t: &Theme, cmd: &str) -> Line<'static> {
    let mut spans = vec![Span::styled("$ ", Style::new().dim())];
    for (i, word) in cmd.split(' ').enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let style = if word.starts_with('-') {
            Style::new().fg(t.transient_argument)
        } else if word.starts_with('‹') {
            Style::new().dim()
        } else {
            Style::new()
        };
        spans.push(Span::styled(word.to_string(), style));
    }
    Line::from(spans)
}

/// The input line: the prompt, the text with a block cursor, and the
/// placeholder while the text is empty.
fn input_line(t: &Theme, input: &InputState) -> Line<'static> {
    let chars: Vec<char> = input.text.chars().collect();
    let before: String = chars[..input.cursor].iter().collect();
    let at: String = chars
        .get(input.cursor)
        .map(|c| c.to_string())
        .unwrap_or_else(|| " ".to_string());
    let after: String = chars[(input.cursor + 1).min(chars.len())..]
        .iter()
        .collect();
    let mut spans = vec![
        Span::styled(
            format!("{} › ", input.prompt),
            Style::new().fg(t.input_prompt),
        ),
        Span::raw(before),
        Span::styled(at, Style::new().add_modifier(Modifier::REVERSED)),
        Span::raw(after),
    ];
    if input.text.is_empty()
        && let Some(example) = &input.placeholder
    {
        spans.push(Span::styled(format!("e.g. {example}"), Style::new().dim()));
    }
    Line::from(spans)
}

/// Screen columns from which a picker shows the selection's preview.
pub const PREVIEW_MIN_WIDTH: u16 = 140;

/// The sheet of a prompt or picker. Its title is the flow it belongs to:
/// its crumbs, else the title of the `menu` it came from and its prompt. A
/// picker is ruled in `accent`; `height`, the rows it may take, bounds its
/// list.
pub fn input_sheet(
    t: &Theme,
    input: &InputState,
    menu: Option<&str>,
    accent: Color,
    width: u16,
    height: u16,
) -> Sheet {
    let mut title = input.crumbs.clone();
    if title.is_empty() {
        title.extend(menu.map(str::to_string));
        title.push(input.prompt.clone());
    }
    let rule = if input.is_picker() {
        accent
    } else {
        t.input_prompt
    };
    let mut aside = Line::default();
    let mut body = vec![input_line(t, input)];
    match &input.check {
        Some(Ok(note)) => body.push(Line::from(vec![
            Span::styled("✓ ", Style::new().fg(t.success)),
            Span::styled(note.clone(), Style::new().dim()),
        ])),
        Some(Err(problem)) => body.push(Line::from(vec![
            Span::styled("✗ ", Style::new().fg(t.error)),
            Span::raw(problem.clone()),
        ])),
        None => {}
    }
    if input.is_picker() {
        let (shown, total) = input.counts();
        aside = Line::from(vec![
            Span::styled(shown.to_string(), Style::new().bold()),
            Span::styled(format!("/{total}"), Style::new().dim()),
        ]);
        let tail = 2 + usize::from(input.preview.is_some()) * 2;
        let room = (height as usize)
            .saturating_sub(body.len() + 2 + tail)
            .max(3);
        let list_width = if width >= PREVIEW_MIN_WIDTH {
            width as usize * 3 / 5
        } else {
            width as usize - 2
        };
        let (list, selected) = picker_rows(t, input, list_width);
        let start = selected
            .saturating_sub(room.saturating_sub(2))
            .min(list.len().saturating_sub(room));
        let mut rows: Vec<Line<'static>> = list.into_iter().skip(start).take(room).collect();
        if input.mode == InputMode::Picker {
            rows.push(Line::default());
            let fallback = input
                .fallback
                .as_deref()
                .unwrap_or("uses the input as typed");
            rows.push(Line::from(vec![
                Span::styled("No match? ", Style::new().dim()),
                Span::styled("RET", Style::new().fg(t.key)),
                Span::styled(format!(" {fallback}"), Style::new().dim()),
            ]));
        }
        let preview = input
            .shown()
            .get(input.selected)
            .map(|(c, _)| c.preview.clone())
            .unwrap_or_default();
        body.push(Line::default());
        if width >= PREVIEW_MIN_WIDTH && !preview.is_empty() {
            body.extend(beside(t, rows, list_width, preview));
        } else {
            body.extend(rows);
        }
    } else if input.history.as_ref().is_some_and(|h| !h.is_empty()) {
        aside = Line::from(vec![
            Span::styled("M-p", Style::new().fg(t.key)),
            Span::raw("/"),
            Span::styled("M-n", Style::new().fg(t.key)),
            Span::styled(" history", Style::new().dim()),
        ]);
    }
    if let Some(cmd) = &input.preview {
        body.push(Line::default());
        body.push(command_line(t, cmd));
    }
    Sheet {
        rule,
        title: crumbs(t, &title),
        aside,
        body,
        scroll: None,
    }
}

/// `left` with `right` beside it past a thin rule, as many rows as the
/// longer.
fn beside(
    t: &Theme,
    left: Vec<Line<'static>>,
    left_width: usize,
    right: Vec<Line<'static>>,
) -> Vec<Line<'static>> {
    let rows = left.len().max(right.len());
    let empty = Line::default();
    (0..rows)
        .map(|r| {
            let (mut spans, used) = truncate_line(left.get(r).unwrap_or(&empty), left_width);
            spans.push(Span::raw(spaces(left_width - used + 2)));
            spans.push(Span::styled("│ ", Style::new().fg(t.scroll_track)));
            spans.extend(right.get(r).unwrap_or(&empty).spans.iter().cloned());
            Line::from(spans)
        })
        .collect()
}

/// The picker's list as rows (group headings, a blank line between
/// groups), and the row of the selection.
fn picker_rows(t: &Theme, input: &InputState, width: usize) -> (Vec<Line<'static>>, usize) {
    let shown = input.shown();
    let value_w = shown
        .iter()
        .map(|(c, _)| c.value.width())
        .max()
        .unwrap_or(0);
    let selected = input.selected.min(shown.len().saturating_sub(1));
    let mut rows = Vec::new();
    let mut selected_row = 0;
    let mut group: Option<Option<String>> = None;
    for (i, (c, indices)) in shown.iter().enumerate() {
        let heading = if c.pinned {
            Some("At point".to_string())
        } else {
            c.group.clone()
        };
        if group.as_ref() != Some(&heading) {
            if group.is_some() {
                rows.push(Line::default());
            }
            if let Some(h) = &heading {
                rows.push(Line::from(Span::styled(h.clone(), Style::new().dim())));
            }
            group = Some(heading);
        }
        let is_sel = i == selected;
        let base = if is_sel {
            Style::new()
                .bg(t.picker_selected_bg)
                .fg(t.picker_selected_fg)
        } else {
            Style::new()
        };
        let marker = if is_sel { "▸ " } else { "  " };
        let mut spans = vec![Span::styled(marker.to_string(), base.fg(t.picker_marker))];
        let value_style = if c.pinned { base.dim() } else { base };
        spans.extend(highlight_spans(
            &c.value,
            indices,
            value_style,
            t.picker_match,
        ));
        spans.push(Span::styled(spaces(value_w - c.value.width() + 2), base));
        spans.extend(
            c.meta
                .spans
                .iter()
                .map(|s| Span::styled(s.content.clone(), base.patch(s.style))),
        );
        let mut line = Line::from(spans);
        if !c.date.is_empty() {
            let (mut cut, used) = truncate_line(&line, width.saturating_sub(c.date.width() + 1));
            cut.push(Span::styled(
                spaces(width.saturating_sub(used + c.date.width())),
                base,
            ));
            cut.push(Span::styled(c.date.clone(), base.fg(t.log_date)));
            line = Line::from(cut);
        } else if is_sel {
            let used = line.width();
            line.spans
                .push(Span::styled(spaces(width.saturating_sub(used)), base));
        }
        if is_sel {
            selected_row = rows.len();
        }
        rows.push(line);
    }
    if shown.is_empty() {
        rows.push(Line::from(Span::styled("(no match)", Style::new().dim())));
    }
    (rows, selected_row)
}

/// One cell of the search's scroll track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    /// Outside the viewport.
    Rest,
    /// Inside it.
    Thumb,
    /// A match lies in the lines this cell covers.
    Match,
    /// The match at point does.
    Current,
}

/// The scroll track of a `height`-row viewport starting at line `top` of a
/// `total`-line buffer: each cell covers an equal share of the buffer, and
/// shows the viewport, where matches lie, and the match at point.
pub fn scroll_track(
    total: usize,
    height: usize,
    top: usize,
    matches: &[usize],
    current: Option<usize>,
) -> Vec<Track> {
    let total = total.max(1);
    let cell = |line: usize| (line * height / total.max(height)).min(height.saturating_sub(1));
    let view_end = (top + height).min(total);
    let mut cells: Vec<Track> = (0..height)
        .map(|r| {
            // The buffer lines this cell covers.
            let (from, to) = if total <= height {
                (r, r + 1)
            } else {
                (
                    r * total / height,
                    ((r + 1) * total / height).max(r * total / height + 1),
                )
            };
            if from < view_end && to > top {
                Track::Thumb
            } else {
                Track::Rest
            }
        })
        .collect();
    for &m in matches {
        if m < total {
            cells[cell(m)] = Track::Match;
        }
    }
    if let Some(c) = current.filter(|c| matches.contains(c)) {
        cells[cell(c)] = Track::Current;
    }
    cells
}

/// Draw `track` down the column at `x` from `y`.
pub fn draw_track(f: &mut Frame, t: &Theme, x: u16, y: u16, track: &[Track]) {
    let buf = f.buffer_mut();
    for (i, cell) in track.iter().enumerate() {
        let (sym, style) = match cell {
            Track::Rest => ("│", Style::new().fg(t.scroll_track)),
            Track::Thumb => ("┃", Style::new().fg(t.scroll_thumb)),
            Track::Match => ("•", Style::new().fg(t.search_current_bg)),
            Track::Current => ("◆", Style::new().fg(t.search_current_bg).bold()),
        };
        if let Some(c) = buf.cell_mut((x, y + i as u16)) {
            c.set_symbol(sym).set_style(style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(title: &str, lines: &[&str], wide: bool) -> SheetGroup {
        SheetGroup {
            title: Line::from(title.to_string()),
            lines: lines.iter().map(|l| Line::from(l.to_string())).collect(),
            wide,
        }
    }

    #[test]
    fn narrow_groups_sit_side_by_side_and_wrap() {
        let groups = [
            group("Arguments", &["  -a  ● --all  Stage all"], true),
            group("Create", &["  c  Commit"], false),
            group("Edit HEAD", &["  a  Amend", "  e  Extend"], false),
            group("Fixup", &["  f  Fixup"], false),
        ];
        let text: Vec<String> = layout_groups(&groups, 30)
            .iter()
            .map(|l| l.to_string().trim_end().to_string())
            .collect();
        assert_eq!(
            text,
            vec![
                "Arguments",
                "  -a  ● --all  Stage all",
                "",
                "Create         Edit HEAD",
                "  c  Commit      a  Amend",
                "                 e  Extend",
                "",
                "Fixup",
                "  f  Fixup",
            ]
        );
    }

    #[test]
    fn the_track_shows_the_viewport_matches_and_point() {
        use Track::*;
        // 20 lines on 10 cells: two lines a cell.
        let track = scroll_track(20, 10, 4, &[0, 9, 19], Some(9));
        assert_eq!(
            track,
            vec![
                Match, Rest, Thumb, Thumb, Current, Thumb, Thumb, Rest, Rest, Match
            ]
        );
        // A buffer shorter than the track maps a line to a cell.
        let track = scroll_track(3, 5, 0, &[1], None);
        assert_eq!(track, vec![Thumb, Match, Thumb, Rest, Rest]);
    }

    #[test]
    fn command_lines_set_options_apart() {
        let t = Theme::default();
        let line = command_line(&t, "git commit --all ‹message›");
        assert_eq!(line.to_string(), "$ git commit --all ‹message›");
        let arg = line.spans.iter().find(|s| s.content == "--all").unwrap();
        assert_eq!(arg.style.fg, Some(t.transient_argument));
    }
}
