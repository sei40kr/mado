//! Data-driven transient menus (Magit's popup system). A menu is pure data:
//! groups of switches and actions over a typed set of choices (`S`), which
//! is the backend-vocabulary options type the actions need. Switches flip
//! fields of `S`; an action turns the current `S` into the backend's action
//! type `A`. No CLI flag survives past a menu definition — the labels that
//! look like flags are display text, as in Magit.
//!
//! This is the engine, each backend defining its menus over its own `A`,
//! and the open menu with its sheet.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use unicode_width::UnicodeWidthStr;

use crate::theme::Theme;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::KeyPress;
use crate::ui::sheet::{self, Sheet, SheetGroup, command_line, key_hint, layout_groups};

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
        /// Prompt with a picker whose candidates the backend supplies. Its
        /// RET never submits empty text, so selecting the arg again while
        /// set clears it instead.
        picker: bool,
    },
    Action {
        key: &'static str,
        desc: &'static str,
        build: fn(&S) -> A,
    },
    /// A setting stored outside the menu (a git config variable): shows its
    /// current value, and selecting it hands `edit`'s action to the backend
    /// while the menu stays open. The backend writes the setting, re-reads
    /// it and stores it back through `OpenMenu::set_value`.
    Variable {
        key: &'static str,
        /// `None` hides the item (a branch variable while not on a branch).
        view: fn(&S) -> Option<VariableView>,
        edit: fn(&S) -> A,
        /// Store a re-read value; empty means unset.
        set: fn(&mut S, &str),
    },
}

/// What a `Variable` item shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableView {
    pub name: String,
    /// `None` while unset.
    pub value: Option<String>,
    /// A closed set of values, rendered inline with the current one lit.
    pub choices: Vec<String>,
    /// What applies while unset (`pull.rebase:true`, `default:false`),
    /// rendered after the choices.
    pub fallback: Option<String>,
}

