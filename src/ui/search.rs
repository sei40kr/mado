//! Buffer search: the search line moves point to the first match as the
//! query is typed, and while a query stays active its matches are lit and
//! the backend's keys walk them, wrapping around.

use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::theme::Theme;
use crate::ui::component::{Component, Handled};
use crate::ui::input::{History, InputResult, InputState};
use crate::ui::keymap::KeyPress;
use crate::ui::pane::Pane;
use crate::ui::sheet::{self, Sheet};

pub struct Search {
    /// While set, its matches are lit and walked; ESC clears it.
    query: Option<String>,
    /// Point when the line opened, where cancelling puts it back.
    origin: usize,
    /// The query being typed, while the search line is open.
    line: Option<InputState>,
    /// Earlier queries, for M-p / M-n.
    history: History,
    /// The keys that walk the matches, named in the messages ("n/N").
    keys: &'static str,
}

impl Search {
    pub fn new(keys: &'static str) -> Self {
        Self {
            query: None,
            origin: 0,
            line: None,
            history: History::default(),
            keys,
        }
    }

    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    pub fn is_open(&self) -> bool {
        self.line.is_some()
    }

    /// The search over the pane in front, which only its parent knows.
    pub fn over<'a, V>(&'a mut self, pane: Option<&'a mut Pane<V>>) -> Over<'a, V> {
        Over { search: self, pane }
    }
}

/// A `Search` over the pane of the buffer in front.
pub struct Over<'a, V> {
    search: &'a mut Search,
    pane: Option<&'a mut Pane<V>>,
}

impl<V> Over<'_, V> {
    /// Open the search line. An active query stays lit until the new one
    /// is typed.
    pub fn open(&mut self) {
        self.search.origin = self.pane.as_ref().map_or(0, |p| p.cursor);
        let mut line = InputState::plain("Search");
        self.search.history.attach(&mut line);
        self.search.line = Some(line);
    }

    /// Point to the next match after it (`forward`) or before it, wrapping
    /// around the buffer; what to tell the user, if anything.
    pub fn step(&mut self, forward: bool) -> Option<String> {
        let query = self.search.query.as_deref()?;
        let pane = self.pane.as_deref_mut()?;
        let cur = pane.cursor;
        let matches = pane.matches_cached(query);
        if matches.is_empty() {
            return Some(format!("no matches for \"{query}\""));
        }
        let (next, wrapped) = if forward {
            match matches.iter().copied().find(|&i| i > cur) {
                Some(i) => (i, false),
                None => (matches[0], true),
            }
        } else {
            match matches.iter().rev().copied().find(|&i| i < cur) {
                Some(i) => (i, false),
                None => (*matches.last().unwrap(), true),
            }
        };
        pane.cursor = next;
        wrapped.then(|| {
            if forward {
                "wrapped to top".into()
            } else {
                "wrapped to bottom".into()
            }
        })
    }

    /// The search line's sheet: the query, and how many lines match with
    /// which one is at point and whether case counts. `None` while closed.
    pub fn sheet(&mut self, t: &Theme) -> Option<Sheet> {
        let line = self.search.line.as_ref()?;
        let (at, total) = self
            .pane
            .as_deref_mut()
            .map(|p| {
                let cursor = p.cursor;
                let m = p.matches_cached(&line.text);
                (m.iter().position(|&i| i == cursor), m.len())
            })
            .unwrap_or((None, 0));
        let mut aside = Vec::new();
        if !line.text.is_empty() {
            aside.push(Span::styled(
                at.map_or("-".to_string(), |i| (i + 1).to_string()),
                Style::new().bold(),
            ));
            aside.push(Span::styled(format!("/{total} · "), Style::new().dim()));
            let case = if line.text.chars().any(char::is_uppercase) {
                "smart-case: matching case"
            } else {
                "smart-case: ignoring case"
            };
            aside.push(Span::styled(case, Style::new().dim()));
        }
        let chars: Vec<char> = line.text.chars().collect();
        let before: String = chars[..line.cursor].iter().collect();
        let at_cursor: String = chars
            .get(line.cursor)
            .map(|c| c.to_string())
            .unwrap_or_else(|| " ".into());
        let after: String = chars[(line.cursor + 1).min(chars.len())..].iter().collect();
        let title = Line::from(vec![
            Span::styled("/", Style::new().fg(t.message).bold()),
            Span::raw(before),
            Span::styled(at_cursor, Style::new().add_modifier(Modifier::REVERSED)),
            Span::raw(after),
        ]);
        Some(Sheet {
            rule: t.message,
            title,
            aside: Line::from(aside),
            body: Vec::new(),
            scroll: None,
        })
    }

    /// Light `query` and move point to its first match at or after where
    /// the search started; an empty one puts point back.
    fn preview(&mut self, query: &str) {
        if query.is_empty() {
            self.restore();
            return;
        }
        self.search.query = Some(query.to_string());
        let origin = self.search.origin;
        let Some(pane) = self.pane.as_deref_mut() else {
            return;
        };
        let matches = pane.matches_cached(query);
        pane.cursor = matches
            .iter()
            .copied()
            .find(|&i| i >= origin)
            .or(matches.first().copied())
            .unwrap_or(origin);
    }

    /// Clear the query and put point back where the search started.
    fn restore(&mut self) {
        self.search.query = None;
        let origin = self.search.origin;
        if let Some(pane) = self.pane.as_deref_mut() {
            pane.cursor = origin.min(pane.line_count().saturating_sub(1));
        }
    }

    /// RET on the line: the query stays active to walk its matches; an
    /// empty one clears it.
    fn submit(&mut self, value: &str) -> Option<String> {
        if value.is_empty() {
            self.search.query = None;
            return None;
        }
        let n = self.pane.as_deref_mut()?.matches_cached(value).len();
        let keys = self.search.keys;
        Some(format!("{n} match(es) — {keys} to navigate, ESC to clear"))
    }
}

