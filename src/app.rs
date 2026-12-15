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
use ratatui::crossterm::event::{KeyEvent, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};

use crate::detect::{Choice, Repo};
use crate::git::app::guard::Colocated;
use crate::git::cli::GitCli;
use crate::git::guard::{JjSide, JjState, Policy};
use crate::jj::cli::JjCli;
use crate::jj::op::{LogQuery, LogScope, Revset};
use crate::jj::types::{LogRow, RevEntry};
use crate::theme::Theme;
use crate::ui::command::Shared;
use crate::ui::component::{Component, Handled};
use crate::ui::keymap::{KeyPress, Keymaps, normalize};
use crate::ui::toast::{Toast, Toasts, Tone};
use crate::ui::top_bar::{Segment, TopBar};
use crate::{event, git, jj};

/// Everything the main loop drains: terminal input, the repository
/// watcher, each backend's worker completions, and what a backend tells
/// the session.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // events are few and short-lived
pub enum AppEvent {
    Key(KeyEvent),
    Resize,
    /// The fs watcher saw the repository change.
    RepoChanged,
    Jj(jj::app::Event),
    Git(git::app::Event),
    Action(Action),
}

/// What a backend tells the session, sent on the event channel from
/// wherever in the backend it happens.
#[derive(Debug)]
pub enum Action {
    Quit,
    /// `g t`.
    SwitchBackend,
    Toast(Toast),
    /// Text for the system clipboard.
    Copy(String),
    /// A command waits to take the terminal (`$EDITOR`, a diff editor):
    /// lend it and call `Session::run_editor`.
    Suspend,
}

/// The version control system the session drives the repository through.
pub enum Backend {
    Jj(jj::app::App),
    Git(git::app::App),
}

impl Component for Backend {
    type Msg = ();

    fn handle_key(&mut self, key: &KeyPress) -> Handled<()> {
        match self {
            Backend::Jj(app) => app.handle_key(key),
            Backend::Git(app) => app.handle_key(key),
        }
    }

    fn next_frame(&self, now: Instant) -> Option<Duration> {
        match self {
            Backend::Jj(app) => app.next_frame(now),
            Backend::Git(app) => app.next_frame(now),
        }
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        match self {
            Backend::Jj(app) => app.draw(f, area, theme),
            Backend::Git(app) => app.draw(f, area, theme),
        }
    }
}

type Watcher = Option<Debouncer<RecommendedWatcher>>;

/// What `g t` carries from one backend to the other: the buffer in front
/// and the thing at point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carry {
    pub view: View,
    pub at: Option<Anchor>,
    /// The buffer in front when the other backend has no such buffer
    /// ("op log"); the landing then shows status and says so.
    pub unmatched: Option<String>,
}

/// A kind of buffer both backends have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    Status,
    Log,
    /// One commit's buffer, by its commit id.
    Revision(String),
    ProcessLog,
}

/// A thing both backends show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Anchor {
    /// A repository-relative path.
    File(String),
    /// A commit id, or a prefix of one.
    Commit(String),
}

impl Anchor {
    /// Whether `id`, a commit id or a prefix of one, names the anchored
    /// commit. git abbreviates to 7 hex digits and jj to 8, so either may
    /// be the prefix of the other.
    pub fn is_commit(&self, id: &str) -> bool {
        matches!(self, Anchor::Commit(c) if !id.is_empty() && (c.starts_with(id) || id.starts_with(c.as_str())))
    }

    pub fn is_file(&self, path: &str) -> bool {
        matches!(self, Anchor::File(p) if p == path)
    }

    fn name(&self) -> &str {
        match self {
            Anchor::File(path) => path,
            Anchor::Commit(id) => &id[..id.len().min(8)],
        }
    }
}

/// The toast a backend raises once `g t` has landed in it: where point
/// went, or why it could not follow.
pub fn landed(backend: &str, carry: &Carry, found: bool) -> Toast {
    let mut text = format!("⇄ switched to {backend}");
    if let Some(kind) = &carry.unmatched {
        text.push_str(&format!(" · {backend} has no {kind}, showing status"));
    }
    match (&carry.at, found) {
        (Some(at), true) => text.push_str(&format!(" · point kept on {}", at.name())),
        (Some(at), false) => {
            text.push_str(&format!(" · {} is not here, point at the top", at.name()))
        }
        (None, _) => {}
    }
    Toast::line(Tone::Info, text)
}

