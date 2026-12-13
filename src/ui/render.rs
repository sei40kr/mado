//! Drawing: the top bar, pane lines with cursor highlight, the bottom bar
//! with its backend and mode pill, and the overlay stack (transient panel,
//! which-key, help, confirm prompt). The kernel draws from a `Screen` the
//! backend hands it each frame, and the top bar from a `TopBar` the
//! session hands it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthChar;

use crate::theme::Theme;
use crate::ui::command::Command;
use crate::ui::input::InputState;
use crate::ui::keymap::{KeyPress, Keymap, format_keys};
use crate::ui::pane::Pane;
use crate::ui::transient::{Gate, OpenMenu};

/// The prompt of the buffer-search input; the bottom bar names its mode
/// SEARCH.
pub const SEARCH_PROMPT: &str = "Search";

/// The bottom bar's pill: the backend's name in its colour, then the mode.
pub struct Pill<'a> {
    /// "GIT", "JJ".
    pub backend: &'a str,
    pub color: Color,
    /// The kind of buffer in front ("STATUS", "LOG"); an open transient,
    /// prompt, search, confirm or help names the mode instead.
    pub buffer: &'a str,
}

/// Everything one frame shows, borrowed from the backend's state. `V` is the
/// backend's section value, `A` its transient action.
pub struct Screen<'a, V, A> {
    pub theme: &'a Theme,
    pub scrolloff: usize,
    pub pill: Pill<'a>,
    /// The pane of the buffer in front.
    pub pane: Option<&'a mut Pane<V>>,
    /// The active buffer-search query: matches are highlighted and counted.
    pub search: Option<&'a str>,
    /// Keys typed so far of a multi-key sequence.
    pub pending: &'a [KeyPress],
    /// Continuations of `pending` as (key, command name): the which-key panel.
    pub which_key: Vec<(String, String)>,
    pub input: Option<&'a InputState>,
    pub transient: Option<&'a dyn OpenMenu<A>>,
    /// The policy gating the menu's actions; `None` opens them all.
    pub gating: Option<Gating<'a, A>>,
    /// A y/n question replacing the status bar.
    pub confirm: Option<&'a str>,
    pub busy: Option<&'a str>,
    pub message: Option<&'a str>,
    /// The help overlay: its lines (see `help_lines`) and the scroll offset,
    /// which drawing clamps to the content.
    pub help: Option<(Vec<Line<'static>>, &'a mut usize)>,
}

/// A policy over which menu actions may run (the git guard).
pub struct Gating<'a, A> {
    /// Beside the menu's title: "guard strict".
    pub badge: String,
    /// The menu's first line: what a blocked action would break.
    pub note: Line<'static>,
    pub gate: &'a dyn Fn(&A) -> Gate,
}

/// Draw `s` into `area`, the screen below the top bar.
pub fn draw<V, A>(f: &mut Frame, area: Rect, mut s: Screen<V, A>) {
    if area.height < 2 {
        return;
    }
    let main = Rect::new(area.x, area.y, area.width, area.height - 1);
    let bar = Rect::new(area.x, area.y + area.height - 1, area.width, 1);

    draw_pane(f, &mut s, main);
    draw_status_bar(f, &mut s, bar);

    if let Some(input) = s.input {
        // Show up to 10 candidates plus the input line.
        let lines = input.render_lines(s.theme, 10);
        draw_bottom_panel(f, s.theme, area, &input.prompt, lines);
    } else if let Some(transient) = s.transient {
        let (title, lines) = match &s.gating {
            None => (
                transient.title().to_string(),
                transient.render_lines(s.theme, &|_| Gate::Open(None)),
            ),
            Some(g) => {
                let mut lines = vec![g.note.clone()];
                lines.extend(transient.render_lines(s.theme, g.gate));
                (format!("{} · {}", transient.title(), g.badge), lines)
            }
        };
        draw_bottom_panel(f, s.theme, area, &title, lines);
    } else if !s.pending.is_empty() && !s.which_key.is_empty() {
        let lines = std::mem::take(&mut s.which_key)
            .into_iter()
            .map(|(k, label)| {
                Line::from(vec![
                    Span::styled(format!(" {k:<8}"), Style::new().fg(s.theme.key)),
                    Span::raw(label),
                ])
            })
            .collect();
        draw_bottom_panel(f, s.theme, area, &format_keys(s.pending), lines);
    }

    if let Some((lines, scroll)) = s.help {
        draw_help(f, s.theme, lines, scroll, area);
    }
}

