//! Drawing: pane lines with the section gutter and the cursor highlight,
//! the bottom bar with its backend and mode pill, breadcrumbs and the keys
//! at point, and the overlays (bottom sheets for transients, pickers,
//! prompts and search; which-key; help). The kernel draws from a `Screen`
//! the backend hands it each frame, and the top bar from a `TopBar` the
//! session hands it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::Theme;
use crate::ui::command::Command;
use crate::ui::graph_image::PLACEHOLDER;
use crate::ui::input::{InputMode, InputState};
use crate::ui::keymap::{KeyPress, Keymap, format_keys};
use crate::ui::pane::Pane;
pub use crate::ui::sheet::SheetGroup;
use crate::ui::sheet::{self, Sheet, command_line, key_hint, layout_groups};
use crate::ui::transient::{Gate, OpenMenu};
use crate::ui::wrap;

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
    /// Diff lines wider than the buffer go on in rows below; otherwise
    /// they are cut at the edge.
    pub wrap: bool,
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
    /// The menu an open prompt came from, kept dimmed above it.
    pub behind: Option<&'a dyn OpenMenu<A>>,
    /// The policy gating the menu's actions; `None` opens them all.
    pub gating: Option<Gating<'a, A>>,
    /// What the backend adds to the open menu's sheet.
    pub extras: MenuExtras,
    /// Keys and what they would do at point, for the bottom bar.
    pub hints: Vec<(String, String)>,
    /// A destructive action's question, drawn as a dialog.
    pub confirm: Option<Dialog<'a>>,
    pub busy: Option<&'a str>,
    pub message: Option<&'a str>,
    /// The help overlay: its lines (see `help_lines`) and the scroll offset,
    /// which drawing clamps to the content.
    pub help: Option<(Vec<Line<'static>>, &'a mut usize)>,
}

/// A destructive action's question: a dialog in the middle of the screen
/// that names what will be lost. `y` or RET answers yes, any other key no.
pub struct Dialog<'a> {
    /// "Discard changes to src/main.rs?": the action's verb first.
    pub title: &'a str,
    /// What will be lost, a line each.
    pub lost: &'a [String],
}

impl Dialog<'_> {
    /// The keys that answer, and what each does.
    fn keys(&self) -> [(String, String); 2] {
        let verb = self.title.split_whitespace().next().unwrap_or("yes");
        [
            ("y RET".into(), verb.to_lowercase()),
            ("any other key".into(), "cancel".into()),
        ]
    }
}

/// What a backend adds to an open menu's sheet.
#[derive(Default)]
pub struct MenuExtras {
    /// Beside the title: what the menu acts on.
    pub subject: Option<Line<'static>>,
    /// A column of its own beside the menu's groups.
    pub aside: Option<SheetGroup>,
    /// The command the menu is assembling, for the sheet's last line.
    pub preview: Option<String>,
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
    let t = s.theme;

    // The sheets, bottom first, each with whether it is dimmed. The buffer
    // gets the rows above them, at least one, so the line at point stays in
    // view; a sheet with too little room is cut or scrolls.
    let (sheets, dim_buffer) = overlay(&mut s, main);
    let covered = sheets
        .iter()
        .map(|(sheet, _)| sheet.height())
        .sum::<u16>()
        .min(main.height.saturating_sub(1));
    let buffer = Rect::new(main.x, main.y, main.width, main.height - covered);
    let mut region = Rect::new(main.x, buffer.bottom(), main.width, covered);

    draw_pane(f, &mut s, buffer);
    draw_status_bar(f, &mut s, bar);
    let dim = Style::new().add_modifier(Modifier::DIM);
    if dim_buffer {
        f.buffer_mut().set_style(buffer, dim);
    }
    for (sheet, dimmed) in sheets {
        let used = sheet::draw(f, t, region, sheet);
        if dimmed {
            f.buffer_mut().set_style(used, dim);
        }
        region.height = used.y - region.y;
    }
    if let Some(dialog) = &s.confirm {
        draw_dialog(f, t, dialog, main);
    }
    draw_help_if(f, s, area);
}

/// Lines of what will be lost the dialog lists; past them it counts the
/// rest.
const LOST_SHOWN: usize = 8;

