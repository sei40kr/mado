use crate::jj::app::menu::DiffChoices;
use crate::jj::op::{DiffQuery, DiffRange};

use super::super::App;

impl App {
    pub(super) fn diff_action(&mut self, c: DiffChoices) {
        let range = match (c.revisions, c.from, c.to) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                self.message = Some("--revisions cannot be combined with --from/--to".into());
                return;
            }
            (r, None, None) => DiffRange::Revisions(r.unwrap_or_else(|| self.rev_at_point())),
            (_, from, to) => DiffRange::Between { from, to },
        };
        let mut title = match &range {
            DiffRange::Revisions(r) => format!("Diff {r}"),
            DiffRange::Between { from, to } => {
                let at = |r: &Option<_>| r.as_ref().map_or("@".into(), ToString::to_string);
                format!("Diff {} → {}", at(from), at(to))
            }
        };
        if let Some(f) = &c.fileset {
            title.push_str(&format!(" -- {f}"));
        }
        let query = DiffQuery {
            range,
            fileset: c.fileset,
            format: c.format,
            context: c.context,
            whitespace: c.whitespace,
        };
        self.load_diff(title, query, false);
    }
}