impl<S, A> Item<S, A> {
    fn key(&self) -> &'static str {
        match self {
            Item::Switch { key, .. }
            | Item::Arg { key, .. }
            | Item::Action { key, .. }
            | Item::Variable { key, .. } => key,
        }
    }

    /// Scoped variables without a scope are hidden, and so unbound.
    fn visible(&self, choices: &S) -> bool {
        match self {
            Item::Variable { view, .. } => view(choices).is_some(),
            _ => true,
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
        picker: bool,
    },
    /// Edit the `Variable` item with this key as `action` says; the menu
    /// stays open and the re-read value comes back through `set_value`.
    Variable { key: &'static str, action: A },
    /// Run this action; menu closes.
    Invoke(A),
    /// Close without running anything.
    Cancel,
    /// Key didn't match any item.
    Unbound,
}

/// Whether an action may run here, as a backend's policy says; the menu
/// shows each action's gate beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// Runs; the note, when there is one, says why that is safe here.
    Open(Option<&'static str>),
    /// Runs, with a warning; the text is what to use instead.
    Warned(&'static str),
    /// Does not run; the text is what to use instead.
    Blocked(&'static str),
}

/// An open menu with its choice type erased, so an app can hold any menu
/// that yields its action type `A`.
pub trait OpenMenu<A> {
    fn title(&self) -> &'static str;
    fn on_key(&mut self, kp: &KeyPress) -> TransientResult<A>;
    /// Answer a `Prompt` for the `Arg` with `key`. `Err` is a message for
    /// the user; the previous value stays.
    fn set_value(&mut self, key: &str, text: &str) -> Result<(), String>;
    /// The menu's groups for the bottom sheet, each action beside its
    /// `gate`.
    fn render_groups(&self, t: &Theme, gate: &dyn Fn(&A) -> Gate) -> Vec<SheetGroup>;
    /// What each action item would run with the current choices.
    fn actions(&self) -> Vec<A>;
    /// Lines the sheet is scrolled down by (↓/↑, PgDn/PgUp), for a menu
    /// taller than the screen.
    fn scroll(&self) -> usize;
}

/// A currently-open transient: the definition, the choices made so far and
/// the multi-char key input buffer (switch keys like "-a" are two keystrokes).
pub struct TransientState<S: 'static, A: 'static> {
    def: &'static MenuDef<S, A>,
    pub choices: S,
    pending: String,
    scroll: usize,
}

impl<S: Default + 'static, A: 'static> TransientState<S, A> {
    pub fn new(def: &'static MenuDef<S, A>) -> Self {
        Self::with_choices(def, S::default())
    }
}

impl<S: 'static, A: 'static> TransientState<S, A> {
    /// Open with choices the backend prepared (a scope, loaded variables).
    pub fn with_choices(def: &'static MenuDef<S, A>, choices: S) -> Self {
        Self {
            def,
            choices,
            pending: String::new(),
            scroll: 0,
        }
    }

    fn items(&self) -> impl Iterator<Item = &'static Item<S, A>> + '_ {
        self.def
            .groups
            .iter()
            .flat_map(|g| g.items.iter())
            .filter(|i| i.visible(&self.choices))
    }

    /// The visible item bound to `key`; returned on its own so the caller
    /// can mutate the choices afterwards.
    fn item(&self, key: &str) -> Option<&'static Item<S, A>> {
        self.items().find(|i| i.key() == key)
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
        // No sheet has more lines than its items and two per group.
        let most = self.items().count() + 2 * self.def.groups.len();
        let scroll = |by: isize| (self.scroll.saturating_add_signed(by)).min(most);
        match kp.code {
            KeyCode::Down => self.scroll = scroll(1),
            KeyCode::Up => self.scroll = scroll(-1),
            KeyCode::PageDown => self.scroll = scroll(10),
            KeyCode::PageUp => self.scroll = scroll(-10),
            _ => {}
        }
        let KeyCode::Char(c) = kp.code else {
            return match kp.code {
                KeyCode::Down | KeyCode::Up | KeyCode::PageDown | KeyCode::PageUp => {
                    TransientResult::Consumed
                }
                _ => TransientResult::Unbound,
            };
        };
        self.pending.push(c);

        if let Some(item) = self.item(&self.pending) {
            self.pending.clear();
            match item {
                Item::Switch { toggle, .. } => {
                    toggle(&mut self.choices);
                    TransientResult::Consumed
                }
                Item::Arg {
                    picker: true,
                    set,
                    shown,
                    ..
                } if shown(&self.choices).is_some() => {
                    // Clearing parses "", which every picker arg accepts.
                    let _ = set(&mut self.choices, "");
                    TransientResult::Consumed
                }
                Item::Arg {
                    key, desc, picker, ..
                } => TransientResult::Prompt {
                    key,
                    desc,
                    picker: *picker,
                },
                Item::Action { build, .. } => TransientResult::Invoke(build(&self.choices)),
                Item::Variable { key, edit, .. } => TransientResult::Variable {
                    key,
                    action: edit(&self.choices),
                },
            }
        } else if self.items().any(|i| i.key().starts_with(&self.pending)) {
            TransientResult::Consumed
        } else {
            self.pending.clear();
            TransientResult::Unbound
        }
    }

    fn set_value(&mut self, key: &str, text: &str) -> Result<(), String> {
        match self.item(key) {
            Some(Item::Arg { set, .. }) => set(&mut self.choices, text.trim()),
            Some(Item::Variable { set, .. }) => {
                set(&mut self.choices, text.trim());
                Ok(())
            }
            _ => Err(format!("{key} takes no value")),
        }
    }

    fn scroll(&self) -> usize {
        self.scroll
    }

    fn actions(&self) -> Vec<A> {
        self.items()
            .filter_map(|item| match item {
                Item::Action { build, .. } => Some(build(&self.choices)),
                _ => None,
            })
            .collect()
    }

    fn render_groups(&self, t: &Theme, gate: &dyn Fn(&A) -> Gate) -> Vec<SheetGroup> {
        let g = &t.glyphs;
        let on = Style::new().fg(t.transient_argument);
        let off = Style::new().dim();
        let key_style = Style::new().fg(t.key);
        let mut out = Vec::new();
        for group in self.def.groups {
            // A group can lose all its items (scoped variables without a
            // scope); drop its title too.
            let items: Vec<&Item<S, A>> = group
                .items
                .iter()
                .filter(|i| i.visible(&self.choices))
                .collect();
            if items.is_empty() {
                continue;
            }
            let key_w = items.iter().map(|i| i.key().width()).max().unwrap_or(0) + 2;
            let label_w = items
                .iter()
                .map(|i| match i {
                    Item::Switch { label, .. } => label.width(),
                    Item::Arg { label, shown, .. } => {
                        label.width() + shown(&self.choices).map_or(0, |v| v.width() + 1)
                    }
                    Item::Action { desc, .. } => desc.width(),
                    Item::Variable { .. } => 0,
                })
                .max()
                .unwrap_or(0);
            let key = |k: &str| Span::styled(format!("  {k:<key_w$}"), key_style);
            let mut lines = Vec::new();
            let mut wide = false;
            for item in items {
                match item {
                    Item::Switch {
                        key: k,
                        label,
                        desc,
                        is_on,
                        ..
                    } => {
                        wide = true;
                        let (glyph, style) = if is_on(&self.choices) {
                            (g.on, on)
                        } else {
                            (g.off, off)
                        };
                        lines.push(Line::from(vec![
                            key(k),
                            Span::styled(format!("{glyph} {label:<label_w$}  "), style),
                            Span::raw(desc.to_string()),
                        ]));
                    }
                    Item::Arg {
                        key: k,
                        label,
                        desc,
                        shown,
                        ..
                    } => {
                        wide = true;
                        let (glyph, text, style) = match shown(&self.choices) {
                            Some(v) => (g.on, format!("{label} {v}"), on),
                            None => (g.off, label.to_string(), off),
                        };
                        lines.push(Line::from(vec![
                            key(k),
                            Span::styled(format!("{glyph} {text:<label_w$}  "), style),
                            Span::raw(desc.to_string()),
                        ]));
                    }
                    Item::Action {
                        key: k,
                        desc,
                        build,
                    } => {
                        let gate = gate(&build(&self.choices));
                        lines.push(action_line(t, key(k), desc, label_w, gate));
                    }
                    Item::Variable { key: k, view, .. } => {
                        wide = true;
                        if let Some(view) = view(&self.choices) {
                            lines.push(variable_line(t, key(k), &view));
                        }
                    }
                }
            }
            out.push(SheetGroup {
                title: Line::from(Span::styled(
                    group.title.to_string(),
                    Style::new()
                        .fg(t.section_heading)
                        .add_modifier(Modifier::BOLD),
                )),
                lines,
                wide,
            });
        }
        out
    }
}

/// `key desc`, and when the policy has a say, its mark and what to use
/// instead (or why it is safe) in a column after the longest description.
fn action_line(
    t: &Theme,
    key: Span<'static>,
    desc: &str,
    desc_w: usize,
    gate: Gate,
) -> Line<'static> {
    let padded = format!("{desc:<desc_w$}   ");
    let spans = match gate {
        Gate::Open(None) => vec![key, Span::raw(desc.to_string())],
        Gate::Open(Some(note)) => vec![
            key,
            Span::raw(padded),
            Span::styled("✓   ", Style::new().fg(t.success)),
            Span::styled(note, Style::new().dim()),
        ],
        Gate::Warned(instead) => vec![
            key,
            Span::raw(padded),
            Span::styled("⚠   ", Style::new().fg(t.warning)),
            Span::styled("→ ", Style::new().fg(t.menu_title)),
            Span::raw(instead),
        ],
        Gate::Blocked(instead) => vec![
            key.dim(),
            Span::styled(padded, Style::new().dim()),
            Span::styled("✗   ", Style::new().fg(t.error)),
            Span::styled("→ ", Style::new().fg(t.menu_title)),
            Span::raw(instead),
        ],
    };
    Line::from(spans)
}

/// `key name value`, or for a closed set every choice inline with the
/// current one lit (`[true|false|default:false]`).
fn variable_line(t: &Theme, key: Span<'static>, v: &VariableView) -> Line<'static> {
    let on = Style::new().fg(t.transient_argument).bold();
    let off = Style::new().dim();
    let mut spans = vec![key, Span::raw(format!("{:<32}", v.name))];
    if v.choices.is_empty() {
        spans.push(match &v.value {
            Some(value) => Span::styled(value.clone(), on),
            None => Span::styled("unset".to_string(), off),
        });
        return Line::from(spans);
    }
    spans.push(Span::styled("[".to_string(), off));
    for (i, choice) in v.choices.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("|".to_string(), off));
        }
        let lit = v.value.as_ref() == Some(choice);
        spans.push(Span::styled(choice.clone(), if lit { on } else { off }));
    }
    if let Some(fallback) = &v.fallback {
        spans.push(Span::styled("|".to_string(), off));
        let lit = v.value.is_none();
        spans.push(Span::styled(fallback.clone(), if lit { on } else { off }));
    }
    spans.push(Span::styled("]".to_string(), off));
    Line::from(spans)
}

