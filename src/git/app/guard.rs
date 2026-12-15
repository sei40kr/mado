//! The guard in the git backend (ADR 0002): what each command and menu
//! action does to a colocated repository, and acting on the policy's
//! verdict before anything runs.

use std::sync::Arc;

use ratatui::style::Stylize;
use ratatui::text::Line;

use crate::app::Action;
use crate::git::guard::{Effect, Guarded, JjSide, Policy, Reason, Verdict};
use crate::git::op::{Op, Push, Refspec, ResetMode, Sequencer};
use crate::git::{Git, GitError, Outcome};
use crate::ui::toast::{Toast, Tone};
use crate::ui::transient::{Gate, Gating, OpenMenu};

use super::App;
use super::command::{Command, Menu, TodoCmd};
use super::menu::TransientAction as A;
use super::ops::branch::BranchAction;
use super::ops::cherry_pick::CherryPickAction;
use super::ops::merge::MergeAction;
use super::ops::tag::TagAction;

/// The git backend in a colocated repository.
#[derive(Clone)]
pub struct Colocated {
    pub policy: Policy,
    pub jj: Arc<dyn JjSide>,
}

fn command_effect(cmd: &Command) -> Effect {
    match cmd {
        Command::Stage | Command::Unstage | Command::StageAll | Command::UnstageAll => {
            Effect::Write
        }
        Command::Discard => Effect::Discard,
        Command::Todo(TodoCmd::Confirm) => Effect::Breaks(Guarded::Rebase),
        // Opening a menu is gated on what it offers (`admit_menu`).
        Command::Shared(_)
        | Command::SearchNext
        | Command::SearchPrev
        | Command::Transient(_)
        | Command::Todo(_)
        | Command::ShowRefs => Effect::Read,
    }
}

fn effect(action: &A) -> Effect {
    use Guarded as G;
    let breaks = Effect::Breaks;
    match action {
        A::Commit(..) => breaks(G::Commit),
        A::Variable(..) | A::Remote(..) | A::Fetch(..) => Effect::Write,
        A::Branch(b) => match b {
            BranchAction::Checkout
            | BranchAction::CheckoutLocal
            | BranchAction::CreateCheckout
            | BranchAction::Spinoff => breaks(G::Checkout),
            BranchAction::Create | BranchAction::Configure => Effect::Write,
            BranchAction::Spinout | BranchAction::Reset => breaks(G::BranchReset),
            BranchAction::Rename => breaks(G::BranchRename),
            BranchAction::Delete => breaks(G::BranchDelete),
        },
        A::Push(_, o) if o.force || o.force_with_lease => breaks(G::ForcePush),
        A::Push(..) => Effect::Write,
        A::Pull(..) => breaks(G::Pull),
        A::Merge(MergeAction::Preview, _) => Effect::Read,
        A::Merge(..) | A::MergeAbort => breaks(G::Merge),
        A::Rebase(..) | A::RebaseEditTodo => breaks(G::Rebase),
        A::Sequencer(seq, _) => breaks(match seq {
            Sequencer::Rebase => G::Rebase,
            Sequencer::CherryPick => G::CherryPick,
            Sequencer::Revert => G::Revert,
        }),
        A::CherryPick(..) => breaks(G::CherryPick),
        A::Revert(..) => breaks(G::Revert),
        A::Reset(ResetMode::Index) => Effect::Write,
        A::Reset(ResetMode::Worktree) => Effect::Discard,
        A::Reset(_) => breaks(G::Reset),
        A::Stash(..) => breaks(G::Stash),
        A::Tag(TagAction::Create, _) => Effect::Write,
        A::Tag(TagAction::Delete, _) => breaks(G::TagDelete),
        A::Log(..) => Effect::Read,
        A::Submodule(..) => breaks(G::Submodule),
        A::Worktree(..) => breaks(G::Worktree),
    }
}

/// The jj operation that does what `action` would, where it is more
/// specific than its guarded operation's.
fn instead(action: &A, reason: Reason) -> &'static str {
    match (action, reason) {
        (A::Branch(BranchAction::CheckoutLocal), Reason::Breaks(_)) => "jj new <bookmark>",
        (A::Branch(BranchAction::CreateCheckout | BranchAction::Spinoff), Reason::Breaks(_)) => {
            "jj new + jj bookmark create"
        }
        (A::Branch(BranchAction::Spinout), Reason::Breaks(_)) => "jj bookmark create -r @-",
        (A::CherryPick(CherryPickAction::Apply, _), Reason::Breaks(_)) => "jj restore --from <rev>",
        _ => reason.instead(),
    }
}

