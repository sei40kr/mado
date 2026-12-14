//! User configuration: `$XDG_CONFIG_HOME/mado/config.toml`.
//!
//! ```toml
//! scrolloff = 3
//! theme = "tokyo-night"   # a built-in preset (see theme::PRESETS)
//! ascii = true            # draw >v*o| for ▸▾●○▎
//! wide_symbols = true     # the font draws ↑ ● ✓ and icons two cells wide
//!
//! [colors]                # role names: see src/theme/mod.rs
//! diff-add  = "green"     # layered on top of the chosen preset
//!
//! [keys.global]           # commands both backends have, bound in both
//! "g r" = "refresh"
//!
//! [git.keys.global]       # git only, in every git buffer
//! "P p" = "push"
//! [git.keys.status]       # status, log, revision, refs, process-log,
//! "x" = "discard"         # rebase-todo
//!
//! [git.colocated]         # the guard in a colocated repository
//! guard = "strict"        # "strict" | "warn" | "off"
//! allow = ["commit"]      # operations opted back in
//!
//! [diff]
//! wrap = false            # cut long diff lines at the edge with a `›`
//!                         # rather than wrap them (the default)
//!
//! [jj]
//! log_revset = "ancestors(@, 12)"
//! [jj.keys.op-log]        # status, log, revision, diff, op-log, op-show,
//! "R" = "op-restore"      # process-log; `global` as for git
//! ```
//!
//! Every invalid entry becomes a startup warning and is skipped; the rest
//! of the file still applies. Only a file that is not TOML at all is
//! dropped whole.

use std::hash::Hash;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::git::guard::{Guarded, Level, Policy};
use crate::theme::Theme;
use crate::ui::command::{Command, Shared};
use crate::ui::keymap::{Keymap, Keymaps, parse_keys};
use crate::{git, jj};

/// One `"keys" = "command"` entry.
pub type Binding = (String, String);

#[derive(Debug, Default)]
pub struct Config {
    pub scrolloff: Option<usize>,
    pub theme: Option<String>,
    /// Draw ASCII in place of the Box Drawing and Geometric Shapes symbols.
    pub ascii: bool,
    /// The font draws arrows, shapes and icons two cells wide: open a gap
    /// after each one that touches text.
    pub wide_symbols: bool,
    pub colors: Vec<(String, String)>,
    /// `[keys.global]`: shared commands, bound in both backends.
    pub shared_keys: Vec<Binding>,
    /// `[git.keys.<buffer>]`, by buffer name.
    pub git_keys: Vec<(String, Vec<Binding>)>,
    /// `[jj.keys.<buffer>]`, by buffer name.
    pub jj_keys: Vec<(String, Vec<Binding>)>,
    /// `[jj] log_revset`: the status log's and default log's revset.
    pub log_revset: Option<String>,
    /// `[git.colocated]`.
    pub guard: Policy,
    /// `[diff] wrap`: whether diff lines start wrapped rather than cut;
    /// wrapped when unset.
    pub wrap: Option<bool>,
}

pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("mado").join("config.toml"))
}

/// Load the file at `path` if there is one.
pub fn load(path: Option<&Path>) -> (Config, Vec<String>) {
    let Some(text) = path.and_then(|p| std::fs::read_to_string(p).ok()) else {
        return (Config::default(), Vec::new());
    };
    match text.parse::<Table>() {
        Ok(table) => parse(&table),
        Err(e) => {
            let path = path.map(|p| p.display().to_string()).unwrap_or_default();
            let e = e.to_string().replace('\n', " ");
            (Config::default(), vec![format!("config: {path}: {e}")])
        }
    }
}

