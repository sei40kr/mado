//! The jj backend's application state and the update half of the
//! Elm-style loop. All jj mutations run on worker threads; results come
//! back as `AppEvent::Jj` events.
//!
//! `App`'s behavior is split across submodules by concern: key routing in
//! `keys`, cursor DWIM in `dwim`, background plumbing in `workers`, and
//! one module per transient menu family under `ops`. This file owns the
//! state, the event loop entry (`update`) and the command dispatch table.
//!
//! The app never sees a command line: it builds `jj::op` values from what is
//! at point and hands them to the `Jj` port, which the main binary wires to
//! the CLI adapter.

pub mod build;
pub mod command;
mod draw;
mod dwim;
mod expand;
mod keys;
pub mod menu;
mod ops;
pub mod section;
mod switch;
mod workers;

use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use crate::app::AppEvent;
use crate::jj::app::command::Command;
use crate::jj::app::menu::TransientAction;
use crate::jj::app::section::{Section, SectionValue};
use crate::jj::op::{CommitId, DiffQuery, Invalid, LogQuery, OperationId, RepoPath, Revset};
use crate::jj::types::{
    DiffArea, FileDiff, LogRow, OpLogRow, OpSummary, RevisionView, StatusSnapshot,
};
use crate::jj::{Jj, JjError, Outcome};
use crate::theme::Theme;
use crate::ui::command::{NavCmd, Shared};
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
    Log,
    Revision,
    Diff,
    OpLog,
    /// Read-only text buffer showing `jj op show` output.
    OpShow,
    ProcessLog,
}

/// One buffer: the kernel's pane plus what it shows and how it reloads.
#[derive(Debug, Clone)]
pub struct Buffer {
    pub kind: BufferKind,
    pub title: String,
    pub pane: Pane<SectionValue>,
    /// Diffs backing the sections, looked up by (area, path) at dispatch
    /// time. The working-copy diff is `Arc`-shared with the snapshot it came
    /// from; `committed` is owned by the revision buffer that loaded it.
    pub wc_diff: Arc<Vec<FileDiff>>,
    pub committed: Vec<FileDiff>,
    /// For a `Log` buffer: the query that produced it, so `g` can re-run it.
    pub log_query: Option<LogQuery>,
    /// For a `Log` buffer: the rows it shows, and the files TAB has opened
    /// under them, to rebuild the tree when a read lands.
    pub log_rows: Vec<LogRow>,
    pub files: build::LoadedFiles,
    /// For an `OpLog` buffer: the same, for operations and their summaries.
    pub op_rows: Vec<OpLogRow>,
    pub summaries: build::OpSummaries,
    /// For a `Revision` buffer: the revision it shows, so `g` can reload it.
    pub rev: Option<Revset>,
    pub diff_query: Option<DiffQuery>,
}

impl Buffer {
    pub fn new(kind: BufferKind, title: String, root: Section) -> Self {
        Self {
            kind,
            title,
            pane: Pane::new(root),
            wc_diff: Arc::default(),
            committed: Vec::new(),
            log_query: None,
            log_rows: Vec::new(),
            files: Default::default(),
            op_rows: Vec::new(),
            summaries: Default::default(),
            rev: None,
            diff_query: None,
        }
    }

    pub fn find_file(&self, area: DiffArea, path: &RepoPath) -> Option<&FileDiff> {
        let list: &[FileDiff] = match area {
            DiffArea::WorkingCopy => &self.wc_diff,
            DiffArea::Committed => &self.committed,
        };
        list.iter().find(|f| f.path == *path)
    }
}

