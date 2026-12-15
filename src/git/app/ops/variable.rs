//! Git config variables in menus: read when a menu opens, edited while it
//! stays open. A variable with a closed set of values cycles through it in
//! place; any other opens a picker prefilled with its value. The write runs
//! on the UI thread, as config writes are fast, and goes to the process log
//! like any mutation.

use crate::git::op::{BranchVar, List, Op, RemoteVar, Variable};
use crate::ui::transient::VariableView;

use super::super::workers::failed;
use super::super::{App, Input};

/// The picker entry that unsets the variable.
const UNSET: &str = "(unset)";

/// A config variable as a menu holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarState {
    pub var: Variable,
    /// `None` while unset.
    pub value: Option<String>,
    /// The closed set the key cycles through; empty edits through a picker.
    pub choices: Vec<String>,
    /// What applies while unset: the fallback variable's value
    /// (`pull.rebase:true`) or git's default (`default:false`).
    pub fallback: Option<String>,
}

impl VarState {
    pub fn view(&self) -> VariableView {
        VariableView {
            name: self.var.key(),
            value: self.value.clone(),
            choices: self.choices.clone(),
            fallback: self.fallback.clone(),
        }
    }

    /// Store a re-read value; empty means unset.
    pub fn set(&mut self, value: &str) {
        self.value = (!value.is_empty()).then(|| value.to_string());
    }
}

/// A `Variable` item over the `Option<VarState>` field `$field` of `$S`,
/// hidden while the field is `None`.
macro_rules! variable {
    ($key:literal, $S:ty, $field:ident) => {
        Item::Variable {
            key: $key,
            view: |s: &$S| s.$field.as_ref().map(VarState::view),
            edit: |s: &$S| {
                let state = s.$field.clone();
                TransientAction::Variable($key, state.expect("a menu binds only shown variables"))
            },
            set: |s: &mut $S, value: &str| {
                if let Some(state) = &mut s.$field {
                    state.set(value);
                }
            },
        }
    };
}
pub(in crate::git::app) use variable;

impl App {
    /// `var` with its current value, and for a closed set its choices and
    /// what applies while it is unset.
    pub(in crate::git::app) fn var_state(&self, var: Variable) -> VarState {
        let words = |ws: &[&str]| ws.iter().map(|w| w.to_string()).collect();
        // (choices, fallback variable, git's default)
        let (choices, fallback, default) = match &var {
            Variable::Branch(_, BranchVar::Rebase) => (
                words(&["true", "false"]),
                Some(Variable::PullRebase),
                Some("false"),
            ),
            Variable::PullRebase => (words(&["true", "false"]), None, Some("false")),
            Variable::Branch(_, BranchVar::PushRemote) => (
                self.git.list(List::Remotes),
                Some(Variable::RemotePushDefault),
                None,
            ),
            Variable::RemotePushDefault => (self.git.list(List::Remotes), None, None),
            Variable::Remote(_, RemoteVar::TagOpt) => (words(&["--no-tags", "--tags"]), None, None),
            Variable::Remote(_, RemoteVar::FollowRemoteHead) => {
                (words(&["create", "always", "warn"]), None, Some("create"))
            }
            Variable::Branch(..) | Variable::Remote(..) => (Vec::new(), None, None),
        };
        // The fallback variable's value wins over git's default.
        let fallback = fallback
            .and_then(|f| self.git.variable(&f).map(|v| format!("{}:{v}", f.key())))
            .or_else(|| default.map(|d| format!("default:{d}")));
        VarState {
            value: self.git.variable(&var),
            var,
            choices,
            fallback,
        }
    }

    /// Cycle a closed set (unset, first, ..., last, unset); pick any other
    /// value from "(unset)" plus its candidates.
    pub(in crate::git::app) fn edit_variable(&mut self, key: &'static str, state: VarState) {
        if !state.choices.is_empty() {
            let at = state
                .value
                .as_ref()
                .and_then(|v| state.choices.iter().position(|c| c == v));
            let next = match at {
                None => state.choices.first(),
                Some(i) => state.choices.get(i + 1),
            };
            return self.set_variable(key, state.var, next.cloned());
        }
        let mut candidates = vec![UNSET.to_string()];
        if let Variable::Branch(_, BranchVar::Upstream) = state.var {
            candidates.extend(self.git.list(List::Branches));
        }
        let prompt = format!("Set {}", state.var.key());
        // The flow names the menu the prompt is asked over.
        let menu = self.transient.as_ref().map(|m| m.title().to_string());
        let flow = menu.into_iter().chain([prompt.clone()]);
        let var = state.var;
        let input = Input::picker(prompt, candidates, move |app, value| {
            let value = (!value.is_empty() && value != UNSET).then_some(value);
            app.set_variable(key, var, value);
        })
        .crumbs(flow)
        .allow_empty();
        self.prompt.open(match state.value {
            Some(value) => input.with_text(value),
            None => input,
        });
    }

    /// Write `var` (`None` unsets it) and show its re-read value in the open
    /// menu's item `key`.
    fn set_variable(&mut self, key: &'static str, var: Variable, value: Option<String>) {
        let outcome = self
            .git
            .run(&Op::SetVariable(var.clone(), value))
            .unwrap_or_else(failed);
        if outcome.ok() {
            let fresh = self.git.variable(&var).unwrap_or_default();
            if let Some(menu) = self.transient.as_mut() {
                // A variable item takes any value.
                let _ = menu.set_value(key, &fresh);
            }
        } else {
            let first = outcome.output.lines().find(|l| !l.trim().is_empty());
            self.message = Some(format!(
                "setting variable failed: {}",
                first.unwrap_or_default()
            ));
        }
        self.push_process_entry(outcome);
        self.after_mutation();
    }
}
