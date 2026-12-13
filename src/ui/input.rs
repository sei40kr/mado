//! Minibuffer input and picker — a single component with three modes:
//! - plain input: free text, e.g. a new bookmark name
//! - picker: text filters `candidates` (case-insensitive fuzzy subsequence,
//!   best match first), UP/DOWN (or C-p/C-n) move the selection, TAB
//!   completes, RET submits the selected candidate (or the raw text when
//!   nothing matches).
//! - strict picker: like the picker, but only a listed candidate can be
//!   submitted — RET with zero matches does nothing.

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::theme::Theme;
use crate::ui::keymap::KeyPress;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputResult {
    Consumed,
    Cancel,
    Submit(String),
}

/// How the submitted value relates to `candidates`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    /// Free text, no candidate list.
    Plain,
    /// Fuzzy-filtered candidates; text matching nothing submits as-is.
    Picker,
    /// Fuzzy-filtered candidates; only a listed candidate submits.
    StrictPicker,
}

#[derive(Debug, Clone)]
pub struct InputState {
    pub prompt: String,
    pub text: String,
    /// Cursor as a char index into `text`.
    pub cursor: usize,
    /// Ignored in `Plain` mode; may be empty in `Picker` mode.
    pub candidates: Vec<String>,
    /// Selection index into `filtered()`.
    pub selected: usize,
    pub mode: InputMode,
}

