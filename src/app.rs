//! The session: the backend driving the repository, and the event loop's
//! entry points routed to it. Every arm is a one-line delegation.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;

use crate::jj;

/// Everything the main loop drains: terminal input, the repository
/// watcher, and each backend's worker completions.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // events are few and short-lived
pub enum AppEvent {
    Key(KeyEvent),
    Resize,
    /// The fs watcher saw the repository change.
    RepoChanged,
    Jj(jj::app::Event),
}

/// The version control system the session drives the repository through.
pub enum Backend {
    Jj(jj::app::App),
}

pub struct Session {
    pub backend: Backend,
}

impl Session {
    pub fn update(&mut self, event: AppEvent) {
        match &mut self.backend {
            Backend::Jj(app) => app.update(event),
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        match &mut self.backend {
            Backend::Jj(app) => app.draw(f),
        }
    }

    pub fn should_quit(&self) -> bool {
        match &self.backend {
            Backend::Jj(app) => app.should_quit,
        }
    }

    /// Text to place on the system clipboard; the main loop owns the
    /// terminal, so it performs the copy.
    pub fn take_clipboard_request(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Jj(app) => app.take_clipboard_request(),
        }
    }

    pub fn set_message(&mut self, message: String) {
        match &mut self.backend {
            Backend::Jj(app) => app.message = Some(message),
        }
    }

    /// Whether a command waits to take over the terminal (`run_editor`).
    pub fn wants_terminal(&self) -> bool {
        match &self.backend {
            Backend::Jj(app) => app.wants_terminal(),
        }
    }

    /// Run the command waiting for the terminal; the caller has left the
    /// TUI and restores it afterwards.
    pub fn run_editor(&mut self) {
        match &mut self.backend {
            Backend::Jj(app) => app.run_editor(),
        }
    }
}