/// Read what is valid out of a parsed file, with a warning for the rest.
pub fn parse(table: &Table) -> (Config, Vec<String>) {
    let mut w = Vec::new();
    let mut cfg = Config::default();
    for (key, value) in table {
        match key.as_str() {
            "scrolloff" => match value.as_integer().and_then(|n| usize::try_from(n).ok()) {
                Some(n) => cfg.scrolloff = Some(n),
                None => w.push("config: scrolloff must be a number of lines".into()),
            },
            "theme" => cfg.theme = string(value, "theme", &mut w),
            "ascii" => match value.as_bool() {
                Some(on) => cfg.ascii = on,
                None => w.push("config: ascii must be true or false".into()),
            },
            "wide_symbols" => match value.as_bool() {
                Some(on) => cfg.wide_symbols = on,
                None => w.push("config: wide_symbols must be true or false".into()),
            },
            "colors" => cfg.colors = strings(value, "[colors]", &mut w),
            "keys" => {
                for (sub, value) in sub_tables(value, "[keys]", &mut w) {
                    if sub == "global" {
                        cfg.shared_keys = strings(value, "[keys.global]", &mut w);
                    } else {
                        w.push(format!(
                            "config: [keys.{sub}]: buffer keys go under \
                             [git.keys.{sub}] or [jj.keys.{sub}]"
                        ));
                    }
                }
            }
            "git" => {
                for (sub, value) in sub_tables(value, "[git]", &mut w) {
                    match sub {
                        "keys" => cfg.git_keys = buffer_keys(value, "git", &mut w),
                        "colocated" => cfg.guard = policy(value, &mut w),
                        _ => w.push(format!("config: [git]: unknown setting {sub}")),
                    }
                }
            }
            "jj" => {
                let Some(t) = value.as_table() else {
                    w.push("config: [jj] must be a table".into());
                    continue;
                };
                for (sub, value) in t {
                    match sub.as_str() {
                        "keys" => cfg.jj_keys = buffer_keys(value, "jj", &mut w),
                        "log_revset" => cfg.log_revset = string(value, "[jj] log_revset", &mut w),
                        _ => w.push(format!("config: [jj]: unknown setting {sub}")),
                    }
                }
            }
            "diff" => {
                let Some(t) = value.as_table() else {
                    w.push("config: [diff] must be a table".into());
                    continue;
                };
                for (sub, value) in t {
                    match (sub.as_str(), value.as_bool()) {
                        ("wrap", Some(on)) => cfg.wrap = Some(on),
                        ("wrap", None) => {
                            w.push("config: [diff] wrap must be true or false".into())
                        }
                        _ => w.push(format!("config: [diff]: unknown setting {sub}")),
                    }
                }
            }
            "log_revset" => w.push("config: log_revset moved to [jj] log_revset".into()),
            _ => w.push(format!("config: unknown setting {key}")),
        }
    }
    (cfg, w)
}

fn string(value: &Value, at: &str, w: &mut Vec<String>) -> Option<String> {
    let s = value.as_str().map(str::to_string);
    if s.is_none() {
        w.push(format!("config: {at} must be a string"));
    }
    s
}

/// A table of strings; entries of another type are skipped with a warning.
fn strings(value: &Value, at: &str, w: &mut Vec<String>) -> Vec<(String, String)> {
    let Some(t) = value.as_table() else {
        w.push(format!("config: {at} must be a table"));
        return Vec::new();
    };
    t.iter()
        .filter_map(|(k, v)| match v.as_str() {
            Some(s) => Some((k.clone(), s.to_string())),
            None => {
                w.push(format!("config: {at} {k:?} must be a string"));
                None
            }
        })
        .collect()
}

/// The sub-tables of a table; other entries are skipped with a warning.
fn sub_tables<'a>(value: &'a Value, at: &str, w: &mut Vec<String>) -> Vec<(&'a str, &'a Value)> {
    let Some(t) = value.as_table() else {
        w.push(format!("config: {at} must be a table"));
        return Vec::new();
    };
    t.iter()
        .filter_map(|(k, v)| {
            if v.is_table() {
                Some((k.as_str(), v))
            } else {
                w.push(format!("config: {at}: unknown setting {k}"));
                None
            }
        })
        .collect()
}

fn buffer_keys(value: &Value, backend: &str, w: &mut Vec<String>) -> Vec<(String, Vec<Binding>)> {
    sub_tables(value, &format!("[{backend}.keys]"), w)
        .into_iter()
        .map(|(buffer, v)| {
            let bindings = strings(v, &format!("[{backend}.keys.{buffer}]"), w);
            (buffer.to_string(), bindings)
        })
        .collect()
}

fn policy(value: &Value, w: &mut Vec<String>) -> Policy {
    let mut policy = Policy::default();
    let Some(t) = value.as_table() else {
        return policy;
    };
    for (key, value) in t {
        match key.as_str() {
            "guard" => match value.as_str().and_then(Level::by_name) {
                Some(level) => policy.level = level,
                None => w.push(format!(
                    "config: [git.colocated] guard must be one of {}",
                    names(Level::ALL.map(Level::name))
                )),
            },
            "allow" => {
                let Some(items) = value.as_array() else {
                    w.push("config: [git.colocated] allow must be a list of operations".into());
                    continue;
                };
                for item in items {
                    match item.as_str().and_then(Guarded::by_name) {
                        Some(op) => policy.allow.push(op),
                        None => w.push(format!(
                            "config: [git.colocated] allow: unknown operation {item} \
                             (one of {})",
                            names(Guarded::ALL.map(Guarded::name))
                        )),
                    }
                }
            }
            _ => w.push(format!("config: [git.colocated]: unknown setting {key}")),
        }
    }
    policy
}