/// The open menu, and which of the backend's menus it is (`K`).
pub struct Transient<A: 'static, K> {
    open: Option<(K, Box<dyn OpenMenu<A>>)>,
}

impl<A, K> Default for Transient<A, K> {
    fn default() -> Self {
        Self { open: None }
    }
}

impl<A, K: Copy> Transient<A, K> {
    pub fn kind(&self) -> Option<K> {
        self.open.as_ref().map(|(kind, _)| *kind)
    }
}

impl<A, K> Transient<A, K> {
    /// Open `menu` in place of any menu open.
    pub fn open(&mut self, kind: K, menu: Box<dyn OpenMenu<A>>) {
        self.open = Some((kind, menu));
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn menu(&self) -> Option<&dyn OpenMenu<A>> {
        self.open.as_ref().map(|(_, menu)| &**menu)
    }

    pub fn menu_mut(&mut self) -> Option<&mut dyn OpenMenu<A>> {
        self.open
            .as_mut()
            .map(|(_, menu)| &mut **menu as &mut dyn OpenMenu<A>)
    }
}

/// What a backend adds to an open menu's sheet.
#[derive(Default)]
pub struct MenuExtras {
    /// Beside the title: what the menu acts on.
    pub subject: Option<Line<'static>>,
    /// A column of its own beside the menu's groups.
    pub aside: Option<SheetGroup>,
    /// The command the menu is assembling, for the sheet's last line.
    pub preview: Option<String>,
}

/// A policy over which menu actions may run (the git guard).
pub struct Gating<'a, A> {
    /// Beside the menu's title: "guard strict".
    pub badge: String,
    /// The menu's first line: what a blocked action would break.
    pub note: Line<'static>,
    pub gate: Box<dyn Fn(&A) -> Gate + 'a>,
}