/// What the jj backend's workers send back, wrapped in `AppEvent::Jj`.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // events are few and short-lived
pub enum Event {
    /// A background snapshot read finished.
    SnapshotReady {
        generation: u64,
        result: Result<StatusSnapshot, String>,
    },
    /// A background jj mutation finished.
    JjDone {
        desc: String,
        outcome: Outcome,
        took: Duration,
    },
    /// `jj log`/`jj evolog` data for a log buffer arrived. `replace` re-uses
    /// the current log buffer (a refresh) instead of pushing a new one.
    LogReady {
        title: String,
        query: LogQuery,
        rows: Vec<LogRow>,
        replace: bool,
    },
    /// A revision buffer's content arrived.
    RevisionReady {
        rev: Revset,
        view: RevisionView,
        replace: bool,
    },
    DiffReady {
        title: String,
        query: DiffQuery,
        view: RevisionView,
        replace: bool,
    },
    /// `jj op log` data arrived.
    OpLogReady { rows: Vec<OpLogRow>, replace: bool },
    /// `jj op show` output arrived.
    OpShowReady { op: OperationId, text: String },
    /// The files a revision changed, for the log buffer that opened it.
    FilesReady {
        commit_id: CommitId,
        files: Vec<FileDiff>,
    },
    /// What an operation did, for the op log that opened it.
    SummaryReady { op: OperationId, summary: OpSummary },
    /// Which revisions near `point` the Rebase menu's scopes move.
    MovesReady {
        point: CommitId,
        with_descendants: Vec<CommitId>,
        branch: Vec<CommitId>,
    },
}

impl From<Event> for AppEvent {
    fn from(event: Event) -> Self {
        AppEvent::Jj(event)
    }
}

/// A mutation to run against the port on a worker thread.
pub type BgOp = Box<dyn FnOnce(&dyn Jj) -> Result<Outcome, JjError> + Send + 'static>;

/// What a confirm runs when answered yes.
pub enum PendingAction {
    Jj { desc: String, run: BgOp },
}

/// A mutation that hands the terminal to jj (for `$EDITOR` or the diff
/// editor); the main loop runs it outside of raw mode.
pub type FgOp = Box<dyn FnOnce(&dyn Jj) -> Result<Outcome, JjError>>;

pub struct EditorRequest {
    pub desc: String,
    pub run: FgOp,
}

pub struct App {
    pub jj: Arc<dyn Jj>,
    /// Revset for the status buffer's log section and the default log
    /// buffer; `None` uses jj's own default (`revsets.log`).
    pub log_revset: Option<Revset>,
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
    pub input: Option<Input>,
    pub confirm: Option<Confirm<PendingAction>>,
    pub help: Option<Help>,
    pub message: Option<String>,
    /// Toasts raised since the session last took them.
    pub toasts: Vec<Toast>,
    pub busy: Option<String>,
    pub process_log: Vec<Outcome>,
    /// How many old entries have been trimmed off `process_log`; keeps the
    /// `$` buffer's section identities stable so fold state and the cursor
    /// don't jump to a different entry after a trim.
    pub process_log_dropped: usize,
    pub snapshot: Option<StatusSnapshot>,
    /// What the open Rebase menu shows moving.
    pub moves: Option<Box<ops::Moves>>,
    pub search: Search,
    pub should_quit: bool,
    /// `g t` asked the session to switch backends.
    pub switch_requested: bool,
    /// What `g t` carried here, until the buffer it lands in is read.
    landing: Option<crate::app::Carry>,
    editor_request: Option<EditorRequest>,
    /// Text to place on the system clipboard. The main loop owns the
    /// terminal, so it performs the copy after `update`.
    clipboard_request: Option<String>,
    refresh_gen: u64,
    /// A snapshot read is in flight. Refreshes requested meanwhile only set
    /// `refresh_dirty` — the watcher can fire faster than a scan completes,
    /// and concurrent scans contend on the repo lock.
    refresh_inflight: bool,
    refresh_dirty: bool,
}

impl App {
    pub fn new(
        jj: Arc<dyn Jj>,
        tx: Sender<AppEvent>,
        keymaps: Keymaps<BufferKind, Command>,
        theme: Theme,
        scrolloff: usize,
    ) -> Self {
        let status = Buffer::new(BufferKind::Status, "status".into(), Section::root());
        Self {
            jj,
            log_revset: None,
            tx,
            buffers: vec![status],
            keys: KeySeq::new(keymaps, |t| t.pill_jj),
            theme,
            scrolloff,
            wrap: false,
            transient: None,
            behind: None,
            history: Default::default(),
            input: None,
            confirm: None,
            help: None,
            message: None,
            toasts: Vec::new(),
            busy: None,
            process_log: Vec::new(),
            process_log_dropped: 0,
            snapshot: None,
            moves: None,
            search: Search::new("n/p"),
            should_quit: false,
            switch_requested: false,
            landing: None,
            editor_request: None,
            clipboard_request: None,
            refresh_gen: 0,
            refresh_inflight: false,
            refresh_dirty: false,
        }
    }

