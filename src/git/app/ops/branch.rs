//! The branch menu: checkout via pickers, creation chaining start point and
//! name, spin-off and spin-out moving the unpushed commits onto a new
//! branch, rename, reset and delete, and the branch's variables. Resetting
//! the current branch and deleting an unmerged one confirm first, since work
//! would be lost.

use crate::git::op::{self, BranchVar, List, Name, Op, ResetMode, Rev, RevQuery, Variable};
use crate::ui::transient::{OpenMenu, TransientState};

use super::super::command::Menu;
use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::{App, Input};
use super::variable::{VarState, variable};

/// The branch menus' variables, read when the menu opens; `None` hides one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchChoices {
    pub description: Option<VarState>,
    /// `.remote` and `.merge` together.
    pub upstream: Option<VarState>,
    pub rebase: Option<VarState>,
    pub push_remote: Option<VarState>,
    /// `pull.rebase`; the configure menu leaves it out.
    pub pull_rebase: Option<VarState>,
    /// `remote.pushDefault`; the configure menu leaves it out.
    pub push_default: Option<VarState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchAction {
    Checkout,
    CheckoutLocal,
    CreateCheckout,
    Create,
    /// Move the unpushed commits onto a new checked-out branch.
    Spinoff,
    /// Like `Spinoff`, but stay on the old branch.
    Spinout,
    /// Open the variables of a picked branch.
    Configure,
    Rename,
    Reset,
    Delete,
}

macro_rules! action {
    ($key:literal, $desc:literal, $action:ident) => {
        Item::Action {
            key: $key,
            desc: $desc,
            build: |_| TransientAction::Branch(BranchAction::$action),
        }
    };
}

/// The per-branch variables: the current branch's in the branch menu, a
/// picked one's in the configure menu.
const BRANCH_VARIABLES: Group<BranchChoices> = Group {
    title: "Configure branch",
    items: &[
        variable!("d", BranchChoices, description),
        variable!("u", BranchChoices, upstream),
        variable!("r", BranchChoices, rebase),
        variable!("p", BranchChoices, push_remote),
    ],
};

pub static BRANCH: MenuDef<BranchChoices> = MenuDef {
    title: "Branch",
    groups: &[
        BRANCH_VARIABLES,
        Group {
            title: "Configure repository defaults",
            items: &[
                variable!("R", BranchChoices, pull_rebase),
                variable!("P", BranchChoices, push_default),
            ],
        },
        Group {
            title: "Checkout",
            items: &[
                action!("b", "branch/revision", Checkout),
                action!("l", "local branch", CheckoutLocal),
                action!("c", "new branch", CreateCheckout),
                action!("s", "new spin-off", Spinoff),
            ],
        },
        Group {
            title: "Create",
            items: &[
                action!("n", "new branch", Create),
                action!("S", "new spin-out", Spinout),
            ],
        },
        Group {
            title: "Do",
            items: &[
                action!("C", "configure...", Configure),
                action!("m", "rename", Rename),
                action!("x", "reset", Reset),
                action!("k", "delete", Delete),
            ],
        },
    ],
};

/// The variables of an explicitly picked branch.
pub static BRANCH_CONFIGURE: MenuDef<BranchChoices> = MenuDef {
    title: "Configure branch",
    groups: &[BRANCH_VARIABLES],
};

impl App {
    /// The branch menu with the current branch's variables (hidden while
    /// detached) and the repository defaults.
    pub(in crate::git::app) fn branch_menu(&self) -> Box<dyn OpenMenu<TransientAction>> {
        let choices = BranchChoices {
            pull_rebase: Some(self.var_state(Variable::PullRebase)),
            push_default: Some(self.var_state(Variable::RemotePushDefault)),
            ..self.branch_vars(self.current_branch_name())
        };
        Box::new(TransientState::with_choices(&BRANCH, choices))
    }

    fn branch_vars(&self, branch: Option<Name>) -> BranchChoices {
        let var = |v| {
            let branch = branch.clone()?;
            Some(self.var_state(Variable::Branch(branch, v)))
        };
        BranchChoices {
            description: var(BranchVar::Description),
            upstream: var(BranchVar::Upstream),
            rebase: var(BranchVar::Rebase),
            push_remote: var(BranchVar::PushRemote),
            pull_rebase: None,
            push_default: None,
        }
    }

