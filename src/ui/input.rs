//! Minibuffer input and picker — a single component with three modes:
//! - plain input: free text, e.g. a new bookmark name
//! - picker: text filters `candidates` (case-insensitive fuzzy subsequence,
//!   best match first), UP/DOWN (or C-p/C-n) move the selection, TAB
//!   completes, RET submits the selected candidate (or the raw text when
//!   nothing matches).
//! - strict picker: like the picker, but only a listed candidate can be
//!   submitted — RET with zero matches does nothing.

use std::collections::HashMap;

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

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

/// One thing a picker offers.
#[derive(Debug, Clone, Default)]
pub struct Candidate {
    /// What the text matches against and RET submits.
    pub value: String,
    /// The heading it sits under ("Local", "Remote"); candidates of one
    /// group are listed together, in the order the groups first appear.
    pub group: Option<String>,
    /// Columns after the value: the commit, an upstream, a description.
    pub meta: Line<'static>,
    /// Right-aligned: a date.
    pub date: String,
    /// Shown beside the list when the screen is wide enough.
    pub preview: Vec<Line<'static>>,
    /// Listed first whatever the text ("At point"), and not counted.
    pub pinned: bool,
}

impl Candidate {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::default()
        }
    }
}

impl From<String> for Candidate {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for Candidate {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl PartialEq<&str> for Candidate {
    fn eq(&self, other: &&str) -> bool {
        self.value == *other
    }
}

#[derive(Debug, Clone)]
pub struct InputState {
    pub prompt: String,
    pub text: String,
    /// Cursor as a char index into `text`.
    pub cursor: usize,
    /// Ignored in `Plain` mode; may be empty in `Picker` mode.
    pub candidates: Vec<Candidate>,
    /// Selection index into `shown()`.
    pub selected: usize,
    pub mode: InputMode,
    /// Where in a flow the input sits ("Branch", "new branch"), the
    /// sheet's title before the prompt.
    pub crumbs: Vec<String>,
    /// Shown dimmed while the text is empty: an example.
    pub placeholder: Option<String>,
    /// The verdict on the text, under the input: `Ok` notes what will
    /// happen, `Err` what is wrong, and keeps RET from submitting.
    pub check: Option<Result<String, String>>,
    /// The command the text would run.
    pub preview: Option<String>,
    /// For a picker: what RET does with text that matches nothing.
    pub fallback: Option<String>,
    /// Earlier answers to this prompt, oldest first, for M-p / M-n.
    pub history: Option<Vec<String>>,
    history_pos: Option<usize>,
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
            crumbs: Vec::new(),
            placeholder: None,
            check: None,
            preview: None,
            fallback: None,
            history: None,
            history_pos: None,
        }
    }

    pub fn picker(
        prompt: impl Into<String>,
        candidates: impl IntoIterator<Item = impl Into<Candidate>>,
    ) -> Self {
        Self {
            candidates: candidates.into_iter().map(Into::into).collect(),
            mode: InputMode::Picker,
            ..Self::plain(prompt)
        }
    }

