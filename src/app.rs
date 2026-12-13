//! The session: the backend driving the repository, the chrome around it
//! (top bar, toasts), and the event loop's entry points routed to it.
//! Keys and repository changes are routed here; each backend receives only
//! its own worker events, so neither handles the other's.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use notify_debouncer_mini::Debouncer;
use notify_debouncer_mini::notify::RecommendedWatcher;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::text::Line;

use crate::detect::{Choice, Repo};
use crate::git::cli::GitCli;
use crate::git::guard::Policy;
use crate::jj::cli::JjCli;
use crate::jj::op::Revset;
use crate::theme::Theme;
use crate::ui::command::Shared;
use crate::ui::keymap::Keymaps;
use crate::ui::render::{self, Segment, TopBar};
use crate::ui::toast::{Toast, Toasts, Tone};
use crate::{event, git, jj};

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

type Watcher = Option<Debouncer<RecommendedWatcher>>;

/// Everything needed to open the repository in either backend, kept so
/// `g t` can open the other one.
pub struct Setup {
    pub repo: Repo,
    pub tx: Sender<AppEvent>,
    pub theme: Theme,
    pub scrolloff: usize,
    pub git_keys: Keymaps<git::app::BufferKind, git::app::command::Command>,
    pub jj_keys: Keymaps<jj::app::BufferKind, jj::app::command::Command>,
    /// `[jj] log_revset`.
    pub log_revset: Option<Revset>,
    /// `[git.colocated]`.
    pub guard: Policy,
}

impl Setup {
    /// Open the repository in `choice`'s backend and start watching it.
    fn open(&self, choice: Choice) -> Result<(Backend, Watcher), String> {
        let root = self.repo.root();
        match choice {
            Choice::Jj => {
                let jj = JjCli::discover(root).map_err(|e| format!("cannot open jj: {e}"))?;
                let watcher = event::spawn_jj_watcher(self.tx.clone(), &jj.jj_dir);
                let mut app = jj::app::App::new(
                    Arc::new(jj),
                    self.tx.clone(),
                    self.jj_keys.clone(),
                    self.theme.clone(),
                    self.scrolloff,
                );
                app.log_revset = self.log_revset.clone();
                Ok((Backend::Jj(app), watcher))
            }
            Choice::Git => {
                let git = GitCli::discover(root).map_err(|e| format!("cannot open git: {e}"))?;
                let watcher = event::spawn_git_watcher(self.tx.clone(), git.git_dir());
                let app = git::app::App::new(
                    Arc::new(git),
                    self.tx.clone(),
                    self.git_keys.clone(),
                    self.theme.clone(),
                    self.scrolloff,
                );
                Ok((Backend::Git(app), watcher))
            }
        }
    }
}

pub struct Session {
    pub backend: Backend,
    setup: Setup,
    toasts: Toasts,
    /// Kept alive while its backend drives the session.
    _watcher: Watcher,
}

impl Session {
    /// Open the repository in `choice`'s backend and read its status.
    pub fn open(setup: Setup, choice: Choice) -> Result<Self, String> {
        let (mut backend, watcher) = setup.open(choice)?;
        match &mut backend {
            Backend::Jj(app) => app.refresh(),
            Backend::Git(app) => app.refresh(),
        }
        Ok(Self {
            backend,
            setup,
            toasts: Toasts::default(),
            _watcher: watcher,
        })
    }

    pub fn update(&mut self, event: AppEvent) {
        match event {
            AppEvent::Key(key) => self.on_key(key),
            AppEvent::Resize => {}
            AppEvent::RepoChanged => self.refresh(),
            AppEvent::Jj(event) => self.on_jj(event),
            AppEvent::Git(event) => self.on_git(event),
        }
        self.collect_toasts();
    }