/// Why an action the guard lets through is safe here.
fn note(action: &A) -> Option<&'static str> {
    match action {
        A::Branch(BranchAction::Create) => Some("imported as a jj bookmark"),
        A::Branch(BranchAction::Configure) | A::Variable(..) => Some("git config only"),
        A::Tag(TagAction::Create, _) => Some("imported as a jj tag"),
        A::Fetch(..) => Some("remote refs come in as remote bookmarks"),
        A::Reset(ResetMode::Index) => Some("the index is invisible to jj"),
        A::Reset(ResetMode::Worktree) => Some("jj snapshots first; jj undo brings it back"),
        _ => None,
    }
}

/// The gate a menu shows beside `action`.
fn gate(colocated: Option<&Colocated>, conflicted: bool, action: &A) -> Gate {
    let verdict = colocated.map_or(Verdict::Run, |c| {
        c.policy.verdict(effect(action), conflicted)
    });
    match verdict {
        Verdict::Run => Gate::Open(note(action)),
        Verdict::Warn(reason) => Gate::Warned(instead(action, reason)),
        Verdict::Block(reason) => Gate::Blocked(instead(action, reason)),
    }
}

/// What the open menu shows about the guard, in a colocated repository,
/// whose jj changes are `conflicted` or not.
pub(super) fn gating(colocated: Option<&Colocated>, conflicted: bool) -> Option<Gating<'_, A>> {
    let c = colocated?;
    Some(Gating {
        badge: format!("guard {}", c.policy.level.name()),
        note: Line::from("✗ moves HEAD or edits refs jj owns · → does it instead, in jj (g t)")
            .dim(),
        gate: Box::new(move |action| gate(colocated, conflicted, action)),
    })
}

impl App {
    pub(super) fn conflicted(&self) -> bool {
        self.snapshot
            .as_ref()
            .and_then(|s| s.jj.as_ref())
            .is_some_and(|jj| jj.conflicted)
    }

    fn verdict(&self, effect: Effect) -> Verdict {
        match &self.colocated {
            Some(c) => c.policy.verdict(effect, self.conflicted()),
            None => Verdict::Run,
        }
    }

    /// Whether `cmd` may run; when not, the guard says why.
    pub(super) fn permit_command(&mut self, cmd: &Command) -> bool {
        let verdict = self.verdict(command_effect(cmd));
        self.act_on(verdict, None)
    }

    /// Whether the menu `action` may run; when not, the guard says why and
    /// the menu stays open.
    pub(super) fn permit_action(&mut self, action: &A) -> bool {
        let verdict = self.verdict(effect(action));
        self.act_on(verdict, Some(action))
    }

    /// Whether `op` may run, for what only the finished op shows: a refspec
    /// typed with a leading `+` force-pushes though no menu switch forced.
    pub(super) fn permit_op(&mut self, op: &Op) -> bool {
        let forced = |p: &Push| {
            !(p.options.force || p.options.force_with_lease)
                && p.refspecs.iter().any(Refspec::forces)
        };
        if !matches!(op, Op::Push(p) if forced(p)) {
            return true;
        }
        let verdict = self.verdict(Effect::Breaks(Guarded::ForcePush));
        self.act_on(verdict, None)
    }

    fn act_on(&mut self, verdict: Verdict, action: Option<&A>) -> bool {
        let instead = |reason| action.map_or(Reason::instead(reason), |a| instead(a, reason));
        match verdict {
            Verdict::Run => true,
            Verdict::Warn(reason) => {
                let lines = vec![
                    Line::from(format!("⚠ {} in a colocated jj repo", reason.what())),
                    Line::from(format!("  jj does it with {}", instead(reason))),
                ];
                self.send(Action::Toast(Toast::new(Tone::Warning, lines, 3)));
                true
            }
            Verdict::Block(reason) => {
                self.send(Action::Toast(blocked_toast(reason, instead(reason))));
                self.message = Some(format!("{} was not run", reason.what()));
                false
            }
        }
    }

