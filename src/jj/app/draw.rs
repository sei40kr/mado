//! Hand the kernel this frame's state to draw.

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::ui::render::{self, MenuExtras, Pill, Screen, help_lines};

use super::{App, BufferKind};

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
        let pane = self.buffers.last_mut().map(|b| &mut b.pane);
        render::draw(
            f,
            area,
            Screen {
                theme: &self.theme,
                scrolloff: self.scrolloff,
                pill: Pill {
                    backend: "JJ",
                    color: self.theme.pill_jj,
                    buffer: &buffer,
                },
                pane,
                search: self.search.query.as_deref(),
                pending: &self.pending,
                which_key,
                input: self.input.as_ref().map(|i| &i.state),
                transient: self.transient.as_deref(),
                behind: self.behind.as_deref().or(self.transient.as_deref()),
                gating: None,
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
    use std::sync::Arc;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use crate::app::AppEvent;
    use crate::jj::app::build::tests::rev;
    use crate::jj::app::tests::app;
    use crate::jj::op::RepoPath;
    use crate::jj::types::{FileDiff, Hunk, LogRow, StatusSnapshot};

    use super::App;

    /// A status buffer with one modified file and a two-revision log.
    fn status_app() -> App {
        let (mut app, _fake, rx) = app();
        let mut wc = rev("wcchange", "wip");
        wc.graph = "@  ".into();
        wc.is_working_copy = true;
        let parent = rev("parent", "first change");
        let mut file = FileDiff::new(RepoPath::parse("a.txt").unwrap());
        file.hunks.push(Hunk {
            old_start: 1,
            old_count: 1,
            new_start: 1,
            new_count: 2,
            header: "@@ -1,1 +1,2 @@".into(),
            lines: vec![" hello".into(), "+world".into()],
        });
        let snapshot = StatusSnapshot {
            working_copy: Some(wc.clone()),
            parents: vec![parent.clone()],
            diff: Arc::new(vec![file]),
            log: vec![LogRow::Rev(wc), LogRow::Rev(parent)],
            ..StatusSnapshot::default()
        };
        app.refresh();
        // The fake's own (empty) snapshot read; replace it with ours.
        let AppEvent::Jj(super::super::Event::SnapshotReady { generation, .. }) =
            rx.recv().unwrap()
        else {
            panic!("expected the snapshot read");
        };
        app.on_snapshot(generation, Ok(snapshot));
        app
    }

    fn render(app: &mut App) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(72, 18)).unwrap();
        terminal.draw(|f| app.draw(f, f.area())).unwrap();
        terminal.backend().clone()
    }

    #[test]
    fn status_buffer() {
        insta::assert_snapshot!(render(&mut status_app()));
    }

    #[test]
    fn log_transient_over_the_status_buffer() {
        let mut app = status_app();
        app.open_transient(crate::jj::app::command::Menu::Log);
        insta::assert_snapshot!(render(&mut app));
    }
}
