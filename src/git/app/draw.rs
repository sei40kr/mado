//! Hand the kernel this frame's state to draw.

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::ui::render::{self, MenuExtras, Pill, Screen, help_lines};

use super::menu::TransientAction;
use super::{App, BufferKind, guard};

impl App {
    /// The buffer in front's title, for the top bar.
    pub fn title(&self) -> &str {
        self.buffers.last().map_or("", |b| b.title.as_str())
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect) {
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
        let kind = self.buffers.last().map_or(BufferKind::Status, |b| b.kind);
        let buffer = kind.mode_name();
        let conflicted = self.conflicted();
        let colocated = self.colocated.as_ref();
        let gate = move |a: &TransientAction| guard::gate(colocated, conflicted, a);
        let pane = self.buffers.last_mut().map(|b| &mut b.pane);
        render::draw(
            f,
            area,
            Screen {
                theme: &self.theme,
                scrolloff: self.scrolloff,
                pill: Pill {
                    backend: "GIT",
                    color: self.theme.pill_git,
                    buffer: &buffer,
                },
                pane,
                search: self.search.query.as_deref(),
                pending: &self.pending,
                which_key,
                input: self.input.as_ref().map(|i| &i.state),
                transient: self.transient.as_deref(),
                behind: self.behind.as_deref().or(self.transient.as_deref()),
                gating: guard::gating(colocated, &gate),
                extras: MenuExtras::default(),
                hints: Vec::new(),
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
        terminal.draw(|f| app.draw(f, f.area())).unwrap();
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