/// A `Transient` with what only the backend knows: the policy gating its
/// actions and what it adds to the sheet.
pub struct Shown<'a, A: 'static, K> {
    pub transient: &'a mut Transient<A, K>,
    /// `None` opens every action.
    pub gating: Option<Gating<'a, A>>,
    pub extras: MenuExtras,
    /// The backend's colour.
    pub rule: Color,
    /// Kept above an open prompt for context: keys go to the prompt, so
    /// it shows its top.
    pub behind: bool,
}

impl<A, K> Shown<'_, A, K> {
    /// The menu's title (and what it acts on), the guard's badge and note,
    /// its groups laid out across `width`, and the command it is assembling;
    /// `None` while no menu is open.
    pub fn sheet(&self, t: &Theme, width: u16) -> Option<Sheet> {
        let (_, menu) = self.transient.open.as_ref()?;
        let mut title = vec![Span::styled(
            menu.title().to_string(),
            Style::new().fg(t.menu_title).bold(),
        )];
        if let Some(subject) = &self.extras.subject {
            title.push(Span::raw(" "));
            title.extend(subject.spans.iter().cloned());
        }
        let mut aside = Vec::new();
        let mut body = Vec::new();
        let groups = match &self.gating {
            None => menu.render_groups(t, &|_| Gate::Open(None)),
            Some(g) => {
                aside.push(Span::styled("guard ", Style::new().dim()));
                let level = g.badge.strip_prefix("guard ").unwrap_or(&g.badge);
                aside.push(Span::styled(level.to_string(), Style::new().bold()));
                aside.push(Span::styled(" · ", Style::new().dim()));
                body.push(g.note.clone());
                menu.render_groups(t, &*g.gate)
            }
        };
        aside.extend(key_hint(t, "C-g", "quit"));
        let mut groups = groups;
        groups.extend(self.extras.aside.clone());
        body.push(Line::default());
        body.extend(layout_groups(&groups, width.saturating_sub(2) as usize));
        if let Some(cmd) = &self.extras.preview {
            body.push(Line::default());
            body.push(command_line(t, cmd));
        }
        Some(Sheet {
            rule: self.rule,
            title: Line::from(title),
            aside: Line::from(aside),
            body,
            scroll: (!self.behind).then(|| menu.scroll()),
        })
    }
}

