//! Key routing: the confirm > input > help > transient > keymap priority
//! chain.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::git::app::menu::TransientResult;
use crate::ui::input::InputResult;
use crate::ui::keymap::{KeyPress, Lookup, normalize};

use super::{App, Input, PendingAction};

impl App {
    pub fn on_key(&mut self, ev: KeyEvent) {
        if ev.kind != KeyEventKind::Press {
            return;
        }
        self.route_key(ev);
        // The menu an action came from stays in view while its prompts
        // are open, and a prompt recalls its earlier answers.
        match self.input.as_mut() {
            Some(input) => self.history.attach(&mut input.state),
            None => self.behind = None,
        }
    }

    fn route_key(&mut self, ev: KeyEvent) {
        let kp = normalize(&ev);
        self.message = None;

        if self.confirm.is_some() {
            self.on_confirm_key(&kp);
            return;
        }
        if let Some(mut input) = self.input.take() {
            // Take the input out so the callbacks can borrow `self` freely;
            // a `Consumed` edit restores it, and `on_submit` is free to open a
            // follow-up prompt (e.g. a branch's start point after its name).
            match input.state.on_key(&kp) {
                InputResult::Consumed => {
                    input.changed(self);
                    self.input = Some(input);
                }
                InputResult::Cancel => {
                    input.cancelled(self);
                    self.message = Some("aborted".into());
                }
                InputResult::Submit(value) => {
                    self.history.record(&input.state, &value);
                    if let Err(e) = input.submit(self, value) {
                        self.message = Some(e.into());
                    }
                }
            }
            return;
        }
        if self.show_help {
            let ctrl = kp.mods.contains(KeyModifiers::CONTROL);
            match kp.code {
                KeyCode::Char('q') | KeyCode::Esc | KeyCode::Char('?') => self.show_help = false,
                KeyCode::Char('j') | KeyCode::Down => self.help_scroll += 1,
                KeyCode::Char('k') | KeyCode::Up => {
                    self.help_scroll = self.help_scroll.saturating_sub(1)
                }
                KeyCode::Char('d') if ctrl => self.help_scroll += 10,
                KeyCode::Char('u') if ctrl => {
                    self.help_scroll = self.help_scroll.saturating_sub(10)
                }
                KeyCode::PageDown => self.help_scroll += 10,
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
                KeyCode::Home | KeyCode::Char('g') => self.help_scroll = 0,
                // Clamped down to the last line by render.
                KeyCode::End | KeyCode::Char('G') => self.help_scroll = usize::MAX,
                _ => {}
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
                    self.input = Some(input.allow_empty());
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
                        self.behind = menu;
                        self.invoke_transient(action);
                    }
                }
            }
            return;
        }

        if kp.code == KeyCode::Esc {
            if !self.pending.is_empty() {
                self.pending.clear();
            } else if self.search.query.take().is_some() {
                self.message = Some("search cleared".into());
            }
            return;
        }
        self.pending.push(kp);
        match self.keymaps.lookup(self.buffer_kind(), &self.pending) {
            Lookup::Command(cmd) => {
                self.pending.clear();
                self.dispatch(cmd);
            }
            Lookup::Pending => {}
            Lookup::Unbound => {
                if self.pending.len() > 1 {
                    self.message = Some(format!(
                        "{} is undefined",
                        crate::ui::keymap::format_keys(&self.pending)
                    ));
                }
                self.pending.clear();
            }
        }
    }

    fn on_confirm_key(&mut self, kp: &KeyPress) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if matches!(
            kp.code,
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter
        ) {
            match confirm.action {
                PendingAction::Git { desc, run } => self.run_bg(desc, run),
            }
        } else {
            self.message = Some("aborted".into());
        }
    }
}
