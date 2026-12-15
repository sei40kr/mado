//! A destructive action's question: a dialog in the middle of the screen
//! that names what will be lost. `y` or RET answers yes, any other key no.

use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};

use crate::theme::Theme;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::KeyPress;
use crate::ui::sheet::key_hint;

/// Lines of what will be lost the dialog lists; past them it counts the
/// rest.
const LOST_SHOWN: usize = 8;

/// The question, and the backend's action `P` a yes runs.
pub struct Confirm<P> {
    /// "Discard changes to src/main.rs?": the action's verb first.
    pub prompt: String,
    /// What will be lost, a line each.
    pub lost: Vec<String>,
    pub action: P,
}

pub enum Answer {
    Yes,
    No,
}

impl<P> Confirm<P> {
    /// The keys that answer, and what each does.
    pub fn keys(&self) -> [(String, String); 2] {
        let verb = self.prompt.split_whitespace().next().unwrap_or("yes");
        [
            ("y RET".into(), verb.to_lowercase()),
            ("any other key".into(), "cancel".into()),
        ]
    }
}

impl<P> Component for Confirm<P> {
    /// Every key answers.
    type Msg = Answer;

    fn handle_key(&mut self, key: &KeyPress) -> Handled<Answer> {
        Handled::Emit(match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => Answer::Yes,
            _ => Answer::No,
        })
    }

    /// The dialog in the middle of `area`, which it dims: the question,
    /// what will be lost, and the keys that answer.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        f.buffer_mut()
            .set_style(area, Style::new().add_modifier(Modifier::DIM));
        let mut lines = vec![
            Line::from(Span::styled(
                self.prompt.clone(),
                Style::new().fg(t.error).bold(),
            )),
            Line::default(),
        ];
        let shown = if self.lost.len() > LOST_SHOWN {
            LOST_SHOWN - 1
        } else {
            self.lost.len()
        };
        lines.extend(self.lost[..shown].iter().map(|l| Line::from(l.clone())));
        if shown < self.lost.len() {
            let more = format!("… {} more", self.lost.len() - shown);
            lines.push(Line::from(Span::styled(more, Style::new().dim())));
        }
        if !self.lost.is_empty() {
            lines.push(Line::default());
        }
        let [yes, no] = self.keys();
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
}