/// The confirm dialog in the middle of `area`, which it dims: the question,
/// what will be lost, and the keys that answer.
fn draw_dialog(f: &mut Frame, t: &Theme, d: &Dialog, area: Rect) {
    f.buffer_mut()
        .set_style(area, Style::new().add_modifier(Modifier::DIM));
    let mut lines = vec![
        Line::from(Span::styled(
            d.title.to_string(),
            Style::new().fg(t.error).bold(),
        )),
        Line::default(),
    ];
    let shown = if d.lost.len() > LOST_SHOWN {
        LOST_SHOWN - 1
    } else {
        d.lost.len()
    };
    lines.extend(d.lost[..shown].iter().map(|l| Line::from(l.clone())));
    if shown < d.lost.len() {
        let more = format!("… {} more", d.lost.len() - shown);
        lines.push(Line::from(Span::styled(more, Style::new().dim())));
    }
    if !d.lost.is_empty() {
        lines.push(Line::default());
    }
    let [yes, no] = d.keys();
    let mut keys = key_hint(t, &yes.0, &yes.1);
    keys.push(Span::raw("   "));
    keys.extend(key_hint(t, &no.0, &no.1));
    lines.push(Line::from(keys));

    // A column of padding inside each border.
    let width = (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 4).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    f.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(t.error))
        .padding(Padding::horizontal(1))
        .style(Style::new().bg(t.sheet_bg));
    f.render_widget(Paragraph::new(lines).block(block), rect);
}

/// The sheets the screen shows over the buffer, bottom first, each with
/// whether it is dimmed, and whether the buffer is.
fn overlay<V, A>(s: &mut Screen<V, A>, main: Rect) -> (Vec<(Sheet, bool)>, bool) {
    let t = s.theme;
    if let Some(input) = s.input {
        if input.prompt == SEARCH_PROMPT {
            return (vec![(search_sheet(s, input), false)], false);
        }
        let mut flow = input.crumbs.clone();
        if flow.is_empty()
            && let Some(menu) = s.behind
        {
            flow = vec![menu.title().to_string(), input.prompt.clone()];
        }
        let rule = if input.is_picker() {
            s.pill.color
        } else {
            t.input_prompt
        };
        let mut sheets = vec![(
            sheet::input_sheet(t, input, flow, rule, main.width, main.height),
            false,
        )];
        if input.mode == InputMode::Plain
            && let Some(menu) = s.behind
        {
            // Context only: keys go to the input, so it shows its top.
            let above = Sheet {
                scroll: None,
                ..menu_sheet(s, menu, main.width)
            };
            sheets.push((above, true));
        }
        return (sheets, true);
    }
    if let Some(menu) = s.transient {
        return (vec![(menu_sheet(s, menu, main.width), false)], true);
    }
    if s.pending.is_empty() || s.which_key.is_empty() {
        return (Vec::new(), false);
    }
    // The keys in columns, filled top to bottom, as many as fit.
    let entries = std::mem::take(&mut s.which_key);
    let entry_w = entries
        .iter()
        .map(|(_, l)| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0)
        + 2
        + 8;
    let cols = ((main.width as usize).saturating_sub(2) / (entry_w + 4)).max(1);
    let rows = entries.len().div_ceil(cols).max(1);
    let groups: Vec<SheetGroup> = entries
        .chunks(rows)
        .map(|chunk| SheetGroup {
            title: Line::default(),
            lines: chunk
                .iter()
                .map(|(k, label)| {
                    Line::from(vec![
                        Span::styled(format!("  {k:<6}"), Style::new().fg(t.key)),
                        Span::raw(label.clone()),
                    ])
                })
                .collect(),
            wide: false,
        })
        .collect();
    let mut body = layout_groups(&groups, main.width as usize);
    body.remove(0);
    let sheet = Sheet {
        rule: s.pill.color,
        title: Line::from(Span::styled(format_keys(s.pending), Style::new().fg(t.key))),
        aside: Line::from(key_hint(t, "ESC", "cancel")),
        body,
        scroll: None,
    };
    (vec![(sheet, false)], false)
}

fn draw_help_if<V, A>(f: &mut Frame, s: Screen<V, A>, area: Rect) {
    if let Some((lines, scroll)) = s.help {
        draw_help(f, s.theme, lines, scroll, area);
    }
}

