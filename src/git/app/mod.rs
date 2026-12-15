//! The git backend's application state and the update half of the
//! Elm-style loop. All git mutations run on worker threads; results come
//! back as `AppEvent::Git` events.
//!
//! `App`'s behavior is split across submodules by concern: key routing in
//! `keys`, cursor DWIM in `dwim`, background plumbing in `workers`, the
//! rebase-todo editor in `todo`, and one module per transient menu family
//! under `ops`. This file owns the state, the event loop entry (`update`)
//! and the command dispatch table.
//!
//! The app never sees a command line: it builds `git::op` values from what
//! is at point and hands them to the `Git` port, which the main binary
//! wires to the CLI adapter.

pub mod build;
pub mod command;
mod draw;
mod dwim;
pub mod guard;
mod keys;
pub mod menu;
mod ops;
pub mod section;
mod switch;
mod todo;
mod workers;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use crate::app::AppEvent;
use crate::git::app::command::{Command, Menu};
use crate::git::app::menu::TransientAction;
use crate::git::app::section::{Section, SectionValue};
use crate::git::op::{Invalid, LogQuery, Rev};
use crate::git::todo::TodoEntry;
use crate::git::types::{
    CommitDetails, DiffArea, FileDiff, LogEntry, RefEntry, RevisionView, StatusSnapshot,
};
use crate::git::{Git, GitError, Outcome};
use crate::theme::Theme;
use crate::ui::command::Shared;
use crate::ui::confirm::Confirm;
use crate::ui::help::Help;
use crate::ui::key_seq::KeySeq;
use crate::ui::keymap::Keymaps;
use crate::ui::pane::Pane;
use crate::ui::search::{self, Search};
use crate::ui::toast::Toast;
use crate::ui::transient::OpenMenu;

type Input = crate::ui::input::Input<App>;

/// Buffer kinds, used to pick the buffer-local keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferKind {
    Status,
    Revision,
    Log,
    ProcessLog,
    /// Branches, remote-tracking branches and tags (`magit-show-refs`).
    Refs,
    /// The interactive-rebase todo editor (Magit's git-rebase-mode).
    RebaseTodo,
}

/// What a `Log` buffer lists and how it was read.
#[derive(Debug, Clone)]
pub struct LogState {
    /// The query that produced it, so `g r` re-runs it.
    pub query: LogQuery,
    pub entries: Vec<LogEntry>,
    /// What TAB has expanded, by hash: read once, kept across refreshes.
    pub details: HashMap<String, CommitDetails>,
}

/// One buffer: the kernel's pane plus what it shows and how it reloads.
#[derive(Debug, Clone)]
pub struct Buffer {
    pub kind: BufferKind,
    pub title: String,
    pub pane: Pane<SectionValue>,
    /// Diffs backing the sections, looked up by (area, path) at dispatch
    /// time. The status diffs are `Arc`-shared with the snapshot they came
    /// from; `committed` is owned by the revision buffer that loaded it.
    pub unstaged: Arc<Vec<FileDiff>>,
    pub staged: Arc<Vec<FileDiff>>,
    pub committed: Vec<FileDiff>,
    /// For a `Log` buffer: what it lists.
    pub log: Option<LogState>,
    /// For a `Revision` buffer: the revision it shows.
    pub rev: Option<Rev>,
    /// For a `RebaseTodo` buffer: the plan being edited.
    pub todo: Option<TodoState>,
}

impl Buffer {
    pub fn new(kind: BufferKind, title: String, root: Section) -> Self {
        Self {
            kind,
            title,
            pane: Pane::new(root),
            unstaged: Arc::default(),
            staged: Arc::default(),
            committed: Vec::new(),
            log: None,
            rev: None,
            todo: None,
        }
    }

    pub fn find_file(&self, area: DiffArea, path: &str) -> Option<&FileDiff> {
        let list: &[FileDiff] = match area {
            DiffArea::Unstaged => &self.unstaged,
            DiffArea::Staged => &self.staged,
            DiffArea::Committed => &self.committed,
            DiffArea::Untracked => return None,
        };
        list.iter().find(|f| f.path == path)
    }
}

/// The plan a rebase-todo buffer edits, and what confirming it runs.
#[derive(Debug, Clone)]
pub struct TodoState {
    pub entries: Vec<TodoEntry>,
    pub target: TodoTarget,
}