    /// ESC first dismisses the toasts, unless the backend has a use for it
    /// (a menu, a prompt, a pending key sequence).
    fn on_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Press
            && key.code == KeyCode::Esc
            && !self.toasts.is_empty()
            && !self.takes_esc()
        {
            self.toasts.dismiss();
            return;
        }
        match &mut self.backend {
            Backend::Jj(app) => app.on_key(key),
            Backend::Git(app) => app.on_key(key),
        }
        if self.take_switch_request() {
            self.switch_backend();
        }
    }

    fn takes_esc(&self) -> bool {
        match &self.backend {
            Backend::Jj(app) => app.takes_esc(),
            Backend::Git(app) => app.takes_esc(),
        }
    }

    fn take_switch_request(&mut self) -> bool {
        match &mut self.backend {
            Backend::Jj(app) => std::mem::take(&mut app.switch_requested),
            Backend::Git(app) => std::mem::take(&mut app.switch_requested),
        }
    }

    fn switch_backend(&mut self) {
        self.toasts.push(Toast::line(
            Tone::Info,
            "switching backends is not ready yet",
        ));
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

    /// Move the toasts the backend raised onto the stack.
    fn collect_toasts(&mut self) {
        let raised = match &mut self.backend {
            Backend::Jj(app) => std::mem::take(&mut app.toasts),
            Backend::Git(app) => std::mem::take(&mut app.toasts),
        };
        for toast in raised {
            self.toasts.push(toast);
        }
        self.toasts.expire(Instant::now());
    }

    pub fn toast(&mut self, toast: Toast) {
        self.toasts.push(toast);
    }

    /// How long the main loop may wait for an event before it redraws:
    /// it ticks only while a command runs (the spinner) or a toast waits
    /// to leave.
    pub fn tick_interval(&self) -> Option<Duration> {
        let busy = match &self.backend {
            Backend::Jj(app) => app.busy.is_some(),
            Backend::Git(app) => app.busy.is_some(),
        };
        let expiry = self.toasts.next_expiry(Instant::now());
        match (busy, expiry) {
            (true, e) => Some(e.map_or(SPIN, |e| e.min(SPIN))),
            (false, e) => e.map(|e| e.max(Duration::from_millis(10))),
        }
    }

    /// Nothing arrived within `tick_interval`.
    pub fn tick(&mut self) {
        self.toasts.expire(Instant::now());
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        if area.height < 3 {
            return;
        }
        let top = Rect::new(area.x, area.y, area.width, 1);
        let rest = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
        let theme = &self.setup.theme;
        let (title, switch_key) = match &self.backend {
            Backend::Jj(app) => (app.title(), switch_key(&app.keymaps)),
            Backend::Git(app) => (app.title(), switch_key(&app.keymaps)),
        };
        let jj_active = matches!(self.backend, Backend::Jj(_));
        let colocated = self.setup.repo.colocated();
        let repo = crate::detect::display_path(self.setup.repo.root());
        let bar = TopBar {
            repo: &repo,
            colocated,
            title,
            backends: [
                Segment {
                    name: "git",
                    color: theme.pill_git,
                    active: !jj_active,
                    available: !jj_active || colocated,
                },
                Segment {
                    name: "jj",
                    color: theme.pill_jj,
                    active: jj_active,
                    available: jj_active || colocated,
                },
            ],
            switch_key,
        };
        render::draw_top_bar(f, top, theme, &bar);
        match &mut self.backend {
            Backend::Jj(app) => app.draw(f, rest),
            Backend::Git(app) => app.draw(f, rest),
        }
        crate::ui::toast::draw(f, rest, theme, &self.toasts);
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
        self.collect_toasts();
    }
}

/// The spinner's frame time.
const SPIN: Duration = Duration::from_millis(80);

fn switch_key<K, C: crate::ui::command::Command>(keymaps: &Keymaps<K, C>) -> Option<String> {
    keymaps.global.keys_for(C::from(Shared::SwitchBackend))
}

