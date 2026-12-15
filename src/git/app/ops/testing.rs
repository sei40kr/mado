//! Test helpers for the menu families: answer a prompt, wait for a
//! mutation, draw a menu, stop git in an operation.

use std::sync::Arc;

use crossbeam_channel::Receiver;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use crate::app::AppEvent;
use crate::git::fake::FakeGit;
use crate::git::types::RepoState;
use crate::ui::component::Component;
use crate::ui::keymap::KeyPress;

use super::super::command::Menu;
use super::super::tests::{recv, status_app};
use super::super::{App, Event};

/// Type `text` into the open prompt and submit it. With no candidate
/// matching, a picker submits the text itself.
pub(super) fn answer(app: &mut App, text: &str) {
    app.prompt.input_mut().expect("a prompt is open").state.text = text.into();
    app.handle_key(&KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
}

/// Feed events back, as the main loop would, until a background mutation
/// finishes; the refresh an earlier mutation started may come first.
pub(super) fn finish(app: &mut App, rx: &Receiver<AppEvent>) {
    loop {
        let ev = recv(rx);
        let done = matches!(ev, Event::GitDone { .. });
        app.update(ev);
        if done {
            return;
        }
    }
}

/// `menu` opened over the status buffer, tall enough for the largest menu.
pub(super) fn render_menu(menu: Menu) -> TestBackend {
    let mut app = status_app().0;
    app.open_transient(menu);
    let mut terminal = Terminal::new(TestBackend::new(72, 30)).unwrap();
    let theme = app.theme.clone();
    terminal.draw(|f| app.draw(f, f.area(), &theme)).unwrap();
    terminal.backend().clone()
}

/// The status buffer of a repository git stopped in `state`.
pub(super) fn stopped_app(state: RepoState) -> (App, Arc<FakeGit>, Receiver<AppEvent>) {
    let (mut app, fake, rx) = status_app();
    app.snapshot.as_mut().unwrap().state = Some(state);
    (app, fake, rx)
}