#[derive(Debug, Clone)]
pub enum TodoTarget {
    /// Start a rebase with this plan.
    Start(crate::git::op::Rebase),
    /// Rewrite the todo of the rebase in progress.
    InProgress,
}

/// What the git backend's workers send back, wrapped in `AppEvent::Git`.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // events are few and short-lived
pub enum Event {
    /// A background snapshot read finished.
    SnapshotReady {
        generation: u64,
        result: Result<StatusSnapshot, String>,
    },
    /// A background git mutation finished.
    GitDone {
        desc: String,
        outcome: Outcome,
        took: Duration,
    },
    /// Log data arrived. `replace` re-uses the current log buffer (a
    /// refresh) instead of pushing a new one.
    LogReady {
        title: String,
        query: LogQuery,
        entries: Vec<LogEntry>,
        replace: bool,
    },
    /// A revision buffer's content arrived.
    RevisionReady {
        title: String,
        rev: Option<Rev>,
        view: RevisionView,
        replace: bool,
    },
    RefsReady {
        entries: Vec<RefEntry>,
        replace: bool,
    },
    /// What a log row expands to arrived.
    DetailsReady {
        hash: String,
        result: Result<CommitDetails, String>,
    },
}

impl From<Event> for AppEvent {
    fn from(event: Event) -> Self {
        AppEvent::Git(event)
    }
}

/// A mutation to run against the port on a worker thread.
pub type BgOp = Box<dyn FnOnce(&dyn Git) -> Result<Outcome, GitError> + Send + 'static>;

/// What a confirm runs when answered yes.
pub enum PendingAction {
    Git { desc: String, run: BgOp },
}

/// A mutation that hands the terminal to git (for `$EDITOR`); the main
/// loop runs it outside of raw mode.
pub type FgOp = Box<dyn FnOnce(&dyn Git) -> Result<Outcome, GitError>>;

pub struct EditorRequest {
    pub desc: String,
    pub run: FgOp,
}

pub struct App {
    pub git: Arc<dyn Git>,
    pub tx: Sender<AppEvent>,
    pub buffers: Vec<Buffer>,
    pub keys: KeySeq<BufferKind, Command>,
    pub theme: Theme,
    pub scrolloff: usize,
    /// Diff lines wider than the buffer go on in rows below (the `wrap`
    /// command toggles it); otherwise they are cut at the edge.
    pub wrap: bool,
    pub transient: Option<Box<dyn OpenMenu<TransientAction>>>,
    /// The menu whose action opened the prompt in front, shown dimmed
    /// above it until the flow ends.
    pub behind: Option<Box<dyn OpenMenu<TransientAction>>>,
    /// Earlier answers to each prompt, for M-p / M-n.
    pub history: crate::ui::input::History,
    /// The menu `transient` shows; it decides the candidates of an
    /// argument's picker.
    pub menu: Option<Menu>,
    pub input: Option<Input>,
    pub confirm: Option<Confirm<PendingAction>>,
    pub help: Option<Help>,
    pub message: Option<String>,
    /// Toasts raised since the session last took them.
    pub toasts: Vec<Toast>,
    pub busy: Option<String>,
    pub process_log: Vec<Outcome>,
    /// How many old entries have been trimmed off `process_log`; keeps the
    /// process-log buffer's section identities stable across a trim.
    pub process_log_dropped: usize,
    pub snapshot: Option<StatusSnapshot>,
    pub search: Search,
    pub should_quit: bool,
    /// `g t` asked the session to switch backends.
    pub switch_requested: bool,
    /// The repository is colocated with jj: the guard holds.
    pub colocated: Option<guard::Colocated>,
    /// What `g t` carried here, until the buffer it lands in is read.
    landing: Option<crate::app::Carry>,
    editor_request: Option<EditorRequest>,
    /// Text to place on the system clipboard. The main loop owns the
    /// terminal, so it performs the copy after `update`.
    clipboard_request: Option<String>,
    refresh_gen: u64,
    /// A snapshot read is in flight. Refreshes requested meanwhile only set
    /// `refresh_dirty`: the watcher can fire faster than a scan completes.
    refresh_inflight: bool,
    refresh_dirty: bool,
}