fn names<const N: usize>(names: [&str; N]) -> String {
    names.join(", ")
}

/// The git backend's keymaps: the defaults, then `[keys.global]`, then
/// `[git.keys.*]`.
pub fn git_keymaps(
    cfg: &Config,
    w: &mut Vec<String>,
) -> Keymaps<git::app::BufferKind, git::app::command::Command> {
    let mut keymaps = git::app::command::default_keymaps();
    apply_keys(
        &mut keymaps,
        "git",
        git::app::command::BUFFERS,
        cfg,
        &cfg.git_keys,
        w,
    );
    keymaps
}

/// The jj backend's keymaps: the defaults, then `[keys.global]`, then
/// `[jj.keys.*]`.
pub fn jj_keymaps(
    cfg: &Config,
    w: &mut Vec<String>,
) -> Keymaps<jj::app::BufferKind, jj::app::command::Command> {
    let mut keymaps = jj::app::command::default_keymaps();
    apply_keys(
        &mut keymaps,
        "jj",
        jj::app::command::BUFFERS,
        cfg,
        &cfg.jj_keys,
        w,
    );
    keymaps
}

fn apply_keys<K: Copy + Eq + Hash, C: Command>(
    keymaps: &mut Keymaps<K, C>,
    backend: &str,
    buffers: &[(&str, K)],
    cfg: &Config,
    own: &[(String, Vec<Binding>)],
    w: &mut Vec<String>,
) {
    // Warned about once, not per backend.
    if backend == "git" {
        for (keys, name) in &cfg.shared_keys {
            if Shared::by_name(name).is_none() {
                w.push(format!(
                    "config: [keys.global] {keys:?} = {name:?}: not a command both \
                     backends have; bind it under [git.keys.global] or [jj.keys.global]"
                ));
            }
        }
    }
    for (keys, name) in &cfg.shared_keys {
        if let Some(cmd) = Shared::by_name(name) {
            bind(&mut keymaps.global, "[keys.global]", keys, C::from(cmd), w);
        }
    }
    for (buffer, bindings) in own {
        let at = format!("[{backend}.keys.{buffer}]");
        let map = if buffer == "global" {
            &mut keymaps.global
        } else if let Some((_, kind)) = buffers.iter().find(|(n, _)| n == buffer) {
            keymaps.local.entry(*kind).or_default()
        } else {
            let known: Vec<&str> = buffers.iter().map(|(n, _)| *n).collect();
            w.push(format!(
                "config: {at}: unknown buffer (one of global, {})",
                known.join(", ")
            ));
            continue;
        };
        for (keys, name) in bindings {
            match C::by_name(name) {
                Some(cmd) => bind(map, &at, keys, cmd, w),
                None => w.push(format!(
                    "config: {at} {keys:?} = {name:?}: no such {backend} command"
                )),
            }
        }
    }
}

fn bind<C: Command>(map: &mut Keymap<C>, at: &str, keys: &str, cmd: C, w: &mut Vec<String>) {
    match parse_keys(keys) {
        Ok(seq) if !seq.is_empty() => map.insert(&seq, cmd),
        Ok(_) => w.push(format!("config: {at}: empty key sequence")),
        Err(e) => w.push(format!("config: {at} {e}")),
    }
}

