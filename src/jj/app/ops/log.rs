//! Log actions: open log buffers over various revsets.

use std::num::NonZeroUsize;

use crate::jj::app::build::log_title;
use crate::jj::app::menu::TransientAction;
use crate::jj::op::{LogQuery, LogScope, Revset};
use crate::jj::types::rev_candidates;

use super::super::{App, Input};

impl App {
    pub(in crate::jj::app) fn log_action(&mut self, action: TransientAction) {
        match action {
            TransientAction::LogDefault(limit) => {
                let title = log_title(self.log_revset.as_ref(), limit);
                let scope = match &self.log_revset {
                    Some(r) => LogScope::Revset(r.clone()),
                    None => LogScope::Default,
                };
                self.load_log(title, LogQuery { scope, limit }, false);
            }
            TransientAction::LogAll(limit) => {
                let revset = Revset::parse("::").expect("literal revset");
                let title = log_title(Some(&revset), limit);
                let scope = LogScope::Revset(revset);
                self.load_log(title, LogQuery { scope, limit }, false);
            }
            TransientAction::LogRevset(limit) => self.prompt_log_revset(limit),
            _ => unreachable!("routed by invoke_transient"),
        }
    }

    fn prompt_log_revset(&mut self, limit: Option<NonZeroUsize>) {
        let candidates: Vec<String> = rev_candidates(self.snapshot.as_ref())
            .iter()
            .map(ToString::to_string)
            .collect();
        self.prompt
            .open(Input::picker("Log revset", candidates, move |app, text| {
                let Some(revset) = app.accept(Revset::parse(&text)) else {
                    return;
                };
                let title = log_title(Some(&revset), limit);
                let query = LogQuery {
                    scope: LogScope::Revset(revset),
                    limit,
                };
                app.load_log(title, query, false);
            }));
    }
}