    /// The checked-out branch; `None` while detached.
    pub(in crate::git::app) fn current_branch_name(&self) -> Option<Name> {
        Name::parse(&self.current_branch()?).ok()
    }

    pub(in crate::git::app) fn branch_action(&mut self, action: BranchAction) {
        match action {
            BranchAction::Checkout => {
                let git = self.git.clone();
                let picker = self.ref_picker("Checkout", |app, rev| {
                    if let Some(rev) = app.accept(Rev::parse(&rev)) {
                        app.run_op(format!("checkout {rev}"), Op::Checkout(rev));
                    }
                });
                self.prompt.open(
                    picker
                        .crumbs(["Branch", "checkout"])
                        .fallback("checks out the input as a rev")
                        .preview(move |rev| {
                            Some(git.command_line(&Op::Checkout(Rev::parse(rev).ok()?)))
                        }),
                );
            }
            BranchAction::CheckoutLocal => {
                self.pick_local_branch("Checkout local branch", |app, branch| {
                    app.run_op(
                        format!("checkout {branch}"),
                        Op::Checkout(Rev::from(&branch)),
                    );
                });
            }
            BranchAction::CreateCheckout => self.create_branch(true),
            BranchAction::Create => self.create_branch(false),
            BranchAction::Spinoff | BranchAction::Spinout => {
                let checkout = action == BranchAction::Spinoff;
                let prompt = if checkout {
                    "Spin off branch"
                } else {
                    "Spin out branch"
                };
                let input = Input::plain(prompt, move |app, name| app.spin_off(name, checkout));
                let check = self.new_branch_check(|name| format!("{name} is free"));
                self.prompt.open(input.check(check));
            }
            BranchAction::Configure => self.configure_branch(),
            BranchAction::Rename => {
                self.pick_local_branch("Rename branch", |app, from| {
                    let prompt = format!("Rename branch '{from}' to");
                    app.prompt.open(Input::plain(prompt, move |app, to| {
                        if let Some(to) = app.accept(Name::parse(&to)) {
                            let desc = format!("rename branch {from} to {to}");
                            app.run_op(desc, Op::RenameBranch { from, to });
                        }
                    }));
                });
            }
            BranchAction::Reset => {
                self.pick_local_branch("Reset branch", |app, branch| {
                    // The target defaults to the branch's upstream.
                    let mut candidates = app.revs_at_point();
                    candidates.retain(|c| c != branch.as_str());
                    let upstream = RevQuery::Upstream(Rev::from(&branch));
                    if let Some(upstream) = app.git.rev_parse(&upstream) {
                        candidates.retain(|c| *c != upstream);
                        candidates.insert(0, upstream);
                    }
                    app.pick(format!("Reset {branch} to"), candidates, move |app, rev| {
                        if let Some(rev) = app.accept(Rev::parse(&rev)) {
                            app.reset_branch(branch, rev);
                        }
                    });
                });
            }
            BranchAction::Delete => {
                self.pick_local_branch("Delete branch", |app, branch| app.delete_branch(branch));
            }
        }
    }

    /// Open the variables menu of a picked branch.
    pub(in crate::git::app) fn configure_branch(&mut self) {
        self.pick_local_branch("Configure branch", |app, branch| {
            let choices = app.branch_vars(Some(branch));
            let menu = TransientState::with_choices(&BRANCH_CONFIGURE, choices);
            app.transient.open(Menu::Branch, Box::new(menu));
        });
    }

    fn pick_local_branch(
        &mut self,
        prompt: impl Into<String>,
        on_pick: impl FnOnce(&mut App, Name) + 'static,
    ) {
        let branches = self.git.list(List::LocalBranches);
        self.pick_strict(prompt, branches, "no local branches", move |app, branch| {
            if let Some(branch) = app.accept(Name::parse(&branch)) {
                on_pick(app, branch);
            }
        });
    }

