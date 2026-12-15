//! Toasts: short notices stacked in the top-right corner, newest on top.
//! A success or a notice leaves by itself; an error stays until ESC.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::theme::Theme;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::KeyPress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub tone: Tone,
    pub lines: Vec<Line<'static>>,
    /// When it leaves; `None` keeps it until ESC.
    pub until: Option<Instant>,
}

/// The widest a success toast's line gets.
const SUCCESS_WIDTH: usize = 54;

impl Toast {
    /// A toast that leaves after `secs` seconds.
    pub fn new(tone: Tone, lines: Vec<Line<'static>>, secs: u64) -> Self {
        Self {
            tone,
            lines,
            until: Some(Instant::now() + Duration::from_secs(secs)),
        }
    }

    /// A toast that stays until ESC.
    pub fn sticky(tone: Tone, lines: Vec<Line<'static>>) -> Self {
        Self {
            tone,
            lines,
            until: None,
        }
    }

    /// One line of text in `tone`, leaving after 3 seconds.
    pub fn line(tone: Tone, text: impl Into<String>) -> Self {
        Self::new(tone, vec![Line::from(text.into())], 3)
    }

    /// A finished command: green with its result and how long it took, or
    /// red with its exit code and the first lines of its output, staying
    /// until ESC. `undo` names the key that undoes a success.
    pub fn finished(
        cmd: &str,
        status: i32,
        output: &str,
        took: Duration,
        undo: Option<&str>,
    ) -> Self {
        let mut lines = output.lines().map(str::trim).filter(|l| !l.is_empty());
        let took = format!("{:.1}s", took.as_secs_f64());
        if status == 0 {
            let mut spans = vec![Span::raw(format!("✓ {cmd}"))];
            // The result gets what is left of a line that fits an 80-column
            // screen, so the duration and the undo key always show.
            let fixed = cmd.chars().count() + took.len() + undo.map_or(0, |k| k.len() + 7) + 8;
            if let Some(result) = lines.next()
                && SUCCESS_WIDTH > fixed + 8
            {
                spans.push(Span::raw("  → ").dim());
                spans.push(Span::raw(truncate(result, SUCCESS_WIDTH - fixed)));
            }
            spans.push(Span::raw(format!("  {took}")).dim());
            if let Some(key) = undo {
                spans.push(Span::raw(format!("  {key}")).bold());
                spans.push(Span::raw(" undo").dim());
            }
            return Self::new(Tone::Success, vec![Line::from(spans)], 3);
        }
        let mut out = vec![Line::from(vec![
            Span::raw(format!("✗ {cmd}")),
            Span::raw(format!("  exit {status} · {took}")).dim(),
        ])];
        out.extend(
            lines
                .take(2)
                .map(|l| Line::from(format!("  {}", truncate(l, 72))).dim()),
        );
        out.push(Line::from(vec![
            Span::raw("$").bold(),
            Span::raw(" full output   ").dim(),
            Span::raw("ESC").bold(),
            Span::raw(" dismiss").dim(),
        ]));
        Self::sticky(Tone::Error, out)
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

/// The live toasts, oldest first.
#[derive(Debug, Default)]
pub struct Toasts(Vec<Toast>);

impl Toasts {
    pub fn push(&mut self, toast: Toast) {
        self.0.push(toast);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Toast> {
        self.0.iter()
    }

    /// Drop the toasts whose time is up.
    pub fn expire(&mut self, now: Instant) {
        self.0.retain(|t| t.until.is_none_or(|until| until > now));
    }
}

impl Component for Toasts {
    type Msg = ();

    /// ESC drops them all.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<()> {
        if key.code != KeyCode::Esc || self.0.is_empty() {
            return Handled::Ignored;
        }
        self.0.clear();
        Handled::Consumed
    }

    /// When the next one leaves, if any will.
    fn next_frame(&self, now: Instant) -> Option<Duration> {
        self.0
            .iter()
            .filter_map(|t| t.until)
            .min()
            .map(|until| until.saturating_duration_since(now))
    }

    /// Stacked in the top-right corner of `area`, newest on top and the
    /// older ones dimmed.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        let max_width = (area.width as usize * 3 / 4).max(20);
        let mut y = area.y;
        for (i, toast) in self.0.iter().rev().enumerate() {
            let (fg, bg) = colors(t, toast.tone);
            let content = toast.lines.iter().map(Line::width).max().unwrap_or(0);
            let width = (content + 4).min(max_width).min(area.width as usize) as u16;
            let height = toast.lines.len() as u16 + 2;
            if y + height > area.y + area.height {
                break;
            }
            let rect = Rect::new(area.x + area.width - width, y, width, height);
            let mut style = Style::new().fg(fg).bg(bg);
            if i > 0 {
                style = style.add_modifier(Modifier::DIM);
            }
            f.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(style)
                .style(style);
            f.render_widget(
                Paragraph::new(toast.lines.clone())
                    .style(style)
                    .block(block.padding(ratatui::widgets::Padding::horizontal(1))),
                rect,
            );
            y += height;
        }
    }
}

fn colors(t: &Theme, tone: Tone) -> (Color, Color) {
    match tone {
        Tone::Success => (t.success, t.toast_success_bg),
        Tone::Error => (t.error, t.toast_error_bg),
        Tone::Warning => (t.warning, t.toast_warning_bg),
        Tone::Info => (t.message, t.toast_info_bg),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;

    #[test]
    fn success_shows_the_command_result_and_duration() {
        let toast = Toast::finished(
            "jj squash",
            0,
            "\nWorking copy now at: nwyx 3f2e (empty)\n",
            Duration::from_millis(230),
            Some("u"),
        );
        assert_eq!(toast.tone, Tone::Success);
        assert!(toast.until.is_some());
        assert_eq!(
            toast.lines[0].to_string(),
            "✓ jj squash  → Working copy now at: nwy…  0.2s  u undo"
        );
    }

    #[test]
    fn an_error_stays_with_its_exit_code_and_two_output_lines() {
        let toast = Toast::finished(
            "git push origin main",
            1,
            "To origin\n ! [rejected] main -> main (non-fast-forward)\nerror: failed\n",
            Duration::from_millis(2100),
            None,
        );
        assert_eq!(toast.until, None);
        let text: Vec<String> = toast.lines.iter().map(|l| l.to_string()).collect();
        assert_eq!(
            text,
            [
                "✗ git push origin main  exit 1 · 2.1s",
                "  To origin",
                "  ! [rejected] main -> main (non-fast-forward)",
                "$ full output   ESC dismiss",
            ]
        );
    }

    #[test]
    fn expiry_keeps_sticky_toasts_and_reports_the_next_deadline() {
        let mut toasts = Toasts::default();
        toasts.push(Toast::sticky(Tone::Error, vec![]));
        toasts.push(Toast::line(Tone::Info, "hi"));
        let now = Instant::now();
        assert!(toasts.next_frame(now).unwrap() <= Duration::from_secs(3));
        toasts.expire(now + Duration::from_secs(4));
        assert_eq!(toasts.iter().count(), 1);
        assert_eq!(toasts.next_frame(now), None);
        toasts.handle_key(&KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(toasts.is_empty());
    }
}