/// Startup warnings, as one toast that stays until ESC.
pub fn warnings_toast(warnings: &[String]) -> Option<Toast> {
    let (first, rest) = warnings.split_first()?;
    let mut lines = vec![Line::from(format!("⚠ {first}"))];
    lines.extend(rest.iter().take(5).map(|w| Line::from(format!("  {w}"))));
    if rest.len() > 5 {
        lines.push(Line::from(format!("  … and {} more", rest.len() - 5)));
    }
    Some(Toast::sticky(Tone::Warning, lines))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::ui::command::Command as _;
    use crate::ui::keymap::{Lookup, parse_keys};

    pub(crate) fn setup(repo: Repo) -> Setup {
        Setup {
            repo,
            tx: crossbeam_channel::unbounded().0,
            theme: Theme::default(),
            scrolloff: 3,
            git_keys: git::app::command::default_keymaps(),
            jj_keys: jj::app::command::default_keymaps(),
            log_revset: None,
            guard: Policy::default(),
        }
    }

    pub(crate) fn colocated() -> Repo {
        Repo::Jj {
            root: "/src/rujutsu".into(),
            colocated: true,
        }
    }

    /// A session over a backend the test built (on a fake port).
    pub(crate) fn session(repo: Repo, backend: Backend) -> Session {
        Session {
            backend,
            setup: setup(repo),
            toasts: Toasts::default(),
            _watcher: None,
        }
    }

    pub(crate) fn render(session: &mut Session, width: u16, height: u16) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| session.draw(f)).unwrap();
        terminal.backend().clone()
    }

    fn esc() -> KeyEvent {
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
    }

    #[test]
    fn chrome_frames_the_backend_with_toasts_on_top() {
        let (app, _fake, _rx) = git::app::tests::status_app();
        let mut session = session(colocated(), Backend::Git(app));
        session.toast(Toast::finished(
            "git push origin main",
            1,
            " ! [rejected] main -> main (non-fast-forward)\nhint: fetch first\n",
            Duration::from_millis(2100),
            None,
        ));
        session.toast(Toast::finished(
            "git commit --signoff",
            0,
            "[main a1b2c3d] subject\n",
            Duration::from_millis(400),
            None,
        ));
        insta::assert_snapshot!(render(&mut session, 80, 16));
    }

    #[test]
    fn esc_dismisses_toasts_before_it_reaches_the_backend() {
        let (app, _fake, _rx) = git::app::tests::status_app();
        let mut session = session(colocated(), Backend::Git(app));
        session.toast(Toast::sticky(Tone::Error, vec![Line::from("boom")]));
        session.update(AppEvent::Key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::NONE,
        )));
        // The commit menu is open: ESC closes it and the toast stays.
        session.update(AppEvent::Key(esc()));
        assert!(!session.toasts.is_empty());
        let Backend::Git(app) = &session.backend else {
            unreachable!()
        };
        assert!(app.transient.is_none());
        session.update(AppEvent::Key(esc()));
        assert!(session.toasts.is_empty());
        assert_eq!(session.tick_interval(), None);
    }

    /// The keys mado adds (`g t`, `$`) and the shared ones mean the same
    /// in both backends, and a shared name resolves in both.
    #[test]
    fn shared_commands_bind_alike_in_both_backends() {
        let git = git::app::command::default_keymaps();
        let jj = jj::app::command::default_keymaps();
        for (spec, cmd) in [
            ("g t", Shared::SwitchBackend),
            ("$", Shared::ProcessLog),
            ("q", Shared::Quit),
            ("?", Shared::Help),
            ("/", Shared::Search),
            ("g r", Shared::Refresh),
            ("y s", Shared::Copy),
        ] {
            let seq = parse_keys(spec).unwrap();
            assert_eq!(
                git.lookup(git::app::BufferKind::Status, &seq),
                Lookup::Command(git::app::command::Command::Shared(cmd)),
                "git {spec}"
            );
            assert_eq!(
                jj.lookup(jj::app::BufferKind::Status, &seq),
                Lookup::Command(jj::app::command::Command::Shared(cmd)),
                "jj {spec}"
            );
        }
        assert_eq!(
            git::app::command::Command::by_name("switch-backend"),
            Some(git::app::command::Command::Shared(Shared::SwitchBackend))
        );
        assert_eq!(
            jj::app::command::Command::by_name("process-log"),
            Some(jj::app::command::Command::Shared(Shared::ProcessLog))
        );
        assert_eq!(
            git.lookup(git::app::BufferKind::Status, &parse_keys("`").unwrap()),
            Lookup::Unbound
        );
    }
}