    pub fn strict_picker(
        prompt: impl Into<String>,
        candidates: impl IntoIterator<Item = impl Into<Candidate>>,
    ) -> Self {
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

    /// What RET would submit: a picker's selection, else the trimmed text;
    /// `None` for a strict picker matching nothing. A pinned candidate the
    /// text does not match stays listed but is not submitted.
    pub fn submission(&self) -> Option<String> {
        if self.is_picker() {
            let shown = self.shown();
            let unmatched = |(c, ix): &&(&Candidate, Vec<usize>)| {
                c.pinned && ix.is_empty() && !self.text.is_empty()
            };
            match shown.get(self.selected.min(shown.len().saturating_sub(1))) {
                Some(sel) if !unmatched(&sel) => return Some(sel.0.value.clone()),
                _ if self.mode == InputMode::StrictPicker => return None,
                _ => {}
            }
        }
        Some(self.text.trim().to_string())
    }

    /// The values of `shown()`, in order.
    pub fn filtered(&self) -> Vec<&str> {
        self.shown()
            .into_iter()
            .map(|(c, _)| c.value.as_str())
            .collect()
    }

    /// What the picker lists for the current text, in order, each with the
    /// char indices of its value the text matched: pinned candidates
    /// first, then the matches, group by group in the order the groups
    /// first appear, best score first within a group (ties keep the
    /// candidates' order).
    pub fn shown(&self) -> Vec<(&Candidate, Vec<usize>)> {
        let matcher = SkimMatcherV2::default().ignore_case();
        let score = |c: &Candidate| {
            if self.text.is_empty() {
                Some((0, Vec::new()))
            } else {
                matcher.fuzzy_indices(&c.value, &self.text)
            }
        };
        let mut groups: Vec<Option<&str>> = Vec::new();
        for c in &self.candidates {
            if !groups.contains(&c.group.as_deref()) {
                groups.push(c.group.as_deref());
            }
        }
        let mut shown: Vec<(bool, usize, i64, &Candidate, Vec<usize>)> = self
            .candidates
            .iter()
            .filter_map(|c| {
                let (s, ix) = match score(c) {
                    Some(m) => m,
                    None if c.pinned => (0, Vec::new()),
                    None => return None,
                };
                let g = groups
                    .iter()
                    .position(|g| *g == c.group.as_deref())
                    .unwrap_or(0);
                Some((!c.pinned, g, -s, c, ix))
            })
            .collect();
        shown.sort_by_key(|(unpinned, g, s, ..)| (*unpinned, *g, *s));
        shown.into_iter().map(|(.., c, ix)| (c, ix)).collect()
    }

    /// Matches and candidates, neither counting the pinned ones.
    pub fn counts(&self) -> (usize, usize) {
        let pinned = self.candidates.iter().filter(|c| c.pinned).count();
        let shown = self.shown().iter().filter(|(c, _)| !c.pinned).count();
        (shown, self.candidates.len() - pinned)
    }

    /// Where the selection goes after an edit: the best match once there
    /// is text, else the first row (what is at point).
    fn reset_selection(&mut self) {
        let shown = self.shown();
        self.selected = if self.text.is_empty() {
            0
        } else {
            shown.iter().position(|(c, _)| !c.pinned).unwrap_or(0)
        };
    }

    pub fn on_key(&mut self, kp: &KeyPress) -> InputResult {
        let ctrl = kp.mods.contains(KeyModifiers::CONTROL);
        let alt = kp.mods.contains(KeyModifiers::ALT);
        match kp.code {
            KeyCode::Esc => return InputResult::Cancel,
            KeyCode::Char('g') if ctrl => return InputResult::Cancel,
            KeyCode::Enter => {
                if matches!(self.check, Some(Err(_))) {
                    return InputResult::Consumed;
                }
                return match self.submission() {
                    Some(value) => InputResult::Submit(value),
                    None => InputResult::Consumed,
                };
            }
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Char('p') if ctrl => self.move_selection(-1),
            KeyCode::Char('n') if ctrl => self.move_selection(1),
            KeyCode::Char('p') if alt => self.recall(-1),
            KeyCode::Char('n') if alt => self.recall(1),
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
                self.reset_selection();
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                let at = byte_index(&self.text, self.cursor);
                self.text.insert(at, c);
                self.cursor += 1;
                self.reset_selection();
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let at = byte_index(&self.text, self.cursor - 1);
                self.text.remove(at);
                self.cursor -= 1;
                self.reset_selection();
            }
            KeyCode::Delete if self.cursor < self.text.chars().count() => {
                let at = byte_index(&self.text, self.cursor);
                self.text.remove(at);
                self.reset_selection();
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

    /// M-p (`-1`, older) / M-n (`1`, newer): replace the text with an
    /// earlier answer; past the newest the text empties.
    fn recall(&mut self, delta: isize) {
        let Some(history) = self.history.as_ref().filter(|h| !h.is_empty()) else {
            return;
        };
        let pos = match (self.history_pos, delta < 0) {
            (None, true) => Some(history.len() - 1),
            (None, false) => None,
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) => (p + 1 < history.len()).then_some(p + 1),
        };
        self.text = pos.map(|p| history[p].clone()).unwrap_or_default();
        self.cursor = self.text.chars().count();
        self.history_pos = pos;
    }
}

/// Answers given to each plain prompt this session, for M-p / M-n. Kept in
/// memory only: mado persists no state.
#[derive(Debug, Default)]
pub struct History(HashMap<String, Vec<String>>);

impl History {
    /// Hand an open plain input its prompt's answers, once.
    pub fn attach(&self, state: &mut InputState) {
        if state.mode == InputMode::Plain && state.history.is_none() {
            state.history = Some(self.0.get(&state.prompt).cloned().unwrap_or_default());
        }
    }

    /// Remember `value` as the newest answer to `state`'s prompt.
    pub fn record(&mut self, state: &InputState, value: &str) {
        if state.mode != InputMode::Plain || value.is_empty() {
            return;
        }
        let answers = self.0.entry(state.prompt.clone()).or_default();
        answers.retain(|a| a != value);
        answers.push(value.to_string());
    }
}

/// Split `text` into spans, styling the chars at `indices` (ascending char
/// positions) with `match_fg`, bold and underlined, layered over `base`.
/// Consecutive chars with the same styling are grouped into one span.
pub fn highlight_spans(
    text: &str,
    indices: &[usize],
    base: Style,
    match_fg: Color,
) -> Vec<Span<'static>> {
    let matched_style = base
        .fg(match_fg)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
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
/// Judges the text on every edit (see `InputState::check`).
type Check = Box<dyn Fn(&str) -> Option<Result<String, String>>>;
/// The command RET would run, given what it would submit (see
/// `InputState::preview`).
type Preview = Box<dyn Fn(&str) -> Option<String>>;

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
    check: Option<Check>,
    preview: Option<Preview>,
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
        candidates: impl IntoIterator<Item = impl Into<Candidate>>,
        on_submit: impl FnOnce(&mut A, String) + 'static,
    ) -> Self {
        Self::new(InputState::picker(prompt, candidates), on_submit)
    }