fn draw_pane<V, A>(f: &mut Frame, s: &mut Screen<V, A>, area: Rect) {
    let cursor_bg = Style::new().bg(s.theme.cursor_bg);
    let search_style = Style::new()
        .bg(s.theme.search_match_bg)
        .fg(s.theme.search_match_fg)
        .add_modifier(Modifier::BOLD);
    let query = s.search;
    let Some(pane) = s.pane.as_deref_mut() else {
        return;
    };
    pane.follow(area.height as usize, s.scrolloff);
    let top = pane.top;
    let end = (top + area.height as usize).min(pane.flat.len());
    let cursor = pane.cursor;

    let lines: Vec<Line> = pane.flat[top..end]
        .iter()
        .enumerate()
        .map(|(i, fl)| {
            let sanitized = sanitize_line(&fl.line);
            let mut content = match &fl.margin {
                Some(m) => with_margin(&sanitized, &sanitize_line(m), area.width),
                None => sanitized,
            };
            // A line ending in a background extends it to the edge, like
            // Emacs's `:extend t`.
            let fill = fl
                .fill_bg
                .or_else(|| content.spans.last().and_then(|s| s.style.bg));
            if let Some(bg) = fill {
                content = fill_background(content, bg, area.width);
            }
            let mut line = if top + i == cursor {
                highlight(&content, cursor_bg, area.width)
            } else {
                content
            };
            if let Some(q) = query {
                line = highlight_query(line, q, search_style);
            }
            line
        })
        .collect();
    f.render_widget(Paragraph::new(Text::from(lines)), area);
}

/// Columns per tab stop when expanding tabs for display.
const TAB_STOP: usize = 8;