impl<A, K> Component for Shown<'_, A, K> {
    type Msg = TransientResult<A>;

    /// The open menu takes every key. Closing it is its own business; what
    /// else it cannot settle (a prompt, an action) goes to the parent, and
    /// an action leaves the menu open until the parent takes it.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<TransientResult<A>> {
        let Some((_, menu)) = self.transient.open.as_mut() else {
            return Handled::Ignored;
        };
        match menu.on_key(key) {
            TransientResult::Consumed => Handled::Consumed,
            TransientResult::Cancel => {
                self.transient.open = None;
                Handled::Consumed
            }
            asked => Handled::Emit(asked),
        }
    }

    /// The sheet at the bottom of `area`.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        if let Some(sheet) = self.sheet(t, area.width) {
            sheet::draw(f, t, area, sheet);
        }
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
    fn an_action_leaves_the_menu_open_and_cancelling_closes_it() {
        let mut open: Transient<bool, char> = Transient::default();
        open.open('t', Box::new(TransientState::new(&MENU)));
        let mut shown = Shown {
            transient: &mut open,
            gating: None,
            extras: MenuExtras::default(),
            rule: Color::Reset,
            behind: false,
        };
        assert!(matches!(
            shown.handle_key(&key('a')),
            Handled::Emit(TransientResult::Invoke(false))
        ));
        assert_eq!(shown.transient.kind(), Some('t'));
        let esc = KeyPress::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(matches!(shown.handle_key(&esc), Handled::Consumed));
        assert_eq!(shown.transient.kind(), None);
    }

    #[test]
    fn unknown_key_is_unbound() {
        let mut st = TransientState::new(&MENU);
        assert_eq!(st.on_key(&key('z')), TransientResult::Unbound);
        assert!(st.pending.is_empty());
    }

    /// A variable item hidden while its scope (the `Option`) is unset.
    static VARS: MenuDef<Option<String>, &'static str> = MenuDef {
        title: "Vars",
        groups: &[Group {
            title: "Configure",
            items: &[Item::Variable {
                key: "r",
                view: |scope| {
                    Some(VariableView {
                        name: format!("branch.{}.rebase", scope.as_ref()?),
                        value: Some("true".into()),
                        choices: vec!["true".into(), "false".into()],
                        fallback: Some("default:false".into()),
                    })
                },
                edit: |_| "edit",
                set: |_, _| {},
            }],
        }],
    };

    #[test]
    fn variables_hide_without_scope_and_edit_with_one() {
        let mut st = TransientState::new(&VARS);
        assert!(
            st.render_groups(&Theme::default(), &|_| Gate::Open(None))
                .is_empty()
        );
        assert_eq!(st.on_key(&key('r')), TransientResult::Unbound);

        let mut st = TransientState::with_choices(&VARS, Some("main".into()));
        assert_eq!(
            st.on_key(&key('r')),
            TransientResult::Variable {
                key: "r",
                action: "edit"
            }
        );
        let groups = st.render_groups(&Theme::default(), &|_| Gate::Open(None));
        assert_eq!(
            groups[0].lines[0].to_string().trim_end(),
            "  r  branch.main.rebase              [true|false|default:false]"
        );
    }

    #[test]
    fn arrows_scroll_the_sheet_and_keep_the_menu_open() {
        let mut st = TransientState::new(&MENU);
        let down = KeyPress::new(KeyCode::Down, KeyModifiers::NONE);
        let up = KeyPress::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(st.on_key(&down), TransientResult::Consumed);
        assert_eq!(st.scroll(), 1);
        for _ in 0..10 {
            st.on_key(&down);
        }
        // Two items and one group: never more than four lines to pass.
        assert_eq!(st.scroll(), 4);
        st.on_key(&up);
        assert_eq!(st.scroll(), 3);
    }

    #[test]
    fn switch_then_action() {
        let mut st = TransientState::new(&MENU);
        st.on_key(&key('-'));
        st.on_key(&key('s'));
        assert_eq!(st.on_key(&key('a')), TransientResult::Invoke(true));
    }
}
