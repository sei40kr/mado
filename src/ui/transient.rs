//! Data-driven transient menus (Magit's popup system). A menu is pure data:
//! groups of switches and actions over a typed set of choices (`S`), which
//! is the backend-vocabulary options type the actions need. Switches flip
//! fields of `S`; an action turns the current `S` into the backend's action
//! type `A`. No CLI flag survives past a menu definition — the labels that
//! look like flags are display text, as in Magit.
//!
//! This is the engine; each backend defines its menus over its own `A`.

use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::theme::Theme;
use crate::ui::keymap::KeyPress;

pub enum Item<S: 'static, A: 'static> {
    Switch {
        key: &'static str,
        label: &'static str,
        desc: &'static str,
        toggle: fn(&mut S),
        is_on: fn(&S) -> bool,
    },
    /// A choice that takes a typed value. Selecting it prompts; the text is
    /// parsed by `set` (empty clears) and `shown` renders the current value.
    Arg {
        key: &'static str,
        label: &'static str,
        desc: &'static str,
        set: fn(&mut S, &str) -> Result<(), String>,
        shown: fn(&S) -> Option<String>,
        /// Prompt with the revision picker. Its RET never submits empty
        /// text, so selecting the arg again clears it instead.
        revision: bool,
    },
    Action {
        key: &'static str,
        desc: &'static str,
        build: fn(&S) -> A,
    },
}

impl<S, A> Item<S, A> {
    fn key(&self) -> &'static str {
        match self {
            Item::Switch { key, .. } | Item::Arg { key, .. } | Item::Action { key, .. } => key,
        }
    }
}

pub struct Group<S: 'static, A: 'static> {
    pub title: &'static str,
    pub items: &'static [Item<S, A>],
}

pub struct MenuDef<S: 'static, A: 'static> {
    pub title: &'static str,
    pub groups: &'static [Group<S, A>],
}

/// Outcome of feeding one key to an open transient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransientResult<A> {
    /// Key consumed (switch toggled or prefix pending); keep the menu open.
    Consumed,
    /// Prompt for the value of the `Arg` item with this key; the menu stays
    /// open and the answer comes back through `OpenMenu::set_value`.
    Prompt {
        key: &'static str,
        desc: &'static str,
        revision: bool,
    },
    /// Run this action; menu closes.
    Invoke(A),
    /// Close without running anything.
    Cancel,
    /// Key didn't match any item.
    Unbound,
}

/// An open menu with its choice type erased, so an app can hold any menu
/// that yields its action type `A`.
pub trait OpenMenu<A> {
    fn title(&self) -> &'static str;
    fn on_key(&mut self, kp: &KeyPress) -> TransientResult<A>;
    /// Answer a `Prompt` for the `Arg` with `key`. `Err` is a message for
    /// the user; the previous value stays.
    fn set_value(&mut self, key: &str, text: &str) -> Result<(), String>;
    /// Lines for the bottom panel.
    fn render_lines(&self, t: &Theme) -> Vec<Line<'static>>;
}

/// A currently-open transient: the definition, the choices made so far and
/// the multi-char key input buffer (switch keys like "-a" are two keystrokes).
pub struct TransientState<S: 'static, A: 'static> {
    def: &'static MenuDef<S, A>,
    pub choices: S,
    pending: String,
}

impl<S: Default + 'static, A: 'static> TransientState<S, A> {
    pub fn new(def: &'static MenuDef<S, A>) -> Self {
        Self {
            def,
            choices: S::default(),
            pending: String::new(),
        }
    }
}

impl<S: 'static, A: 'static> TransientState<S, A> {
    fn items(&self) -> impl Iterator<Item = &'static Item<S, A>> + use<S, A> {
        self.def.groups.iter().flat_map(|g| g.items.iter())
    }
}