/// Everything needed to open the repository in either backend, kept so
/// `g t` can open the other one.
pub struct Setup {
    pub repo: Repo,
    pub tx: Sender<AppEvent>,
    pub theme: Theme,
    pub scrolloff: usize,
    /// `[diff] wrap`: whether diff lines start wrapped.
    pub wrap: bool,
    /// `wide_symbols`.
    pub wide_symbols: bool,
    pub git_keys: Keymaps<git::app::BufferKind, git::app::command::Command>,
    pub jj_keys: Keymaps<jj::app::BufferKind, jj::app::command::Command>,
    /// `[jj] log_revset`.
    pub log_revset: Option<Revset>,
    /// `[git.colocated]`.
    pub guard: Policy,
}

/// jj beside the git backend in a colocated repository: what the guard
/// reads of it, over the jj port.
pub struct JjBeside(pub Arc<dyn jj::Jj>);

impl JjSide for JjBeside {
    fn state(&self) -> Result<JjState, String> {
        let wc = Revset::working_copy();
        let query = LogQuery {
            scope: LogScope::Revset(
                Revset::parse(&format!("{wc} | {}", wc.parents())).map_err(|e| e.to_string())?,
            ),
            limit: None,
        };
        let rows = self.0.log(&query).map_err(|e| e.to_string())?;
        let revs: Vec<&RevEntry> = rows
            .iter()
            .filter_map(|row| match row {
                LogRow::Rev(entry) => Some(entry),
                LogRow::Graph(_) => None,
            })
            .collect();
        let at = revs
            .iter()
            .find(|e| e.is_working_copy)
            .ok_or("jj shows no working-copy commit")?;
        let parent = revs.iter().find(|e| !e.is_working_copy);
        Ok(JjState {
            change: at.change_id.to_string(),
            change_prefix: at.change_id_prefix_len,
            subject: at.subject.clone(),
            parent: parent.map(|p| p.commit_id.to_string()).unwrap_or_default(),
            conflicted: revs.iter().any(|e| e.has_conflict),
        })
    }

    fn snapshot(&self) -> Result<(), String> {
        match self.0.snapshot_working_copy() {
            Ok(outcome) if outcome.ok() => Ok(()),
            Ok(outcome) => Err(outcome.output),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A colocated repository without a usable jj.
struct NoJj(String);

impl JjSide for NoJj {
    fn state(&self) -> Result<JjState, String> {
        Err(self.0.clone())
    }

    fn snapshot(&self) -> Result<(), String> {
        Err(self.0.clone())
    }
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
                app.wrap = self.wrap;
                Ok((Backend::Jj(app), watcher))
            }
            Choice::Git => {
                let git = GitCli::discover(root).map_err(|e| format!("cannot open git: {e}"))?;
                let watcher = event::spawn_git_watcher(self.tx.clone(), git.git_dir());
                let mut app = git::app::App::new(
                    Arc::new(git),
                    self.tx.clone(),
                    self.git_keys.clone(),
                    self.theme.clone(),
                    self.scrolloff,
                );
                app.wrap = self.wrap;
                // Without jj on PATH the guard still holds; discards then
                // fail, since nothing can snapshot first.
                if self.repo.colocated() {
                    let jj: Arc<dyn JjSide> = match JjCli::discover(root) {
                        Ok(jj) => Arc::new(JjBeside(Arc::new(jj))),
                        Err(e) => Arc::new(NoJj(e.to_string())),
                    };
                    app.colocated = Some(Colocated {
                        policy: self.guard.clone(),
                        jj,
                    });
                }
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
            AppEvent::RepoChanged => self.on_repo_changed(),
            AppEvent::Jj(event) => self.on_jj(event),
            AppEvent::Git(event) => self.on_git(event),
            AppEvent::Action(action) => self.on_action(action),
        }
        self.toasts.expire(Instant::now());
    }

    /// The backend first; an ESC nothing in it takes closes the toasts.
    fn on_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        let key = normalize(&key);
        if let Handled::Ignored = self.backend.handle_key(&key) {
            self.toasts.handle_key(&key);
        }
    }

    /// The main loop keeps what needs the terminal (quitting, copying,
    /// lending it) for itself.
    fn on_action(&mut self, action: Action) {
        match action {
            Action::Toast(toast) => self.toasts.push(toast),
            Action::SwitchBackend => self.switch_backend(),
            Action::Quit | Action::Copy(_) | Action::Suspend => {}
        }
    }

