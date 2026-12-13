//! The session: the backend driving the repository, and the event loop's
//! entry points routed to it. Every arm is a one-line delegation. Keys and
//! repository changes are routed here; each backend receives only its own
//! worker events, so neither handles the other's.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;

use crate::{git, jj};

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
    Git(git::app::Event),
}

/// The version control system the session drives the repository through.
pub enum Backend {
    Jj(jj::app::App),
    Git(git::app::App),
}

pub struct Session {
    pub backend: Backend,
}

impl Session {
    pub fn update(&mut self, event: AppEvent) {
        match event {
            AppEvent::Key(key) => self.on_key(key),
            AppEvent::Resize => {}
            AppEvent::RepoChanged => self.refresh(),
            AppEvent::Jj(event) => self.on_jj(event),
            AppEvent::Git(event) => self.on_git(event),
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        match &mut self.backend {
            Backend::Jj(app) => app.on_key(key),
            Backend::Git(app) => app.on_key(key),
        }
    }

    fn refresh(&mut self) {
        match &mut self.backend {
            Backend::Jj(app) => app.refresh(),
            Backend::Git(app) => app.refresh(),
        }
    }

    /// A worker of a backend no longer driving the session reports late;
    /// its result is dropped.
    fn on_jj(&mut self, event: jj::app::Event) {
        if let Backend::Jj(app) = &mut self.backend {
            app.update(event);
        }
    }

    fn on_git(&mut self, event: git::app::Event) {
        if let Backend::Git(app) = &mut self.backend {
            app.update(event);
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        match &mut self.backend {
            Backend::Jj(app) => app.draw(f),
            Backend::Git(app) => app.draw(f),
        }
    }

    pub fn should_quit(&self) -> bool {
        match &self.backend {
            Backend::Jj(app) => app.should_quit,
            Backend::Git(app) => app.should_quit,
        }
    }

    /// Text to place on the system clipboard; the main loop owns the
    /// terminal, so it performs the copy.
    pub fn take_clipboard_request(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Jj(app) => app.take_clipboard_request(),
            Backend::Git(app) => app.take_clipboard_request(),
        }
    }

    pub fn set_message(&mut self, message: String) {
        match &mut self.backend {
            Backend::Jj(app) => app.message = Some(message),
            Backend::Git(app) => app.message = Some(message),
        }
    }

    /// Whether a command waits to take over the terminal (`run_editor`).
    pub fn wants_terminal(&self) -> bool {
        match &self.backend {
            Backend::Jj(app) => app.wants_terminal(),
            Backend::Git(app) => app.wants_terminal(),
        }
    }

    /// Run the command waiting for the terminal; the caller has left the
    /// TUI and restores it afterwards.
    pub fn run_editor(&mut self) {
        match &mut self.backend {
            Backend::Jj(app) => app.run_editor(),
            Backend::Git(app) => app.run_editor(),
        }
    }
}
