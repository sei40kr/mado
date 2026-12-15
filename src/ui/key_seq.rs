//! Multi-key sequences: the keys typed so far, looked up in the keymaps of
//! the buffer in front, and the which-key sheet listing what may follow.

use std::hash::Hash;

use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::theme::Theme;
use crate::ui::command::Command;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::{KeyPress, Keymaps, Lookup, format_keys};
use crate::ui::sheet::{self, Sheet, SheetGroup, key_hint, layout_groups};

pub struct KeySeq<K, C> {
    keymaps: Keymaps<K, C>,
    /// Keys typed so far of a sequence the keymaps go on with.
    pending: Vec<KeyPress>,
    /// The backend's colour, which rules the which-key sheet.
    accent: fn(&Theme) -> Color,
}

impl<K: Eq + Hash + Copy, C: Command> KeySeq<K, C> {
    pub fn new(keymaps: Keymaps<K, C>, accent: fn(&Theme) -> Color) -> Self {
        Self {
            keymaps,
            pending: Vec::new(),
            accent,
        }
    }

    pub fn keymaps(&self) -> &Keymaps<K, C> {
        &self.keymaps
    }

    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The sequence typed over a buffer of `kind`, whose keymap shadows the
    /// global one.
    pub fn at(&mut self, kind: K) -> At<'_, K, C> {
        At { seq: self, kind }
    }
}

/// A `KeySeq` over the buffer in front, which only its parent knows.
pub struct At<'a, K, C> {
    seq: &'a mut KeySeq<K, C>,
    kind: K,
}

/// What a key ends a sequence with.
pub enum Typed<C> {
    Command(C),
    /// "g x is undefined": a sequence of two keys or more nothing binds.
    Undefined(String),
}

impl<K: Eq + Hash + Copy, C: Command> At<'_, K, C> {
    pub fn which_key(&self, t: &Theme) -> WhichKey<'_> {
        let seq = &*self.seq;
        WhichKey {
            keys: &seq.pending,
            entries: if seq.pending.is_empty() {
                Vec::new()
            } else {
                seq.keymaps.candidates(self.kind, &seq.pending)
            },
            rule: (seq.accent)(t),
        }
    }
}

impl<K: Eq + Hash + Copy, C: Command> Component for At<'_, K, C> {
    type Msg = Typed<C>;

    /// ESC drops a pending sequence, and is ignored without one.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<Typed<C>> {
        let seq = &mut *self.seq;
        if key.code == KeyCode::Esc {
            if seq.pending.is_empty() {
                return Handled::Ignored;
            }
            seq.pending.clear();
            return Handled::Consumed;
        }
        seq.pending.push(*key);
        match seq.keymaps.lookup(self.kind, &seq.pending) {
            Lookup::Command(cmd) => {
                seq.pending.clear();
                Handled::Emit(Typed::Command(cmd))
            }
            Lookup::Pending => Handled::Consumed,
            Lookup::Unbound => {
                let undefined = (seq.pending.len() > 1)
                    .then(|| format!("{} is undefined", format_keys(&seq.pending)));
                seq.pending.clear();
                undefined.map_or(Handled::Ignored, |m| Handled::Emit(Typed::Undefined(m)))
            }
        }
    }

    /// The which-key sheet at the bottom of `area`.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        self.which_key(t).draw(f, area, t);
    }
}

/// What the which-key sheet shows, built each frame.
pub struct WhichKey<'a> {
    /// Keys typed so far; the bottom bar shows them too.
    pub keys: &'a [KeyPress],
    /// What may follow them, as (key, command name).
    pub entries: Vec<(String, String)>,
    pub rule: Color,
}

impl WhichKey<'_> {
    /// The keys in columns, filled top to bottom, as many as fit `width`;
    /// none while no sequence is pending.
    pub fn sheet(&self, t: &Theme, width: u16) -> Option<Sheet> {
        if self.keys.is_empty() || self.entries.is_empty() {
            return None;
        }
        let entry_w = self
            .entries
            .iter()
            .map(|(_, l)| UnicodeWidthStr::width(l.as_str()))
            .max()
            .unwrap_or(0)
            + 2
            + 8;
        let cols = ((width as usize).saturating_sub(2) / (entry_w + 4)).max(1);
        let rows = self.entries.len().div_ceil(cols).max(1);
        let groups: Vec<SheetGroup> = self
            .entries
            .chunks(rows)
            .map(|chunk| SheetGroup {
                title: Line::default(),
                lines: chunk
                    .iter()
                    .map(|(k, label)| {
                        Line::from(vec![
                            Span::styled(format!("  {k:<6}"), Style::new().fg(t.key)),
                            Span::raw(label.clone()),
                        ])
                    })
                    .collect(),
                wide: false,
            })
            .collect();
        let mut body = layout_groups(&groups, width as usize);
        body.remove(0);
        Some(Sheet {
            rule: self.rule,
            title: Line::from(Span::styled(format_keys(self.keys), Style::new().fg(t.key))),
            aside: Line::from(key_hint(t, "ESC", "cancel")),
            body,
            scroll: None,
        })
    }
}

impl Component for WhichKey<'_> {
    type Msg = ();

    /// The sheet at the bottom of `area`, while a sequence is pending.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        if let Some(sheet) = self.sheet(t, area.width) {
            sheet::draw(f, t, area, sheet);
        }
    }
}
