//! The help overlay: the keymaps of the buffer it was opened over, scrolled
//! like a pager.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::theme::Theme;
use crate::ui::command::Command;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::{KeyPress, Keymap};

pub struct Help {
    lines: Vec<Line<'static>>,
    /// Clamped to the content when drawn.
    scroll: usize,
}

impl Help {
    /// The buffer-local keymap (when there is one) above the global one,
    /// each binding with its command's name and description.
    pub fn new<C: Command>(t: &Theme, local: Option<&Keymap<C>>, global: &Keymap<C>) -> Self {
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
        Self { lines, scroll: 0 }
    }
}

impl Component for Help {
    /// Emitted by a key that closes it; it takes every other key.
    type Msg = ();

    fn handle_key(&mut self, key: &KeyPress) -> Handled<()> {
        let ctrl = key.mods.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::Char('?') => return Handled::Emit(()),
            KeyCode::Char('j') | KeyCode::Down => self.scroll += 1,
            KeyCode::Char('k') | KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Char('d') if ctrl => self.scroll += 10,
            KeyCode::Char('u') if ctrl => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::PageDown => self.scroll += 10,
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Home | KeyCode::Char('g') => self.scroll = 0,
            // Clamped down to the last line by draw.
            KeyCode::End | KeyCode::Char('G') => self.scroll = usize::MAX,
            _ => {}
        }
        Handled::Consumed
    }

    fn draw(&mut self, f: &mut Frame, screen: Rect, t: &Theme) {
        let lines = &self.lines;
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
        self.scroll = self.scroll.min(max_scroll);
        let title = if max_scroll > 0 {
            format!(
                " Help ({}-{}/{}) ",
                self.scroll + 1,
                (self.scroll + content_height).min(lines.len()),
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
            Paragraph::new(Text::from(lines.clone()))
                .block(block)
                .scroll((self.scroll as u16, 0)),
            area,
        );
    }
}