    /// Pick the start point, then name the branch.
    fn create_branch(&mut self, checkout: bool) {
        let prompt = if checkout {
            "Create and checkout branch starting at"
        } else {
            "Create branch starting at"
        };
        let picker = self.ref_picker(prompt, move |app, start| {
            if let Some(start) = app.accept(Rev::parse(&start)) {
                app.name_branch(start, checkout);
            }
        });
        let picker = picker
            .crumbs(["Branch", "new branch", "from"])
            .fallback("starts at the input as a rev");
        self.prompt.open(picker);
    }

    /// Name a branch starting at `start`: the name is judged as it is
    /// typed, and a bad or taken one keeps RET from creating it.
    fn name_branch(&mut self, start: Rev, checkout: bool) {
        let crumbs = ["Branch", "new branch", &format!("from {start}"), "name"].map(String::from);
        let at = match self.git.rev_parse(&RevQuery::Short(start.clone())) {
            Some(short) if short != start.as_str() => format!("{start} {short}"),
            _ => start.to_string(),
        };
        let create = move |name: Name| Op::CreateBranch {
            name,
            start: Some(start.clone()),
            checkout,
        };
        let git = self.git.clone();
        let preview = create.clone();
        let input = Input::plain("Name", move |app, name| {
            let Some(name) = app.accept(op::branch_name(&name)) else {
                return;
            };
            let desc = if checkout {
                format!("create+checkout {name}")
            } else {
                format!("create branch {name}")
            };
            app.run_op(desc, create(name));
        });
        self.prompt.open(
            input
                .crumbs(crumbs)
                .placeholder("feat/search-ui")
                .check(
                    self.new_branch_check(move |name| format!("{name} is free · starts at {at}")),
                )
                .preview(move |text| Some(git.command_line(&preview(op::branch_name(text).ok()?)))),
        );
    }