    /// A picker over a closed set: only a listed candidate submits.
    pub fn strict_picker(
        prompt: impl Into<String>,
        candidates: impl IntoIterator<Item = impl Into<Candidate>>,
        on_submit: impl FnOnce(&mut A, String) + 'static,
    ) -> Self {
        Self::new(InputState::strict_picker(prompt, candidates), on_submit)
    }

    /// Prefill the text, cursor at the end.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.state = self.state.with_text(text);
        self.refresh();
        self
    }

    /// Name the flow the input belongs to (see `InputState::crumbs`).
    pub fn crumbs(mut self, crumbs: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.state.crumbs = crumbs.into_iter().map(Into::into).collect();
        self
    }

    /// An example shown while the text is empty.
    pub fn placeholder(mut self, example: impl Into<String>) -> Self {
        self.state.placeholder = Some(example.into());
        self
    }

    /// For a picker: what RET does with text that matches nothing.
    pub fn fallback(mut self, note: impl Into<String>) -> Self {
        self.state.fallback = Some(note.into());
        self
    }

    /// Judge the text on every edit; an `Err` keeps RET from submitting.
    pub fn check(mut self, f: impl Fn(&str) -> Option<Result<String, String>> + 'static) -> Self {
        self.check = Some(Box::new(f));
        self.refresh();
        self
    }

    /// Show the command RET would run: `f` gets what RET would submit, a
    /// picker's selection or the text.
    pub fn preview(mut self, f: impl Fn(&str) -> Option<String> + 'static) -> Self {
        self.preview = Some(Box::new(f));
        self.refresh();
        self
    }

    /// Re-judge the text and its command.
    fn refresh(&mut self) {
        if let Some(check) = &self.check {
            self.state.check = check(&self.state.text);
        }
        if let Some(preview) = &self.preview {
            self.state.preview = self.state.submission().and_then(|v| preview(&v));
        }
    }

    fn new(state: InputState, on_submit: impl FnOnce(&mut A, String) + 'static) -> Self {
        Self {
            state,
            on_submit: Box::new(on_submit),
            on_change: None,
            on_cancel: None,
            check: None,
            preview: None,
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

    /// Feed the live text to `on_change`, if any, and re-judge it.
    pub fn changed(&mut self, app: &mut A) {
        self.refresh();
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
            vec!["main", "develop", "feature/a", "feature/b"],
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
        let mut st = InputState::picker("Destination", vec!["main"]);
        type_str(&mut st, "abc123..@");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("abc123..@".into())
        );
    }

    #[test]
    fn picker_matches_fuzzy_subsequences() {
        let mut st = InputState::picker("Checkout", vec!["feature/a", "feature/b", "main"]);
        type_str(&mut st, "fb");
        assert_eq!(st.filtered(), vec!["feature/b"]);
    }

    #[test]
    fn picker_ranks_better_matches_first() {
        let st = InputState {
            text: "ma".into(),
            ..InputState::picker("Checkout", vec!["dev-map", "main", "master"])
        };
        // Prefix matches outrank a late match; ties keep candidate order.
        assert_eq!(st.filtered(), vec!["main", "master", "dev-map"]);
    }

    #[test]
    fn picker_match_is_case_insensitive_and_multibyte_safe() {
        let st = InputState {
            text: "FEAT".into(),
            ..InputState::picker("Checkout", vec!["feature/a", "main"])
        };
        assert_eq!(st.filtered(), vec!["feature/a"]);
        let st = InputState {
            text: "本語".into(),
            ..InputState::picker("Checkout", vec!["日本語"])
        };
        // Highlight indices are char positions, multibyte-safe.
        assert_eq!(st.shown()[0].1, vec![1, 2]);
    }

    #[test]
    fn picker_with_no_candidates_submits_typed_text() {
        let mut st = InputState::picker("Checkout", Vec::<String>::new());
        assert!(st.is_picker());
        type_str(&mut st, "v1.2.3");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("v1.2.3".into())
        );
    }

    #[test]
    fn strict_picker_submits_only_candidates() {
        let mut st = InputState::strict_picker("Delete branch", vec!["main"]);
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
            vec!["main", "develop", "feature/a", "feature/b"],
        );
        type_str(&mut st, "feat");
        assert_eq!(st.counts(), (2, 4));
    }

    #[test]
    fn pinned_candidates_lead_and_groups_stay_together() {
        let group = |value: &str, group: &str| Candidate {
            group: Some(group.into()),
            ..Candidate::new(value)
        };
        let mut st = InputState::picker(
            "Checkout",
            vec![
                Candidate {
                    pinned: true,
                    ..Candidate::new("4e5d6f7")
                },
                group("feat/picker", "Local"),
                group("origin/feat/picker", "Remote"),
                group("main", "Local"),
            ],
        );
        assert_eq!(st.selected, 0);
        assert_eq!(
            st.filtered(),
            vec!["4e5d6f7", "feat/picker", "main", "origin/feat/picker"]
        );
        type_str(&mut st, "fepi");
        // At point stays though it does not match, and the selection skips
        // it to the best match.
        assert_eq!(
            st.filtered(),
            vec!["4e5d6f7", "feat/picker", "origin/feat/picker"]
        );
        assert_eq!(st.selected, 1);
        assert_eq!(st.counts(), (2, 3));
    }

    #[test]
    fn text_matching_only_the_pinned_candidate_submits_as_typed() {
        let at_point = Candidate {
            pinned: true,
            ..Candidate::new("4e5d6f7")
        };
        let mut st = InputState::picker("Checkout", [at_point, Candidate::new("main")]);
        assert_eq!(st.submission().as_deref(), Some("4e5d6f7"));
        type_str(&mut st, "HEAD~3");
        assert_eq!(
            st.on_key(&key(KeyCode::Enter)),
            InputResult::Submit("HEAD~3".into())
        );
        st.text.clear();
        type_str(&mut st, "4e5");
        assert_eq!(st.submission().as_deref(), Some("4e5d6f7"));
    }

    #[test]
    fn a_picker_previews_the_selection_it_would_submit() {
        let mut input = Input::<()>::picker("Checkout", ["main", "dev"], |_, _| {})
            .preview(|v| Some(format!("git checkout {v}")));
        assert_eq!(input.state.preview.as_deref(), Some("git checkout main"));
        input.state.on_key(&key(KeyCode::Down));
        input.changed(&mut ());
        assert_eq!(input.state.preview.as_deref(), Some("git checkout dev"));
        type_str(&mut input.state, "v1.0");
        input.changed(&mut ());
        assert_eq!(input.state.preview.as_deref(), Some("git checkout v1.0"));
    }

    #[test]
    fn a_failed_check_keeps_enter_from_submitting() {
        let mut st = InputState::plain("Name");
        st.check = Some(Err("bad".into()));
        assert_eq!(st.on_key(&key(KeyCode::Enter)), InputResult::Consumed);
    }

    #[test]
    fn alt_p_and_alt_n_walk_the_prompt_history() {
        let alt = |c| KeyPress::new(KeyCode::Char(c), KeyModifiers::ALT);
        let mut history = History::default();
        let mut st = InputState::plain("Name");
        history.record(&st, "one");
        history.record(&st, "two");
        history.record(&st, "one");
        history.attach(&mut st);
        st.on_key(&alt('p'));
        assert_eq!(st.text, "one");
        st.on_key(&alt('p'));
        assert_eq!(st.text, "two");
        st.on_key(&alt('n'));
        assert_eq!(st.text, "one");
        st.on_key(&alt('n'));
        assert_eq!(st.text, "");
    }

    #[test]
    fn tab_completes_to_selection_and_ctrl_u_clears() {
        let mut st = InputState::picker("Destination", vec!["main", "master"]);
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