impl App {
    pub fn new(
        git: Arc<dyn Git>,
        tx: Sender<AppEvent>,
        keymaps: Keymaps<BufferKind, Command>,
        theme: Theme,
        scrolloff: usize,
    ) -> Self {
        let status = Buffer::new(BufferKind::Status, "status".into(), Section::root());
        Self {
            git,
            tx,
            buffers: vec![status],
            keys: KeySeq::new(keymaps, |t| t.pill_git),
            theme,
            scrolloff,
            wrap: false,
            transient: None,
            behind: None,
            history: Default::default(),
            menu: None,
            input: None,
            confirm: None,
            help: None,
            message: None,
            toasts: Vec::new(),
            busy: None,
            process_log: Vec::new(),
            process_log_dropped: 0,
            snapshot: None,
            search: Search::new("n/N"),
            should_quit: false,
            switch_requested: false,
            colocated: None,
            landing: None,
            editor_request: None,
            clipboard_request: None,
            refresh_gen: 0,
            refresh_inflight: false,
            refresh_dirty: false,
        }
    }

    /// Whether ESC means something here: it closes a menu, prompt, confirm
    /// or help, or drops a pending key sequence.
    pub fn takes_esc(&self) -> bool {
        self.confirm.is_some()
            || self.input.is_some()
            || self.search.is_open()
            || self.transient.is_some()
            || self.help.is_some()
            || self.keys.is_pending()
    }

    /// Whether a command waits to hand the terminal to git (`run_editor`).
    pub fn wants_terminal(&self) -> bool {
        self.editor_request.is_some()
    }

    /// Run the waiting editor request in the foreground (the caller has
    /// released the terminal), then record its outcome and refresh.
    pub fn run_editor(&mut self) {
        if let Some(req) = self.editor_request.take() {
            let started = Instant::now();
            let outcome = (req.run)(&*self.git);
            self.git.refresh_index();
            self.on_editor_done(req.desc, outcome, started.elapsed());
        }
    }

    pub fn take_clipboard_request(&mut self) -> Option<String> {
        self.clipboard_request.take()
    }

    pub(crate) fn request_editor(
        &mut self,
        desc: impl Into<String>,
        run: impl FnOnce(&dyn Git) -> Result<Outcome, GitError> + 'static,
    ) {
        self.editor_request = Some(EditorRequest {
            desc: desc.into(),
            run: Box::new(run),
        });
    }

    fn buffer_kind(&self) -> BufferKind {
        self.buffers
            .last()
            .map(|b| b.kind)
            .unwrap_or(BufferKind::Status)
    }

    // ---- event handling ----------------------------------------------------

    /// Pure router: every arm is a one-line delegation. Event bodies live in
    /// the submodule that owns the concern (see the module docs). Keys and
    /// repository changes reach `on_key` and `refresh` from the session.
    pub fn update(&mut self, event: Event) {
        match event {
            Event::SnapshotReady { generation, result } => self.on_snapshot(generation, result),
            Event::GitDone {
                desc,
                outcome,
                took,
            } => self.on_git_done(desc, outcome, took),
            Event::LogReady {
                title,
                query,
                entries,
                replace,
            } => self.on_log_ready(title, query, entries, replace),
            Event::RevisionReady {
                title,
                rev,
                view,
                replace,
            } => self.on_revision_ready(title, rev, view, replace),
            Event::RefsReady { entries, replace } => self.on_refs_ready(entries, replace),
            Event::DetailsReady { hash, result } => self.on_details_ready(hash, result),
        }
    }

    // ---- command dispatch --------------------------------------------------

    /// Pure router, like `update`: an arm that grows a body gets extracted
    /// into a submodule method.
    fn dispatch(&mut self, cmd: Command) {
        if !self.permit_command(&cmd) {
            return;
        }
        match cmd {
            Command::Shared(cmd) => self.shared(cmd),
            Command::Stage => self.stage_at_point(),
            Command::Unstage => self.unstage_at_point(),
            Command::StageAll => self.stage_all(),
            Command::UnstageAll => self.unstage_all(),
            Command::Discard => self.discard_at_point(),
            Command::SearchNext => self.search_step(true),
            Command::SearchPrev => self.search_step(false),
            Command::Transient(menu) => self.open_transient(menu),
            Command::Todo(cmd) => self.todo_command(cmd),
            Command::ShowRefs => self.show_refs(false),
        }
    }

