use crate::app::Action;
use crate::jj::app::menu::TransientAction;
use crate::jj::app::section::SectionValue;
use crate::jj::op::{WorkspaceName, WorkspaceOp};
use crate::ui::confirm::Confirm;

use super::super::{App, Input, PendingAction};

impl App {
    fn workspace_bg(&mut self, desc: String, op: WorkspaceOp) {
        self.run_bg(desc, move |jj| jj.workspace(&op));
    }

    /// Run `then` with the workspace at point, else with one picked by name.
    /// Says so instead of opening an empty picker.
    fn with_workspace(
        &mut self,
        prompt: &str,
        then: impl FnOnce(&mut App, WorkspaceName) + 'static,
    ) {
        if let Some(SectionValue::Workspace { name, .. }) =
            self.buffers.last().map(|b| b.pane.value_at_cursor())
        {
            then(self, name);
            return;
        }
        let cands: Vec<String> = self
            .snapshot
            .as_ref()
            .map(|s| s.workspaces.iter().map(|w| w.name.to_string()).collect())
            .unwrap_or_default();
        if cands.is_empty() {
            self.message = Some("no workspaces".into());
            return;
        }
        self.prompt
            .open(Input::picker(prompt, cands, move |app, text| {
                if let Some(name) = app.accept(WorkspaceName::parse(&text)) {
                    then(app, name);
                }
            }));
    }

