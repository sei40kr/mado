use crate::jj::app::menu::MetaeditChoices;
use crate::jj::op::Metaedit;

use super::super::App;

impl App {
    pub(super) fn metaedit_action(&mut self, c: MetaeditChoices) {
        let op = Metaedit {
            revisions: c.revisions.unwrap_or_else(|| self.rev_at_point()),
            options: c.options,
        };
        self.run_bg(format!("metaedit {}", op.revisions), move |jj| {
            jj.metaedit(&op)
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::jj::app::menu::{MetaeditChoices, TransientAction};
    use crate::jj::app::section::SectionValue;
    use crate::jj::app::tests::{app, point_at, settle};
    use crate::jj::fake::Call;
    use crate::jj::op::{ChangeId, Metaedit, MetaeditOptions, Revset};

    fn options() -> MetaeditOptions {
        MetaeditOptions {
            update_change_id: true,
            ..Default::default()
        }
    }

    #[test]
    fn defaults_to_the_revision_at_point() {
        let (mut app, fake, rx) = app();
        point_at(
            &mut app,
            SectionValue::Revision {
                change_id: ChangeId::parse("xyz").unwrap(),
                commit_id: crate::jj::op::CommitId::parse("abcd1234").unwrap(),
            },
        );
        app.invoke_transient(TransientAction::Metaedit(MetaeditChoices {
            revisions: None,
            options: options(),
        }));
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Metaedit(Metaedit {
                revisions: Revset::parse("xyz").unwrap(),
                options: options(),
            })]
        );
    }

    #[test]
    fn revisions_from_the_menu_win_over_point() {
        let (mut app, fake, rx) = app();
        let main = Revset::parse("main").unwrap();
        app.invoke_transient(TransientAction::Metaedit(MetaeditChoices {
            revisions: Some(main.clone()),
            options: options(),
        }));
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Metaedit(Metaedit {
                revisions: main,
                options: options(),
            })]
        );
    }
}