impl InputState {
    pub fn plain(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            text: String::new(),
            cursor: 0,
            candidates: Vec::new(),
            selected: 0,
            mode: InputMode::Plain,
        }
    }

    pub fn picker(prompt: impl Into<String>, candidates: Vec<String>) -> Self {
        Self {
            candidates,
            mode: InputMode::Picker,
            ..Self::plain(prompt)
        }
    }

    pub fn strict_picker(prompt: impl Into<String>, candidates: Vec<String>) -> Self {
        Self {
            mode: InputMode::StrictPicker,
            ..Self::picker(prompt, candidates)
        }
    }

    /// Prefill the text (e.g. a variable's current value), cursor at the end.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self.cursor = self.text.chars().count();
        self
    }

    pub fn is_picker(&self) -> bool {
        self.mode != InputMode::Plain
    }

    /// Candidates fuzzy-matching the current text, best score first (ties
    /// keep the original candidate order).
    pub fn filtered(&self) -> Vec<&str> {
        self.matches().into_iter().map(|(c, _)| c).collect()
    }

    /// Like `filtered`, but each candidate carries the char indices matched
    /// by the current text, for highlighting.
    fn matches(&self) -> Vec<(&str, Vec<usize>)> {
        // Empty input: everything matches, in the original order.
        if self.text.is_empty() {
            return self
                .candidates
                .iter()
                .map(|c| (c.as_str(), Vec::new()))
                .collect();
        }
        let matcher = SkimMatcherV2::default().ignore_case();
        let mut scored: Vec<(i64, &str, Vec<usize>)> = self
            .candidates
            .iter()
            .filter_map(|c| {
                matcher
                    .fuzzy_indices(c, &self.text)
                    .map(|(score, indices)| (score, c.as_str(), indices))
            })
            .collect();
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        scored.into_iter().map(|(_, c, ix)| (c, ix)).collect()
    }

    pub fn on_key(&mut self, kp: &KeyPress) -> InputResult {
        let ctrl = kp.mods.contains(KeyModifiers::CONTROL);
        match kp.code {
            KeyCode::Esc => return InputResult::Cancel,
            KeyCode::Char('g') if ctrl => return InputResult::Cancel,
            KeyCode::Enter => {
                let value = if self.is_picker() {
                    let filtered = self.filtered();
                    match filtered.get(self.selected.min(filtered.len().saturating_sub(1))) {
                        Some(sel) => sel.to_string(),
                        // A strict picker has nothing to submit.
                        None if self.mode == InputMode::StrictPicker => {
                            return InputResult::Consumed;
                        }
                        None => self.text.trim().to_string(),
                    }
                } else {
                    self.text.trim().to_string()
                };
                return InputResult::Submit(value);
            }
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Char('p') if ctrl => self.move_selection(-1),
            KeyCode::Char('n') if ctrl => self.move_selection(1),
            KeyCode::Tab => {
                // Complete the input to the selected candidate.
                if let Some(sel) = self.filtered().get(self.selected) {
                    self.text = sel.to_string();
                    self.cursor = self.text.chars().count();
                }
            }
            KeyCode::Char('u') if ctrl => {
                self.text.clear();
                self.cursor = 0;
                self.selected = 0;
            }
            KeyCode::Char(c) if !ctrl && !kp.mods.contains(KeyModifiers::ALT) => {
                let at = byte_index(&self.text, self.cursor);
                self.text.insert(at, c);
                self.cursor += 1;
                self.selected = 0;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let at = byte_index(&self.text, self.cursor - 1);
                self.text.remove(at);
                self.cursor -= 1;
                self.selected = 0;
            }
            KeyCode::Delete if self.cursor < self.text.chars().count() => {
                let at = byte_index(&self.text, self.cursor);
                self.text.remove(at);
                self.selected = 0;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.chars().count()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.chars().count(),
            _ => {}
        }
        InputResult::Consumed
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.filtered().len();
        if len == 0 {
            return;
        }
        self.selected = self
            .selected
            .min(len - 1)
            .saturating_add_signed(delta)
            .min(len - 1);
    }

    /// Lines for the bottom panel: candidate list (picker only), then the
    /// input line with a block cursor.
    pub fn render_lines(&self, t: &Theme, max_candidates: usize) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        // Filtered / total candidate counts, appended to the input line.
        let mut counts = None;
        if self.is_picker() {
            let matches = self.matches();
            counts = Some((matches.len(), self.candidates.len()));
            let selected = self.selected.min(matches.len().saturating_sub(1));
            // Keep the selection in view within the candidate window.
            let start = selected.saturating_sub(max_candidates.saturating_sub(1));
            for (i, (cand, indices)) in matches.iter().enumerate().skip(start).take(max_candidates)
            {
                let base = if i == selected {
                    Style::new()
                        .bg(t.picker_selected_bg)
                        .fg(t.picker_selected_fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                };
                let marker = if i == selected { "▸ " } else { "  " };
                let mut spans = vec![Span::styled(marker.to_string(), base.fg(t.picker_marker))];
                spans.extend(highlight_spans(cand, indices, base, t.picker_match));
                out.push(Line::from(spans));
            }
            if matches.is_empty() {
                let hint = if self.mode == InputMode::StrictPicker {
                    "  (no match)"
                } else {
                    "  (no match — RET uses the typed text)"
                };
                out.push(Line::from(Span::styled(
                    hint.to_string(),
                    Style::new().dim(),
                )));
            }
        }
        // Input line with a visible cursor cell.
        let chars: Vec<char> = self.text.chars().collect();
        let before: String = chars[..self.cursor].iter().collect();
        let at: String = chars
            .get(self.cursor)
            .map(|c| c.to_string())
            .unwrap_or_else(|| " ".to_string());
        let after: String = chars[(self.cursor + 1).min(chars.len())..].iter().collect();
        let mut spans = vec![
            Span::styled("> ".to_string(), Style::new().fg(t.input_prompt).bold()),
            Span::raw(before),
            Span::styled(at, Style::new().add_modifier(Modifier::REVERSED)),
            Span::raw(after),
        ];
        if let Some((shown, total)) = counts {
            spans.push(Span::styled(
                format!("  {shown}/{total}"),
                Style::new().fg(t.picker_count),
            ));
        }
        out.push(Line::from(spans));
        out
    }
}

/// Split `text` into spans, styling the chars at `indices` (ascending char
/// positions) with `match_fg` layered over `base`. Consecutive chars with
/// the same styling are grouped into one span.
fn highlight_spans(
    text: &str,
    indices: &[usize],
    base: Style,
    match_fg: ratatui::style::Color,
) -> Vec<Span<'static>> {
    let matched_style = base.fg(match_fg).add_modifier(Modifier::BOLD);
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut buf_matched = false;
    let mut next = indices.iter().peekable();
    for (i, c) in text.chars().enumerate() {
        let matched = next.peek() == Some(&&i);
        if matched {
            next.next();
        }
        if matched != buf_matched && !buf.is_empty() {
            let style = if buf_matched { matched_style } else { base };
            spans.push(Span::styled(std::mem::take(&mut buf), style));
        }
        buf_matched = matched;
        buf.push(c);
    }
    if !buf.is_empty() {
        let style = if buf_matched { matched_style } else { base };
        spans.push(Span::styled(buf, style));
    }
    spans
}

