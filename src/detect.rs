//! Which backend opens the repository mado starts in: `.jj` → jj, else
//! `.git` → git. A colocated repository opens in jj unless `-g` asks for
//! git.

use std::path::{Path, PathBuf};

/// A backend asked for on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// `-g`
    Git,
    /// `-j`
    Jj,
}

/// The repository found from the starting directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repo {
    Jj { root: PathBuf, colocated: bool },
    Git { root: PathBuf },
}

impl Repo {
    pub fn root(&self) -> &Path {
        match self {
            Repo::Jj { root, .. } | Repo::Git { root } => root,
        }
    }

    /// Whether both backends can drive it.
    pub fn colocated(&self) -> bool {
        matches!(
            self,
            Repo::Jj {
                colocated: true,
                ..
            }
        )
    }
}

/// `path` with the home directory shortened to `~`, for display.
pub fn display_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Git,
    Jj,
}

/// The nearest repository at or above `start`.
pub fn find(start: &Path) -> Option<Repo> {
    start.ancestors().find_map(|dir| {
        let git = dir.join(".git").exists();
        if dir.join(".jj").is_dir() {
            Some(Repo::Jj {
                root: dir.to_path_buf(),
                colocated: git,
            })
        } else {
            git.then(|| Repo::Git {
                root: dir.to_path_buf(),
            })
        }
    })
}

/// The backend to open `repo` in, or why it cannot open as asked.
pub fn choose(repo: Option<&Repo>, flag: Option<Flag>) -> Result<Choice, String> {
    match (repo, flag) {
        (None, _) => Err("not inside a git or jj repository".into()),
        (Some(Repo::Jj { .. }), None | Some(Flag::Jj)) => Ok(Choice::Jj),
        (
            Some(Repo::Jj {
                colocated: true, ..
            }),
            Some(Flag::Git),
        ) => Ok(Choice::Git),
        (Some(Repo::Jj { root, .. }), Some(Flag::Git)) => Err(format!(
            "{} is a jj repository without a git working copy, so -g cannot open it\n\
             hint: run `jj git colocation enable` there to colocate it with git",
            root.display()
        )),
        (Some(Repo::Git { .. }), None | Some(Flag::Git)) => Ok(Choice::Git),
        (Some(Repo::Git { root }), Some(Flag::Jj)) => Err(format!(
            "{} is a git repository without jj, so -j cannot open it\n\
             hint: run `jj git init` there to add jj",
            root.display()
        )),
    }
}

/// `-g` / `-j` from the arguments after the program name.
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Flag>, String> {
    let mut flag = None;
    for arg in args {
        let next = match arg.as_str() {
            "-g" => Flag::Git,
            "-j" => Flag::Jj,
            _ => return Err(format!("unknown argument: {arg}\nusage: mado [-g | -j]")),
        };
        if flag.is_some_and(|f| f != next) {
            return Err("-g and -j cannot be combined".into());
        }
        flag = Some(next);
    }
    Ok(flag)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repo(dirs: &[&str]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        for d in dirs {
            fs::create_dir_all(tmp.path().join(d)).unwrap();
        }
        tmp
    }

    #[test]
    fn finds_the_nearest_repository() {
        let tmp = repo(&[".jj", ".git", "sub/.git", "sub/deep"]);
        assert_eq!(
            find(&tmp.path().join("sub/deep")),
            Some(Repo::Git {
                root: tmp.path().join("sub")
            })
        );
        assert_eq!(
            find(tmp.path()),
            Some(Repo::Jj {
                root: tmp.path().to_path_buf(),
                colocated: true
            })
        );
    }

    #[test]
    fn a_git_worktree_file_counts() {
        let tmp = repo(&[]);
        fs::write(tmp.path().join(".git"), "gitdir: elsewhere\n").unwrap();
        assert!(matches!(find(tmp.path()), Some(Repo::Git { .. })));
    }

    #[test]
    fn colocated_opens_jj_unless_asked_for_git() {
        let colocated = Repo::Jj {
            root: "/r".into(),
            colocated: true,
        };
        assert_eq!(choose(Some(&colocated), None), Ok(Choice::Jj));
        assert_eq!(choose(Some(&colocated), Some(Flag::Git)), Ok(Choice::Git));
    }

    #[test]
    fn refusals_name_the_fix() {
        let jj_only = Repo::Jj {
            root: "/r".into(),
            colocated: false,
        };
        let err = choose(Some(&jj_only), Some(Flag::Git)).unwrap_err();
        assert!(err.contains("jj git colocation enable"), "{err}");
        let git = Repo::Git { root: "/r".into() };
        assert_eq!(choose(Some(&git), None), Ok(Choice::Git));
        assert!(
            choose(Some(&git), Some(Flag::Jj))
                .unwrap_err()
                .contains("jj git init")
        );
        assert!(choose(None, None).is_err());
    }

    #[test]
    fn parses_flags() {
        let args = |a: &[&str]| parse_args(a.iter().map(|s| s.to_string()));
        assert_eq!(args(&[]), Ok(None));
        assert_eq!(args(&["-g"]), Ok(Some(Flag::Git)));
        assert_eq!(args(&["-j", "-j"]), Ok(Some(Flag::Jj)));
        assert!(args(&["-g", "-j"]).is_err());
        assert!(args(&["--frobnicate"]).is_err());
    }
}