    pub fn take_editor_request(&mut self) -> Option<EditorRequest> {
        self.editor_request.take()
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

    /// Whether a command waits to hand the terminal to jj (`run_editor`).
    pub fn wants_terminal(&self) -> bool {
        self.editor_request.is_some()
    }

    /// Run the waiting editor request in the foreground — the caller has
    /// released the terminal — then record its outcome and refresh.
    pub fn run_editor(&mut self) {
        if let Some(req) = self.take_editor_request() {
            let started = Instant::now();
            let outcome = (req.run)(&*self.jj);
            self.on_editor_done(req.desc, outcome, started.elapsed());
        }
    }

    pub fn take_clipboard_request(&mut self) -> Option<String> {
        self.clipboard_request.take()
    }

    pub(crate) fn request_editor(
        &mut self,
        desc: impl Into<String>,
        run: impl FnOnce(&dyn Jj) -> Result<Outcome, JjError> + 'static,
    ) {
        self.editor_request = Some(EditorRequest {
            desc: desc.into(),
            run: Box::new(run),
        });
    }

    // ---- event handling ----------------------------------------------------

    /// Pure router: every arm is a one-line delegation. Event bodies live in
    /// the submodule that owns the concern (see the module docs). Keys and
    /// repository changes reach `on_key` and `refresh` from the session.
    pub fn update(&mut self, event: Event) {
        match event {
            Event::SnapshotReady { generation, result } => self.on_snapshot(generation, result),
            Event::JjDone {
                desc,
                outcome,
                took,
            } => self.on_jj_done(desc, outcome, took),
            Event::LogReady {
                title,
                query,
                rows,
                replace,
            } => self.on_log_ready(title, query, rows, replace),
            Event::RevisionReady { rev, view, replace } => {
                self.on_revision_ready(rev, view, replace)
            }
            Event::DiffReady {
                title,
                query,
                view,
                replace,
            } => self.on_diff_ready(title, query, view, replace),
            Event::OpLogReady { rows, replace } => self.on_op_log_ready(rows, replace),
            Event::OpShowReady { op, text } => self.on_op_show_ready(op, text),
            Event::FilesReady { commit_id, files } => self.on_files_ready(commit_id, files),
            Event::SummaryReady { op, summary } => self.on_summary_ready(op, summary),
            Event::MovesReady {
                point,
                with_descendants,
                branch,
            } => self.on_moves_ready(point, with_descendants, branch),
        }
    }

    // ---- command dispatch --------------------------------------------------

    /// Pure router, like `update`: an arm that grows a body gets extracted
    /// into a submodule method.
    fn dispatch(&mut self, cmd: Command) {
        match cmd {
            Command::Shared(cmd) => self.shared(cmd),
            Command::AbandonOrRestore => self.abandon_or_restore_at_point(),
            Command::Edit => self.edit_at_point(),
            Command::Absorb => self.absorb(),
            Command::Duplicate => self.duplicate_at_point(),
            Command::Split => self.split_at_point(),
            Command::Evolog => self.evolog_at_point(),
            Command::Undo => self.run_bg("undo", |jj| jj.undo()),
            Command::Redo => self.run_bg("redo", |jj| jj.redo()),
            Command::Transient(menu) => self.open_transient(menu),
            Command::OpRestore => self.op_restore_at_point(),
            Command::OpLog => self.open_op_log(),
        }
    }

    /// The commands every backend has; a router like `dispatch`.
    fn shared(&mut self, cmd: Shared) {
        let height = 40; // page motions use a nominal height; follow() clamps
        match cmd {
            Shared::Quit => self.quit_or_pop(),
            Shared::Refresh => self.refresh_announced(),
            // While a search is active, n/p walk matches instead of sections.
            Shared::Nav(NavCmd::NextSection) if self.search.query().is_some() => {
                self.search_step(true)
            }
            Shared::Nav(NavCmd::PrevSection) if self.search.query().is_some() => {
                self.search_step(false)
            }
            Shared::Nav(nav) => self.pane_mut(|p| p.navigate(nav, height)),
            Shared::Fold(fold) => self.fold_at_point(fold),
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

    /// The explicit (`g r`) refresh, which says so.
    fn refresh_announced(&mut self) {
        self.refresh_current();
        self.message = Some("refreshing".into());
    }

    fn open_help(&mut self) {
        let local = self
            .buffers
            .last()
            .and_then(|b| self.keys.keymaps().local.get(&b.kind));
        self.help = Some(Help::new(&self.theme, local, &self.keys.keymaps().global));
    }

    fn quit_or_pop(&mut self) {
        if self.buffers.len() > 1 {
            self.buffers.pop();
        } else {
            self.should_quit = true;
        }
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

    /// The revision at point, falling back to `@`. Most revision-targeting
    /// commands use this DWIM rule.
    pub(crate) fn rev_at_point(&self) -> Revset {
        match self.buffers.last().map(|b| b.pane.value_at_cursor()) {
            Some(SectionValue::Revision { change_id, .. })
            | Some(SectionValue::Workspace {
                target: change_id, ..
            }) => change_id.into(),
            _ => Revset::working_copy(),
        }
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
    use super::*;
    use crate::jj::app::menu::SquashChoices;
    use crate::jj::fake::{Call, FakeJj};
    use crate::jj::op::{
        Checkout, EmptiedSource, HunkSelection, NewChange, Placement, Squash, SquashDescription,
        SquashMessage, SquashOptions, SquashSource,
    };

    pub(crate) fn app() -> (App, Arc<FakeJj>, crossbeam_channel::Receiver<AppEvent>) {
        let fake = FakeJj::new();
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

    /// The next jj event a worker sent, unwrapped from the session's event.
    pub(super) fn recv(rx: &crossbeam_channel::Receiver<AppEvent>) -> Event {
        match rx.recv().unwrap() {
            AppEvent::Jj(event) => event,
            other => panic!("expected a jj event, got {other:?}"),
        }
    }

    /// Wait for the worker thread spawned by `run_bg` and feed its result
    /// back, as the main loop would.
    pub(super) fn settle(app: &mut App, rx: &crossbeam_channel::Receiver<AppEvent>) {
        let ev = recv(rx);
        assert!(matches!(ev, Event::JjDone { .. }));
        app.update(ev);
    }

    /// Open a buffer whose only line carries `value`, with the cursor on it.
    pub(super) fn point_at(app: &mut App, value: SectionValue) {
        let mut root = Section::root();
        let line = ratatui::text::Line::raw("point");
        root.children.push(Section::new(0, "point", value, line));
        app.buffers
            .push(Buffer::new(BufferKind::Log, "point".into(), root));
    }

    #[test]
    fn undo_reaches_the_port() {
        let (mut app, fake, rx) = app();
        app.dispatch(Command::Undo);
        settle(&mut app, &rx);
        assert_eq!(fake.calls(), vec![Call::Undo]);
        assert_eq!(app.message.as_deref(), Some("undo done"));
    }

    #[test]
    fn new_action_anchors_on_the_revision_at_point() {
        let (mut app, fake, rx) = app();
        // Nothing at point: the working copy is the anchor.
        app.invoke_transient(TransientAction::New(Placement::After, Checkout::StayPut));
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::NewChange(NewChange {
                anchor: Revset::working_copy(),
                placement: Placement::After,
                checkout: Checkout::StayPut,
            })]
        );
    }

    #[test]
    fn revert_defaults_to_the_revision_at_point_onto_the_working_copy() {
        use crate::jj::op::{Destination, Revert};
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::Revert(Default::default()));
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Revert(Revert {
                revisions: Revset::working_copy(),
                destination: Destination::Onto(Revset::working_copy()),
            })]
        );
    }

    #[test]
    fn revert_maps_the_picked_destination() {
        use crate::jj::app::menu::{DestinationChoices, RevertChoices};
        use crate::jj::op::{Destination, Revert};
        let r = |s| Revset::parse(s).unwrap();
        let cases = [
            (Some("a"), None, None, Destination::Onto(r("a"))),
            (None, Some("a"), None, Destination::After(r("a"))),
            (None, None, Some("b"), Destination::Before(r("b"))),
            (
                None,
                Some("a"),
                Some("b"),
                Destination::Between {
                    after: r("a"),
                    before: r("b"),
                },
            ),
        ];
        for (onto, after, before, destination) in cases {
            let (mut app, fake, rx) = app();
            app.invoke_transient(TransientAction::Revert(RevertChoices {
                revisions: Some(r("main")),
                destination: DestinationChoices {
                    onto: onto.map(r),
                    after: after.map(r),
                    before: before.map(r),
                },
            }));
            settle(&mut app, &rx);
            assert_eq!(
                fake.calls(),
                vec![Call::Revert(Revert {
                    revisions: r("main"),
                    destination,
                })]
            );
        }
    }

    fn press(app: &mut App, keys: &str) {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        for c in keys.chars() {
            app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    #[test]
    fn revision_arg_prompts_with_the_revision_picker() {
        use crate::jj::op::{Destination, Revert};
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (mut app, fake, rx) = app();
        press(&mut app, "V-o");
        let input = app.input.as_ref().expect("prompt open");
        assert_eq!(input.state.filtered(), vec!["@", "@-", "trunk()"]);
        for code in [KeyCode::Down, KeyCode::Enter] {
            app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        press(&mut app, "V");
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Revert(Revert {
                revisions: Revset::working_copy(),
                destination: Destination::Onto(Revset::working_copy().parents()),
            })]
        );
    }

    #[test]
    fn non_revision_arg_prompts_with_plain_input() {
        let (mut app, _fake, _rx) = app();
        press(&mut app, "l-n");
        assert!(!app.input.as_ref().expect("prompt open").state.is_picker());
    }

    #[test]
    fn interactive_restore_changes_in_hands_over_the_terminal() {
        use crate::jj::app::menu::RestoreChoices;
        use crate::jj::op::{DiffTool, Restore, RestoreSource, RestoreSpec};
        let (mut app, fake, _rx) = app();
        let tool = DiffTool::parse("meld").unwrap();
        let choices = RestoreChoices {
            tool: Some(tool.clone()),
            ..RestoreChoices::default()
        };
        app.invoke_transient(TransientAction::RestoreChangesIn(choices));
        let req = app.take_editor_request().expect("editor handoff");
        (req.run)(&*fake).unwrap();
        assert_eq!(
            fake.calls(),
            vec![Call::RestoreInEditor(
                Restore::Spec(RestoreSpec {
                    source: RestoreSource::ChangesIn(Revset::working_copy()),
                    fileset: None,
                    descendants: Default::default(),
                }),
                Some(tool),
            )]
        );
    }

    #[test]
    fn restore_changes_in_refuses_from_into() {
        use crate::jj::app::menu::RestoreChoices;
        let (mut app, fake, _rx) = app();
        let choices = RestoreChoices {
            from: Some(Revset::parse("main").unwrap()),
            ..RestoreChoices::default()
        };
        app.invoke_transient(TransientAction::RestoreChangesIn(choices));
        assert!(app.take_editor_request().is_none());
        assert!(fake.calls().is_empty());
        assert!(app.message.is_some());
    }

    #[test]
    fn diff_defaults_to_the_revision_at_point_and_opens_a_buffer() {
        use crate::jj::app::menu::DiffChoices;
        use crate::jj::op::{DiffQuery, DiffRange};
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::Diff(DiffChoices::default()));
        app.update(recv(&rx));
        assert_eq!(
            fake.calls(),
            vec![Call::Diff(DiffQuery {
                range: DiffRange::Revisions(Revset::working_copy()),
                fileset: None,
                format: Default::default(),
                context: None,
                whitespace: Default::default(),
            })]
        );
        assert_eq!(app.buffers.last().map(|b| b.kind), Some(BufferKind::Diff));
    }

    #[test]
    fn diff_with_only_from_or_to_keeps_the_other_side_unset() {
        use crate::jj::app::menu::DiffChoices;
        use crate::jj::op::{DiffQuery, DiffRange};
        let main = Revset::parse("main").unwrap();
        for (from, to) in [(Some(main.clone()), None), (None, Some(main.clone()))] {
            let (mut app, fake, rx) = app();
            let choices = DiffChoices {
                from: from.clone(),
                to: to.clone(),
                ..DiffChoices::default()
            };
            app.invoke_transient(TransientAction::Diff(choices));
            app.update(recv(&rx));
            assert_eq!(
                fake.calls(),
                vec![Call::Diff(DiffQuery {
                    range: DiffRange::Between { from, to },
                    fileset: None,
                    format: Default::default(),
                    context: None,
                    whitespace: Default::default(),
                })]
            );
        }
    }

    #[test]
    fn diff_refuses_revisions_with_from_to() {
        use crate::jj::app::menu::DiffChoices;
        let (mut app, fake, _rx) = app();
        let choices = DiffChoices {
            revisions: Some(Revset::parse("main").unwrap()),
            to: Some(Revset::parse("@").unwrap()),
            ..DiffChoices::default()
        };
        app.invoke_transient(TransientAction::Diff(choices));
        assert!(fake.calls().is_empty());
        assert!(app.message.is_some());
    }

    #[test]
    fn squash_goes_through_the_editor_with_its_options() {
        let (mut app, fake, _rx) = app();
        let choices = SquashChoices {
            options: SquashOptions {
                emptied: EmptiedSource::Keep,
                ..SquashOptions::default()
            },
            ..SquashChoices::default()
        };
        app.invoke_transient(TransientAction::Squash(choices));
        let req = app.take_editor_request().expect("editor handoff");
        (req.run)(&*fake).unwrap();
        assert_eq!(
            fake.calls(),
            vec![Call::SquashInEditor(
                Squash {
                    source: SquashSource::Revision(Revset::working_copy()),
                    fileset: None,
                    hunks: HunkSelection::All,
                    emptied: EmptiedSource::Keep,
                },
                None,
            )]
        );
    }

    #[test]
    fn squash_from_defaults_into_its_parent() {
        let (mut app, fake, rx) = app();
        let main = Revset::parse("main").unwrap();
        let choices = SquashChoices {
            from: Some(main.clone()),
            options: SquashOptions {
                description: SquashDescription::UseDestination,
                ..SquashOptions::default()
            },
            ..SquashChoices::default()
        };
        app.invoke_transient(TransientAction::Squash(choices));
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Squash(
                Squash {
                    source: SquashSource::Between {
                        into: Some(main.parents()),
                        from: Some(main),
                    },
                    fileset: None,
                    hunks: HunkSelection::All,
                    emptied: EmptiedSource::Abandon,
                },
                SquashMessage::UseDestination,
            )]
        );
    }

    #[test]
    fn interactive_squash_keeping_the_message_still_hands_over_the_terminal() {
        let (mut app, fake, _rx) = app();
        let choices = SquashChoices {
            interactive: true,
            options: SquashOptions {
                description: SquashDescription::UseDestination,
                ..SquashOptions::default()
            },
            ..SquashChoices::default()
        };
        app.invoke_transient(TransientAction::SquashInto(choices));
        let req = app.take_editor_request().expect("editor handoff");
        (req.run)(&*fake).unwrap();
        assert_eq!(
            fake.calls(),
            vec![Call::SquashInEditor(
                Squash {
                    source: SquashSource::Between {
                        from: None,
                        into: Some(Revset::working_copy()),
                    },
                    fileset: None,
                    hunks: HunkSelection::Interactive,
                    emptied: EmptiedSource::Abandon,
                },
                Some(SquashMessage::UseDestination),
            )]
        );
    }

    #[test]
    fn squash_refuses_into_with_a_new_revision_destination() {
        use crate::jj::app::menu::DestinationChoices;
        let (mut app, fake, _rx) = app();
        let choices = SquashChoices {
            into: Some(Revset::parse("main").unwrap()),
            destination: DestinationChoices {
                onto: Some(Revset::parse("main").unwrap()),
                ..DestinationChoices::default()
            },
            ..SquashChoices::default()
        };
        app.invoke_transient(TransientAction::Squash(choices));
        assert!(app.take_editor_request().is_none());
        assert!(fake.calls().is_empty());
        assert_eq!(
            app.message.as_deref(),
            Some("--into cannot be combined with --onto/-A/-B")
        );
    }

    #[test]
    fn a_repo_change_reloads_the_revision_on_top() {
        let (mut app, _fake, rx) = app();
        let rev = Revset::parse("kxyz").unwrap();
        let mut buf = Buffer::new(BufferKind::Revision, "kxyz".into(), Section::root());
        buf.rev = Some(rev.clone());
        app.buffers.push(buf);
        app.on_repo_changed();
        // The revision read and the status snapshot run on separate threads.
        let reloaded = [recv(&rx), recv(&rx)]
            .into_iter()
            .any(|ev| matches!(ev, Event::RevisionReady { rev: r, replace: true, .. } if r == rev));
        assert!(reloaded);
    }
}
