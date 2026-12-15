//! Key routing: the confirm > search > prompt > help > transient > keymap
//! priority chain.

use crate::git::app::menu::TransientResult;
use crate::ui::component::{Component, Handled};
use crate::ui::confirm::Answer;
use crate::ui::key_seq::Typed;
use crate::ui::keymap::KeyPress;
use crate::ui::prompt::Asked;
use crate::ui::transient::{MenuExtras, Shown};

use super::{App, Input, PendingAction, guard};

impl App {
    /// `Ignored` when nothing takes the key: ESC with nothing open, no
    /// pending sequence and no active search, or a key nothing binds.
    pub(super) fn on_key(&mut self, kp: &KeyPress) -> Handled<()> {
        self.message = None;

        if self.confirm.is_some() {
            self.on_confirm_key(kp);
            return Handled::Consumed;
        }
        if self.search.is_open() {
            return self.on_search_key(kp);
        }
        if self.prompt.is_open() {
            self.on_prompt_key(kp);
            return Handled::Consumed;
        }
        if let Some(help) = self.help.as_mut() {
            if let Handled::Emit(()) = help.handle_key(kp) {
                self.help = None;
            }
            return Handled::Consumed;
        }
        if self.transient.is_open() {
            self.on_transient_key(kp);
            return Handled::Consumed;
        }

        let kind = self.buffer_kind();
        match self.keys.at(kind).handle_key(kp) {
            Handled::Emit(Typed::Command(cmd)) => self.dispatch(cmd),
            Handled::Emit(Typed::Undefined(undefined)) => self.message = Some(undefined),
            Handled::Ignored => return self.on_search_key(kp),
            Handled::Consumed => {}
        }
        Handled::Consumed
    }

    /// The open menu takes every key and hands on what it cannot settle:
    /// a value to ask for, an action to run.
    fn on_transient_key(&mut self, kp: &KeyPress) {
        let handled = Shown {
            extras: MenuExtras {
                preview: self.menu_preview(),
                ..MenuExtras::default()
            },
            gating: guard::gating(self.colocated.as_ref(), self.conflicted()),
            transient: &mut self.transient,
            rule: self.theme.pill_git,
            behind: false,
        }
        .handle_key(kp);
        let Handled::Emit(asked) = handled else {
            return;
        };
        match asked {
            TransientResult::Unbound => self.message = Some("key not bound in this menu".into()),
            TransientResult::Prompt { key, desc, picker } => self.ask_value(key, desc, picker),
            // The menu stays open to show the variable's new value.
            TransientResult::Variable { action, .. } => {
                if self.permit_action(&action) {
                    self.invoke_transient(action);
                }
            }
            // A blocked action leaves the menu open.
            TransientResult::Invoke(action) => {
                if self.permit_action(&action) {
                    let menu = std::mem::take(&mut self.transient);
                    self.invoke_transient(action);
                    self.prompt.carry(menu);
                }
            }
            TransientResult::Consumed | TransientResult::Cancel => {}
        }
    }

    /// Prompt for the value of the open menu's argument `key` over the
    /// menu, which parses the answer; an empty one clears the value.
    fn ask_value(&mut self, key: &'static str, desc: &'static str, picker: bool) {
        let flow = self
            .transient
            .menu()
            .map(|m| m.title())
            .into_iter()
            .chain([desc]);
        let on_submit = move |app: &mut App, value: String| {
            if let Some(menu) = app.transient.menu_mut()
                && let Err(e) = menu.set_value(key, &value)
            {
                app.message = Some(e);
            }
        };
        let input = if picker {
            Input::picker(desc, self.arg_candidates(key), on_submit)
        } else {
            Input::plain(desc, on_submit)
        };
        self.prompt.open(input.crumbs(flow).allow_empty());
    }

    /// The open search line takes every key; otherwise ESC clears the
    /// active query.
    fn on_search_key(&mut self, kp: &KeyPress) -> Handled<()> {
        match self.searching().handle_key(kp) {
            Handled::Emit(message) => self.message = Some(message),
            Handled::Consumed => {}
            Handled::Ignored => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// The answer runs with the prompt closed, so `on_submit` is free to
    /// open a follow-up prompt (a branch's start point after its name),
    /// which keeps the menu behind.
    fn on_prompt_key(&mut self, kp: &KeyPress) {
        match self.prompt.handle_key(kp) {
            Handled::Emit(Asked::Cancelled) => self.message = Some("aborted".into()),
            Handled::Emit(Asked::Answered {
                input,
                value,
                behind,
            }) => {
                if let Err(e) = input.submit(self, value) {
                    self.message = Some(e.into());
                }
                self.prompt.carry(behind);
            }
            Handled::Consumed | Handled::Ignored => {}
        }
    }

    fn on_confirm_key(&mut self, kp: &KeyPress) {
        let Some(mut confirm) = self.confirm.take() else {
            return;
        };
        if let Handled::Emit(Answer::Yes) = confirm.handle_key(kp) {
            match confirm.action {
                PendingAction::Git { desc, run } => self.run_bg(desc, run),
            }
        } else {
            self.message = Some("aborted".into());
        }
    }
}
