//! Key routing: the confirm > search > prompt > help > transient > keymap
//! priority chain.

use ratatui::crossterm::event::{KeyEvent, KeyEventKind};

use crate::git::app::menu::TransientResult;
use crate::ui::component::{Component, Handled};
use crate::ui::confirm::Answer;
use crate::ui::key_seq::Typed;
use crate::ui::keymap::{KeyPress, normalize};
use crate::ui::prompt::Asked;

use super::{App, Input, PendingAction};

impl App {
    pub fn on_key(&mut self, ev: KeyEvent) {
        if ev.kind != KeyEventKind::Press {
            return;
        }
        let kp = normalize(&ev);
        self.message = None;

        if self.confirm.is_some() {
            self.on_confirm_key(&kp);
            return;
        }
        if self.search.is_open() {
            self.on_search_key(&kp);
            return;
        }
        if self.prompt.is_open() {
            self.on_prompt_key(&kp);
            return;
        }
        if let Some(help) = self.help.as_mut() {
            if let Handled::Emit(()) = help.handle_key(&kp) {
                self.help = None;
            }
            return;
        }
        if let Some(transient) = self.transient.as_mut() {
            match transient.on_key(&kp) {
                TransientResult::Consumed => {}
                TransientResult::Cancel => self.close_transient(),
                TransientResult::Unbound => {
                    self.message = Some("key not bound in this menu".into());
                }
                TransientResult::Prompt { key, desc, picker } => {
                    // Prompt for the value over the still-open transient; the
                    // submit callback hands it back to the menu to parse.
                    // An empty answer clears the value.
                    let flow = [transient.title(), desc];
                    let on_submit = move |app: &mut App, value: String| {
                        if let Some(t) = app.transient.as_mut()
                            && let Err(e) = t.set_value(key, &value)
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
                // The menu stays open to show the variable's new value.
                TransientResult::Variable { action, .. } => {
                    if self.permit_action(&action) {
                        self.invoke_transient(action);
                    }
                }
                // A blocked action leaves the menu open.
                TransientResult::Invoke(action) => {
                    if self.permit_action(&action) {
                        let menu = self.transient.take();
                        self.close_transient();
                        self.invoke_transient(action);
                        self.prompt.carry(menu);
                    }
                }
            }
            return;
        }

        let kind = self.buffer_kind();
        match self.keys.at(kind).handle_key(&kp) {
            Handled::Emit(Typed::Command(cmd)) => self.dispatch(cmd),
            Handled::Emit(Typed::Undefined(undefined)) => self.message = Some(undefined),
            Handled::Ignored => self.on_search_key(&kp),
            Handled::Consumed => {}
        }
    }

    /// The open search line takes every key; otherwise ESC clears the
    /// active query.
    fn on_search_key(&mut self, kp: &KeyPress) {
        if let Handled::Emit(message) = self.searching().handle_key(kp) {
            self.message = Some(message);
        }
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