    /// The commands every backend has; a router like `dispatch`.
    fn shared(&mut self, cmd: Shared) {
        let height = 40; // page motions use a nominal height; follow() clamps
        match cmd {
            Shared::Quit => self.quit_or_pop(),
            Shared::Refresh => self.refresh_current(),
            Shared::Nav(nav) => self.pane_mut(|p| p.navigate(nav, height)),
            Shared::Fold(fold) => self.fold(fold),
            Shared::Visit => self.visit_at_point(),
            Shared::Search => self.searching().open(),
            Shared::Help => self.open_help(),
            Shared::ProcessLog => self.open_process_log(),
            Shared::Copy => self.copy_at_point(),
            Shared::CopyRevision => self.copy_buffer_revision(),
            Shared::SwitchBackend => self.switch_requested = true,
            Shared::ToggleWrap => self.wrap = !self.wrap,
        }
    }

    fn quit_or_pop(&mut self) {
        if self.buffers.len() > 1 {
            self.buffers.pop();
        } else {
            self.should_quit = true;
        }
    }

    fn open_help(&mut self) {
        let local = self
            .buffers
            .last()
            .and_then(|b| self.keys.keymaps().local.get(&b.kind));
        self.help = Some(Help::new(&self.theme, local, &self.keys.keymaps().global));
    }

