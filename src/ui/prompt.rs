//! The open prompt: an input, with the menu whose action opened it kept
//! dimmed above until the flow ends, and the answers given to each prompt.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::theme::Theme;
use crate::ui::component::{Component, Handled};
use crate::ui::input::{History, Input, InputResult, InputState};
use crate::ui::keymap::KeyPress;
use crate::ui::sheet::{self, Sheet};
use crate::ui::transient::Transient;

/// `A` is the app the inputs' callbacks drive; `T` and `K` are the action
/// type and the kind of the menu behind.
pub struct Prompt<A, T: 'static, K> {
    open: Option<Open<A, T, K>>,
    /// Earlier answers to each prompt, for M-p / M-n.
    history: History,
    /// The backend's colour, which rules a picker's sheet.
    accent: fn(&Theme) -> Color,
}

struct Open<A, T: 'static, K> {
    input: Input<A>,
    /// It closes with the prompt.
    behind: Transient<T, K>,
}

/// What a key the prompt takes tells its parent.
#[allow(clippy::large_enum_variant)] // one per key, handled at once
pub enum Asked<A, T: 'static, K> {
    Cancelled,
    /// RET: the parent runs `input`'s submit with the app, then hands
    /// `behind` to `carry`, so a prompt the answer opens keeps the menu.
    Answered {
        input: Input<A>,
        value: String,
        behind: Transient<T, K>,
    },
}

impl<A, T, K> Prompt<A, T, K> {
    pub fn new(accent: fn(&Theme) -> Color) -> Self {
        Self {
            open: None,
            history: History::default(),
            accent,
        }
    }

    /// Open `input` in place of any prompt open, with its earlier answers.
    pub fn open(&mut self, mut input: Input<A>) {
        self.history.attach(&mut input.state);
        self.open = Some(Open {
            input,
            behind: Transient::default(),
        });
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn input(&self) -> Option<&Input<A>> {
        self.open.as_ref().map(|o| &o.input)
    }

    pub fn input_mut(&mut self) -> Option<&mut Input<A>> {
        self.open.as_mut().map(|o| &mut o.input)
    }

    /// Close the prompt, handing back its input.
    pub fn take(&mut self) -> Option<Input<A>> {
        self.open.take().map(|o| o.input)
    }

    /// The open input's sheet and the menu kept behind it, apart, so the
    /// parent can show both.
    pub fn parts(&mut self) -> Option<(InputSheet<'_>, &mut Transient<T, K>)> {
        let open = self.open.as_mut()?;
        let sheet = InputSheet {
            input: &open.input.state,
            menu: open.behind.menu().map(|m| m.title()),
            accent: self.accent,
        };
        Some((sheet, &mut open.behind))
    }

    /// Keep `menu`, whose action has just run, dimmed above the prompt that
    /// action opened; with none open, the menu closes.
    pub fn carry(&mut self, menu: Transient<T, K>) {
        if let Some(open) = self.open.as_mut() {
            open.behind = menu;
        }
    }
}

impl<A, T, K> Component for Prompt<A, T, K> {
    type Msg = Asked<A, T, K>;

    /// The open prompt takes every key.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<Asked<A, T, K>> {
        let Some(mut open) = self.open.take() else {
            return Handled::Ignored;
        };
        match open.input.state.on_key(key) {
            InputResult::Consumed => {
                open.input.refresh();
                self.open = Some(open);
                Handled::Consumed
            }
            InputResult::Cancel => Handled::Emit(Asked::Cancelled),
            InputResult::Submit(value) => {
                self.history.record(&open.input.state, &value);
                Handled::Emit(Asked::Answered {
                    input: open.input,
                    value,
                    behind: open.behind,
                })
            }
        }
    }

    /// The input's sheet at the bottom of `area`.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        if let Some((mut sheet, _)) = self.parts() {
            sheet.draw(f, area, t);
        }
    }
}

/// What an open prompt shows: its input's sheet.
pub struct InputSheet<'a> {
    pub input: &'a InputState,
    /// The title of the menu the prompt came from, for one without crumbs.
    pub menu: Option<&'static str>,
    /// The backend's colour, which rules a picker's sheet.
    pub accent: fn(&Theme) -> Color,
}

impl InputSheet<'_> {
    /// The sheet in `area`, whose rows bound a picker's list.
    pub fn sheet(&self, t: &Theme, area: Rect) -> Sheet {
        let accent = (self.accent)(t);
        sheet::input_sheet(t, self.input, self.menu, accent, area.width, area.height)
    }
}

impl Component for InputSheet<'_> {
    type Msg = ();

    /// The sheet at the bottom of `area`.
    fn draw(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        sheet::draw(f, t, area, self.sheet(t, area));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;
    use crate::ui::transient::{MenuDef, TransientState};

    static MENU: MenuDef<(), ()> = MenuDef {
        title: "Branch",
        groups: &[],
    };

    fn menu() -> Transient<(), ()> {
        let mut menu = Transient::default();
        menu.open((), Box::new(TransientState::new(&MENU)));
        menu
    }

    /// The title of the menu behind the open prompt.
    fn title_behind(prompt: &mut Prompt<(), (), ()>) -> Option<&'static str> {
        prompt.parts()?.0.menu
    }

    fn press(prompt: &mut Prompt<(), (), ()>, code: KeyCode) -> Handled<Asked<(), (), ()>> {
        prompt.handle_key(&KeyPress::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn the_menu_behind_goes_on_to_a_follow_up_prompt_and_closes_with_the_last() {
        let mut prompt = Prompt::new(|t| t.pill_git);
        prompt.carry(menu());
        assert!(title_behind(&mut prompt).is_none(), "no prompt to keep it");

        prompt.open(Input::plain("Name", |_, _| {}));
        prompt.carry(menu());
        press(&mut prompt, KeyCode::Char('x'));
        let Handled::Emit(Asked::Answered { value, behind, .. }) =
            press(&mut prompt, KeyCode::Enter)
        else {
            panic!("RET answers");
        };
        assert_eq!(value, "x");
        prompt.open(Input::plain("Start", |_, _| {}));
        prompt.carry(behind);
        assert_eq!(title_behind(&mut prompt), Some("Branch"));

        assert!(matches!(
            press(&mut prompt, KeyCode::Esc),
            Handled::Emit(Asked::Cancelled)
        ));
        assert!(!prompt.is_open() && title_behind(&mut prompt).is_none());
    }

    #[test]
    fn a_prompt_recalls_its_earlier_answers() {
        let mut prompt = Prompt::<(), (), ()>::new(|t| t.pill_git);
        prompt.open(Input::plain("Name", |_, _| {}));
        press(&mut prompt, KeyCode::Char('x'));
        press(&mut prompt, KeyCode::Enter);
        prompt.open(Input::plain("Name", |_, _| {}));
        prompt.handle_key(&KeyPress::new(KeyCode::Char('p'), KeyModifiers::ALT));
        assert_eq!(prompt.input().map(|i| i.state.text.as_str()), Some("x"));
    }
}
