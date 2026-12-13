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
        let hints = self.hints_at_point();
        let extras = MenuExtras {
            preview: self.menu_preview(),
            ..MenuExtras::default()
        };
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
                extras,
                hints,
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

    use std::sync::Arc;

    use super::App;
    use crate::git::app::command::{Command, Menu};
    use crate::git::app::tests::{app, goto, recv, status_app};
    use crate::git::types::StatusSnapshot;
    use crate::git::types::{BranchInfo, FileDiff, Hunk, LogEntry, RefDistance, StashInfo};
    use crate::ui::keymap::Keymaps;

    fn render(app: &mut App) -> TestBackend {
        render_at(app, 72, 22)
    }

    fn render_at(app: &mut App, width: u16, height: u16) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f, f.area())).unwrap();
        terminal.backend().clone()
    }

    fn lines(ls: &[&str]) -> Vec<String> {
        ls.iter().map(|s| s.to_string()).collect()
    }

    fn file(path: &str, hunks: Vec<Hunk>) -> FileDiff {
        FileDiff {
            path: path.into(),
            hunks,
            ..FileDiff::default()
        }
    }

    fn commit(hash: &str, refs: &str, subject: &str, author: &str, date: &str) -> LogEntry {
        LogEntry {
            hash: hash.into(),
            refs: refs.into(),
            subject: subject.into(),
            author: author.into(),
            date: date.into(),
            ..LogEntry::default()
        }
    }

    /// The repository the design canvas's status screen shows.
    fn canvas_snapshot() -> StatusSnapshot {
        let render_rs = file(
            "src/ui/render.rs",
            vec![Hunk {
                old_start: 322,
                new_start: 322,
                header: "@@ -322,7 +322,10 @@ fn draw_status_bar".into(),
                lines: lines(&[
                    "     let t = &app.theme;",
                    "     let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);",
                    "-    let left = vec![title_span(app)];",
                    "+    let mut left = vec![mode_pill(t, app.mode())];",
                    "+    left.push(Span::raw(\" \"));",
                    "+    left.extend(breadcrumbs(t, &app.panes));",
                    "     if let Some(busy) = &app.busy",
                    "         left.push(spinner(t, busy));",
                    "-    let x = 1;",
                    "-    let y = 2;",
                ]),
                ..Hunk::default()
            }],
        );
        let theme = file(
            "src/theme/tokyo_night.rs",
            vec![Hunk {
                old_start: 40,
                new_start: 40,
                header: "@@ -40,0 +40,6 @@".into(),
                lines: (0..6).map(|i| format!("+    role_{i}: blue,")).collect(),
                ..Hunk::default()
            }],
        );
        let chrome = FileDiff {
            is_new: true,
            ..file(
                "src/ui/chrome.rs",
                vec![Hunk {
                    old_start: 0,
                    new_start: 1,
                    header: "@@ -0,0 +1,142 @@".into(),
                    lines: (0..142).map(|i| format!("+line {i}")).collect(),
                    ..Hunk::default()
                }],
            )
        };
        StatusSnapshot {
            branch: BranchInfo {
                head: Some("main".into()),
                oid: Some("a1b2c3d".into()),
                upstream: Some("origin/main".into()),
                ahead: 2,
                ..Default::default()
            },
            head_summary: Some("a1b2c3d fix(render): keep margin column aligned".into()),
            untracked: vec!["docs/screenshots/".into()],
            unstaged: Arc::new(vec![render_rs, theme]),
            staged: Arc::new(vec![chrome]),
            stashes: vec![
                StashInfo {
                    index: 0,
                    message: "WIP on main: a1b2c3d fix".into(),
                },
                StashInfo {
                    index: 1,
                    message: "WIP on main: 9f8e7d6 feat".into(),
                },
            ],
            recent: vec![
                commit(
                    "a1b2c3d",
                    "HEAD -> refs/heads/main, refs/remotes/origin/main",
                    "fix(render): keep margin column aligned",
                    "sei40kr",
                    "2 hours ago",
                ),
                commit(
                    "9f8e7d6",
                    "",
                    "feat(search): smart-case incremental search",
                    "sei40kr",
                    "1 day ago",
                ),
                commit(
                    "4e5d6f7",
                    "",
                    "feat(picker): fuzzy matching via skim",
                    "ada",
                    "3 days ago",
                ),
            ],
            push: Some(RefDistance {
                name: "origin/main".into(),
                ahead: 2,
            }),
            tag: Some(RefDistance {
                name: "v0.1.0".into(),
                ahead: 14,
            }),
            ..Default::default()
        }
    }

    /// The canvas's status screen, point on an added line, folded as the
    /// canvas folds it.
    fn canvas_status(app: &mut App, rx: &crossbeam_channel::Receiver<crate::app::AppEvent>) {
        app.refresh();
        let ev = recv(rx);
        app.update(ev);
        for folded in ["tokyo_night.rs", "chrome.rs", "Stashes"] {
            goto(app, folded);
            let pane = &mut app.buffers.last_mut().unwrap().pane;
            pane.fold(crate::ui::command::FoldCmd::Toggle);
        }
        goto(app, "+    left.push");
    }

    #[test]
    fn status_buffer_as_the_canvas_draws_it() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        insta::assert_snapshot!(render_at(&mut app, 110, 34));
    }

    #[test]
    fn commit_sheet_as_the_canvas_draws_it() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        crate::git::app::tests::keys(&mut app, "c-a-s");
        insta::assert_snapshot!(render_at(&mut app, 110, 34));
    }

    #[test]
    fn hints_name_what_the_keys_do_at_point() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        let hint = |app: &App| -> Vec<String> {
            app.hints_at_point()
                .into_iter()
                .map(|(k, w)| format!("{k} {w}"))
                .collect()
        };
        assert_eq!(hint(&app), ["s stage line", "x discard hunk", "? help"]);
        goto(&mut app, "@@ -322,7");
        assert_eq!(hint(&app), ["s stage hunk", "x discard hunk", "? help"]);
        goto(&mut app, "chrome.rs");
        assert_eq!(hint(&app), ["u unstage", "? help"]);
        goto(&mut app, "9f8e7d6");
        assert_eq!(
            hint(&app),
            ["RET show", "A cherry-pick", "y s copy", "? help"]
        );
    }

    #[test]
    fn hints_follow_a_rebound_key() {
        let (mut app, fake, rx) = app();
        let mut keymaps = Keymaps {
            global: Default::default(),
            local: Default::default(),
        };
        keymaps.global.bind("C-x s", Command::Stage);
        app.keymaps = keymaps;
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        let hints = app.hints_at_point();
        assert_eq!(hints, [("C-x s".to_string(), "stage line".to_string())]);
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