    pub(super) fn workspace_action(&mut self, action: TransientAction) {
        match action {
            TransientAction::WorkspaceAdd => {
                self.prompt
                    .open(Input::plain("Add workspace at", |app, text| {
                        let path = text.trim();
                        if path.is_empty() {
                            app.message = Some("workspace path must not be empty".into());
                            return;
                        }
                        app.workspace_bg(
                            format!("add workspace {path}"),
                            WorkspaceOp::Add {
                                destination: path.into(),
                            },
                        );
                    }));
            }
            TransientAction::WorkspaceRename => {
                self.prompt
                    .open(Input::plain("Rename current workspace to", |app, text| {
                        if let Some(name) = app.accept(WorkspaceName::parse(&text)) {
                            app.workspace_bg(
                                format!("rename workspace to {name}"),
                                WorkspaceOp::Rename(name),
                            );
                        }
                    }));
            }
            TransientAction::WorkspaceUpdateStale => {
                self.workspace_bg("update stale workspace".into(), WorkspaceOp::UpdateStale);
            }
            TransientAction::WorkspaceForget => {
                self.with_workspace("Forget workspace", |app, name| {
                    let op = WorkspaceOp::Forget(name.clone());
                    app.confirm = Some(Confirm {
                        prompt: format!("Forget workspace {name}?"),
                        lost: vec![name.to_string()],
                        action: PendingAction::Jj {
                            desc: format!("forget workspace {name}"),
                            run: Box::new(move |jj| jj.workspace(&op)),
                        },
                    });
                });
            }
            TransientAction::WorkspaceCopyRoot => {
                self.with_workspace("Copy root of workspace", |app, name| {
                    let root = app
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.workspaces.iter().find(|w| w.name == name))
                        .map(|w| w.root.to_string_lossy().into_owned());
                    match root {
                        Some(root) => {
                            app.message = Some(format!("copied: {root}"));
                            app.send(Action::Copy(root));
                        }
                        None => app.message = Some(format!("no workspace {name}")),
                    }
                });
            }
            _ => unreachable!("routed by invoke_transient"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::actions;
    use crate::app::{Action, AppEvent};
    use crate::jj::app::menu::TransientAction;
    use crate::jj::app::section::SectionValue;
    use crate::jj::app::tests::{app, point_at, settle};
    use crate::jj::fake::Call;
    use crate::jj::op::{ChangeId, WorkspaceName, WorkspaceOp};
    use crate::jj::types::{StatusSnapshot, WorkspaceRow};
    use crate::ui::component::Component;
    use crate::ui::keymap::KeyPress;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn name(s: &str) -> WorkspaceName {
        WorkspaceName::parse(s).unwrap()
    }

    fn with_workspaces() -> (
        crate::jj::app::App,
        std::sync::Arc<crate::jj::fake::FakeJj>,
        crossbeam_channel::Receiver<AppEvent>,
    ) {
        let (mut app, fake, rx) = app();
        let row = |n: &str, current| WorkspaceRow {
            name: name(n),
            target: ChangeId::parse("abc").unwrap(),
            subject: String::new(),
            root: format!("/repo/{n}").into(),
            current,
        };
        app.snapshot = Some(StatusSnapshot {
            workspaces: vec![row("default", true), row("ws2", false)],
            ..StatusSnapshot::default()
        });
        (app, fake, rx)
    }

    fn at_ws2(app: &mut crate::jj::app::App) {
        point_at(
            app,
            SectionValue::Workspace {
                name: name("ws2"),
                target: ChangeId::parse("abc").unwrap(),
            },
        );
    }

    #[test]
    fn add_runs_with_the_typed_path() {
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::WorkspaceAdd);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "../ws2".into())
            .unwrap();
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Workspace(WorkspaceOp::Add {
                destination: "../ws2".into()
            })]
        );
    }

    #[test]
    fn add_rejects_empty_input() {
        let (mut app, fake, _rx) = app();
        app.invoke_transient(TransientAction::WorkspaceAdd);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "  ".into())
            .unwrap();
        assert!(app.message.is_some());
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn rename_runs_with_the_typed_name() {
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::WorkspaceRename);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "main".into())
            .unwrap();
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Workspace(WorkspaceOp::Rename(name("main")))]
        );
    }

    #[test]
    fn update_stale_runs_directly() {
        let (mut app, fake, rx) = app();
        app.invoke_transient(TransientAction::WorkspaceUpdateStale);
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Workspace(WorkspaceOp::UpdateStale)]
        );
    }

    #[test]
    fn forget_and_copy_root_refuse_without_workspaces() {
        for action in [
            TransientAction::WorkspaceForget,
            TransientAction::WorkspaceCopyRoot,
        ] {
            let (mut app, _fake, _rx) = app();
            app.invoke_transient(action);
            assert!(!app.prompt.is_open());
            assert_eq!(app.message.as_deref(), Some("no workspaces"));
        }
    }

    #[test]
    fn forget_confirms_the_workspace_at_point() {
        let (mut app, fake, rx) = with_workspaces();
        at_ws2(&mut app);
        app.invoke_transient(TransientAction::WorkspaceForget);
        assert!(!app.prompt.is_open());
        let prompt = app.confirm.as_ref().map(|c| c.prompt.as_str());
        assert_eq!(prompt, Some("Forget workspace ws2?"));
        assert!(fake.calls().is_empty());

        let y = KeyPress::new(KeyCode::Char('y'), KeyModifiers::NONE);
        app.handle_key(&y);
        settle(&mut app, &rx);
        assert_eq!(
            fake.calls(),
            vec![Call::Workspace(WorkspaceOp::Forget(name("ws2")))]
        );
    }

    #[test]
    fn forget_picks_a_workspace_when_none_is_at_point() {
        let (mut app, fake, _rx) = with_workspaces();
        app.invoke_transient(TransientAction::WorkspaceForget);
        let input = app.prompt.take().unwrap();
        assert_eq!(input.state.filtered(), vec!["default", "ws2"]);
        input.submit(&mut app, "ws2".into()).unwrap();
        let prompt = app.confirm.as_ref().map(|c| c.prompt.as_str());
        assert_eq!(prompt, Some("Forget workspace ws2?"));
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn copy_root_copies_the_path_of_the_workspace_at_point() {
        let (mut app, _fake, rx) = with_workspaces();
        at_ws2(&mut app);
        app.invoke_transient(TransientAction::WorkspaceCopyRoot);
        assert!(matches!(&actions(&rx)[..], [Action::Copy(text)] if text == "/repo/ws2"));
        assert_eq!(app.message.as_deref(), Some("copied: /repo/ws2"));
    }

    #[test]
    fn copy_root_picks_when_none_is_at_point() {
        let (mut app, _fake, rx) = with_workspaces();
        app.invoke_transient(TransientAction::WorkspaceCopyRoot);
        app.prompt
            .take()
            .unwrap()
            .submit(&mut app, "default".into())
            .unwrap();
        assert!(matches!(&actions(&rx)[..], [Action::Copy(text)] if text == "/repo/default"));
    }
}