    /// The search over the buffer in front.
    fn searching(&mut self) -> search::Over<'_, SectionValue> {
        self.search
            .over(self.buffers.last_mut().map(|b| &mut b.pane))
    }

    /// The next or previous match of the active search.
    fn search_step(&mut self, forward: bool) {
        if let Some(message) = self.searching().step(forward) {
            self.message = Some(message);
        }
    }

    fn pane_mut(&mut self, f: impl FnOnce(&mut Pane<SectionValue>)) {
        if let Some(b) = self.buffers.last_mut() {
            f(&mut b.pane);
        }
    }

    fn value_at_point(&self) -> SectionValue {
        self.buffers
            .last()
            .map(|b| b.pane.value_at_cursor())
            .unwrap_or_default()
    }

    /// The commit or stash at point, if the cursor is on one.
    pub(crate) fn rev_at_point(&self) -> Option<Rev> {
        match self.value_at_point() {
            SectionValue::Commit { hash } => Rev::parse(&hash).ok(),
            SectionValue::Stash { index } => Some(Rev::stash(index)),
            _ => None,
        }
    }

    /// The checked-out branch, per the latest snapshot.
    pub(crate) fn current_branch(&self) -> Option<String> {
        self.snapshot.as_ref()?.branch.head.clone()
    }

    /// Whether HEAD names a commit (false on an unborn branch).
    pub(crate) fn head_exists(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_none_or(|s| s.branch.oid.is_some())
    }

    /// Unwrap a value object parse, turning a rejection into the status
    /// message. Used where free text enters: the minibuffer.
    pub(crate) fn accept<T>(&mut self, parsed: Result<T, Invalid>) -> Option<T> {
        match parsed {
            Ok(v) => Some(v),
            Err(e) => {
                self.message = Some(e.to_string());
                None
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::git::fake::FakeGit;
    use crate::git::types::Hunk;

    pub(crate) fn app() -> (App, Arc<FakeGit>, crossbeam_channel::Receiver<AppEvent>) {
        let fake = FakeGit::new();
        let (tx, rx) = crossbeam_channel::unbounded();
        let app = App::new(
            fake.clone(),
            tx,
            command::default_keymaps(),
            Theme::default(),
            3,
        );
        (app, fake, rx)
    }

    /// The next git event a worker sent, unwrapped from the session's event.
    pub(crate) fn recv(rx: &crossbeam_channel::Receiver<AppEvent>) -> Event {
        match rx.recv().unwrap() {
            AppEvent::Git(event) => event,
            other => panic!("expected a git event, got {other:?}"),
        }
    }

    /// Wait for the worker thread spawned by `run_bg` and feed its result
    /// back, as the main loop would.
    pub(crate) fn settle(app: &mut App, rx: &crossbeam_channel::Receiver<AppEvent>) {
        let ev = recv(rx);
        assert!(matches!(ev, Event::GitDone { .. }), "{ev:?}");
        app.update(ev);
    }

    pub(crate) fn keys(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    /// One modified file with a two-line hunk.
    pub(crate) fn modified(path: &str) -> FileDiff {
        FileDiff {
            path: path.into(),
            hunks: vec![Hunk {
                old_start: 1,
                old_count: 1,
                new_start: 1,
                new_count: 2,
                header: "@@ -1,1 +1,2 @@".into(),
                lines: vec![" hello".into(), "+world".into()],
            }],
            ..FileDiff::default()
        }
    }

    /// The status buffer of a repository on `main` with one unstaged and one
    /// staged file, one untracked file and two commits.
    pub(crate) fn status_app() -> (App, Arc<FakeGit>, crossbeam_channel::Receiver<AppEvent>) {
        let (mut app, fake, rx) = app();
        let snapshot = StatusSnapshot {
            branch: crate::git::types::BranchInfo {
                head: Some("main".into()),
                oid: Some("abc1234".into()),
                upstream: Some("origin/main".into()),
                ahead: 1,
                ..Default::default()
            },
            head_summary: Some("abc1234 second".into()),
            untracked: vec!["notes.txt".into()],
            unstaged: Arc::new(vec![modified("a.txt")]),
            staged: Arc::new(vec![modified("b.txt")]),
            recent: vec![
                LogEntry {
                    hash: "abc1234".into(),
                    refs: "HEAD -> refs/heads/main".into(),
                    subject: "second".into(),
                    ..Default::default()
                },
                LogEntry {
                    hash: "def5678".into(),
                    subject: "first".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        fake.set_snapshot(snapshot);
        app.refresh();
        let ev = recv(&rx);
        app.update(ev);
        (app, fake, rx)
    }

    /// Put the cursor on the first line whose text contains `needle`.
    pub(crate) fn goto(app: &mut App, needle: &str) {
        let buf = app.buffers.last_mut().unwrap();
        let line = crate::ui::section::flatten(&buf.pane.root)
            .iter()
            .position(|l| l.line.to_string().contains(needle))
            .unwrap_or_else(|| panic!("no line contains {needle:?}"));
        buf.pane.cursor = line;
    }

    #[test]
    fn s_stages_the_file_at_point() {
        let (mut app, fake, rx) = status_app();
        goto(&mut app, "a.txt");
        keys(&mut app, "s");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![crate::git::op::Op::Stage(vec!["a.txt".into()])]
        );
        assert_eq!(app.message.as_deref(), Some("stage a.txt done"));
    }

    #[test]
    fn u_on_the_staged_group_unstages_everything() {
        let (mut app, fake, rx) = status_app();
        goto(&mut app, "Staged changes");
        keys(&mut app, "u");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![crate::git::op::Op::Unstage {
                paths: crate::git::op::Pathspec::All,
                unborn: false,
            }]
        );
    }

    #[test]
    fn x_on_an_untracked_file_asks_before_cleaning() {
        let (mut app, fake, rx) = status_app();
        goto(&mut app, "notes.txt");
        keys(&mut app, "x");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Delete untracked notes.txt?")
        );
        keys(&mut app, "y");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![crate::git::op::Op::Clean(vec!["notes.txt".into()])]
        );
    }

    #[test]
    fn the_wrap_command_toggles_wrap() {
        let (mut app, ..) = status_app();
        let wrap = Command::Shared(crate::ui::command::Shared::ToggleWrap);
        app.dispatch(wrap);
        assert!(app.wrap);
        app.dispatch(wrap);
        assert!(!app.wrap);
    }

    #[test]
    fn stage_line_at_point_applies_a_one_line_patch() {
        let (mut app, fake, rx) = status_app();
        goto(&mut app, "+world");
        keys(&mut app, "s");
        settle(&mut app, &rx);
        let ops = fake.ops();
        let [crate::git::op::Op::Apply { patch, to, reverse }] = ops.as_slice() else {
            panic!("expected one apply, got {:?}", fake.ops());
        };
        assert_eq!(*to, crate::git::op::ApplyTo::Index);
        assert!(!reverse);
        assert!(patch.contains("+world"), "{patch}");
    }
}