/// The theme: a built-in preset if `theme = "<name>"` names one, else the
/// default, with `[colors]` layered on top.
pub fn theme(cfg: &Config, w: &mut Vec<String>) -> Theme {
    let mut theme = match cfg.theme.as_deref() {
        None => Theme::default(),
        Some(name) => Theme::preset(name).unwrap_or_else(|| {
            w.push(format!(
                "config: theme: unknown preset {name:?} (available: {})",
                crate::theme::preset_names()
            ));
            Theme::default()
        }),
    };
    for (key, value) in &cfg.colors {
        if let Err(e) = theme.set(key, value) {
            w.push(format!("config: {e}"));
        }
    }
    if cfg.ascii {
        theme.glyphs = crate::theme::Glyphs::ASCII;
    }
    theme
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::keymap::Lookup;

    fn parsed(text: &str) -> (Config, Vec<String>) {
        parse(&text.parse::<Table>().unwrap())
    }

    const VALID: &str = r#"
scrolloff = 5
theme = "tokyo-night"
ascii = true
wide_symbols = true

[colors]
diff-add = "green"

[keys.global]
"g R" = "refresh"

[git.keys.global]
"P P" = "push"

[git.keys.status]
"X" = "discard"

[git.colocated]
guard = "warn"
allow = ["commit", "rebase"]

[jj]
log_revset = "::@"

[jj.keys.op-log]
"R" = "op-restore"
"#;

    #[test]
    fn a_valid_file_applies_without_warnings() {
        let (cfg, mut w) = parsed(VALID);
        assert_eq!(cfg.scrolloff, Some(5));
        assert!(cfg.wide_symbols);
        assert_eq!(theme(&cfg, &mut w).glyphs, crate::theme::Glyphs::ASCII);
        assert_eq!(cfg.log_revset.as_deref(), Some("::@"));
        assert_eq!(
            cfg.guard,
            Policy {
                level: Level::Warn,
                allow: vec![Guarded::Commit, Guarded::Rebase],
            }
        );
        let git = git_keymaps(&cfg, &mut w);
        let jj = jj_keymaps(&cfg, &mut w);
        theme(&cfg, &mut w);
        assert_eq!(w, Vec::<String>::new());

        use git::app::BufferKind as G;
        use git::app::command::{Command as GitCmd, Menu};
        let keys = |s| parse_keys(s).unwrap();
        // One [keys.global] entry binds the shared command in both.
        assert_eq!(
            git.lookup(G::Log, &keys("g R")),
            Lookup::Command(GitCmd::Shared(Shared::Refresh))
        );
        assert_eq!(
            jj.lookup(jj::app::BufferKind::Log, &keys("g R")),
            Lookup::Command(jj::app::command::Command::Shared(Shared::Refresh))
        );
        assert_eq!(
            git.lookup(G::Log, &keys("P P")),
            Lookup::Command(GitCmd::Transient(Menu::Push))
        );
        assert_eq!(
            git.lookup(G::Status, &keys("X")),
            Lookup::Command(GitCmd::Discard)
        );
        assert_eq!(git.lookup(G::Log, &keys("X")), Lookup::Unbound);
        assert_eq!(
            jj.lookup(jj::app::BufferKind::OpLog, &keys("R")),
            Lookup::Command(jj::app::command::Command::OpRestore)
        );
    }

    #[test]
    fn invalid_entries_become_warnings() {
        let (cfg, mut w) = parsed(
            r#"
scrolloff = "three"
log_revset = "::@"
frobnicate = true
theme = "solarized"

[colors]
no-such-role = "red"
diff-add = "not-a-color"

[keys.global]
"P p" = "push"
"g R" = "refresh"

[keys.status]
"s" = "stage"

[git.keys.status]
"s" = "squash"
"C-" = "stage"

[git.keys.nowhere]
"s" = "stage"

[git.colocated]
guard = "loose"
allow = ["commit", "comit"]
mode = 1

[jj]
revset = "x"

[jj.keys.status]
"s" = "stage"
"#,
        );
        git_keymaps(&cfg, &mut w);
        jj_keymaps(&cfg, &mut w);
        theme(&cfg, &mut w);
        assert_eq!(cfg.guard.allow, vec![Guarded::Commit]);
        insta::assert_snapshot!(w.join("\n"));
    }

    #[test]
    fn diff_wrap_is_left_to_the_default_unless_the_file_sets_it() {
        assert_eq!(parsed("").0.wrap, None);
        let (cfg, w) = parsed("[diff]\nwrap = false\n");
        assert_eq!(cfg.wrap, Some(false));
        assert_eq!(w, Vec::<String>::new());
        let (cfg, mut w) = parsed("[diff]\nwrap = \"yes\"\nwidth = 3\n");
        assert_eq!(cfg.wrap, None);
        w.sort();
        assert_eq!(
            w,
            [
                "config: [diff] wrap must be true or false",
                "config: [diff]: unknown setting width",
            ]
        );
    }

    #[test]
    fn a_file_that_is_not_toml_is_dropped_with_one_warning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "scrolloff = \n").unwrap();
        let (cfg, w) = load(Some(&path));
        assert_eq!(cfg.scrolloff, None);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("config: "), "{w:?}");
        assert_eq!(load(Some(&dir.path().join("missing.toml"))).1.len(), 0);
    }
}
