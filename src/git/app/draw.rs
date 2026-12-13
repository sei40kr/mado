//! Hand the kernel this frame's state to draw.

use ratatui::Frame;

use crate::ui::render::{self, Screen, help_lines};

use super::App;

impl App {
    pub fn draw(&mut self, f: &mut Frame) {
        let help = self.show_help.then(|| {
            let local = self
                .buffers
                .last()
                .and_then(|b| self.keymaps.local.get(&b.kind));
            help_lines(&self.theme, local, &self.keymaps.global)
        });
        let which_key = if self.pending.is_empty() {
            Vec::new()
        } else {
            self.which_key_candidates()
        };
        let (title, pane) = match self.buffers.last_mut() {
            Some(b) => (b.title.as_str(), Some(&mut b.pane)),
            None => ("", None),
        };
        render::draw(
            f,
            Screen {
                theme: &self.theme,
                scrolloff: self.scrolloff,
                title,
                pane,
                search: self.search.query.as_deref(),
                pending: &self.pending,
                which_key,
                input: self.input.as_ref().map(|i| &i.state),
                transient: self.transient.as_deref(),
                confirm: self.confirm.as_ref().map(|c| c.prompt.as_str()),
                busy: self.busy.as_deref(),
                message: self.message.as_deref(),
                help: help.map(|lines| (lines, &mut self.help_scroll)),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::App;
    use crate::git::app::command::Menu;
    use crate::git::app::tests::status_app;

    fn render(app: &mut App) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(72, 22)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        terminal.backend().clone()
    }

    #[test]
    fn status_buffer() {
        insta::assert_snapshot!(render(&mut status_app().0));
    }

    #[test]
    fn commit_transient_over_the_status_buffer() {
        let mut app = status_app().0;
        app.open_transient(Menu::Commit);
        insta::assert_snapshot!(render(&mut app));
    }
}