/// The open menu's sheet: its title (and what it acts on), the guard's
/// badge and note, its groups laid out across the width, and the command it
/// is assembling.
fn menu_sheet<V, A>(s: &Screen<V, A>, menu: &dyn OpenMenu<A>, width: u16) -> Sheet {
    let t = s.theme;
    let mut title = vec![Span::styled(
        menu.title().to_string(),
        Style::new().fg(t.menu_title).bold(),
    )];
    if let Some(subject) = &s.extras.subject {
        title.push(Span::raw(" "));
        title.extend(subject.spans.iter().cloned());
    }
    let mut aside = Vec::new();
    let mut body = Vec::new();
    let groups = match &s.gating {
        None => menu.render_groups(t, &|_| Gate::Open(None)),
        Some(g) => {
            aside.push(Span::styled("guard ", Style::new().dim()));
            let level = g.badge.strip_prefix("guard ").unwrap_or(&g.badge);
            aside.push(Span::styled(level.to_string(), Style::new().bold()));
            aside.push(Span::styled(" · ", Style::new().dim()));
            body.push(g.note.clone());
            menu.render_groups(t, g.gate)
        }
    };
    aside.extend(key_hint(t, "C-g", "quit"));
    let mut groups = groups;
    groups.extend(s.extras.aside.clone());
    body.push(Line::default());
    body.extend(layout_groups(&groups, width.saturating_sub(2) as usize));
    if let Some(cmd) = &s.extras.preview {
        body.push(Line::default());
        body.push(command_line(t, cmd));
    }
    Sheet {
        rule: s.pill.color,
        title: Line::from(title),
        aside: Line::from(aside),
        body,
        scroll: Some(menu.scroll()),
    }
}

