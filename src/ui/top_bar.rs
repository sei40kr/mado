//! The session's top bar, built each frame from what it borrows.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::theme::Theme;
use crate::ui::component::Component;
use crate::ui::render::sanitize_line;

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

impl Component for TopBar<'_> {
    type Msg = ();

    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);
        let badge = Style::new().bg(t.badge_bg).fg(t.badge_fg);
        let mut right = vec![Span::raw("backend ").dim()];
        // The operation goes first when the bar is too narrow for it.
        if let Some(op) = &self.op
            && area.width >= 100
        {
            let mut spans = vec![Span::raw("op ").dim()];
            spans.extend(op.spans.iter().cloned());
            spans.push(Span::raw("   "));
            right.splice(0..0, spans);
        }
        for seg in &self.backends {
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
        if let Some(key) = &self.switch_key {
            right.push(Span::raw(format!("  {key} ")).dim());
        } else {
            right.push(Span::raw(" "));
        }
        let right = Line::from(right);
        let right_width = (right.width() as u16).min(area.width);
        let left_width = area.width - right_width;

        let mut tail = Vec::new();
        if self.colocated {
            tail.push(Span::styled(" colocated ", badge));
            tail.push(Span::raw("  "));
        }
        tail.push(Span::raw(self.title.to_string()));
        let fixed = " mado".len() + 4 + tail.iter().map(Span::width).sum::<usize>() + 1;
        let repo = keep_tail(self.repo, (left_width as usize).saturating_sub(fixed));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_tail_cuts_the_front() {
        assert_eq!(keep_tail("~/src/mado", 20), "~/src/mado");
        assert_eq!(keep_tail("/tmp/a/b/colo", 6), "…/colo");
        assert_eq!(keep_tail("abc", 0), "…");
    }
}