impl<S: 'static, A: 'static> OpenMenu<A> for TransientState<S, A> {
    fn title(&self) -> &'static str {
        self.def.title
    }

    fn on_key(&mut self, kp: &KeyPress) -> TransientResult<A> {
        if kp.code == KeyCode::Esc
            || (kp.code == KeyCode::Char('g') && kp.mods.contains(KeyModifiers::CONTROL))
        {
            if self.pending.is_empty() {
                return TransientResult::Cancel;
            }
            self.pending.clear();
            return TransientResult::Consumed;
        }
        let KeyCode::Char(c) = kp.code else {
            return TransientResult::Unbound;
        };
        self.pending.push(c);

        if let Some(item) = self.items().find(|i| i.key() == self.pending) {
            self.pending.clear();
            match item {
                Item::Switch { toggle, .. } => {
                    toggle(&mut self.choices);
                    TransientResult::Consumed
                }
                Item::Arg {
                    revision: true,
                    set,
                    shown,
                    ..
                } if shown(&self.choices).is_some() => {
                    // Clearing parses "", which every revision arg accepts.
                    let _ = set(&mut self.choices, "");
                    TransientResult::Consumed
                }
                Item::Arg {
                    key,
                    desc,
                    revision,
                    ..
                } => TransientResult::Prompt {
                    key,
                    desc,
                    revision: *revision,
                },
                Item::Action { build, .. } => TransientResult::Invoke(build(&self.choices)),
            }
        } else if self.items().any(|i| i.key().starts_with(&self.pending)) {
            TransientResult::Consumed
        } else {
            self.pending.clear();
            TransientResult::Unbound
        }
    }

    fn set_value(&mut self, key: &str, text: &str) -> Result<(), String> {
        match self.items().find(|i| i.key() == key) {
            Some(Item::Arg { set, .. }) => set(&mut self.choices, text.trim()),
            _ => Err(format!("{key} takes no value")),
        }
    }

    fn render_lines(&self, t: &Theme) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        for group in self.def.groups {
            out.push(Line::from(Span::styled(
                group.title.to_string(),
                Style::new().fg(t.menu_title).add_modifier(Modifier::BOLD),
            )));
            for item in group.items {
                match item {
                    Item::Switch {
                        key,
                        label,
                        desc,
                        is_on,
                        ..
                    } => {
                        let style = if is_on(&self.choices) {
                            Style::new().fg(t.transient_argument).bold()
                        } else {
                            Style::new().dim()
                        };
                        out.push(Line::from(vec![
                            Span::raw(" "),
                            Span::styled(format!("{key:<4}"), Style::new().fg(t.key)),
                            Span::styled(format!("{label:<26}"), style),
                            Span::raw(desc.to_string()),
                        ]));
                    }
                    Item::Arg {
                        key,
                        label,
                        desc,
                        shown,
                        ..
                    } => {
                        let (text, style) = match shown(&self.choices) {
                            Some(v) => (
                                format!("{label} {v}"),
                                Style::new().fg(t.transient_argument).bold(),
                            ),
                            None => (label.to_string(), Style::new().dim()),
                        };
                        out.push(Line::from(vec![
                            Span::raw(" "),
                            Span::styled(format!("{key:<4}"), Style::new().fg(t.key)),
                            Span::styled(format!("{text:<26}"), style),
                            Span::raw(desc.to_string()),
                        ]));
                    }
                    Item::Action { key, desc, .. } => {
                        out.push(Line::from(vec![
                            Span::raw(" "),
                            Span::styled(format!("{key:<4}"), Style::new().fg(t.key)),
                            Span::raw(desc.to_string()),
                        ]));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> KeyPress {
        KeyPress::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    /// One switch (`-s`) and one action (`a`) reporting the switch's state.
    static MENU: MenuDef<bool, bool> = MenuDef {
        title: "Test",
        groups: &[Group {
            title: "Items",
            items: &[
                Item::Switch {
                    key: "-s",
                    label: "--switch",
                    desc: "A switch",
                    toggle: |on| *on = !*on,
                    is_on: |on| *on,
                },
                Item::Action {
                    key: "a",
                    desc: "Report the switch",
                    build: |on| *on,
                },
            ],
        }],
    };

    #[test]
    fn esc_cancels() {
        let mut st = TransientState::new(&MENU);
        let esc = KeyPress::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(st.on_key(&esc), TransientResult::Cancel);
    }

    #[test]
    fn esc_with_a_pending_prefix_only_clears_it() {
        let mut st = TransientState::new(&MENU);
        st.on_key(&key('-'));
        let esc = KeyPress::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(st.on_key(&esc), TransientResult::Consumed);
        assert_eq!(st.on_key(&key('a')), TransientResult::Invoke(false));
    }

    #[test]
    fn unknown_key_is_unbound() {
        let mut st = TransientState::new(&MENU);
        assert_eq!(st.on_key(&key('z')), TransientResult::Unbound);
        assert!(st.pending.is_empty());
    }

    #[test]
    fn switch_then_action() {
        let mut st = TransientState::new(&MENU);
        st.on_key(&key('-'));
        st.on_key(&key('s'));
        assert_eq!(st.on_key(&key('a')), TransientResult::Invoke(true));
    }
}