    /// Judge a new branch's name as it is typed: refused where git would
    /// refuse it or a local branch has it; `free` notes what a good one does.
    fn new_branch_check(
        &self,
        free: impl Fn(&Name) -> String + 'static,
    ) -> impl Fn(&str) -> Option<Result<String, String>> + 'static {
        let taken = self.git.list(List::LocalBranches);
        move |text| {
            if text.trim().is_empty() {
                return None;
            }
            Some(match op::branch_name(text) {
                Err(e) => Err(e.to_string()),
                Ok(name) if taken.iter().any(|b| b == name.as_str()) => {
                    Err(format!("{name} already exists"))
                }
                Ok(name) => Ok(free(&name)),
            })
        }
    }

    fn reset_branch(&mut self, branch: Name, to: Rev) {
        let desc = format!("reset {branch} to {to}");
        if self.current_branch_name().as_ref() == Some(&branch) {
            // The checked-out branch resets hard, losing uncommitted changes.
            let prompt = format!("Discard uncommitted changes and hard-reset to {to}?");
            let mode = ResetMode::Hard;
            self.confirm_op(
                prompt,
                self.lost_uncommitted(),
                desc,
                Op::Reset { mode, to },
            );
        } else {
            self.run_op(desc, Op::ResetBranch { branch, to });
        }
    }

    /// A merged branch goes right away; an unmerged one needs force and a
    /// confirmation.
    fn delete_branch(&mut self, name: Name) {
        let desc = format!("delete branch {name}");
        if self.git.is_ancestor(&Rev::from(&name), &Rev::head()) {
            self.run_op(desc, Op::DeleteBranch { name, force: false });
        } else {
            let prompt = format!("Delete unmerged branch {name}?");
            let lost = vec![format!("the commits on {name} that HEAD does not have")];
            self.confirm_op(prompt, lost, desc, Op::DeleteBranch { name, force: true });
        }
    }

    /// Create `name` at the current branch and move the unpushed commits to
    /// it: the old branch goes back to where it forked from its upstream.
    /// With `checkout` HEAD moves to the new branch; without, HEAD stays and
    /// the old branch resets hard, which would lose a dirty worktree's
    /// changes, so a dirty one checks out the new branch instead.
    fn spin_off(&mut self, name: String, mut checkout: bool) {
        let Some(name) = self.accept(op::branch_name(&name)) else {
            return;
        };
        let dirty = self.snapshot.as_ref().is_none_or(|s| {
            !s.staged.is_empty() || !s.unstaged.is_empty() || !s.unmerged.is_empty()
        });
        if !checkout && dirty {
            self.message = Some("uncommitted changes; checking out the new branch".into());
            checkout = true;
        }
        let desc = format!("spin {} {name}", if checkout { "off" } else { "out" });
        let current = self.current_branch_name();
        let start = current.as_ref().map(Rev::from);
        let mut ops = vec![Op::CreateBranch {
            name,
            start,
            checkout,
        }];
        // Creating the branch moves neither the old one nor its upstream, so
        // the fork point is read up front.
        if let Some(branch) = current
            && let Some(to) = self.fork_point(&branch)
        {
            ops.push(if checkout {
                Op::ResetBranch { branch, to }
            } else {
                let mode = ResetMode::Hard;
                Op::Reset { mode, to }
            });
        }
        self.run_op(desc, Op::Seq(ops));
    }

    /// Where `branch` forked from its upstream; `None` without an upstream
    /// or unpushed commits.
    fn fork_point(&self, branch: &Name) -> Option<Rev> {
        let rev = Rev::from(branch);
        let upstream = self.git.rev_parse(&RevQuery::Upstream(rev.clone()))?;
        let base = self.git.merge_base(&rev, &Rev::parse(&upstream).ok()?)?;
        let head = self.git.rev_parse(&RevQuery::Verify(rev));
        if head.as_ref() == Some(&base) {
            return None;
        }
        Rev::parse(&base).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::answer;
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use crate::git::app::App;
    use crate::git::app::tests::{keys, settle, status_app};
    use crate::git::op::{BranchVar, List, Name, Op, ResetMode, Rev, RevQuery, Variable};

    fn rev(s: &str) -> Rev {
        Rev::parse(s).unwrap()
    }

    fn name(s: &str) -> Name {
        Name::parse(s).unwrap()
    }

    fn var(branch: &str, v: BranchVar) -> Variable {
        Variable::Branch(name(branch), v)
    }

    /// Answer the open prompt with `text`.
    fn prompt(app: &App) -> &str {
        &app.prompt.input().expect("a prompt is open").state.prompt
    }

    fn menu_lines(app: &App) -> Vec<String> {
        let theme = crate::theme::Theme::default();
        let menu = app.transient.menu().expect("a menu is open");
        let groups = menu.render_groups(&theme, &|_| crate::ui::transient::Gate::Open(None));
        groups
            .iter()
            .flat_map(|g| std::iter::once(&g.title).chain(&g.lines))
            .map(|l| l.to_string().trim_end().into())
            .collect()
    }

    #[test]
    fn branch_menu_over_the_status_buffer() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Remotes, &["origin"]);
        fake.set_variable(&var("main", BranchVar::Upstream), "origin/main");
        fake.set_variable(&var("main", BranchVar::Rebase), "true");
        fake.set_variable(&Variable::RemotePushDefault, "origin");
        keys(&mut app, "b");
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        let theme = app.theme.clone();
        terminal.draw(|f| app.draw(f, f.area(), &theme)).unwrap();
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn checkout_runs_the_picked_revision() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "bb");
        assert_eq!(prompt(&app), "Checkout");
        answer(&mut app, "v1.0");
        settle(&mut app, &rx);
        assert_eq!(fake.ops(), vec![Op::Checkout(rev("v1.0"))]);
    }

    #[test]
    fn checkout_local_offers_only_local_branches() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        keys(&mut app, "bl");
        assert_eq!(
            app.prompt.input().unwrap().state.candidates,
            vec!["main", "topic"]
        );
        answer(&mut app, "topic");
        settle(&mut app, &rx);
        assert_eq!(fake.ops(), vec![Op::Checkout(rev("topic"))]);
    }

    #[test]
    fn create_picks_the_start_then_the_name() {
        for (keys_, checkout) in [("bc", true), ("bn", false)] {
            let (mut app, fake, rx) = status_app();
            keys(&mut app, keys_);
            answer(&mut app, "def5678");
            assert_eq!(prompt(&app), "Name");
            assert_eq!(
                app.prompt.input().unwrap().state.crumbs,
                ["Branch", "new branch", "from def5678", "name"]
            );
            answer(&mut app, "topic");
            settle(&mut app, &rx);
            assert_eq!(
                fake.ops(),
                vec![Op::CreateBranch {
                    name: name("topic"),
                    start: Some(rev("def5678")),
                    checkout,
                }]
            );
        }
    }

    #[test]
    fn a_bad_or_taken_branch_name_keeps_ret_from_creating() {
        let enter = || KeyPress::new(KeyCode::Enter, KeyModifiers::NONE);
        for (typed, verdict) in [
            ("main", Err("main already exists")),
            ("a..b", Err("a branch name cannot contain '..'")),
            ("feat/x", Ok("feat/x is free · starts at main a1b2c3d")),
        ] {
            let (mut app, fake, rx) = status_app();
            fake.set_list(List::LocalBranches, &["main"]);
            fake.set_rev(RevQuery::Short(rev("main")), "a1b2c3d");
            keys(&mut app, "bc");
            answer(&mut app, "main");
            keys(&mut app, typed);
            let state = &app.prompt.input().unwrap().state;
            let verdict = verdict.map(String::from).map_err(String::from);
            assert_eq!(state.check, Some(verdict.clone()), "{typed}");
            if verdict.is_ok() {
                assert_eq!(
                    state.preview.as_deref(),
                    Some("git checkout -b feat/x main")
                );
            }
            app.handle_key(&enter());
            if verdict.is_ok() {
                settle(&mut app, &rx);
                assert_eq!(fake.ops().len(), 1, "{typed}");
            } else {
                assert!(app.prompt.is_open(), "RET is refused for {typed}");
                assert!(fake.ops().is_empty(), "{typed}");
            }
        }
    }

    #[test]
    fn spin_off_and_spin_out_judge_the_name_as_new_branch_does() {
        let enter = || KeyPress::new(KeyCode::Enter, KeyModifiers::NONE);
        for menu_keys in ["bs", "bS"] {
            for (typed, verdict) in [
                ("main", Err("main already exists")),
                ("a..b", Err("a branch name cannot contain '..'")),
                ("wip", Ok("wip is free")),
            ] {
                let (mut app, fake, _rx) = ahead_of_upstream();
                fake.set_list(List::LocalBranches, &["main"]);
                keys(&mut app, menu_keys);
                keys(&mut app, typed);
                let state = &app.prompt.input().unwrap().state;
                let verdict = verdict.map(String::from).map_err(String::from);
                assert_eq!(state.check, Some(verdict.clone()), "{menu_keys} {typed}");
                if verdict.is_err() {
                    app.handle_key(&enter());
                    assert!(app.prompt.is_open(), "RET is refused for {typed}");
                    assert!(fake.ops().is_empty(), "{menu_keys} {typed}");
                }
            }
        }
    }

    #[test]
    fn checkout_previews_the_selection_and_falls_back_to_the_input() {
        let (mut app, fake, rx) = status_app();
        fake.set_refs(vec![crate::git::types::RefEntry {
            kind: crate::git::types::RefKind::LocalBranch,
            name: "topic".into(),
            hash: String::new(),
            subject: String::new(),
            upstream: String::new(),
            track: String::new(),
            is_head: false,
            date: String::new(),
        }]);
        keys(&mut app, "bb");
        let preview = |app: &App| app.prompt.input().unwrap().state.preview.clone();
        assert_eq!(preview(&app).as_deref(), Some("git checkout topic"));
        keys(&mut app, "HEAD~2");
        assert_eq!(preview(&app).as_deref(), Some("git checkout HEAD~2"));
        app.handle_key(&KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
        settle(&mut app, &rx);
        assert_eq!(fake.ops(), vec![Op::Checkout(rev("HEAD~2"))]);
    }

    /// `main` is two commits ahead of where it forked from `origin/main`.
    fn ahead_of_upstream() -> (
        App,
        std::sync::Arc<crate::git::fake::FakeGit>,
        crossbeam_channel::Receiver<crate::app::AppEvent>,
    ) {
        let (app, fake, rx) = status_app();
        fake.set_rev(RevQuery::Upstream(rev("main")), "origin/main");
        fake.set_rev(RevQuery::Verify(rev("main")), "abc1234");
        fake.set_merge_base("0123456");
        (app, fake, rx)
    }

    #[test]
    fn spin_off_moves_the_unpushed_commits_and_resets_the_old_branch() {
        let (mut app, fake, rx) = ahead_of_upstream();
        keys(&mut app, "bs");
        answer(&mut app, "wip");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![
                Op::CreateBranch {
                    name: name("wip"),
                    start: Some(rev("main")),
                    checkout: true,
                },
                Op::ResetBranch {
                    branch: name("main"),
                    to: rev("0123456"),
                },
            ])]
        );
    }

    #[test]
    fn spin_off_without_unpushed_commits_only_creates() {
        let (mut app, fake, rx) = ahead_of_upstream();
        fake.set_merge_base("abc1234");
        keys(&mut app, "bs");
        answer(&mut app, "wip");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![Op::CreateBranch {
                name: name("wip"),
                start: Some(rev("main")),
                checkout: true,
            }])]
        );
    }

    #[test]
    fn spin_out_on_a_clean_worktree_stays_and_resets_hard() {
        let (mut app, fake, rx) = ahead_of_upstream();
        let snapshot = app.snapshot.as_mut().unwrap();
        snapshot.staged = Default::default();
        snapshot.unstaged = Default::default();
        keys(&mut app, "bS");
        answer(&mut app, "wip");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Seq(vec![
                Op::CreateBranch {
                    name: name("wip"),
                    start: Some(rev("main")),
                    checkout: false,
                },
                Op::Reset {
                    mode: ResetMode::Hard,
                    to: rev("0123456"),
                },
            ])]
        );
    }

    #[test]
    fn spin_out_on_a_dirty_worktree_checks_out_instead() {
        let (mut app, fake, rx) = ahead_of_upstream();
        keys(&mut app, "bS");
        answer(&mut app, "wip");
        assert_eq!(
            app.message.as_deref(),
            Some("uncommitted changes; checking out the new branch")
        );
        settle(&mut app, &rx);
        let ops = fake.ops();
        let [Op::Seq(seq)] = ops.as_slice() else {
            panic!("expected one sequence, got {ops:?}");
        };
        assert!(matches!(
            seq.as_slice(),
            [
                Op::CreateBranch { checkout: true, .. },
                Op::ResetBranch { .. }
            ]
        ));
    }

    #[test]
    fn rename_asks_for_the_new_name() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        keys(&mut app, "bm");
        answer(&mut app, "topic");
        assert_eq!(prompt(&app), "Rename branch 'topic' to");
        answer(&mut app, "feature");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::RenameBranch {
                from: name("topic"),
                to: name("feature"),
            }]
        );
    }

    #[test]
    fn reset_offers_the_upstream_first_and_moves_another_branch() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        fake.set_list(List::Branches, &["main", "topic", "origin/topic"]);
        fake.set_rev(RevQuery::Upstream(rev("topic")), "origin/topic");
        keys(&mut app, "bx");
        answer(&mut app, "topic");
        assert_eq!(
            app.prompt.input().unwrap().state.candidates,
            vec!["origin/topic", "main"]
        );
        answer(&mut app, "origin/topic");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::ResetBranch {
                branch: name("topic"),
                to: rev("origin/topic"),
            }]
        );
    }

    #[test]
    fn reset_of_the_current_branch_confirms_a_hard_reset() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main"]);
        keys(&mut app, "bx");
        answer(&mut app, "main");
        answer(&mut app, "def5678");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Discard uncommitted changes and hard-reset to def5678?")
        );
        keys(&mut app, "y");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Reset {
                mode: ResetMode::Hard,
                to: rev("def5678"),
            }]
        );
    }

    #[test]
    fn delete_of_a_merged_branch_runs_right_away() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        keys(&mut app, "bk");
        answer(&mut app, "topic");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::DeleteBranch {
                name: name("topic"),
                force: false,
            }]
        );
    }

    #[test]
    fn delete_of_an_unmerged_branch_confirms_a_forced_delete() {
        let (mut app, fake, rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        fake.set_unmerged();
        keys(&mut app, "bk");
        answer(&mut app, "topic");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Delete unmerged branch topic?")
        );
        keys(&mut app, "y");
        settle(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::DeleteBranch {
                name: name("topic"),
                force: true,
            }]
        );
    }

    #[test]
    fn branch_pickers_without_local_branches_say_so() {
        let (mut app, _fake, _rx) = status_app();
        keys(&mut app, "bk");
        assert!(!app.prompt.is_open());
        assert_eq!(app.message.as_deref(), Some("no local branches"));
    }

    #[test]
    fn choice_variables_cycle_from_unset_through_the_choices_and_back() {
        let (mut app, fake, _rx) = status_app();
        keys(&mut app, "brrr");
        let rebase = var("main", BranchVar::Rebase);
        assert_eq!(
            fake.ops(),
            vec![
                Op::SetVariable(rebase.clone(), Some("true".into())),
                Op::SetVariable(rebase.clone(), Some("false".into())),
                Op::SetVariable(rebase, None),
            ]
        );
        assert_eq!(app.process_log.len(), 3);
        assert!(app.transient.is_open());
    }

    #[test]
    fn a_variable_shows_its_fallback_while_unset() {
        let (mut app, fake, _rx) = status_app();
        fake.set_variable(&Variable::PullRebase, "true");
        keys(&mut app, "b");
        assert!(menu_lines(&app).contains(
            &"  r  branch.main.rebase              [true|false|pull.rebase:true]".to_string()
        ));
    }

    #[test]
    fn push_remote_cycles_through_the_remotes() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Remotes, &["origin", "fork"]);
        fake.set_variable(&var("main", BranchVar::PushRemote), "origin");
        keys(&mut app, "bp");
        assert_eq!(
            fake.ops(),
            vec![Op::SetVariable(
                var("main", BranchVar::PushRemote),
                Some("fork".into())
            )]
        );
    }

    #[test]
    fn upstream_picks_a_branch_or_unsets() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::Branches, &["main", "origin/main"]);
        fake.set_variable(&var("main", BranchVar::Upstream), "origin/main");
        keys(&mut app, "bu");
        let input = &app.prompt.input().unwrap().state;
        assert_eq!(input.prompt, "Set branch.main.upstream");
        assert_eq!(input.text, "origin/main");
        assert_eq!(input.candidates, vec!["(unset)", "main", "origin/main"]);
        answer(&mut app, "(unset)");
        assert_eq!(
            fake.ops(),
            vec![Op::SetVariable(var("main", BranchVar::Upstream), None)]
        );
        // The menu stays open for the next edit.
        assert!(app.transient.is_open());
    }

    #[test]
    fn branch_variables_hide_while_detached() {
        let (mut app, _fake, _rx) = status_app();
        app.snapshot.as_mut().unwrap().branch.head = None;
        keys(&mut app, "b");
        assert!(!menu_lines(&app).iter().any(|l| l.contains("branch.")));
        keys(&mut app, "d");
        assert_eq!(app.message.as_deref(), Some("key not bound in this menu"));
    }

    #[test]
    fn configure_opens_the_variables_of_a_picked_branch() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::LocalBranches, &["main", "topic"]);
        keys(&mut app, "bC");
        answer(&mut app, "topic");
        let menu = app.transient.menu().unwrap();
        assert_eq!(menu.title(), "Configure branch");
        assert_eq!(
            menu_lines(&app),
            vec![
                "Configure branch",
                "  d  branch.topic.description        unset",
                "  u  branch.topic.upstream           unset",
                "  r  branch.topic.rebase             [true|false|default:false]",
                "  p  branch.topic.pushRemote         unset",
            ]
        );
    }
}