impl<V> Component for Over<'_, V> {
    /// A message for the bottom bar.
    type Msg = String;

    /// The open line takes every key; with it closed, ESC clears an active
    /// query and every other key is ignored.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<String> {
        let Some(line) = self.search.line.as_mut() else {
            if key.code == KeyCode::Esc && self.search.query.take().is_some() {
                return Handled::Emit("search cleared".into());
            }
            return Handled::Ignored;
        };
        match line.on_key(key) {
            InputResult::Consumed => {
                let text = line.text.clone();
                self.preview(&text);
                Handled::Consumed
            }
            InputResult::Cancel => {
                self.search.line = None;
                self.restore();
                Handled::Emit("aborted".into())
            }
            InputResult::Submit(value) => {
                if let Some(line) = self.search.line.take() {
                    self.search.history.record(&line, &value);
                }
                self.submit(&value).map_or(Handled::Consumed, Handled::Emit)
            }
        }
    }

    /// The search line's sheet at the bottom of `area`.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        if let Some(sheet) = self.sheet(t) {
            sheet::draw(f, t, area, sheet);
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;
    use ratatui::text::Line;

    use super::*;
    use crate::ui::section::Section;

    fn pane(lines: &[&str]) -> Pane<()> {
        let mut root = Section::root();
        for (i, text) in lines.iter().enumerate() {
            let line = Line::from(text.to_string());
            root.children
                .push(Section::new(0, &i.to_string(), (), line));
        }
        root.compact = true;
        Pane::new(root)
    }

    fn press(search: &mut Search, pane: &mut Pane<()>, code: KeyCode) -> Option<String> {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        match search.over(Some(pane)).handle_key(&key) {
            Handled::Emit(message) => Some(message),
            _ => None,
        }
    }

    #[test]
    fn a_search_previews_walks_its_matches_and_puts_point_back() {
        let mut p = pane(&["a", "hit", "b", "hit", "c"]);
        p.cursor = 2;
        let mut search = Search::new("n/N");
        search.over(Some(&mut p)).open();
        press(&mut search, &mut p, KeyCode::Char('h'));
        assert_eq!(p.cursor, 3, "the first match at or after point");
        let submitted = press(&mut search, &mut p, KeyCode::Enter);
        assert_eq!(
            submitted.as_deref(),
            Some("2 match(es) — n/N to navigate, ESC to clear")
        );
        let wrapped = search.over(Some(&mut p)).step(true);
        assert_eq!((p.cursor, wrapped.as_deref()), (1, Some("wrapped to top")));
        let cleared = press(&mut search, &mut p, KeyCode::Esc);
        assert_eq!(
            (search.query(), cleared.as_deref()),
            (None, Some("search cleared"))
        );

        search.over(Some(&mut p)).open();
        press(&mut search, &mut p, KeyCode::Char('c'));
        assert_eq!(p.cursor, 4);
        let aborted = press(&mut search, &mut p, KeyCode::Esc);
        assert_eq!((p.cursor, aborted.as_deref()), (1, Some("aborted")));
    }
}
