//! The tag menu: create asks for the name, then the revision to tag; a tag
//! that takes a message stops in `$EDITOR`, so it takes the foreground.
//! Delete picks from the existing tags.

use crate::git::op::{List, Name, Op, Rev, TagOp, TagOptions};

use super::super::menu::{Group, Item, MenuDef, TransientAction};
use super::super::{App, Input};
use super::args;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagAction {
    Create,
    Delete,
}

pub static TAG: MenuDef<TagOptions> = MenuDef {
    title: "Tag",
    groups: &[
        Group {
            title: "Arguments",
            items: &[
                Item::Switch {
                    key: "-f",
                    label: "--force",
                    desc: "Force",
                    toggle: |o| o.force = !o.force,
                    is_on: |o| o.force,
                },
                Item::Switch {
                    key: "-e",
                    label: "--edit",
                    desc: "Edit message",
                    toggle: |o| o.edit = !o.edit,
                    is_on: |o| o.edit,
                },
                Item::Switch {
                    key: "-a",
                    label: "--annotate",
                    desc: "Annotate",
                    toggle: |o| o.annotate = !o.annotate,
                    is_on: |o| o.annotate,
                },
                Item::Switch {
                    key: "-s",
                    label: "--sign",
                    desc: "Sign",
                    toggle: |o| o.sign = !o.sign,
                    is_on: |o| o.sign,
                },
                Item::Arg {
                    key: "-u",
                    label: "--local-user",
                    desc: "Sign as",
                    set: |o, t| {
                        o.local_user = args::key_id(t)?;
                        Ok(())
                    },
                    shown: |o| o.local_user.as_ref().map(ToString::to_string),
                    picker: true,
                },
            ],
        },
        Group {
            title: "Actions",
            items: &[
                Item::Action {
                    key: "t",
                    desc: "Create tag",
                    build: |o| TransientAction::Tag(TagAction::Create, o.clone()),
                },
                Item::Action {
                    key: "k",
                    desc: "Delete tag",
                    build: |o| TransientAction::Tag(TagAction::Delete, o.clone()),
                },
            ],
        },
    ],
};

impl App {
    pub(in crate::git::app) fn tag_action(&mut self, action: TagAction, options: TagOptions) {
        match action {
            TagAction::Create => {
                self.input = Some(Input::plain("Tag name", move |app, name| {
                    if let Some(name) = app.accept(Name::parse(&name)) {
                        app.place_tag(name, options);
                    }
                }));
            }
            TagAction::Delete => {
                let tags = self.git.list(List::Tags);
                self.pick_strict("Delete tag", tags, "no tags", |app, tag| {
                    if let Some(name) = app.accept(Name::parse(&tag)) {
                        app.run_op(format!("delete tag {tag}"), Op::Tag(TagOp::Delete(name)));
                    }
                });
            }
        }
    }

    fn place_tag(&mut self, name: Name, options: TagOptions) {
        let revs = self.revs_at_point();
        self.pick("Place tag on", revs, move |app, rev| {
            let Some(rev) = app.accept(Rev::parse(&rev)) else {
                return;
            };
            let desc = format!("tag {name} at {rev}");
            let editor = options.needs_message();
            let op = Op::Tag(TagOp::Create { name, rev, options });
            if editor {
                app.request_editor(desc, move |git| git.run_in_editor(&op));
            } else {
                app.run_op(desc, op);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::git::app::command::Menu;
    use crate::git::app::tests::{keys, status_app};
    use crate::git::fake::Call;
    use crate::git::op::{KeyId, List, Name, Op, Rev, TagOp, TagOptions};

    use super::super::testing::{answer, finish, render_menu};

    fn create(options: TagOptions) -> Op {
        Op::Tag(TagOp::Create {
            name: Name::parse("v1").unwrap(),
            rev: Rev::parse("abc1234").unwrap(),
            options,
        })
    }

    #[test]
    fn menu() {
        insta::assert_snapshot!(render_menu(Menu::Tag));
    }

    #[test]
    fn a_lightweight_tag_runs_in_the_background() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "t-ft");
        answer(&mut app, "v1");
        assert_eq!(app.input.as_ref().unwrap().state.prompt, "Place tag on");
        answer(&mut app, "abc1234");
        finish(&mut app, &rx);
        let force = TagOptions {
            force: true,
            ..Default::default()
        };
        assert_eq!(fake.ops(), vec![create(force)]);
        assert_eq!(app.message.as_deref(), Some("tag v1 at abc1234 done"));
    }

    #[test]
    fn a_tag_with_a_message_takes_the_foreground() {
        let (mut app, fake, _rx) = status_app();
        fake.set_list(List::SigningKeys, &["ABCD1234 A U Thor <a@example.com>"]);
        keys(&mut app, "t-u");
        answer(&mut app, "ABCD");
        keys(&mut app, "t");
        answer(&mut app, "v1");
        answer(&mut app, "abc1234");
        app.run_editor();
        let signed = TagOptions {
            local_user: Some(KeyId::parse("ABCD1234").unwrap()),
            ..Default::default()
        };
        assert_eq!(fake.calls(), vec![Call::RunInEditor(create(signed))]);
    }

    #[test]
    fn delete_picks_an_existing_tag() {
        let (mut app, fake, rx) = status_app();
        keys(&mut app, "tk");
        assert_eq!(app.message.as_deref(), Some("no tags"));
        fake.set_list(List::Tags, &["v2", "v1"]);
        keys(&mut app, "tk");
        answer(&mut app, "v1");
        finish(&mut app, &rx);
        assert_eq!(
            fake.ops(),
            vec![Op::Tag(TagOp::Delete(Name::parse("v1").unwrap()))]
        );
    }
}
