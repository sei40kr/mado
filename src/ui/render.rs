//! The screen below the top bar: the buffer in front, the bottom sheets
//! stacked over its bottom (transients, pickers, prompts, search,
//! which-key), the bottom bar, and the dialogs over them; and the text
//! helpers drawing shares.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use crate::theme::Theme;
use crate::ui::component::Component;
use crate::ui::confirm::Confirm;
use crate::ui::help::Help;
use crate::ui::input::InputMode;
use crate::ui::key_seq::WhichKey;
use crate::ui::pane::Pane;
use crate::ui::pane_view::PaneView;
use crate::ui::prompt::InputSheet;
use crate::ui::search::Search;
use crate::ui::sheet::{self, Sheet};
use crate::ui::status_bar::{Pill, StatusBar};
use crate::ui::transient::Shown;

/// Everything one frame shows, borrowed from the backend's state. `V` is the
/// backend's section value, `A` and `K` its transient action and menu kind,
/// `P` what its confirm runs.
pub struct Screen<'a, V, A: 'static, K, P> {
    /// The pill's mode is the kind of buffer in front, unless something
    /// else is.
    pub pill: Pill<'a>,
    /// The pane of the buffer in front.
    pub pane: Option<&'a mut Pane<V>>,
    pub scrolloff: usize,
    /// Diff lines wider than the buffer go on in rows below; otherwise
    /// they are cut at the edge.
    pub wrap: bool,
    pub search: &'a mut Search,
    /// Keys typed so far of a multi-key sequence and what may follow.
    pub which_key: WhichKey<'a>,
    pub prompt: Option<InputSheet<'a>>,
    /// The open menu, or the menu an open prompt came from, which it keeps
    /// dimmed above it.
    pub menu: Option<Shown<'a, A, K>>,
    /// Keys and what they would do at point, for the bottom bar.
    pub hints: Vec<(String, String)>,
    pub confirm: Option<&'a mut Confirm<P>>,
    pub busy: Option<&'a str>,
    pub message: Option<&'a str>,
    pub help: Option<&'a mut Help>,
}

/// A bottom sheet the screen stacks over the buffer.
#[derive(Clone, Copy)]
enum Layer {
    Search,
    Prompt,
    Menu,
    WhichKey,
}

impl<V, A, K, P> Screen<'_, V, A, K, P> {
    /// The sheets over the buffer, bottom first, each with whether it is
    /// dimmed, and whether the buffer is.
    fn layers(&self) -> (Vec<(Layer, bool)>, bool) {
        if self.search.is_open() {
            return (vec![(Layer::Search, false)], false);
        }
        if let Some(prompt) = &self.prompt {
            let mut layers = vec![(Layer::Prompt, false)];
            if prompt.input.mode == InputMode::Plain && self.menu.is_some() {
                layers.push((Layer::Menu, true));
            }
            return (layers, true);
        }
        if self.menu.is_some() {
            return (vec![(Layer::Menu, false)], true);
        }
        (vec![(Layer::WhichKey, false)], false)
    }

    /// The sheet `layer` would draw in `area`; `None` while it has none.
    fn sheet(&mut self, layer: Layer, t: &Theme, area: Rect) -> Option<Sheet> {
        match layer {
            Layer::Search => self.search.over(self.pane.as_deref_mut()).sheet(t),
            Layer::Prompt => self.prompt.as_ref().map(|p| p.sheet(t, area)),
            Layer::Menu => self.menu.as_ref()?.sheet(t, area.width),
            Layer::WhichKey => self.which_key.sheet(t, area.width),
        }
    }

    fn draw_layer(&mut self, layer: Layer, f: &mut Frame, area: Rect, t: &Theme) {
        match layer {
            Layer::Search => self.search.over(self.pane.as_deref_mut()).draw(f, area, t),
            Layer::Prompt => self.prompt.iter_mut().for_each(|p| p.draw(f, area, t)),
            Layer::Menu => self.menu.iter_mut().for_each(|m| m.draw(f, area, t)),
            Layer::WhichKey => self.which_key.draw(f, area, t),
        }
    }

    /// What the pill names after the backend: what is in front.
    fn mode(&self) -> String {
        if self.confirm.is_some() {
            "CONFIRM".into()
        } else if self.search.is_open() {
            "SEARCH".into()
        } else if let Some(prompt) = &self.prompt {
            match prompt.input.mode {
                InputMode::Plain => "INPUT".into(),
                _ => "PICK".into(),
            }
        } else if self.help.is_some() {
            "HELP".into()
        } else if let Some(menu) = self.menu.as_ref().and_then(|m| m.transient.menu()) {
            menu.title().to_uppercase()
        } else {
            self.pill.mode.to_string()
        }
    }

    /// The keys of what is in front, and what they do.
    fn keys(&mut self) -> Vec<(String, String)> {
        let fixed = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, w)| (k.to_string(), w.to_string()))
                .collect()
        };
        match &self.prompt {
            _ if self.confirm.is_some() => self.confirm.iter().flat_map(|c| c.keys()).collect(),
            _ if self.search.is_open() => {
                fixed(&[("RET", "confirm, then n/N"), ("ESC", "back to origin")])
            }
            Some(p) if p.input.is_picker() => fixed(&[
                ("C-n/C-p", "move"),
                ("TAB", "complete"),
                ("RET", "choose"),
                ("ESC", "back"),
            ]),
            Some(_) => fixed(&[("C-u", "clear"), ("ESC", "cancel"), ("RET", "submit")]),
            None if self.menu.is_some() => fixed(&[("C-g", "quit")]),
            _ if self.help.is_some() => fixed(&[("q", "close")]),
            _ => std::mem::take(&mut self.hints),
        }
    }

    /// The active search's query and which of its matches is at point; a
    /// question's keys take its room.
    fn count(&mut self) -> Option<String> {
        if self.search.is_open() || self.prompt.is_some() || self.confirm.is_some() {
            return None;
        }
        let query = self.search.query()?;
        let pane = self.pane.as_deref_mut()?;
        let cursor = pane.cursor;
        let m = pane.matches_cached(query);
        let at = m
            .iter()
            .position(|&i| i == cursor)
            .map_or("-".to_string(), |i| (i + 1).to_string());
        Some(format!("/{query} {at}/{}", m.len()))
    }
}

