//! Hand the kernel this frame's state to draw.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

use crate::jj::app::build;
use crate::jj::app::command::{Command, Menu};
use crate::jj::app::section::{Group, SectionValue};
use crate::jj::types::DiffArea;
use crate::ui::command::{FoldCmd, Shared};
use crate::ui::render::{self, Dialog, Pill, Screen, help_lines};

use super::{App, BufferKind};

/// Columns of an operation's description in the top bar.
const OP_DESCRIPTION_WIDTH: usize = 32;

impl App {
    /// The operation the repository is at, for the top bar: its id, what
    /// it did and how long ago.
    pub fn top_bar_op(&self) -> Option<Line<'static>> {
        let op = self.snapshot.as_ref()?.operation.as_ref()?;
        let t = &self.theme;
        let mut description: String = op.description.chars().take(OP_DESCRIPTION_WIDTH).collect();
        if description.len() < op.description.len() {
            description.pop();
            description.push('…');
        }
        let mut spans = build::op_id_spans(t, op.id.as_str()).to_vec();
        spans.push(Span::styled(
            format!(" {description} · {}", build::short_age(&op.time)),
            Style::new().dim(),
        ));
        Some(Line::from(spans))
    }

    /// The key bound to `cmd` in the buffer in front, for hints.
    pub(super) fn key_for(&self, cmd: Command) -> Option<String> {
        let kind = self.buffers.last().map_or(BufferKind::Status, |b| b.kind);
        self.key_in(kind, cmd)
    }

    /// The key bound to `cmd` in a buffer of `kind`.
    pub(super) fn key_in(&self, kind: BufferKind, cmd: Command) -> Option<String> {
        self.keymaps
            .local
            .get(&kind)
            .and_then(|m| m.keys_for(cmd))
            .or_else(|| self.keymaps.global.keys_for(cmd))
    }

    /// What the keys do at point, for the bottom bar.
    fn hints(&self) -> Vec<(String, String)> {
        let Some(buf) = self.buffers.last() else {
            return Vec::new();
        };
        let fold = buf
            .pane
            .section_at_cursor()
            .filter(|s| s.is_foldable())
            .map(|s| {
                let what = if s.collapsed { "expand" } else { "collapse" };
                (Command::Shared(Shared::Fold(FoldCmd::Toggle)), what)
            });
        let visit = (Command::Shared(Shared::Visit), "show");
        let undo = (Command::Undo, "undo");
        let wanted: Vec<(Command, &str)> = match (buf.kind, buf.pane.value_at_cursor()) {
            (BufferKind::OpLog, SectionValue::Operation { .. }) => vec![
                (Command::OpRestore, "restore"),
                visit,
                undo,
                (Command::Redo, "redo"),
            ],
            (BufferKind::Log, SectionValue::Revision { .. }) => fold
                .into_iter()
                .chain([
                    visit,
                    (Command::Edit, "edit"),
                    (Command::Transient(Menu::Rebase), "rebase"),
                ])
                .collect(),
            (_, SectionValue::Revision { .. }) => vec![
                (Command::Edit, "edit"),
                (Command::Transient(Menu::Squash), "squash"),
                (Command::Transient(Menu::Rebase), "rebase"),
                (Command::AbandonOrRestore, "abandon"),
                undo,
            ],
            (
                _,
                SectionValue::File {
                    area: DiffArea::WorkingCopy,
                    ..
                }
                | SectionValue::Hunk {
                    area: DiffArea::WorkingCopy,
                    ..
                }
                | SectionValue::Group(Group::Changes),
            ) => fold
                .into_iter()
                .chain([
                    (Command::AbandonOrRestore, "restore"),
                    (Command::Transient(Menu::Squash), "squash"),
                    (Command::Transient(Menu::Describe), "describe"),
                ])
                .collect(),
            _ => fold
                .into_iter()
                .chain([(Command::Shared(Shared::Help), "help")])
                .collect(),
        };
        wanted
            .into_iter()
            .filter_map(|(cmd, what)| Some((self.key_for(cmd)?, what.to_string())))
            .collect()
    }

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
        let hints = self.hints();
        let extras = self.rebase_extras().unwrap_or_default();
        let pane = self.buffers.last_mut().map(|b| &mut b.pane);
        render::draw(
            f,
            area,
            Screen {
                theme: &self.theme,
                scrolloff: self.scrolloff,
                wrap: self.wrap,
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
                extras,
                hints,
                confirm: self.confirm.as_ref().map(|c| Dialog {
                    title: &c.prompt,
                    lost: &c.lost,
                }),
                busy: self.busy.as_deref(),
                message: self.message.as_deref(),
                help: help.map(|lines| (lines, &mut self.help_scroll)),
            },
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use crate::app::AppEvent;
    use crate::jj::app::build::tests::rev;
    use crate::jj::app::section::SectionValue;
    use crate::jj::app::tests::app;
    use crate::jj::fake::FakeJj;
    use crate::jj::op::{BookmarkRef, ChangeId, CommitId, RepoPath, TagName};
    use crate::jj::types::{FileDiff, Hunk, LogRow, RevEntry, StatusSnapshot};
    use crate::theme::Theme;

    use super::App;

    /// A revision as the canvas draws it: two-letter unique prefixes.
    pub(crate) fn canvas_rev(
        graph: &str,
        change: &str,
        commit: &str,
        subject: &str,
        date: &str,
    ) -> RevEntry {
        RevEntry {
            graph: graph.into(),
            change_id: ChangeId::parse(change).unwrap(),
            commit_id: CommitId::parse(commit).unwrap(),
            change_id_prefix_len: 2,
            commit_id_prefix_len: 2,
            author: "sei40kr".into(),
            date: date.into(),
            ..rev(change, subject)
        }
    }

    fn file(path: &str, added: usize, removed: usize) -> FileDiff {
        let mut f = FileDiff::new(RepoPath::parse(path).unwrap());
        f.is_new = removed == 0;
        f.is_deleted = added == 0;
        let lines = (0..removed)
            .map(|i| format!("-old {i}"))
            .chain((0..added).map(|i| format!("+new {i}")))
            .collect();
        f.hunks.push(Hunk {
            old_start: 1,
            old_count: removed as u32,
            new_start: 1,
            new_count: added as u32,
            header: format!("@@ -1,{removed} +1,{added} @@ fn draw"),
            lines,
        });
        f
    }

    /// The repository the design canvas shows: a conflict, three changed
    /// files, and a log with a side branch, bookmarks and a tag.
    pub(crate) fn canvas_snapshot() -> StatusSnapshot {
        let mut wc = canvas_rev("@  ", "kpqxywon", "3f2e1a9b", "", "now");
        wc.is_working_copy = true;
        let mut main = canvas_rev(
            "◆  ",
            "zzmnrlox",
            "8d7c6b5a",
            "feat: transient menus",
            "1 day ago",
        );
        main.is_immutable = true;
        main.bookmarks = vec![BookmarkRef::parse("main").unwrap()];
        let mut parent = main.clone();
        parent.graph.clear();
        main.bookmarks
            .push(BookmarkRef::parse("main@origin").unwrap());
        let mut conflicted = canvas_rev(
            "×  ",
            "vruxwmqv",
            "e1f2a3b4",
            "refactor(theme): split roles",
            "2 hours ago",
        );
        conflicted.has_conflict = true;
        let mut side = canvas_rev(
            "│ ○  ",
            "wsmtpqzk",
            "6b5c4d3e",
            "feat(ui): bottom-sheet transient",
            "3 hours ago",
        );
        side.bookmarks = vec![BookmarkRef::parse("sheet-ui").unwrap()];
        let mut older = canvas_rev(
            "◆  ",
            "qlnswmto",
            "910a1b2c",
            "feat(op): restore from the operation log",
            "3 days ago",
        );
        older.is_immutable = true;
        older.author = "ada".into();
        let mut release = canvas_rev(
            "◆  ",
            "rrkuyxpv",
            "554e3d2c",
            "release: v0.1.0",
            "1 week ago",
        );
        release.is_immutable = true;
        release.tags = "v0.1.0".into();
        let point = canvas_rev(
            "○  ",
            "ytoqrzxn",
            "a7b8c9d0",
            "feat(ui): mode pill and breadcrumbs",
            "1 hour ago",
        );
        StatusSnapshot {
            working_copy: Some(RevEntry {
                graph: String::new(),
                ..wc.clone()
            }),
            parents: vec![parent],
            conflicts: vec![(
                RepoPath::parse("src/jj/parse.rs").unwrap(),
                "2-sided conflict".into(),
            )],
            diff: Arc::new(vec![
                FileDiff {
                    is_new: false,
                    is_deleted: false,
                    ..file("src/ui/render.rs", 9, 3)
                },
                file("src/ui/chrome.rs", 142, 0),
                file("src/ui/old_bar.rs", 0, 40),
            ]),
            log: vec![
                LogRow::Rev(wc),
                LogRow::Rev(point),
                LogRow::Rev(conflicted),
                LogRow::Rev(side),
                LogRow::Graph("├─╯".into()),
                LogRow::Rev(main),
                LogRow::Rev(older),
                LogRow::Rev(release),
                LogRow::Graph("~  (elided revisions)".into()),
            ],
            bookmarks: ["main", "main@origin", "sheet-ui"]
                .map(|b| BookmarkRef::parse(b).unwrap())
                .to_vec(),
            tags: vec![TagName::parse("v0.1.0").unwrap()],
            ..StatusSnapshot::default()
        }
    }

    type Parts = (App, Arc<FakeJj>, crossbeam_channel::Receiver<AppEvent>);

    /// The status buffer of `snapshot`, in the tokyo-night theme, with the
    /// fake under it and the channel its workers report on.
    pub(crate) fn status_parts(snapshot: StatusSnapshot) -> Parts {
        status_parts_in(Theme::preset("tokyo-night").unwrap(), snapshot)
    }

    fn status_parts_in(theme: Theme, snapshot: StatusSnapshot) -> Parts {
        let (mut app, fake, rx) = app();
        app.theme = theme;
        app.refresh();
        // The fake's own (empty) snapshot read; replace it with ours.
        let AppEvent::Jj(super::super::Event::SnapshotReady { generation, .. }) =
            rx.recv().unwrap()
        else {
            panic!("expected the snapshot read");
        };
        app.on_snapshot(generation, Ok(snapshot));
        (app, fake, rx)
    }

    pub(crate) fn status_app_of(snapshot: StatusSnapshot) -> App {
        status_parts(snapshot).0
    }

    /// The canvas's status buffer, point on the revision below `@`.
    pub(crate) fn canvas_parts() -> Parts {
        let (mut app, fake, rx) = status_parts(canvas_snapshot());
        let pane = &mut app.buffers[0].pane;
        assert!(pane.seek(|v| matches!(
            v,
            SectionValue::Revision { change_id, .. } if change_id.as_str() == "ytoqrzxn"
        )));
        (app, fake, rx)
    }

    pub(crate) fn canvas_app() -> App {
        canvas_parts().0
    }

    pub(crate) fn render_at(app: &mut App, width: u16, height: u16) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f, f.area())).unwrap();
        terminal.backend().clone()
    }

    #[test]
    fn status_buffer() {
        insta::assert_snapshot!(render_at(&mut canvas_app(), 120, 32));
    }

    #[test]
    fn status_buffer_with_the_image_graph() {
        let mut theme = Theme::preset("tokyo-night").unwrap();
        theme.graph_image = true;
        let (mut app, _, _) = status_parts_in(theme, canvas_snapshot());
        let backend = render_at(&mut app, 120, 24);
        insta::assert_snapshot!(crate::ui::graph_image::screen(backend.buffer()));
    }

    #[test]
    fn the_top_bar_names_the_current_operation() {
        use crate::app::tests::{colocated, render, session};
        use crate::jj::op::OperationId;
        use crate::jj::types::OpEntry;
        let mut snapshot = canvas_snapshot();
        snapshot.operation = Some(OpEntry {
            graph: String::new(),
            id: OperationId::parse("3f9a1c2b4d5e").unwrap(),
            description: "snapshot working copy".into(),
            time: "12 seconds ago".into(),
            is_current: true,
        });
        let backend = crate::app::Backend::Jj(status_app_of(snapshot));
        insta::assert_snapshot!(render(&mut session(colocated(), backend), 120, 6));
    }

    #[test]
    fn abandoning_asks_in_a_dialog_naming_the_revision() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = canvas_app();
        app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        insta::assert_snapshot!(render_at(&mut app, 120, 32));
    }

    #[test]
    fn status_hints_follow_point() {
        let mut app = canvas_app();
        let keys = |app: &App| -> Vec<String> { app.hints().into_iter().map(|(k, _)| k).collect() };
        assert_eq!(keys(&app), ["e", "s", "r", "x", "u"]);
        app.buffers[0]
            .pane
            .seek(|v| matches!(v, SectionValue::File { .. }));
        assert_eq!(keys(&app), ["TAB", "x", "s", "c"]);
        assert_eq!(app.hints()[0].1, "expand");
        assert_eq!(
            app.buffers[0].pane.crumbs(),
            ["Working copy changes", "render.rs"]
        );
    }

    #[test]
    fn an_open_file_shows_its_hunks() {
        let mut app = status_app_of(canvas_snapshot());
        let pane = &mut app.buffers[0].pane;
        pane.seek(|v| matches!(v, SectionValue::File { .. }));
        pane.toggle_at_cursor();
        pane.move_cursor(3);
        insta::assert_snapshot!(render_at(&mut app, 100, 24));
    }

    #[test]
    fn an_open_file_wraps_its_long_lines() {
        let mut render_rs = file("src/ui/render.rs", 1, 1);
        render_rs.is_new = false;
        render_rs.is_deleted = false;
        render_rs.hunks[0].lines = vec![
            "-    let left = vec![title_span(app), Span::raw(\" \"), breadcrumbs(t, &app.panes)];"
                .into(),
            "+    let mut left = vec![mode_pill(t, app.mode()), Span::raw(\" \"), \
             breadcrumbs(t, &app.panes, app.focused_section())];"
                .into(),
        ];
        let mut app = status_app_of(StatusSnapshot {
            diff: Arc::new(vec![render_rs]),
            ..canvas_snapshot()
        });
        app.wrap = true;
        let pane = &mut app.buffers[0].pane;
        pane.seek(|v| matches!(v, SectionValue::File { .. }));
        pane.toggle_at_cursor();
        insta::assert_snapshot!(render_at(&mut app, 64, 24));
    }

    #[test]
    fn log_transient_over_the_status_buffer() {
        let mut app = canvas_app();
        app.open_transient(crate::jj::app::command::Menu::Log);
        insta::assert_snapshot!(render_at(&mut app, 100, 30));
    }
}