fn byte_index(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

/// Runs with the submitted (trimmed) text when the user hits RET.
type OnSubmit<A> = Box<dyn FnOnce(&mut A, String)>;
/// Runs on every edit; the arg is the current text (for incremental search).
type OnChange<A> = Box<dyn FnMut(&mut A, &str)>;
/// Runs when the user aborts with ESC / C-g.
type OnCancel<A> = Box<dyn FnOnce(&mut A)>;

/// The open minibuffer input, plus what to do with its result. The widget
/// (`state`) is app-agnostic; the callbacks close over the pending operation
/// — the rebase flags awaiting a destination, the revision a bookmark will
/// point at, and so on — so there is no central routing table and no opaque
/// `carry` to unpack positionally. `A` is the app the callbacks drive.
pub struct Input<A> {
    pub state: InputState,
    on_submit: OnSubmit<A>,
    on_change: Option<OnChange<A>>,
    on_cancel: Option<OnCancel<A>>,
    /// When false (the default), an empty submission is rejected with a
    /// message instead of firing `on_submit`.
    allow_empty: bool,
}

impl<A> Input<A> {
    /// A free-text prompt.
    pub fn plain(
        prompt: impl Into<String>,
        on_submit: impl FnOnce(&mut A, String) + 'static,
    ) -> Self {
        Self::new(InputState::plain(prompt), on_submit)
    }

    /// A prompt that filters `candidates`; RET submits the selection (or the
    /// typed text when nothing matches).
    pub fn picker(
        prompt: impl Into<String>,
        candidates: Vec<String>,
        on_submit: impl FnOnce(&mut A, String) + 'static,
    ) -> Self {
        Self::new(InputState::picker(prompt, candidates), on_submit)
    }

    /// A picker over a closed set: only a listed candidate submits.
    pub fn strict_picker(
        prompt: impl Into<String>,
        candidates: Vec<String>,
        on_submit: impl FnOnce(&mut A, String) + 'static,
    ) -> Self {
        Self::new(InputState::strict_picker(prompt, candidates), on_submit)
    }

    /// Prefill the text, cursor at the end.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.state = self.state.with_text(text);
        self
    }

    fn new(state: InputState, on_submit: impl FnOnce(&mut A, String) + 'static) -> Self {
        Self {
            state,
            on_submit: Box::new(on_submit),
            on_change: None,
            on_cancel: None,
            allow_empty: false,
        }
    }

    /// React to every keystroke, not just the final submit.
    pub fn on_change(mut self, f: impl FnMut(&mut A, &str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// Run cleanup when the input is aborted.
    pub fn on_cancel(mut self, f: impl FnOnce(&mut A) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    /// Let an empty submission through to `on_submit`.
    pub fn allow_empty(mut self) -> Self {
        self.allow_empty = true;
        self
    }

    /// Feed the live text to `on_change`, if any.
    pub fn changed(&mut self, app: &mut A) {
        if let Some(on_change) = self.on_change.as_mut() {
            let text = self.state.text.clone();
            on_change(app, &text);
        }
    }

    /// Fire `on_cancel`, if any.
    pub fn cancelled(self, app: &mut A) {
        if let Some(on_cancel) = self.on_cancel {
            on_cancel(app);
        }
    }

    /// Fire `on_submit` with `value`, unless it is empty and empties are not
    /// allowed — then nothing runs and `Err` carries the message to show.
    pub fn submit(self, app: &mut A, value: String) -> Result<(), &'static str> {
        if value.is_empty() && !self.allow_empty {
            return Err("empty input");
        }
        (self.on_submit)(app, value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyPress {
        KeyPress::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyPress {
        KeyPress::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn type_str(st: &mut InputState, s: &str) {
        for c in s.chars() {
            st.on_key(&key(KeyCode::Char(c)));
        }
    }

    #[test]
    fn plain_input_edit_and_submit() {
        let mut st = InputState::plain("Name");
        type_str(&mut st, "featurex");
        st.on_key(&key(KeyCode::Left));
        st.on_key(&key(KeyCode::Backspace)); // delete 'e' before 'x'
        type_str(&mut st, "-");
        assert_eq!(st.text, "featur-x");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("featur-x".into())
        );
    }

    #[test]
    fn multibyte_editing_is_char_based() {
        let mut st = InputState::plain("Name");
        type_str(&mut st, "日本語");
        st.on_key(&key(KeyCode::Backspace));
        assert_eq!(st.text, "日本");
        st.on_key(&key(KeyCode::Home));
        st.on_key(&key(KeyCode::Delete));
        assert_eq!(st.text, "本");
    }

    #[test]
    fn picker_filters_and_submits_selection() {
        let mut st = InputState::picker(
            "Destination",
            vec![
                "main".into(),
                "develop".into(),
                "feature/a".into(),
                "feature/b".into(),
            ],
        );
        type_str(&mut st, "feat");
        assert_eq!(st.filtered(), vec!["feature/a", "feature/b"]);
        st.on_key(&key(KeyCode::Down));
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("feature/b".into())
        );
    }

    #[test]
    fn picker_falls_back_to_typed_text_when_no_match() {
        let mut st = InputState::picker("Destination", vec!["main".into()]);
        type_str(&mut st, "abc123..@");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("abc123..@".into())
        );
    }

    #[test]
    fn picker_matches_fuzzy_subsequences() {
        let mut st = InputState::picker(
            "Checkout",
            vec!["feature/a".into(), "feature/b".into(), "main".into()],
        );
        type_str(&mut st, "fb");
        assert_eq!(st.filtered(), vec!["feature/b"]);
    }

    #[test]
    fn picker_ranks_better_matches_first() {
        let st = InputState {
            text: "ma".into(),
            ..InputState::picker(
                "Checkout",
                vec!["dev-map".into(), "main".into(), "master".into()],
            )
        };
        // Prefix matches outrank a late match; ties keep candidate order.
        assert_eq!(st.filtered(), vec!["main", "master", "dev-map"]);
    }

    #[test]
    fn picker_match_is_case_insensitive_and_multibyte_safe() {
        let st = InputState {
            text: "FEAT".into(),
            ..InputState::picker("Checkout", vec!["feature/a".into(), "main".into()])
        };
        assert_eq!(st.filtered(), vec!["feature/a"]);
        let st = InputState {
            text: "本語".into(),
            ..InputState::picker("Checkout", vec!["日本語".into()])
        };
        // Highlight indices are char positions, multibyte-safe.
        assert_eq!(st.matches()[0].1, vec![1, 2]);
    }

    #[test]
    fn picker_with_no_candidates_submits_typed_text() {
        let mut st = InputState::picker("Checkout", Vec::new());
        assert!(st.is_picker());
        type_str(&mut st, "v1.2.3");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("v1.2.3".into())
        );
    }

    #[test]
    fn strict_picker_submits_only_candidates() {
        let mut st = InputState::strict_picker("Delete branch", vec!["main".into()]);
        type_str(&mut st, "nope");
        assert_eq!(st.on_key(&key(KeyCode::Enter)), InputResult::Consumed);
        st.on_key(&ctrl('u'));
        type_str(&mut st, "ma");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("main".into())
        );
    }

    #[test]
    fn with_text_prefills_and_puts_the_cursor_at_the_end() {
        let mut st = InputState::plain("Set").with_text("abc");
        type_str(&mut st, "d");
        assert_eq!(st.text, "abcd");
    }

    #[test]
    fn picker_input_line_shows_filtered_and_total_counts() {
        let mut st = InputState::picker(
            "Checkout",
            vec![
                "main".into(),
                "develop".into(),
                "feature/a".into(),
                "feature/b".into(),
            ],
        );
        type_str(&mut st, "feat");
        let lines = st.render_lines(&Theme::default(), 10);
        assert!(lines.last().unwrap().to_string().ends_with("2/4"));
    }

    #[test]
    fn tab_completes_to_selection_and_ctrl_u_clears() {
        let mut st = InputState::picker("Destination", vec!["main".into(), "master".into()]);
        type_str(&mut st, "mas");
        st.on_key(&key(KeyCode::Tab));
        assert_eq!(st.text, "master");
        st.on_key(&ctrl('u'));
        assert_eq!(st.text, "");
        assert_eq!(st.filtered().len(), 2);
    }

    #[test]
    fn esc_and_ctrl_g_cancel() {
        let mut st = InputState::plain("Name");
        assert_eq!(st.on_key(&key(KeyCode::Esc)), InputResult::Cancel);
        assert_eq!(st.on_key(&ctrl('g')), InputResult::Cancel);
    }
}