impl<V, A, K, P> Component for Screen<'_, V, A, K, P> {
    type Msg = ();

    /// Into `area`, the screen below the top bar.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        if area.height < 2 {
            return;
        }
        let main = Rect::new(area.x, area.y, area.width, area.height - 1);
        let bar = Rect::new(area.x, area.y + area.height - 1, area.width, 1);

        // The sheets stack up from the bottom. The buffer gets the rows
        // above them, at least one, so the line at point stays in view; a
        // sheet with too little room is cut or scrolls.
        let (layers, dim_buffer) = self.layers();
        if let Some(menu) = &mut self.menu {
            menu.behind = self.prompt.is_some();
        }
        let mut free = Rect::new(main.x, main.y + 1, main.width, main.height - 1);
        let heights: Vec<u16> = layers
            .iter()
            .map(|&(layer, _)| self.sheet(layer, t, free).map_or(0, |s| s.height()))
            .collect();
        let covered = heights.iter().sum::<u16>().min(main.height - 1);
        let buffer = Rect::new(main.x, main.y, main.width, main.height - covered);

        if let Some(pane) = self.pane.as_deref_mut() {
            PaneView {
                pane,
                scrolloff: self.scrolloff,
                wrap: self.wrap,
                query: self.search.query(),
            }
            .draw(f, buffer, t);
        }
        let mode = self.mode();
        StatusBar {
            keys: self.keys(),
            count: self.count(),
            pill: Pill {
                mode: &mode,
                ..self.pill
            },
            busy: self.busy,
            message: self.message,
            crumbs: self.pane.as_deref().map(Pane::crumbs).unwrap_or_default(),
            pending: self.which_key.keys,
        }
        .draw(f, bar, t);
        let dim = Style::new().add_modifier(Modifier::DIM);
        if dim_buffer {
            f.buffer_mut().set_style(buffer, dim);
        }
        for (&(layer, dimmed), height) in layers.iter().zip(heights) {
            self.draw_layer(layer, f, free, t);
            let used = sheet::rows(free, height);
            if dimmed {
                f.buffer_mut().set_style(used, dim);
            }
            free.height -= used.height;
        }
        if let Some(confirm) = self.confirm.as_deref_mut() {
            confirm.draw(f, main, t);
        }
        if let Some(help) = self.help.as_deref_mut() {
            help.draw(f, area, t);
        }
    }
}

/// Columns per tab stop when expanding tabs for display.
const TAB_STOP: usize = 8;