/// Rewrite control characters into a printable form: tabs expand to the next
/// tab stop, C0 controls and DEL (a CR left by a CRLF diff, a stray ESC in
/// command output) become caret notation (`^M`, `^[`, `^?`), and any other
/// non-printable character becomes `?`. A raw control byte in a cell is acted
/// on by the terminal (a tab jumps the cursor without erasing) while ratatui's
/// model advances a single column, so every later diff-update lands on
/// desynced cells and stale content from the previous frame survives on
/// screen.
fn sanitize_line(line: &Line<'static>) -> Line<'static> {
    if !line
        .spans
        .iter()
        .any(|s| s.content.chars().any(char::is_control))
    {
        return line.clone();
    }
    let mut col = 0usize;
    let spans: Vec<Span<'static>> = line
        .spans
        .iter()
        .map(|span| {
            let mut out = String::with_capacity(span.content.len());
            for c in span.content.chars() {
                match c {
                    '\t' => {
                        let n = TAB_STOP - col % TAB_STOP;
                        for _ in 0..n {
                            out.push(' ');
                        }
                        col += n;
                    }
                    '\x7f' => {
                        out.push_str("^?");
                        col += 2;
                    }
                    c if (c as u32) < 0x20 => {
                        out.push('^');
                        // 0x00..0x20 offset by 0x40 is always a valid char
                        // ('@'..'_'), e.g. CR -> M, ESC -> [.
                        out.push(char::from_u32(c as u32 + 0x40).unwrap_or('?'));
                        col += 2;
                    }
                    c if c.is_control() => {
                        out.push('?');
                        col += 1;
                    }
                    c => {
                        out.push(c);
                        col += UnicodeWidthChar::width(c).unwrap_or(0);
                    }
                }
            }
            Span::styled(out, span.style)
        })
        .collect();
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

fn spaces(n: usize) -> String {
    " ".repeat(n)
}

/// Extend `line`'s background across the full pane width by appending a
/// `bg`-colored blank tail (the log header bar). The line's own spans keep
/// their styles; only the trailing gap is added.
fn fill_background(line: Line<'static>, bg: ratatui::style::Color, width: u16) -> Line<'static> {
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

/// Truncate a styled line to at most `max` display columns, preserving span
/// styles and never splitting a full-width glyph. Returns the surviving spans
/// and their total display width (`<= max`); an ellipsis takes the last column
/// when anything was cut.
fn truncate_line(line: &Line<'static>, max: usize) -> (Vec<Span<'static>>, usize) {
    if line.width() <= max {
        return (line.spans.to_vec(), line.width());
    }
    let budget = max.saturating_sub(1); // reserve one column for '…'
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    'spans: for span in &line.spans {
        let mut seg = String::new();
        for c in span.content.chars() {
            let w = UnicodeWidthChar::width(c).unwrap_or(0);
            if used + w > budget {
                if !seg.is_empty() {
                    out.push(Span::styled(seg, span.style));
                }
                break 'spans;
            }
            seg.push(c);
            used += w;
        }
        if !seg.is_empty() {
            out.push(Span::styled(seg, span.style));
        }
    }
    out.push(Span::raw("…"));
    (out, used + 1)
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
/// per-span foregrounds.
fn highlight(line: &Line<'static>, hl: Style, width: u16) -> Line<'static> {
    let mut spans: Vec<Span> = line
        .spans
        .iter()
        .map(|s| Span::styled(s.content.clone(), s.style.patch(hl)))
        .collect();
    let pad = (width as usize).saturating_sub(line.width()).max(1);
    spans.push(Span::styled(spaces(pad), hl));
    Line::from(spans)
}

fn draw_status_bar<V, A>(f: &mut Frame, s: &mut Screen<V, A>, area: Rect) {
    // Computed first: the match count is the one part that needs `&mut`
    // (it is memoized on the pane rather than rescanning the buffer).
    let right = if !s.pending.is_empty() {
        format!("{} ", format_keys(s.pending))
    } else if let Some(query) = s.search {
        let n = s
            .pane
            .as_deref_mut()
            .map(|p| p.matches_cached(query).len())
            .unwrap_or(0);
        format!("/{query} ({n}) ")
    } else {
        String::new()
    };

    let t = s.theme;
    let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);

    if let Some(confirm) = s.confirm {
        let p = Paragraph::new(Line::from(vec![
            Span::styled(confirm.to_string(), Style::new().fg(t.warning).bold()),
            Span::styled(" (y/n)", Style::new().fg(t.warning)),
        ]))
        .style(base);
        f.render_widget(p, area);
        return;
    }

    let mode = mode(s);
    let mut left: Vec<Span> = vec![
        Span::styled(
            format!(" {} {mode} ", s.pill.backend),
            Style::new().bg(s.pill.color).fg(t.pill_fg).bold(),
        ),
        Span::raw(" "),
    ];
    if let Some(busy) = s.busy {
        left.push(Span::styled(
            format!("{} {busy}", spinner()),
            Style::new().fg(t.warning),
        ));
    } else if let Some(msg) = s.message {
        left.push(Span::styled(msg.to_string(), Style::new().fg(t.message)));
    }

    let left_width = area.width.saturating_sub(right.len() as u16);
    // The message can carry raw command output (tabs, newlines in stderr) —
    // sanitize so no control byte reaches the terminal.
    f.render_widget(
        Paragraph::new(sanitize_line(&Line::from(left))).style(base),
        Rect::new(area.x, area.y, left_width, 1),
    );
    if !right.is_empty() {
        f.render_widget(
            Paragraph::new(right).style(base.fg(t.key)),
            Rect::new(area.x + left_width, area.y, area.width - left_width, 1),
        );
    }
}

/// The mode the bottom bar's pill names after the backend.
fn mode<V, A>(s: &Screen<V, A>) -> String {
    if s.confirm.is_some() {
        "CONFIRM".into()
    } else if let Some(input) = s.input {
        match input.mode {
            _ if input.prompt == SEARCH_PROMPT => "SEARCH".into(),
            crate::ui::input::InputMode::Plain => "INPUT".into(),
            _ => "PICK".into(),
        }
    } else if s.help.is_some() {
        "HELP".into()
    } else if let Some(transient) = s.transient {
        transient.title().to_uppercase()
    } else {
        s.pill.buffer.to_string()
    }
}

/// A braille spinner frame; the main loop ticks while something is busy.
fn spinner() -> char {
    const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    FRAMES[(ms / 80 % FRAMES.len() as u128) as usize]
}

/// One backend's segment in the top bar.
pub struct Segment<'a> {
    pub name: &'a str,
    pub color: Color,
    /// The backend driving the session.
    pub active: bool,
    /// Whether `g t` can reach it in this repository; struck through if not.
    pub available: bool,
}

/// What the top bar shows: mado, the repository, the buffer in front and
/// the backends.
pub struct TopBar<'a> {
    /// The repository root, for display.
    pub repo: &'a str,
    pub colocated: bool,
    /// The buffer in front (not coloured).
    pub title: &'a str,
    pub backends: [Segment<'a>; 2],
    /// The key that switches backends, as a hint.
    pub switch_key: Option<String>,
}

pub fn draw_top_bar(f: &mut Frame, area: Rect, t: &Theme, bar: &TopBar) {
    let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);
    let badge = Style::new().bg(t.badge_bg).fg(t.badge_fg);
    let mut right = vec![Span::raw("backend ").dim()];
    for seg in &bar.backends {
        let mut style = if seg.active {
            Style::new().bg(seg.color).fg(t.pill_fg).bold()
        } else {
            badge
        };
        if !seg.available {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        right.push(Span::styled(format!(" {} ", seg.name), style));
    }
    if let Some(key) = &bar.switch_key {
        right.push(Span::raw(format!("  {key} ")).dim());
    } else {
        right.push(Span::raw(" "));
    }
    let right = Line::from(right);
    let right_width = (right.width() as u16).min(area.width);
    let left_width = area.width - right_width;

    let mut tail = Vec::new();
    if bar.colocated {
        tail.push(Span::styled(" colocated ", badge));
        tail.push(Span::raw("  "));
    }
    tail.push(Span::raw(bar.title.to_string()));
    let fixed = " mado".len() + 4 + tail.iter().map(Span::width).sum::<usize>() + 1;
    let repo = keep_tail(bar.repo, (left_width as usize).saturating_sub(fixed));
    let mut left = vec![
        Span::raw(" mado").bold(),
        Span::raw(format!("  {repo}  ")).dim(),
    ];
    left.extend(tail);
    f.render_widget(
        Paragraph::new(sanitize_line(&Line::from(left))).style(base),
        Rect::new(area.x, area.y, left_width, 1),
    );
    f.render_widget(
        Paragraph::new(right).style(base),
        Rect::new(area.x + left_width, area.y, right_width, 1),
    );
}

/// The last `width` columns of `s`, led by `…` when it had to be cut.
fn keep_tail(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len <= width {
        return s.to_string();
    }
    let kept: String = s.chars().skip(len + 1 - width.max(1)).collect();
    format!("…{kept}")
}

/// Bordered panel anchored to the bottom of the screen (transient/which-key).
fn draw_bottom_panel(
    f: &mut Frame,
    t: &Theme,
    screen: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
) {
    // Picker candidates include paths and other repo-controlled strings —
    // sanitize so no control byte reaches the terminal.
    let lines: Vec<Line<'static>> = lines.iter().map(sanitize_line).collect();
    let height = (lines.len() as u16 + 2).min(screen.height.saturating_sub(2));
    let area = Rect::new(
        screen.x,
        screen.y + screen.height - 1 - height,
        screen.width,
        height,
    );
    f.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {title} "))
        .border_style(Style::new().fg(t.menu_title));
    f.render_widget(Paragraph::new(Text::from(lines)).block(block), area);
}

/// The help overlay's lines: the buffer-local keymap (when there is one)
/// above the global one, each binding with its command's name and
/// description.
pub fn help_lines<C: Command>(
    t: &Theme,
    local: Option<&Keymap<C>>,
    global: &Keymap<C>,
) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut push_map = |title: &str, bindings: Vec<(String, C)>| {
        if bindings.is_empty() {
            return;
        }
        lines.push(Line::from(Span::styled(
            title.to_string(),
            Style::new().fg(t.menu_title).bold(),
        )));
        for (keys, cmd) in bindings {
            lines.push(Line::from(vec![
                Span::styled(format!(" {keys:<10}"), Style::new().fg(t.key)),
                Span::styled(format!("{:<20}", cmd.name()), Style::new().fg(t.command)),
                Span::raw(cmd.desc().to_string()),
            ]));
        }
        lines.push(Line::default());
    };
    if let Some(local) = local {
        push_map("Buffer keys", local.bindings());
    }
    push_map("Global keys", global.bindings());
    lines.push(Line::from(Span::styled(
        "j/k scroll · q or ESC to close".to_string(),
        Style::new().dim(),
    )));
    lines
}

fn draw_help(
    f: &mut Frame,
    t: &Theme,
    lines: Vec<Line<'static>>,
    scroll: &mut usize,
    screen: Rect,
) {
    let width = screen.width.saturating_sub(6).clamp(20, 76);
    let height = screen.height.saturating_sub(2).min(lines.len() as u16 + 2);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );

    // Clamp the scroll so the last content line stays at the bottom edge.
    let content_height = height.saturating_sub(2) as usize;
    let max_scroll = lines.len().saturating_sub(content_height);
    *scroll = (*scroll).min(max_scroll);
    let title = if max_scroll > 0 {
        format!(
            " Help ({}-{}/{}) ",
            *scroll + 1,
            (*scroll + content_height).min(lines.len()),
            lines.len()
        )
    } else {
        " Help ".to_string()
    };

    f.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::new().fg(t.help_border));
    f.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block)
            .scroll((*scroll as u16, 0)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_tail_cuts_the_front() {
        assert_eq!(keep_tail("~/src/mado", 20), "~/src/mado");
        assert_eq!(keep_tail("/tmp/a/b/colo", 6), "…/colo");
        assert_eq!(keep_tail("abc", 0), "…");
    }
    use ratatui::style::Color;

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
        let out = fill_background(line, Color::Blue, 30);
        assert_eq!(out.width(), 30);
        // The appended tail carries the fill background.
        assert_eq!(out.spans.last().unwrap().style.bg, Some(Color::Blue));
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
    fn sanitize_expands_tabs_to_tab_stops() {
        // Tab stops depend on the column: "a" leaves col 1, so the tab pads 7.
        let out = sanitize_line(&Line::from("a\tb".to_string()));
        assert_eq!(out.to_string(), "a       b");
        // A tab right on a stop advances a full TAB_STOP.
        let out = sanitize_line(&Line::from("12345678\tx".to_string()));
        assert_eq!(out.to_string(), "12345678        x");
    }

    #[test]
    fn sanitize_tab_stops_count_display_columns_of_wide_glyphs() {
        // "日" is 2 columns, so the tab expands 6 to reach column 8.
        let out = sanitize_line(&Line::from("日\tx".to_string()));
        assert_eq!(out.to_string(), "日      x");
    }

    #[test]
    fn sanitize_tab_column_tracks_across_spans() {
        let line = Line::from(vec![
            Span::raw("abc".to_string()),
            Span::raw("\tx".to_string()),
        ]);
        // col 3 at the span boundary; the tab pads 5 to reach column 8.
        assert_eq!(sanitize_line(&line).to_string(), "abc     x");
    }

    #[test]
    fn sanitize_carets_control_chars_and_keeps_style() {
        let style = Style::new().fg(Color::Green);
        let line = Line::from(Span::styled("+crlf line\r".to_string(), style));
        let out = sanitize_line(&line);
        assert_eq!(out.to_string(), "+crlf line^M");
        assert!(out.spans.iter().all(|s| s.style.fg == Some(Color::Green)));
        let out = sanitize_line(&Line::from("\x1b[31mred\x7f".to_string()));
        assert_eq!(out.to_string(), "^[[31mred^?");
    }

    #[test]
    fn sanitize_leaves_clean_lines_untouched() {
        let line = Line::from("plain 日本語 text".to_string());
        let out = sanitize_line(&line);
        assert_eq!(out.to_string(), "plain 日本語 text");
        assert_eq!(out.spans.len(), line.spans.len());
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
        let base = Style::new().fg(Color::Green);
        let line = Line::from(vec![
            Span::styled("+hello ".to_string(), base),
            Span::styled("world".to_string(), base),
        ]);
        // Match spans the boundary between the two spans.
        let hl = Style::new().bg(Color::Yellow);
        let out = highlight_query(line, "lo wor", hl);
        assert_eq!(out.to_string(), "+hello world");
        // Split into: "+hel", "lo ", "wor", "ld".
        let bgs: Vec<Option<Color>> = out.spans.iter().map(|s| s.style.bg).collect();
        assert_eq!(
            bgs,
            vec![None, Some(Color::Yellow), Some(Color::Yellow), None]
        );
        assert!(out.spans.iter().all(|s| s.style.fg == Some(Color::Green)));
    }

    #[test]
    fn highlight_query_multibyte_alignment() {
        let line = Line::from("日本語 diff 行".to_string());
        let out = highlight_query(line, "diff", Style::new().bg(Color::Yellow));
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
        let out = highlight_query(line, "zzz", Style::new().bg(Color::Yellow));
        assert_eq!(out.spans.len(), 1);
        assert_eq!(out.spans[0].style.bg, None);
    }
}