    /// `g t`: open the repository in the other backend, carrying the
    /// buffer in front and point over. A repository only one backend can
    /// drive stays where it is, with a toast saying why.
    fn switch_backend(&mut self) {
        let (target, busy) = match &self.backend {
            Backend::Jj(app) => (Choice::Git, app.busy.clone()),
            Backend::Git(app) => (Choice::Jj, app.busy.clone()),
        };
        if let Some(busy) = busy {
            self.set_message(format!("g t: wait for {busy} to finish"));
            return;
        }
        if let Some((toast, message)) = refusal(&self.setup.repo, target) {
            self.toasts.push(toast);
            self.set_message(message);
            return;
        }
        // Wrap is a view setting of the session, not of a backend.
        let (carry, wrap) = match &self.backend {
            Backend::Jj(app) => (app.carry(), app.wrap),
            Backend::Git(app) => (app.carry(), app.wrap),
        };
        let (mut backend, watcher) = match self.setup.open(target) {
            Ok(opened) => opened,
            Err(e) => {
                self.toasts
                    .push(Toast::sticky(Tone::Error, vec![Line::from(e)]));
                return;
            }
        };
        // A fresh jj backend's first read snapshots the working copy, so it
        // sees what git changed.
        match &mut backend {
            Backend::Jj(app) => {
                app.wrap = wrap;
                app.land(carry);
                app.refresh();
            }
            Backend::Git(app) => {
                app.wrap = wrap;
                app.land(carry);
                app.refresh();
            }
        }
        self.backend = backend;
        self._watcher = watcher;
    }

    fn on_repo_changed(&mut self) {
        match &mut self.backend {
            Backend::Jj(app) => app.on_repo_changed(),
            Backend::Git(app) => app.on_repo_changed(),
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

    pub fn toast(&mut self, toast: Toast) {
        self.toasts.push(toast);
    }

    /// How long the main loop may wait for an event before it redraws:
    /// until the backend's or the toasts' next frame, the soonest, if
    /// either has one (a spinner, a toast waiting to leave).
    pub fn tick_interval(&self) -> Option<Duration> {
        let now = Instant::now();
        [self.backend.next_frame(now), self.toasts.next_frame(now)]
            .into_iter()
            .flatten()
            .min()
            .map(|wait| wait.max(Duration::from_millis(10)))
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
            Backend::Jj(app) => (app.title(), switch_key(app.keys.keymaps())),
            Backend::Git(app) => (app.title(), switch_key(app.keys.keymaps())),
        };
        let jj_active = matches!(self.backend, Backend::Jj(_));
        let colocated = self.setup.repo.colocated();
        let repo = crate::detect::display_path(self.setup.repo.root());
        let mut bar = TopBar {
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
            op: match &self.backend {
                Backend::Jj(app) => app.top_bar_op(),
                Backend::Git(_) => None,
            },
        };
        bar.draw(f, top, theme);
        self.backend.draw(f, rest, theme);
        self.toasts.draw(f, rest, theme);
        if self.setup.wide_symbols {
            crate::ui::widen::widen(f.buffer_mut(), area);
        }
    }

    pub fn set_message(&mut self, message: String) {
        match &mut self.backend {
            Backend::Jj(app) => app.message = Some(message),
            Backend::Git(app) => app.message = Some(message),
        }
    }

    /// Run the command waiting for the terminal (`Action::Suspend`); the
    /// caller has lent it and takes it back afterwards.
    pub fn run_editor(&mut self) {
        match &mut self.backend {
            Backend::Jj(app) => app.run_editor(),
            Backend::Git(app) => app.run_editor(),
        }
    }
}

/// Why `g t` cannot reach `target` in `repo`: a toast and the status-bar
/// message.
fn refusal(repo: &Repo, target: Choice) -> Option<(Toast, String)> {
    let path = crate::detect::display_path(repo.root());
    let (name, other, why, hint, fix) = match (repo, target) {
        (Repo::Git { .. }, Choice::Jj) => (
            "jj",
            "git",
            format!("{path} is a plain git repo (no .jj)."),
            "To use jj here, set it up first: ",
            "jj git init",
        ),
        (
            Repo::Jj {
                colocated: false, ..
            },
            Choice::Git,
        ) => (
            "git",
            "jj",
            format!("{path} is a jj repo without a git working copy."),
            "To colocate it with git: ",
            "jj git colocation enable",
        ),
        _ => return None,
    };
    let toast = Toast::new(
        Tone::Warning,
        vec![
            Line::from(format!("⚠ Can't switch to {name}")).bold(),
            Line::from(why),
            Line::from(vec![Span::raw(hint).dim(), Span::raw(fix)]),
            Line::from("closes by itself in 5s · ESC now").dim(),
        ],
        5,
    );
    let message = format!("g t: the {name} backend is unavailable in this repo · still in {other}");
    Some((toast, message))
}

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

    use crossbeam_channel::Receiver;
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
            wrap: false,
            wide_symbols: false,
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

    /// What a backend told the session, taken off `rx` in the order sent;
    /// the workers' events are dropped.
    pub(crate) fn actions(rx: &Receiver<AppEvent>) -> Vec<Action> {
        rx.try_iter()
            .filter_map(|ev| match ev {
                AppEvent::Action(action) => Some(action),
                _ => None,
            })
            .collect()
    }

