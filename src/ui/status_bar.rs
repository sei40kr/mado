//! The bottom bar, built each frame from what it borrows: the backend and
//! mode pill, then the command running, the message or where point is; on
//! the right the keys and what they do.

use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::theme::Theme;
use crate::ui::component::Component;
use crate::ui::keymap::{KeyPress, format_keys};
use crate::ui::render::sanitize_line;
use crate::ui::sheet::key_hint;

/// The bottom bar's pill: the backend's name in its colour, then the mode.
pub struct Pill<'a> {
    /// "GIT", "JJ".
    pub backend: &'a str,
    pub color: Color,
    /// What is in front: the kind of buffer ("STATUS", "LOG"), or an open
    /// menu, prompt, search, confirm or help.
    pub mode: &'a str,
}

pub struct StatusBar<'a> {
    pub pill: Pill<'a>,
    /// The command running, beside a spinner.
    pub busy: Option<&'a str>,
    pub message: Option<&'a str>,
    /// Where point is, outermost first.
    pub crumbs: Vec<String>,
    /// Keys typed so far of a sequence; they take the right side.
    pub pending: &'a [KeyPress],
    /// The active search's "/query 3/7", before the keys.
    pub count: Option<String>,
    /// Keys and what they do.
    pub keys: Vec<(String, String)>,
}

impl Component for StatusBar<'_> {
    type Msg = ();

    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);

        let mut right: Vec<Span<'static>> = Vec::new();
        if !self.pending.is_empty() {
            right.push(Span::styled(
                format_keys(self.pending),
                Style::new().fg(t.key),
            ));
        } else {
            right.extend(
                self.count
                    .take()
                    .map(|count| Span::styled(count, Style::new().fg(t.message))),
            );
            for (k, what) in &self.keys {
                if !right.is_empty() {
                    right.push(Span::raw("  "));
                }
                right.extend(key_hint(t, k, what));
            }
        }
        right.push(Span::raw(" "));

        let mut left: Vec<Span> = vec![
            Span::styled(
                format!(" {} {} ", self.pill.backend, self.pill.mode),
                Style::new().bg(self.pill.color).fg(t.pill_fg).bold(),
            ),
            Span::raw(" "),
        ];
        if let Some(busy) = self.busy {
            left.push(Span::styled(
                format!("{} {busy}", spinner()),
                Style::new().fg(t.warning),
            ));
        } else if let Some(msg) = self.message {
            left.push(Span::styled(msg.to_string(), Style::new().fg(t.message)));
        } else {
            let crumbs = &self.crumbs;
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
        let room =
            (area.width as usize).saturating_sub(left.width().min(area.width as usize / 2) + 1);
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
}

/// The spinner's frame time.
pub const SPIN: Duration = Duration::from_millis(80);

/// A braille spinner frame; the main loop ticks while something is busy.
fn spinner() -> char {
    const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    FRAMES[(ms / SPIN.as_millis() % FRAMES.len() as u128) as usize]
}