/// The search mini-buffer above the bottom bar: the query, and how many
/// lines match with which one is at point and whether case counts.
fn search_sheet<V, A>(s: &mut Screen<V, A>, input: &InputState) -> Sheet {
    let t = s.theme;
    let (at, total) = s
        .pane
        .as_deref_mut()
        .map(|p| {
            let cursor = p.cursor;
            let m = p.matches_cached(&input.text);
            (m.iter().position(|&i| i == cursor), m.len())
        })
        .unwrap_or((None, 0));
    let mut aside = Vec::new();
    if !input.text.is_empty() {
        aside.push(Span::styled(
            at.map_or("-".to_string(), |i| (i + 1).to_string()),
            Style::new().bold(),
        ));
        aside.push(Span::styled(format!("/{total} · "), Style::new().dim()));
        let case = if input.text.chars().any(char::is_uppercase) {
            "smart-case: matching case"
        } else {
            "smart-case: ignoring case"
        };
        aside.push(Span::styled(case, Style::new().dim()));
    }
    let chars: Vec<char> = input.text.chars().collect();
    let before: String = chars[..input.cursor].iter().collect();
    let at_cursor: String = chars
        .get(input.cursor)
        .map(|c| c.to_string())
        .unwrap_or_else(|| " ".into());
    let after: String = chars[(input.cursor + 1).min(chars.len())..]
        .iter()
        .collect();
    let title = Line::from(vec![
        Span::styled("/", Style::new().fg(t.message).bold()),
        Span::raw(before),
        Span::styled(at_cursor, Style::new().add_modifier(Modifier::REVERSED)),
        Span::raw(after),
    ]);
    Sheet {
        rule: t.message,
        title,
        aside: Line::from(aside),
        body: Vec::new(),
        scroll: None,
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

fn draw_pane<V, A>(f: &mut Frame, s: &mut Screen<V, A>, area: Rect) {
    let t = s.theme;
    let cursor_bg = Style::new().bg(t.cursor_bg);
    let match_style = Style::new().bg(t.search_match_bg).fg(t.search_match_fg);
    let current_style = Style::new()
        .bg(t.search_current_bg)
        .fg(t.search_current_fg)
        .add_modifier(Modifier::BOLD);
    let query = s.search;
    let Some(pane) = s.pane.as_deref_mut() else {
        return;
    };
    // Column 0 is the gutter; the content gets the rest.
    let width = area.width.saturating_sub(1);
    let wrap = s.wrap;
    pane.follow(area.height as usize, s.scrolloff, |fl| {
        match &fl.continuation {
            Some(more) if wrap => wrap::row_count(&sanitize_line(&fl.line), more, width as usize),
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
        let track = sheet::scroll_track(total, area.height as usize, top, &matches, Some(cursor));
        sheet::draw_track(f, t, area.x + area.width - 1, area.y, &track);
    }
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
pub(crate) fn sanitize_line(line: &Line<'static>) -> Line<'static> {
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

pub(crate) fn spaces(n: usize) -> String {
    " ".repeat(n)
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

/// Truncate a styled line to at most `max` display columns, preserving span
/// styles and never splitting a full-width glyph. Returns the surviving spans
/// and their total display width (`<= max`); an ellipsis takes the last column
/// when anything was cut.
pub(crate) fn truncate_line(line: &Line<'static>, max: usize) -> (Vec<Span<'static>>, usize) {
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

fn draw_status_bar<V, A>(f: &mut Frame, s: &mut Screen<V, A>, area: Rect) {
    let t = s.theme;
    let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);

    let mut right: Vec<Span<'static>> = Vec::new();
    if !s.pending.is_empty() {
        right.push(Span::styled(format_keys(s.pending), Style::new().fg(t.key)));
    } else {
        let fixed = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, w)| (k.to_string(), w.to_string()))
                .collect()
        };
        let hints = match (s.input, s.transient) {
            _ if s.confirm.is_some() => s.confirm.iter().flat_map(Dialog::keys).collect(),
            (Some(i), _) if i.prompt == SEARCH_PROMPT => {
                fixed(&[("RET", "confirm, then n/N"), ("ESC", "back to origin")])
            }
            (Some(i), _) if i.is_picker() => fixed(&[
                ("C-n/C-p", "move"),
                ("TAB", "complete"),
                ("RET", "choose"),
                ("ESC", "back"),
            ]),
            (Some(_), _) => fixed(&[("C-u", "clear"), ("ESC", "cancel"), ("RET", "submit")]),
            (None, Some(_)) => fixed(&[("C-g", "quit")]),
            _ if s.help.is_some() => fixed(&[("q", "close")]),
            _ => std::mem::take(&mut s.hints),
        };
        // A question's keys take the room the search count would.
        if let (Some(query), None, None) = (s.search, s.input, &s.confirm)
            && let Some(pane) = s.pane.as_deref_mut()
        {
            let cursor = pane.cursor;
            let m = pane.matches_cached(query);
            let at = m
                .iter()
                .position(|&i| i == cursor)
                .map_or("-".to_string(), |i| (i + 1).to_string());
            right.push(Span::styled(
                format!("/{query} {at}/{}", m.len()),
                Style::new().fg(t.message),
            ));
        }
        for (k, what) in hints {
            if !right.is_empty() {
                right.push(Span::raw("  "));
            }
            right.extend(key_hint(t, &k, &what));
        }
    }
    right.push(Span::raw(" "));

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
    } else if let Some(pane) = s.pane.as_deref() {
        let crumbs = pane.crumbs();
        for (i, c) in crumbs.iter().enumerate() {
            if i + 1 < crumbs.len() {
                left.push(Span::styled(format!("{c} › "), Style::new().dim()));
            } else {
                left.push(Span::raw(c.clone()));
            }
        }
    }

    // The keys give way to the left side, which names the mode.
    let left = sanitize_line(&Line::from(left));
    let right = Line::from(right);
    let room = (area.width as usize).saturating_sub(left.width().min(area.width as usize / 2) + 1);
    let right_width = if right.width() <= room {
        right.width()
    } else {
        0
    } as u16;
    let left_width = area.width - right_width;
    f.render_widget(
        Paragraph::new(left).style(base),
        Rect::new(area.x, area.y, left_width, 1),
    );
    if right_width > 0 {
        f.render_widget(
            Paragraph::new(right).style(base),
            Rect::new(area.x + left_width, area.y, right_width, 1),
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
            InputMode::Plain => "INPUT".into(),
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
    /// The repository's current operation (jj), before the backends: what
    /// `u` would undo.
    pub op: Option<Line<'static>>,
}

pub fn draw_top_bar(f: &mut Frame, area: Rect, t: &Theme, bar: &TopBar) {
    let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);
    let badge = Style::new().bg(t.badge_bg).fg(t.badge_fg);
    let mut right = vec![Span::raw("backend ").dim()];
    // The operation goes first when the bar is too narrow for it.
    if let Some(op) = &bar.op
        && area.width >= 100
    {
        let mut spans = vec![Span::raw("op ").dim()];
        spans.extend(op.spans.iter().cloned());
        spans.push(Span::raw("   "));
        right.splice(0..0, spans);
    }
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

    mod screens {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::text::Line;

        use crate::theme::Theme;
        use crate::ui::input::{Candidate, Input, InputState};
        use crate::ui::pane::Pane;
        use crate::ui::render::{MenuExtras, Pill, SEARCH_PROMPT, Screen, draw};
        use crate::ui::section::Section;
        use crate::ui::transient::{Group, Item, MenuDef, OpenMenu, TransientState};

        static BRANCH: MenuDef<(), ()> = MenuDef {
            title: "Branch",
            groups: &[
                Group {
                    title: "Checkout",
                    items: &[
                        Item::Action {
                            key: "b",
                            desc: "branch/revision",
                            build: |_| (),
                        },
                        Item::Action {
                            key: "c",
                            desc: "new branch",
                            build: |_| (),
                        },
                    ],
                },
                Group {
                    title: "Create",
                    items: &[Item::Action {
                        key: "n",
                        desc: "new branch",
                        build: |_| (),
                    }],
                },
            ],
        };

        /// A buffer of `n` sections, every ninth line mentioning "margin".
        fn pane(n: usize) -> Pane<()> {
            let mut root = Section::root();
            for i in 0..n {
                let text = if i % 9 == 2 {
                    format!("line {i}: keep the margin")
                } else {
                    format!("line {i}")
                };
                root.children
                    .push(Section::new(0, &i.to_string(), (), Line::from(text)));
            }
            root.compact = true;
            Pane::new(root)
        }

        fn render(width: u16, height: u16, s: Screen<'_, (), ()>) -> TestBackend {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut s = Some(s);
            terminal
                .draw(|f| draw(f, f.area(), s.take().unwrap()))
                .unwrap();
            terminal.backend().clone()
        }

        #[test]
        fn only_a_line_styled_as_a_whole_carries_its_background_to_the_edge() {
            use ratatui::style::Style;
            use ratatui::text::Span;
            // The preset's roles differ from each other; the default's do not.
            let t = Theme::preset("tokyo-night").unwrap();
            let mut root = Section::root();
            let chip = Line::from(vec![
                Span::raw("Changes "),
                Span::styled(" 4 ", Style::new().bg(t.badge_bg)),
            ]);
            let band = Line::from("band").style(Style::new().bg(t.band_bg).fg(t.warning));
            // Point sits on the first line, away from the two under test.
            for (key, line) in [("top", Line::from("top")), ("chip", chip), ("band", band)] {
                root.children.push(Section::new(0, key, (), line));
            }
            root.compact = true;
            let mut pane = Pane::new(root);
            let buf = render(40, 6, screen(&t, Some(&mut pane)));
            let cell = |x, y| buf.buffer()[(x, y)].clone();
            // The chip keeps to its own three columns.
            assert_eq!(cell(10, 1).bg, t.badge_bg);
            assert_ne!(cell(30, 1).bg, t.badge_bg);
            // The band's style reaches its text and the right edge.
            assert_eq!(cell(1, 2).fg, t.warning);
            assert_eq!(cell(39, 2).bg, t.band_bg);
        }

        fn screen<'a>(t: &'a Theme, pane: Option<&'a mut Pane<()>>) -> Screen<'a, (), ()> {
            Screen {
                theme: t,
                scrolloff: 0,
                wrap: false,
                pill: Pill {
                    backend: "GIT",
                    color: t.pill_git,
                    buffer: "STATUS",
                },
                pane,
                search: None,
                pending: &[],
                which_key: Vec::new(),
                input: None,
                transient: None,
                behind: None,
                gating: None,
                extras: MenuExtras::default(),
                hints: vec![("s".into(), "stage".into()), ("?".into(), "help".into())],
                confirm: None,
                busy: None,
                message: None,
                help: None,
            }
        }

        #[test]
        fn a_long_confirmation_counts_what_it_leaves_out() {
            let t = Theme::default();
            let lost: Vec<String> = (1..=10).map(|i| format!("file{i}")).collect();
            let shown = render(
                60,
                20,
                Screen {
                    confirm: Some(super::super::Dialog {
                        title: "Discard all unstaged changes?",
                        lost: &lost,
                    }),
                    ..screen(&t, None)
                },
            )
            .to_string();
            assert!(
                shown.contains("file7") && !shown.contains("file8"),
                "{shown}"
            );
            assert!(shown.contains("… 3 more"), "{shown}");
            assert!(shown.contains("y RET discard"), "{shown}");
        }

        #[test]
        fn which_key_lists_the_prefix_keys_in_columns() {
            let mut p = pane(20);
            let pending = [crate::ui::keymap::KeyPress::new(
                ratatui::crossterm::event::KeyCode::Char('z'),
                ratatui::crossterm::event::KeyModifiers::NONE,
            )];
            let keys = [
                ("a", "toggle"),
                ("A", "toggle recursively"),
                ("o", "open"),
                ("c", "close"),
                ("O", "open recursively"),
                ("C", "close recursively"),
                ("R", "open all"),
                ("M", "close all"),
            ];
            let t = Theme::default();
            insta::assert_snapshot!(render(
                80,
                16,
                Screen {
                    pending: &pending,
                    which_key: keys
                        .iter()
                        .map(|(k, l)| (k.to_string(), l.to_string()))
                        .collect(),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn search_shows_its_line_count_and_scroll_track() {
            let mut p = pane(60);
            p.cursor = 11;
            let mut input = InputState::plain(SEARCH_PROMPT);
            input.text = "margin".into();
            input.cursor = 6;
            let t = Theme::default();
            insta::assert_snapshot!(render(
                60,
                16,
                Screen {
                    search: Some("margin"),
                    input: Some(&input),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn a_prompt_keeps_its_menu_dimmed_above_it() {
            let menu = TransientState::new(&BRANCH);
            let input: Input<()> = Input::plain("Name", |_, _| ())
                .crumbs(["Branch", "new branch", "from main", "name"])
                .placeholder("feat/new-thing")
                .check(|name| Some(Ok(format!("{name} is free · starts at main"))))
                .preview(|name| Some(format!("git checkout -b {name} main")))
                .with_text("feat/search-ui");
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                72,
                20,
                Screen {
                    input: Some(&input.state),
                    behind: Some(&menu as &dyn OpenMenu<()>),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        fn checkout_picker() -> Input<()> {
            let local = |v: &str, meta: &str, date: &str| Candidate {
                group: Some("Local".into()),
                meta: Line::from(meta.to_string()),
                date: date.into(),
                preview: vec![Line::from(format!("◆ {v}")), Line::from("  feat: picker")],
                ..Candidate::new(v)
            };
            Input::picker(
                "Checkout",
                vec![
                    Candidate {
                        pinned: true,
                        meta: Line::from("detached · feat(picker): fuzzy matching"),
                        date: "3d".into(),
                        ..Candidate::new("4e5d6f7")
                    },
                    local("feat/picker", "origin/feat/picker ↑1", "3d"),
                    local("feat/pick-ui", "no upstream", "5d"),
                    Candidate {
                        group: Some("Remote".into()),
                        date: "3d".into(),
                        ..Candidate::new("origin/feat/picker")
                    },
                ],
                |_, _| (),
            )
            .crumbs(["Branch", "checkout"])
            .fallback("checks out the input as a rev")
            .preview(|_| Some("git checkout feat/picker".into()))
        }

        #[test]
        fn a_picker_groups_its_candidates_at_80_columns() {
            let mut input = checkout_picker();
            for c in "fepi".chars() {
                input.state.on_key(&crate::ui::keymap::KeyPress::new(
                    ratatui::crossterm::event::KeyCode::Char(c),
                    ratatui::crossterm::event::KeyModifiers::NONE,
                ));
            }
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                80,
                24,
                Screen {
                    input: Some(&input.state),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn a_picker_previews_the_selection_from_140_columns() {
            let mut input = checkout_picker();
            input.state.selected = 1;
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                150,
                20,
                Screen {
                    input: Some(&input.state),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }
    }

    #[test]
    fn keep_tail_cuts_the_front() {
        assert_eq!(keep_tail("~/src/mado", 20), "~/src/mado");
        assert_eq!(keep_tail("/tmp/a/b/colo", 6), "…/colo");
        assert_eq!(keep_tail("abc", 0), "…");
    }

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
        let style = Style::new().fg(Theme::default().success);
        let line = Line::from(Span::styled("+crlf line\r".to_string(), style));
        let out = sanitize_line(&line);
        assert_eq!(out.to_string(), "+crlf line^M");
        assert!(
            out.spans
                .iter()
                .all(|s| s.style.fg == Some(Theme::default().success))
        );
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
