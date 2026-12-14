//! The reset menu: pick a revision, then move HEAD, the index and the
//! worktree to it as the mode says. Hard and worktree throw uncommitted
//! changes away, so they confirm once the revision is picked.

use crate::git::op::{Op, ResetMode, Rev};

use super::super::App;
use super::super::menu::{Group, Item, MenuDef, TransientAction};

pub static RESET: MenuDef<()> = MenuDef {
    title: "Reset",
    groups: &[Group {
        title: "Reset",
        items: &[
            Item::Action {
                key: "m",
                desc: "mixed    (HEAD and index)",
                build: |_| TransientAction::Reset(ResetMode::Mixed),
            },
            Item::Action {
                key: "s",
                desc: "soft     (HEAD only)",
                build: |_| TransientAction::Reset(ResetMode::Soft),
            },
            Item::Action {
                key: "h",
                desc: "hard     (HEAD, index and worktree)",
                build: |_| TransientAction::Reset(ResetMode::Hard),
            },
            Item::Action {
                key: "k",
                desc: "keep     (HEAD and index, keeping uncommitted)",
                build: |_| TransientAction::Reset(ResetMode::Keep),
            },
            Item::Action {
                key: "i",
                desc: "index    (only)",
                build: |_| TransientAction::Reset(ResetMode::Index),
            },
            Item::Action {
                key: "w",
                desc: "worktree (only)",
                build: |_| TransientAction::Reset(ResetMode::Worktree),
            },
        ],
    }],
};

impl App {
    pub(in crate::git::app) fn reset_action(&mut self, mode: ResetMode) {
        let prompt = match mode {
            ResetMode::Mixed => "Reset (mixed) to",
            ResetMode::Soft => "Reset (soft) to",
            ResetMode::Hard => "Reset (hard) to",
            ResetMode::Keep => "Reset (keep) to",
            ResetMode::Index => "Reset index to",
            ResetMode::Worktree => "Reset worktree to",
        };
        let revs = self.revs_at_point();
        self.pick(prompt, revs, move |app, rev| {
            if let Some(to) = app.accept(Rev::parse(&rev)) {
                app.reset_to(mode, to);
            }
        });
    }

    fn reset_to(&mut self, mode: ResetMode, to: Rev) {
        let (desc, confirm) = match mode {
            ResetMode::Mixed => (format!("reset to {to}"), None),
            ResetMode::Soft => (format!("soft reset to {to}"), None),
            ResetMode::Hard => (
                format!("hard reset to {to}"),
                Some(format!(
                    "Discard uncommitted changes and hard-reset to {to}?"
                )),
            ),
            ResetMode::Keep => (format!("keep reset to {to}"), None),
            ResetMode::Index => (format!("reset index to {to}"), None),
            ResetMode::Worktree => (
                format!("reset worktree to {to}"),
                Some(format!("Discard worktree changes and reset files to {to}?")),
            ),
        };
        let op = Op::Reset { mode, to };
        match confirm {
            Some(prompt) => self.confirm_op(prompt, self.lost_uncommitted(), desc, op),
            None => self.run_op(desc, op),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, status_app};
    use crate::git::op::{Op, ResetMode, Rev};

    use super::super::testing::{answer, finish, render_menu};

    fn reset(mode: ResetMode) -> Op {
        Op::Reset {
            mode,
            to: Rev::parse("HEAD~1").unwrap(),
        }
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Reset));
    }

    #[test]
    fn mixed_soft_keep_and_index_reset_right_away() {
        let (mut app, fake, rx) = status_app();
        for (key, prompt, done) in [
            ('m', "Reset (mixed) to", "reset to HEAD~1 done"),
            ('s', "Reset (soft) to", "soft reset to HEAD~1 done"),
            ('k', "Reset (keep) to", "keep reset to HEAD~1 done"),
            ('i', "Reset index to", "reset index to HEAD~1 done"),
        ] {
            keys(&mut app, &format!("O{key}"));
            assert_eq!(app.input.as_ref().unwrap().state.prompt, prompt);
            answer(&mut app, "HEAD~1");
            finish(&mut app, &rx);
            assert_eq!(app.message.as_deref(), Some(done));
        }
        assert_eq!(
            fake.ops(),
            [
                ResetMode::Mixed,
                ResetMode::Soft,
                ResetMode::Keep,
                ResetMode::Index
            ]
            .map(reset)
        );
    }

    #[test]
    fn hard_and_worktree_confirm_first() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "Oh");
        answer(&mut app, "HEAD~1");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Discard uncommitted changes and hard-reset to HEAD~1?")
        );
        keys(&mut app, "y");
        finish(&mut app, &rx);
        keys(&mut app, "Ow");
        answer(&mut app, "HEAD~1");
        assert_eq!(
            app.confirm.as_ref().map(|c| c.prompt.as_str()),
            Some("Discard worktree changes and reset files to HEAD~1?")
        );
        keys(&mut app, "n");
        assert_eq!(fake.ops(), vec![reset(ResetMode::Hard)]);
    }
}
