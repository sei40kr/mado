use crate::jj::app::build::log_title;
use crate::jj::app::menu::TransientAction;
use crate::jj::op::{LogQuery, LogScope, Revset, TagName, TagOp};
use crate::ui::confirm::Confirm;

use super::super::{App, Input, PendingAction};

impl App {
    fn tag_names(&self) -> Vec<String> {
        self.snapshot
            .as_ref()
            .map(|s| s.tags.iter().map(ToString::to_string).collect())
            .unwrap_or_default()
    }

    fn tag_bg(&mut self, desc: String, op: TagOp) {
        self.run_bg(desc, move |jj| jj.tag(&op));
    }

    pub(super) fn tag_action(&mut self, action: TransientAction) {
        let rev = self.rev_at_point();
        if action == TransientAction::TagList {
            let revset = Revset::parse("tags()").expect("literal revset");
            let title = log_title(Some(&revset), None);
            let query = LogQuery {
                scope: LogScope::Revset(revset),
                limit: None,
            };
            self.load_log(title, query, false);
            return;
        }
        if action == TransientAction::TagCreate {
            self.prompt.open(Input::plain(
                format!("Create tag at {rev}"),
                move |app, text| {
                    if let Some(name) = app.accept(TagName::parse(&text)) {
                        app.tag_bg(
                            format!("create tag {name}"),
                            TagOp::Create { name, at: rev },
                        );
                    }
                },
            ));
            return;
        }
        let cands = self.tag_names();
        if cands.is_empty() {
            self.message = Some("no tags".into());
            return;
        }
        self.prompt.open(match action {
            TransientAction::TagMove => {
                Input::picker(format!("Move tag to {rev}"), cands, move |app, text| {
                    if let Some(name) = app.accept(TagName::parse(&text)) {
                        app.tag_bg(
                            format!("move tag {name} to {rev}"),
                            TagOp::Move { name, at: rev },
                        );
                    }
                })
            }
            TransientAction::TagDelete => Input::picker("Delete tag", cands, |app, text| {
                if let Some(name) = app.accept(TagName::parse(&text)) {
                    let op = TagOp::Delete(name.clone());
                    app.confirm = Some(Confirm {
                        prompt: format!("Delete tag {name}?"),
                        lost: vec![name.to_string()],
                        action: PendingAction::Jj {
                            desc: format!("delete tag {name}"),
                            run: Box::new(move |jj| jj.tag(&op)),
                        },
                    });
                }
            }),
            _ => unreachable!("routed by invoke_transient"),
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::app::AppEvent;
    use crate::jj::app::Event;
    use crate::jj::app::menu::TransientAction;
    use crate::jj::app::section::SectionValue;
    use crate::jj::app::tests::{app, point_at, settle};
    use crate::jj::fake::Call;
    use crate::jj::op::{ChangeId, LogQuery, LogScope, Revset, TagName, TagOp};
    use crate::jj::types::StatusSnapshot;
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn v1() -> TagName {
        TagName::parse("v1").unwrap()
    }

    fn xyz() -> Revset {
        Revset::parse("xyz").unwrap()
    }

    fn at_xyz_with_v1() -> (
        crate::jj::app::App,
        std::sync::Arc<crate::jj::fake::FakeJj>,
        crossbeam_channel::Receiver<AppEvent>,
    ) {
        let (mut app, fake, rx) = app();
        app.snapshot = Some(StatusSnapshot {
            tags: vec![v1()],
            ..StatusSnapshot::default()
        });
        point_at(
            &mut app,
            SectionValue::Revision {
                change_id: ChangeId::parse("xyz").unwrap(),
                commit_id: crate::jj::op::CommitId::parse("abcd1234").unwrap(),
            },
        );
        (app, fake, rx)
    }

    #[test]
    fn list_opens_a_log_of_the_tags() {
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::TagList);
        assert!(matches!(
            rx.recv().unwrap(),
            AppEvent::Jj(Event::LogReady { .. })
        ));
        assert_eq!(
            fake.calls(),
            vec![Call::Log(LogQuery {
                scope: LogScope::Revset(Revset::parse("tags()").unwrap()),
                limit: None,
            })]
        );
    }

    #[test]
    fn create_tags_the_revision_at_point() {
        let (mut app, fake, rx) = at_xyz_with_v1();
        app.invoke_transient(TransientAction::TagCreate);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "v2".into())
            .unwrap();
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Tag(TagOp::Create {
                name: TagName::parse("v2").unwrap(),
                at: xyz(),
            })]
        );
    }

    #[test]
    fn create_rejects_an_invalid_name() {
        let (mut app, fake, _rx) = app();
        app.invoke_transient(TransientAction::TagCreate);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "v 1".into())
            .unwrap();
        assert!(app.message.is_some());
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn move_and_delete_refuse_without_tags() {
        for action in [TransientAction::TagMove, TransientAction::TagDelete] {
            let (mut app, _fake, _rx) = app();
            app.invoke_transient(action);
            assert!(!app.prompt.is_open());
            assert_eq!(app.message.as_deref(), Some("no tags"));
        }
    }

    #[test]
    fn move_retags_the_revision_at_point() {
        let (mut app, fake, rx) = at_xyz_with_v1();
        app.invoke_transient(TransientAction::TagMove);
        let input = app.prompt.take().unwrap();
        assert_eq!(input.state.filtered(), vec!["v1"]);
        input.submit(&mut app, "v1".into()).unwrap();
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Tag(TagOp::Move {
                name: v1(),
                at: xyz(),
            })]
        );
    }

    #[test]
    fn delete_asks_first() {
        let (mut app, fake, rx) = at_xyz_with_v1();
        app.invoke_transient(TransientAction::TagDelete);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "v1".into())
            .unwrap();
        let prompt = app.confirm.as_ref().map(|c| c.prompt.as_str());
        assert_eq!(prompt, Some("Delete tag v1?"));
        assert!(fake.calls().is_empty());

        let y = KeyPress::new(KeyCode::Char('y'), KeyModifiers::NONE);
        app.handle_key(&y);
        settle(&mut app, &rx);
        assert_eq!(fake.calls(), vec![Call::Tag(TagOp::Delete(v1()))]);
    }
}