/// Rewrite control characters into a printable form: tabs expand to the next
/// tab stop, C0 controls and DEL (a CR left by a CRLF diff, a stray ESC in
/// command output) become caret notation (`^M`, `^[`, `^?`), and any other
/// non-printable character becomes `?`. A raw control byte in a cell is acted
/// on by the terminal (a tab jumps the cursor without erasing) while ratatui's
/// model advances a single column, so every later diff-update lands on
/// desynced cells and stale content from the previous frame survives on
/// screen.
pub(crate) fn sanitize_line(line: &Line<'static>) -> Line<'static> {
    if !line
        .spans
        .iter()
        .any(|s| s.content.chars().any(char::is_control))
    {
        return line.clone();
    }
    let mut col = 0usize;
    let spans: Vec<Span<'static>> = line
        .spans
        .iter()
        .map(|span| {
            let mut out = String::with_capacity(span.content.len());
            for c in span.content.chars() {
                match c {
                    '\t' => {
                        let n = TAB_STOP - col % TAB_STOP;
                        for _ in 0..n {
                            out.push(' ');
                        }
                        col += n;
                    }
                    '\x7f' => {
                        out.push_str("^?");
                        col += 2;
                    }
                    c if (c as u32) < 0x20 => {
                        out.push('^');
                        // 0x00..0x20 offset by 0x40 is always a valid char
                        // ('@'..'_'), e.g. CR -> M, ESC -> [.
                        out.push(char::from_u32(c as u32 + 0x40).unwrap_or('?'));
                        col += 2;
                    }
                    c if c.is_control() => {
                        out.push('?');
                        col += 1;
                    }
                    c => {
                        out.push(c);
                        col += UnicodeWidthChar::width(c).unwrap_or(0);
                    }
                }
            }
            Span::styled(out, span.style)
        })
        .collect();
    Line::from(spans)
}

pub(crate) fn spaces(n: usize) -> String {
    " ".repeat(n)
}

/// Truncate a styled line to at most `max` display columns, preserving span
/// styles and never splitting a full-width glyph. Returns the surviving spans
/// and their total display width (`<= max`); an ellipsis takes the last column
/// when anything was cut.
pub(crate) fn truncate_line(line: &Line<'static>, max: usize) -> (Vec<Span<'static>>, usize) {
    if line.width() <= max {
        return (line.spans.to_vec(), line.width());
    }
    let budget = max.saturating_sub(1); // reserve one column for '…'
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    'spans: for span in &line.spans {
        let mut seg = String::new();
        for c in span.content.chars() {
            let w = UnicodeWidthChar::width(c).unwrap_or(0);
            if used + w > budget {
                if !seg.is_empty() {
                    out.push(Span::styled(seg, span.style));
                }
                break 'spans;
            }
            seg.push(c);
            used += w;
        }
        if !seg.is_empty() {
            out.push(Span::styled(seg, span.style));
        }
    }
    out.push(Span::raw("…"));
    (out, used + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod screens {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::text::Line;

        use crate::theme::Theme;
        use crate::ui::component::Component;
        use crate::ui::confirm::Confirm;
        use crate::ui::input::{Candidate, Input};
        use crate::ui::key_seq::WhichKey;
        use crate::ui::pane::Pane;
        use crate::ui::prompt::InputSheet;
        use crate::ui::render::Screen;
        use crate::ui::search::Search;
        use crate::ui::section::Section;
        use crate::ui::status_bar::Pill;
        use crate::ui::transient::{
            Group, Item, MenuDef, MenuExtras, Shown, Transient, TransientState,
        };

        static BRANCH: MenuDef<(), ()> = MenuDef {
            title: "Branch",
            groups: &[
                Group {
                    title: "Checkout",
                    items: &[
                        Item::Action {
                            key: "b",
                            desc: "branch/revision",
                            build: |_| (),
                        },
                        Item::Action {
                            key: "c",
                            desc: "new branch",
                            build: |_| (),
                        },
                    ],
                },
                Group {
                    title: "Create",
                    items: &[Item::Action {
                        key: "n",
                        desc: "new branch",
                        build: |_| (),
                    }],
                },
            ],
        };

        /// A buffer of `n` sections, every ninth line mentioning "margin".
        fn pane(n: usize) -> Pane<()> {
            let mut root = Section::root();
            for i in 0..n {
                let text = if i % 9 == 2 {
                    format!("line {i}: keep the margin")
                } else {
                    format!("line {i}")
                };
                root.children
                    .push(Section::new(0, &i.to_string(), (), Line::from(text)));
            }
            root.compact = true;
            Pane::new(root)
        }

        fn render(
            width: u16,
            height: u16,
            t: &Theme,
            mut s: Screen<'_, (), (), (), ()>,
        ) -> TestBackend {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| s.draw(f, f.area(), t)).unwrap();
            terminal.backend().clone()
        }

        #[test]
        fn only_a_line_styled_as_a_whole_carries_its_background_to_the_edge() {
            use ratatui::style::Style;
            use ratatui::text::Span;
            // The preset's roles differ from each other; the default's do not.
            let t = Theme::preset("tokyo-night").unwrap();
            let mut root = Section::root();
            let chip = Line::from(vec![
                Span::raw("Changes "),
                Span::styled(" 4 ", Style::new().bg(t.badge_bg)),
            ]);
            let band = Line::from("band").style(Style::new().bg(t.band_bg).fg(t.warning));
            // Point sits on the first line, away from the two under test.
            for (key, line) in [("top", Line::from("top")), ("chip", chip), ("band", band)] {
                root.children.push(Section::new(0, key, (), line));
            }
            root.compact = true;
            let mut pane = Pane::new(root);
            let buf = render(40, 6, &t, screen(&t, Some(&mut pane)));
            let cell = |x, y| buf.buffer()[(x, y)].clone();
            // The chip keeps to its own three columns.
            assert_eq!(cell(10, 1).bg, t.badge_bg);
            assert_ne!(cell(30, 1).bg, t.badge_bg);
            // The band's style reaches its text and the right edge.
            assert_eq!(cell(1, 2).fg, t.warning);
            assert_eq!(cell(39, 2).bg, t.band_bg);
        }

        fn screen<'a>(t: &'a Theme, pane: Option<&'a mut Pane<()>>) -> Screen<'a, (), (), (), ()> {
            Screen {
                pill: Pill {
                    backend: "GIT",
                    color: t.pill_git,
                    mode: "STATUS",
                },
                pane,
                scrolloff: 0,
                wrap: false,
                search: Box::leak(Box::new(Search::new("n/N"))),
                which_key: WhichKey {
                    keys: &[],
                    entries: Vec::new(),
                    rule: t.pill_git,
                },
                prompt: None,
                menu: None,
                hints: vec![("s".into(), "stage".into()), ("?".into(), "help".into())],
                confirm: None,
                busy: None,
                message: None,
                help: None,
            }
        }

        #[test]
        fn a_long_confirmation_counts_what_it_leaves_out() {
            let t = Theme::default();
            let lost: Vec<String> = (1..=10).map(|i| format!("file{i}")).collect();
            let shown = render(
                60,
                20,
                &t,
                Screen {
                    confirm: Some(&mut Confirm {
                        prompt: "Discard all unstaged changes?".into(),
                        lost,
                        action: (),
                    }),
                    ..screen(&t, None)
                },
            )
            .to_string();
            assert!(
                shown.contains("file7") && !shown.contains("file8"),
                "{shown}"
            );
            assert!(shown.contains("… 3 more"), "{shown}");
            assert!(shown.contains("y RET discard"), "{shown}");
        }

        #[test]
        fn which_key_lists_the_prefix_keys_in_columns() {
            let mut p = pane(20);
            let pending = [crate::ui::keymap::KeyPress::new(
                ratatui::crossterm::event::KeyCode::Char('z'),
                ratatui::crossterm::event::KeyModifiers::NONE,
            )];
            let keys = [
                ("a", "toggle"),
                ("A", "toggle recursively"),
                ("o", "open"),
                ("c", "close"),
                ("O", "open recursively"),
                ("C", "close recursively"),
                ("R", "open all"),
                ("M", "close all"),
            ];
            let t = Theme::default();
            insta::assert_snapshot!(render(
                80,
                16,
                &t,
                Screen {
                    which_key: WhichKey {
                        keys: &pending,
                        entries: keys
                            .iter()
                            .map(|(k, l)| (k.to_string(), l.to_string()))
                            .collect(),
                        rule: t.pill_git,
                    },
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn search_shows_its_line_count_and_scroll_track() {
            let mut p = pane(60);
            p.cursor = 11;
            let mut search = Search::new("n/N");
            let mut over = search.over(Some(&mut p));
            over.open();
            for c in "margin".chars() {
                over.handle_key(&crate::ui::keymap::KeyPress::new(
                    ratatui::crossterm::event::KeyCode::Char(c),
                    ratatui::crossterm::event::KeyModifiers::NONE,
                ));
            }
            let t = Theme::default();
            insta::assert_snapshot!(render(
                60,
                16,
                &t,
                Screen {
                    search: &mut search,
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn a_prompt_keeps_its_menu_dimmed_above_it() {
            let mut menu = Transient::default();
            menu.open((), Box::new(TransientState::new(&BRANCH)));
            let input: Input<()> = Input::plain("Name", |_, _| ())
                .crumbs(["Branch", "new branch", "from main", "name"])
                .placeholder("feat/new-thing")
                .check(|name| Some(Ok(format!("{name} is free · starts at main"))))
                .preview(|name| Some(format!("git checkout -b {name} main")))
                .with_text("feat/search-ui");
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                72,
                20,
                &t,
                Screen {
                    prompt: Some(InputSheet {
                        input: &input.state,
                        menu: Some("Branch"),
                        accent: |t| t.pill_git,
                    }),
                    menu: Some(Shown {
                        transient: &mut menu,
                        gating: None,
                        extras: MenuExtras::default(),
                        rule: t.pill_git,
                        behind: false,
                    }),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        fn checkout_picker() -> Input<()> {
            let local = |v: &str, meta: &str, date: &str| Candidate {
                group: Some("Local".into()),
                meta: Line::from(meta.to_string()),
                date: date.into(),
                preview: vec![Line::from(format!("◆ {v}")), Line::from("  feat: picker")],
                ..Candidate::new(v)
            };
            Input::picker(
                "Checkout",
                vec![
                    Candidate {
                        pinned: true,
                        meta: Line::from("detached · feat(picker): fuzzy matching"),
                        date: "3d".into(),
                        ..Candidate::new("4e5d6f7")
                    },
                    local("feat/picker", "origin/feat/picker ↑1", "3d"),
                    local("feat/pick-ui", "no upstream", "5d"),
                    Candidate {
                        group: Some("Remote".into()),
                        date: "3d".into(),
                        ..Candidate::new("origin/feat/picker")
                    },
                ],
                |_, _| (),
            )
            .crumbs(["Branch", "checkout"])
            .fallback("checks out the input as a rev")
            .preview(|_| Some("git checkout feat/picker".into()))
        }

        #[test]
        fn a_picker_groups_its_candidates_at_80_columns() {
            let mut input = checkout_picker();
            for c in "fepi".chars() {
                input.state.on_key(&crate::ui::keymap::KeyPress::new(
                    ratatui::crossterm::event::KeyCode::Char(c),
                    ratatui::crossterm::event::KeyModifiers::NONE,
                ));
            }
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                80,
                24,
                &t,
                Screen {
                    prompt: Some(InputSheet {
                        input: &input.state,
                        menu: None,
                        accent: |t| t.pill_git,
                    }),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }

        #[test]
        fn a_picker_previews_the_selection_from_140_columns() {
            let mut input = checkout_picker();
            input.state.selected = 1;
            let mut p = pane(20);
            let t = Theme::default();
            insta::assert_snapshot!(render(
                150,
                20,
                &t,
                Screen {
                    prompt: Some(InputSheet {
                        input: &input.state,
                        menu: None,
                        accent: |t| t.pill_git,
                    }),
                    ..screen(&t, Some(&mut p))
                }
            ));
        }
    }

    #[test]
    fn sanitize_expands_tabs_to_tab_stops() {
        // Tab stops depend on the column: "a" leaves col 1, so the tab pads 7.
        let out = sanitize_line(&Line::from("a\tb".to_string()));
        assert_eq!(out.to_string(), "a       b");
        // A tab right on a stop advances a full TAB_STOP.
        let out = sanitize_line(&Line::from("12345678\tx".to_string()));
        assert_eq!(out.to_string(), "12345678        x");
    }

    #[test]
    fn sanitize_tab_stops_count_display_columns_of_wide_glyphs() {
        // "日" is 2 columns, so the tab expands 6 to reach column 8.
        let out = sanitize_line(&Line::from("日\tx".to_string()));
        assert_eq!(out.to_string(), "日      x");
    }

    #[test]
    fn sanitize_tab_column_tracks_across_spans() {
        let line = Line::from(vec![
            Span::raw("abc".to_string()),
            Span::raw("\tx".to_string()),
        ]);
        // col 3 at the span boundary; the tab pads 5 to reach column 8.
        assert_eq!(sanitize_line(&line).to_string(), "abc     x");
    }

    #[test]
    fn sanitize_carets_control_chars_and_keeps_style() {
        let style = Style::new().fg(Theme::default().success);
        let line = Line::from(Span::styled("+crlf line\r".to_string(), style));
        let out = sanitize_line(&line);
        assert_eq!(out.to_string(), "+crlf line^M");
        assert!(
            out.spans
                .iter()
                .all(|s| s.style.fg == Some(Theme::default().success))
        );
        let out = sanitize_line(&Line::from("\x1b[31mred\x7f".to_string()));
        assert_eq!(out.to_string(), "^[[31mred^?");
    }

    #[test]
    fn sanitize_leaves_clean_lines_untouched() {
        let line = Line::from("plain 日本語 text".to_string());
        let out = sanitize_line(&line);
        assert_eq!(out.to_string(), "plain 日本語 text");
        assert_eq!(out.spans.len(), line.spans.len());
    }
}