    /// Whether `menu` opens: not when the guard blocks every action in it.
    /// When it blocks some, the status bar says how many are left.
    pub(super) fn admit_menu(&mut self, menu: Menu, opened: &dyn OpenMenu<A>) -> bool {
        if self.colocated.is_none() {
            return true;
        }
        let actions = opened.actions();
        let conflicted = self.conflicted();
        let gates: Vec<Gate> = actions
            .iter()
            .map(|a| gate(self.colocated.as_ref(), conflicted, a))
            .collect();
        let open = gates
            .iter()
            .filter(|g| !matches!(g, Gate::Blocked(_)))
            .count();
        if open == 0
            && let Some(first) = actions.first()
            && let Verdict::Block(reason) = self.verdict(effect(first))
        {
            self.send(Action::Toast(blocked_toast(reason, instead(first, reason))));
            let keys = self
                .keys
                .keymaps()
                .global
                .keys_for(Command::Transient(menu))
                .map(|k| format!("{k}: "))
                .unwrap_or_default();
            let name = match reason {
                Reason::Breaks(g) => g.name(),
                Reason::Conflicts => opened.title(),
            };
            self.message = Some(format!("{keys}{} was not run", name.to_lowercase()));
            return false;
        }
        if open < gates.len() {
            self.message = Some(format!("{open} of {} actions available here", gates.len()));
        }
        true
    }

    /// `op` on a worker; a discard first has jj snapshot the working copy,
    /// so `jj undo` brings back what it throws away. When jj cannot, nothing
    /// is discarded.
    pub(super) fn guarded_op(
        &self,
        op: Op,
    ) -> impl FnOnce(&dyn Git) -> Result<Outcome, GitError> + Send + 'static {
        let jj = self
            .colocated
            .as_ref()
            .filter(|_| op.discards())
            .map(|c| c.jj.clone());
        move |git| {
            if let Some(jj) = jj
                && let Err(e) = jj.snapshot()
            {
                return Ok(Outcome {
                    cmd: "snapshot before discard".into(),
                    status: 1,
                    output: format!(
                        "jj could not snapshot the working copy, so nothing was discarded\n{e}"
                    ),
                });
            }
            git.run(&op)
        }
    }
}

fn blocked_toast(reason: Reason, instead: &str) -> Toast {
    let first = match reason {
        Reason::Breaks(g) => format!("✗ {} is blocked in a colocated jj repo", g.what()),
        Reason::Conflicts => "✗ jj has conflicts at @ or @-; git only reads".to_string(),
    };
    let lines = vec![Line::from(first), Line::from(format!("  use {instead}"))];
    Toast::new(Tone::Error, lines, 3)
}

#[cfg(test)]
mod tests {
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;
    use std::sync::Mutex;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;
    use crate::app::tests::toasts;
    use crate::git::app::tests::{goto, keys, recv, status_app};
    use crate::git::fake::Call;
    use crate::git::guard::{JjState, Level};

    /// jj, as the guard's tests need it: a fixed state, and a log of
    /// snapshots.
    #[derive(Default)]
    pub(crate) struct FakeJjSide {
        pub conflicted: bool,
        pub snapshots: Mutex<usize>,
    }

    impl JjSide for FakeJjSide {
        fn state(&self) -> Result<JjState, String> {
            Ok(JjState {
                change: "kpqxywon".into(),
                change_prefix: 2,
                subject: String::new(),
                parent: "8d7c6b5a1234".into(),
                conflicted: self.conflicted,
            })
        }

        fn snapshot(&self) -> Result<(), String> {
            *self.snapshots.lock().unwrap() += 1;
            Ok(())
        }
    }

    /// Make `app`'s repository colocated, and re-read its status.
    pub(crate) fn colocated(app: &mut App, level: Level, jj: Arc<FakeJjSide>) {
        let state = jj.state().unwrap();
        app.colocated = Some(Colocated {
            policy: Policy {
                level,
                allow: Vec::new(),
            },
            jj,
        });
        if let Some(mut snapshot) = app.snapshot.clone() {
            snapshot.jj = Some(state);
            app.on_snapshot(app.refresh_gen, Ok(snapshot));
        }
    }

