//! Hand the kernel this frame's state to draw.

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::ui::render::{self, Dialog, MenuExtras, Pill, Screen, help_lines};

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
                wrap: self.wrap,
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
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use std::sync::Arc;

    use super::App;
    use crate::app::AppEvent;
    use crate::git::app::command::{Command, Menu};
    use crate::git::app::tests::{app, goto, recv, status_app};
    use crate::git::fake::FakeGit;
    use crate::git::types::StatusSnapshot;
    use crate::git::types::{BranchInfo, FileDiff, Hunk, LogEntry, RefDistance, StashInfo};
    use crate::ui::keymap::Keymaps;
    use crossbeam_channel::Receiver;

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
    fn discarding_a_hunk_asks_in_a_dialog_naming_what_is_lost() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        goto(&mut app, "@@ -322");
        crate::git::app::tests::keys(&mut app, "x");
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

    /// The history the design canvas's log screen shows: two side branches
    /// merged into main, one after the other.
    fn canvas_log() -> Vec<LogEntry> {
        let row =
            |hash: &str, refs: &str, subject: &str, author: &str, date: &str, parents: &[&str]| {
                LogEntry {
                    parents: parents.iter().map(|p| p.to_string()).collect(),
                    ..commit(hash, refs, subject, author, date)
                }
            };
        let me = "sei40kr";
        vec![
            row(
                "a1b2c3d",
                "HEAD -> refs/heads/main, refs/remotes/origin/main",
                "fix(render): keep margin column aligned",
                me,
                "2 hours ago",
                &["9f8e7d6"],
            ),
            row(
                "9f8e7d6",
                "",
                "feat(search): smart-case incremental search",
                me,
                "1 day ago",
                &["8e7d6c5"],
            ),
            row(
                "8e7d6c5",
                "",
                "docs: describe the flattening cache",
                me,
                "1 day ago",
                &["77c1e20"],
            ),
            row(
                "77c1e20",
                "",
                "Merge branch 'feat/picker'",
                me,
                "2 days ago",
                &["2b3c4d5", "4e5d6f7"],
            ),
            row(
                "4e5d6f7",
                "",
                "feat(picker): fuzzy matching via skim",
                "ada",
                "3 days ago",
                &["3c4d5e6"],
            ),
            row(
                "3c4d5e6",
                "",
                "feat(picker): strict picker for tags",
                "ada",
                "3 days ago",
                &["1a2b3c4"],
            ),
            row(
                "2b3c4d5",
                "",
                "chore: bump ratatui to 0.30",
                me,
                "4 days ago",
                &["1a2b3c4"],
            ),
            row(
                "1a2b3c4",
                "tag: refs/tags/v0.1.0",
                "release: v0.1.0",
                me,
                "1 week ago",
                &["0f1e2d3"],
            ),
            row(
                "0f1e2d3",
                "",
                "feat(transient): data-driven engine",
                me,
                "1 week ago",
                &["e0d1c2b"],
            ),
            row(
                "e0d1c2b",
                "",
                "feat(status): line-level staging",
                me,
                "2 weeks ago",
                &["d9c8b7a"],
            ),
            row(
                "d9c8b7a",
                "",
                "test: roundtrip the patch builder against git",
                me,
                "2 weeks ago",
                &["c8b7a69"],
            ),
            row(
                "c8b7a69",
                "",
                "Merge branch 'refs-buffer'",
                me,
                "2 weeks ago",
                &["a695847", "b7a6958"],
            ),
            row(
                "b7a6958",
                "",
                "feat(refs): show upstream tracking state",
                "ada",
                "3 weeks ago",
                &["a695847"],
            ),
            row("a695847", "", "init", me, "1 month ago", &[]),
        ]
    }

    #[test]
    fn log_as_the_canvas_draws_it() {
        use crate::git::types::{CommitDetails, FileStat};
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        fake.set_log(canvas_log());
        let stat = |path: &str, added, removed| FileStat {
            path: path.into(),
            added,
            removed,
        };
        fake.set_details(CommitDetails {
            author: "ada <ada@example.com>".into(),
            date: "2026-12-11 14:02 +0900".into(),
            files: vec![
                stat("src/ui/input.rs", 48, 12),
                stat("src/ui/render.rs", 9, 2),
                stat("Cargo.toml", 1, 0),
            ],
        });
        crate::git::app::tests::keys(&mut app, "ll");
        let ev = recv(&rx);
        app.update(ev);
        goto(&mut app, "4e5d6f7");
        assert!(
            app.hints_at_point()
                .contains(&("TAB".into(), "expand".into())),
            "{:?}",
            app.hints_at_point()
        );

        // The first TAB reads the details through the port, then opens.
        app.on_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let ev = recv(&rx);
        app.update(ev);

        insta::assert_snapshot!(render_at(&mut app, 110, 26));
        assert!(
            app.hints_at_point()
                .contains(&("TAB".into(), "collapse".into()))
        );
    }

    #[test]
    fn log_with_the_image_graph() {
        use crate::git::types::{CommitDetails, FileStat};
        use crate::ui::graph_image;
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (mut app, fake, rx) = app();
        app.theme.graph_image = true;
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        fake.set_log(canvas_log());
        fake.set_details(CommitDetails {
            author: "ada <ada@example.com>".into(),
            date: "2026-12-11 14:02 +0900".into(),
            files: vec![FileStat {
                path: "src/ui/input.rs".into(),
                added: 48,
                removed: 12,
            }],
        });
        crate::git::app::tests::keys(&mut app, "ll");
        let ev = recv(&rx);
        app.update(ev);
        goto(&mut app, "4e5d6f7");
        app.on_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let ev = recv(&rx);
        app.update(ev);

        let backend = render_at(&mut app, 110, 18);
        insta::assert_snapshot!(graph_image::screen(backend.buffer()));
        // The section gutter stays blank beside an image graph: the marker
        // shows the commit.
        let buf = backend.buffer();
        let gutter = app.theme.glyphs.gutter.to_string();
        assert!((0..buf.area.height).all(|y| buf[(0, y)].symbol() != gutter));
        // The cursor bar paints the commit's text, never its graph, the
        // blank and marker after it or the gutter left of it.
        let row = |y| (0..9).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let y = (0..buf.area.height)
            .find(|&y| row(y).ends_with(" 4"))
            .expect("the commit at point");
        assert!(buf[(1, y)].symbol().starts_with(graph_image::PLACEHOLDER));
        assert_eq!(buf[(5, y)].symbol(), " ");
        assert_eq!(buf[(6, y)].symbol(), app.theme.glyphs.gutter.to_string());
        for x in [0, 1, 5, 6] {
            assert_eq!(buf[(x, y)].bg, ratatui::style::Color::Reset, "column {x}");
        }
        assert_eq!(buf[(8, y)].bg, app.theme.cursor_bg);
    }

    #[test]
    fn search_as_the_canvas_draws_it() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        goto(&mut app, "Head");
        crate::git::app::tests::keys(&mut app, "/left");
        insta::assert_snapshot!(render_at(&mut app, 110, 34));
    }

    /// The refs the design canvas's checkout picker lists.
    fn canvas_refs() -> Vec<crate::git::types::RefEntry> {
        use crate::git::types::{RefEntry, RefKind};
        let branch = |kind, name: &str, upstream: &str, track: &str, date: &str| RefEntry {
            kind,
            name: name.into(),
            upstream: upstream.into(),
            track: track.into(),
            date: date.into(),
            hash: String::new(),
            subject: String::new(),
            is_head: false,
        };
        use RefKind::{LocalBranch, RemoteBranch, Tag};
        vec![
            branch(LocalBranch, "feat/pick-ui", "", "", "5 days ago"),
            branch(
                LocalBranch,
                "feat/picker",
                "origin/feat/picker",
                "[ahead 1]",
                "3 days ago",
            ),
            branch(
                LocalBranch,
                "main",
                "origin/main",
                "[ahead 2]",
                "2 hours ago",
            ),
            branch(RemoteBranch, "origin/feat/picker", "", "", "3 days ago"),
            branch(
                RemoteBranch,
                "origin/fix/perf-picker",
                "",
                "",
                "2 weeks ago",
            ),
            branch(RemoteBranch, "origin/main", "", "", "1 day ago"),
            branch(Tag, "v0.1.0", "", "", "1 week ago"),
        ]
    }

    #[test]
    fn checkout_picker_as_the_canvas_draws_it() {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        fake.set_refs(canvas_refs());
        goto(&mut app, "9f8e7d6");
        crate::git::app::tests::keys(&mut app, "bbfepi");
        insta::assert_snapshot!(render_at(&mut app, 80, 30));
    }

    #[test]
    fn new_branch_prompt_as_the_canvas_draws_it() {
        use crate::git::op::{Rev, RevQuery};
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (mut app, fake, rx) = app();
        fake.set_snapshot(canvas_snapshot());
        canvas_status(&mut app, &rx);
        fake.set_refs(canvas_refs());
        fake.set_rev(RevQuery::Short(Rev::parse("main").unwrap()), "a1b2c3d");
        crate::git::app::tests::keys(&mut app, "bcmain");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.input.as_ref().unwrap().state.text.is_empty());
        let placeholder = render_at(&mut app, 80, 30);
        assert!(format!("{placeholder:?}").contains("feat/search-ui"));
        crate::git::app::tests::keys(&mut app, "feat/search-ui");
        insta::assert_snapshot!(render_at(&mut app, 80, 30));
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

    /// The added line of `long_lines`, wider than the screen.
    const LONG_ADDED: &str = "+    let mut left = vec![mode_pill(t, app.mode()), \
                              Span::raw(\" \"), breadcrumbs(t, &app.panes, app.focused_section())];";

    /// A hunk with a context, a removed and an added line wider than 64
    /// columns, after `lead` short context lines.
    fn long_lines(lead: usize) -> StatusSnapshot {
        let mut body: Vec<String> = (0..lead).map(|i| format!("     let v{i} = {i};")).collect();
        body.extend(lines(&[
            "     let base = Style::new().bg(t.bar_bg).fg(t.bar_fg).add_modifier(Modifier::BOLD);",
            "-    let left = vec![title_span(app), Span::raw(\" \"), breadcrumbs(t, &app.panes)];",
            LONG_ADDED,
            "+    left.push(Span::raw(\" \"));",
            "     if let Some(busy) = &app.busy {",
        ]));
        StatusSnapshot {
            branch: BranchInfo {
                head: Some("main".into()),
                oid: Some("a1b2c3d".into()),
                ..Default::default()
            },
            head_summary: Some("a1b2c3d fix(render): keep margin column aligned".into()),
            unstaged: Arc::new(vec![file(
                "src/ui/render.rs",
                vec![Hunk {
                    old_start: 322,
                    new_start: 322,
                    header: "@@ -322,7 +322,8 @@ fn draw_status_bar".into(),
                    lines: body,
                    ..Hunk::default()
                }],
            )]),
            ..Default::default()
        }
    }

    /// The status buffer of `long_lines(lead)`, point on the long added
    /// line, diff lines wrapped or not.
    fn long_status(lead: usize, wrap: bool) -> (App, Arc<FakeGit>, Receiver<AppEvent>) {
        let (mut app, fake, rx) = app();
        fake.set_snapshot(long_lines(lead));
        app.refresh();
        let ev = recv(&rx);
        app.update(ev);
        app.wrap = wrap;
        goto(&mut app, "+    let mut left");
        (app, fake, rx)
    }

    #[test]
    fn long_diff_lines_are_cut_with_a_mark_when_wrap_is_off() {
        insta::assert_snapshot!(render_at(&mut long_status(0, false).0, 64, 16));
    }

    #[test]
    fn long_diff_lines_wrap_under_a_hanging_indent_when_wrap_is_on() {
        insta::assert_snapshot!(render_at(&mut long_status(0, true).0, 64, 16));
    }

    #[test]
    fn a_wrapped_line_at_point_near_the_bottom_shows_whole() {
        let mut app = long_status(12, true).0;
        let screen = render_at(&mut app, 64, 16);
        let text: String = screen
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        // The added line's last row, and the scrolloff line under it.
        assert!(text.contains("focused_section())];"), "{screen}");
        assert!(text.contains("left.push"), "{screen}");
        insta::assert_snapshot!(screen);
    }

    #[test]
    fn wrap_leaves_a_screen_without_long_lines_alone() {
        let (mut app, ..) = status_app();
        let off = render(&mut app);
        app.wrap = true;
        assert_eq!(render(&mut app), off);
    }

    #[test]
    fn s_on_a_wrapped_line_stages_the_whole_line() {
        let (mut app, fake, rx) = long_status(0, true);
        // Up from the line below lands on the wrapped line, not on a row of it.
        goto(&mut app, "+    left.push");
        crate::git::app::tests::keys(&mut app, "k");
        render_at(&mut app, 64, 16);
        crate::git::app::tests::keys(&mut app, "s");
        crate::git::app::tests::settle(&mut app, &rx);
        let ops = fake.ops();
        let [crate::git::op::Op::Apply { patch, .. }] = ops.as_slice() else {
            panic!("expected one apply, got {ops:?}");
        };
        assert!(patch.contains(LONG_ADDED), "{patch}");
        assert!(!patch.contains("+    left.push"), "{patch}");
    }

    #[test]
    fn commit_transient_over_the_status_buffer() {
        let mut app = status_app().0;
        app.open_transient(Menu::Commit);
        insta::assert_snapshot!(render(&mut app));
    }
}