    /// The toasts among `actions(rx)`.
    pub(crate) fn toasts(rx: &Receiver<AppEvent>) -> Vec<Toast> {
        actions(rx)
            .into_iter()
            .filter_map(|action| match action {
                Action::Toast(toast) => Some(toast),
                _ => None,
            })
            .collect()
    }

    /// Feed the session what waits on `rx`, as the main loop would.
    pub(crate) fn pump(session: &mut Session, rx: &Receiver<AppEvent>) {
        while let Ok(ev) = rx.try_recv() {
            session.update(ev);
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

    /// Type `keys`, each followed by what the backend sent.
    fn press(session: &mut Session, rx: &Receiver<AppEvent>, keys: &str) {
        for key in parse_keys(keys).unwrap() {
            session.update(AppEvent::Key(KeyEvent::new(key.code, key.mods)));
            pump(session, rx);
        }
    }

    #[test]
    fn esc_reaches_the_backend_before_the_toasts() {
        let (app, _fake, rx) = git::app::tests::status_app();
        let mut session = session(colocated(), Backend::Git(app));
        session.toast(Toast::sticky(Tone::Error, vec![Line::from("boom")]));
        press(&mut session, &rx, "c");
        // The commit menu is open: ESC closes it and the toast stays.
        session.update(AppEvent::Key(esc()));
        assert!(!session.toasts.is_empty());
        let Backend::Git(app) = &session.backend else {
            unreachable!()
        };
        assert!(!app.transient.is_open());
        // So does an active search: ESC clears it.
        press(&mut session, &rx, "/ a RET");
        session.update(AppEvent::Key(esc()));
        assert!(!session.toasts.is_empty());
        let Backend::Git(app) = &session.backend else {
            unreachable!()
        };
        assert_eq!(app.search.query(), None);
        session.update(AppEvent::Key(esc()));
        assert!(session.toasts.is_empty());
        assert_eq!(session.tick_interval(), None);
    }

    #[test]
    fn g_t_in_a_plain_git_repo_stays_in_git_and_says_why() {
        let (app, _fake, rx) = git::app::tests::status_app();
        let repo = Repo::Git {
            root: "/src/plain".into(),
        };
        let mut session = session(repo, Backend::Git(app));
        press(&mut session, &rx, "g t");
        assert!(matches!(session.backend, Backend::Git(_)));
        insta::assert_snapshot!(render(&mut session, 80, 16));
    }

    #[test]
    fn g_t_in_a_jj_repo_without_git_hints_at_colocation() {
        let (app, _fake, rx) = jj::app::tests::app();
        let repo = Repo::Jj {
            root: "/src/solo".into(),
            colocated: false,
        };
        let mut session = session(repo, Backend::Jj(app));
        press(&mut session, &rx, "g t");
        assert!(matches!(session.backend, Backend::Jj(_)));
        let toast: Vec<String> = session
            .toasts
            .iter()
            .next()
            .unwrap()
            .lines
            .iter()
            .map(|l| l.to_string())
            .collect();
        assert_eq!(toast[0], "⚠ Can't switch to git");
        assert_eq!(
            toast[2],
            "To colocate it with git: jj git colocation enable"
        );
    }

    #[test]
    fn landing_says_where_point_went() {
        let carry = |at, unmatched: Option<&str>| Carry {
            view: View::Status,
            at,
            unmatched: unmatched.map(Into::into),
        };
        let text = |t: Toast| t.lines[0].to_string();
        assert_eq!(
            text(landed(
                "jj",
                &carry(Some(Anchor::File("a.rs".into())), None),
                true
            )),
            "⇄ switched to jj · point kept on a.rs"
        );
        assert_eq!(
            text(landed("git", &carry(None, Some("op log")), false)),
            "⇄ switched to git · git has no op log, showing status"
        );
        assert!(Anchor::Commit("8d7c6b5a".into()).is_commit("8d7c6b5"));
        assert!(Anchor::Commit("8d7c6b5".into()).is_commit("8d7c6b5a"));
        assert!(!Anchor::Commit("8d7c6b5".into()).is_commit("8d7c6b6"));
        assert!(!Anchor::Commit("8d7c6b5".into()).is_commit(""));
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
        // Wrap has no key until the config binds its name.
        assert_eq!(
            jj.lookup(jj::app::BufferKind::Status, &parse_keys("z w").unwrap()),
            Lookup::Unbound
        );
        assert_eq!(
            git::app::command::Command::by_name("wrap"),
            Some(git::app::command::Command::Shared(Shared::ToggleWrap))
        );
    }
}