    fn render(app: &mut App) -> TestBackend {
        render_at(app, 80, 30)
    }

    fn render_at(app: &mut App, width: u16, height: u16) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let theme = app.theme.clone();
        terminal.draw(|f| app.draw(f, f.area(), &theme)).unwrap();
        terminal.backend().clone()
    }

    #[test]
    fn the_branch_menu_dims_what_the_guard_blocks() {
        let (mut app, _fake, _rx) = status_app();
        colocated(&mut app, Level::Strict, Arc::default());
        keys(&mut app, "b");
        assert_eq!(
            app.message.as_deref(),
            Some("2 of 10 actions available here")
        );
        insta::assert_snapshot!(render(&mut app));
    }

    #[test]
    fn the_branch_menu_scrolls_on_a_24_row_terminal() {
        let (mut app, _fake, _rx) = status_app();
        colocated(&mut app, Level::Strict, Arc::default());
        keys(&mut app, "b");
        let top = render_at(&mut app, 80, 23);
        for _ in 0..20 {
            app.handle_key(&KeyPress::new(KeyCode::Down, KeyModifiers::NONE));
        }
        assert!(app.transient.is_open(), "scrolling keeps the menu open");
        insta::assert_snapshot!(format!("{top}\n{}", render_at(&mut app, 80, 23)));
    }

    #[test]
    fn a_blocked_action_keeps_the_menu_open() {
        let (mut app, fake, _rx) = status_app();
        colocated(&mut app, Level::Strict, Arc::default());
        keys(&mut app, "bk");
        assert!(app.transient.is_open());
        assert_eq!(
            app.message.as_deref(),
            Some("git branch delete was not run")
        );
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn warn_runs_it_with_a_warning() {
        let (mut app, _fake, rx) = status_app();
        colocated(&mut app, Level::Warn, Arc::default());
        keys(&mut app, "r");
        assert!(app.transient.is_open());
        keys(&mut app, "e");
        let toasts = toasts(&rx);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].tone, Tone::Warning);
    }

    #[test]
    fn a_discard_has_jj_snapshot_first() {
        let (mut app, fake, rx) = status_app();
        let jj = Arc::new(FakeJjSide::default());
        colocated(&mut app, Level::Strict, jj.clone());
        goto(&mut app, "a.txt");
        keys(&mut app, "xy");
        recv(&rx);
        assert_eq!(*jj.snapshots.lock().unwrap(), 1);
        assert!(matches!(
            fake.calls()[..],
            [Call::Run(Op::DiscardUnstaged(_))]
        ));
    }

    #[test]
    fn conflicts_in_jj_leave_git_only_reading() {
        let (mut app, fake, rx) = status_app();
        let jj = Arc::new(FakeJjSide {
            conflicted: true,
            ..Default::default()
        });
        colocated(&mut app, Level::Strict, jj);
        goto(&mut app, "a.txt");
        keys(&mut app, "s");
        assert!(fake.calls().is_empty());
        assert!(
            toasts(&rx)[0].lines[0]
                .to_string()
                .starts_with("✗ jj has conflicts")
        );
        // Reading still works.
        keys(&mut app, "l");
        assert!(app.transient.is_open());
    }

    #[test]
    fn a_refspec_led_by_plus_is_a_blocked_force_push() {
        let (mut app, fake, _rx) = status_app();
        colocated(&mut app, Level::Strict, Arc::default());
        app.run_op(
            "push",
            Op::Push(Push {
                remote: crate::git::op::Name::parse("origin").unwrap(),
                refspecs: vec![Refspec::parse("+main:main").unwrap()],
                options: Default::default(),
            }),
        );
        assert!(fake.calls().is_empty());
        assert_eq!(app.message.as_deref(), Some("git push --force was not run"));
    }

    #[test]
    fn opening_the_rebase_menu_is_refused_with_a_toast() {
        let (mut app, _fake, rx) = status_app();
        colocated(&mut app, Level::Strict, Arc::default());
        keys(&mut app, "r");
        assert!(!app.transient.is_open());
        assert_eq!(app.message.as_deref(), Some("r: rebase was not run"));
        assert_eq!(
            toasts(&rx)[0].lines[0].to_string(),
            "✗ git rebase is blocked in a colocated jj repo"
        );
    }
}
