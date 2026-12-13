//! `mado doctor`, and the version warnings at startup. The probes run in
//! the CLI adapters; this module compares and renders, free of I/O.

use std::fmt::Write as _;

use crate::detect::{Choice, Flag, Repo, display_path};
use crate::git::guard::Policy;

/// The oldest versions the integration tests pass against (the flake's
/// nixpkgs); older ones get a warning, never a refusal.
pub const MIN_JJ: [u32; 3] = [0, 48, 0];
pub const MIN_GIT: [u32; 3] = [2, 56, 1];

/// The first `x.y.z` in `text` ("jj 0.48.0-abc", "git version 2.56.1").
pub fn parse_version(text: &str) -> Option<[u32; 3]> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word.split(['.', '-', '+']).map(|p| p.parse::<u32>().ok());
        Some([
            parts.next()??,
            parts.next()??,
            parts.next().flatten().unwrap_or(0),
        ])
    })
}

fn dotted(v: [u32; 3]) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

/// Why `tool` at `version` may misbehave, if it is older than `min`.
pub fn version_warning(tool: &str, version: &str, min: [u32; 3]) -> Option<String> {
    let v = parse_version(version)?;
    (v < min).then(|| {
        format!(
            "{tool} {} is older than {}, the oldest version mado is tested with",
            dotted(v),
            dotted(min)
        )
    })
}

/// What `mado doctor` found.
pub struct Report<'a> {
    pub repo: Option<&'a Repo>,
    /// Each tool's version, or why it could not be run.
    pub jj: Result<String, String>,
    pub git: Result<String, String>,
    pub flag: Option<Flag>,
    pub choice: Result<Choice, String>,
    /// The config file, and whether it exists.
    pub config: Option<(String, bool)>,
    pub guard: &'a Policy,
    pub warnings: &'a [String],
}

pub fn render(r: &Report) -> String {
    let mut out = String::new();
    let mut row = |key: &str, mark: &str, value: &str, note: &str| {
        let value = if mark.is_empty() {
            value.to_string()
        } else {
            format!("{mark} {value}")
        };
        let line = format!("{key:<9}{value:<10} {note}");
        let _ = writeln!(out, "{}", line.trim_end());
    };
    match r.repo {
        Some(repo) => row("repo", "", &display_path(repo.root()), ""),
        None => row("repo", "✗", "none", "not inside a git or jj repository"),
    }
    let (jj_note, git_note) = match r.repo {
        Some(Repo::Jj {
            colocated: true, ..
        }) => (".jj/", "colocated (.git beside .jj)"),
        Some(Repo::Jj { .. }) => (".jj/", "not colocated: no git working copy"),
        Some(Repo::Git { .. }) => ("no .jj here", ".git/"),
        None => ("", ""),
    };
    for (tool, found, min, note) in [
        ("jj", &r.jj, MIN_JJ, jj_note),
        ("git", &r.git, MIN_GIT, git_note),
    ] {
        match found {
            Ok(version) => {
                let v = parse_version(version).map_or(version.clone(), dotted);
                match version_warning(tool, version, min) {
                    Some(_) => row(
                        tool,
                        "⚠",
                        &v,
                        &format!("older than {}, the oldest tested; {note}", dotted(min)),
                    ),
                    None => row(tool, "✓", &v, note),
                }
            }
            Err(e) => row(tool, "✗", "missing", e),
        }
    }
    let colocated = r.repo.is_some_and(Repo::colocated);
    match (&r.choice, r.flag) {
        (Ok(choice), flag) => {
            let name = match choice {
                Choice::Jj => "jj",
                Choice::Git => "git",
            };
            let why = match (flag, colocated, choice) {
                (Some(Flag::Git), ..) => "forced by --git".to_string(),
                (Some(Flag::Jj), ..) => "forced by --jj".to_string(),
                (None, true, _) => "auto: jj wins in a colocated repo · -g for git".to_string(),
                (None, false, Choice::Jj) => "auto: .jj found".to_string(),
                (None, false, Choice::Git) => "auto: .git found".to_string(),
            };
            row("backend", "", name, &why);
        }
        (Err(e), _) => row("backend", "✗", "none", e.lines().next().unwrap_or("")),
    }
    match &r.config {
        Some((path, true)) => row("config", "", path, ""),
        Some((path, false)) => row("config", "", path, "(not found; defaults)"),
        None => row(
            "config",
            "",
            "none",
            "no $XDG_CONFIG_HOME or $HOME; defaults",
        ),
    }
    if colocated {
        row(
            "guard",
            "",
            r.guard.level.name(),
            "mado guard shows what the git backend may do here",
        );
    }
    if !r.warnings.is_empty() {
        let _ = writeln!(out, "\nwarnings");
        for w in r.warnings {
            let _ = writeln!(out, "  ⚠ {w}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("jj 0.48.0-1f2e3d"), Some([0, 48, 0]));
        assert_eq!(parse_version("git version 2.56.1"), Some([2, 56, 1]));
        assert_eq!(parse_version("git version 2.39"), Some([2, 39, 0]));
        assert_eq!(parse_version("garbage"), None);
        assert_eq!(version_warning("jj", "jj 0.48.0", MIN_JJ), None);
        assert_eq!(version_warning("jj", "jj 0.49.1", MIN_JJ), None);
        assert_eq!(
            version_warning("jj", "jj 0.41.0", MIN_JJ).as_deref(),
            Some("jj 0.41.0 is older than 0.48.0, the oldest version mado is tested with")
        );
    }

    #[test]
    fn a_colocated_repo() {
        let repo = Repo::Jj {
            root: "/src/rujutsu".into(),
            colocated: true,
        };
        let policy = Policy::default();
        insta::assert_snapshot!(render(&Report {
            repo: Some(&repo),
            jj: Ok("jj 0.41.0".into()),
            git: Ok("git version 2.56.1".into()),
            flag: None,
            choice: Ok(Choice::Jj),
            config: Some(("~/.config/mado/config.toml".into(), true)),
            guard: &policy,
            warnings: &[
                "config: [keys.status]: move it under [git.keys.status] or [jj.keys.status]".into()
            ],
        }));
    }

    #[test]
    fn outside_a_repo_without_jj() {
        let policy = Policy::default();
        insta::assert_snapshot!(render(&Report {
            repo: None,
            jj: Err("cannot run jj: No such file or directory".into()),
            git: Ok("git version 2.56.1".into()),
            flag: Some(Flag::Git),
            choice: Err("not inside a git or jj repository".into()),
            config: Some(("~/.config/mado/config.toml".into(), false)),
            guard: &policy,
            warnings: &[],
        }));
    }
}
