//! The command line: options, and the subcommand to run.

use std::path::PathBuf;

use crate::detect::Flag;

pub const HELP: &str = "\
mado (魔導 / 窓) — a Magit-style window onto git and jj. One binary, two backends.

Usage: mado [OPTIONS] [COMMAND]

Commands:
  status         status buffer (default)
  doctor         show detected backends, versions and the config file
  guard          show what the git backend may do in a colocated repo

Options:
  -g, --git      use the git backend (also inside a colocated jj repo)
  -j, --jj       use the jj backend
  -C PATH        run as if started in PATH
  --config FILE  read this config instead of $XDG_CONFIG_HOME/mado/config.toml
  -h, --help     show this help
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Status,
    Doctor,
    Guard,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    pub flag: Option<Flag>,
    /// `-C`
    pub dir: Option<PathBuf>,
    /// `--config`
    pub config: Option<PathBuf>,
    pub command: Command,
}

/// The arguments after the program name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli {
        flag: None,
        dir: None,
        config: None,
        command: Command::Status,
    };
    let mut command = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .map(PathBuf::from)
                .ok_or(format!("{name} needs a value"))
        };
        match arg.as_str() {
            "-g" | "--git" | "-j" | "--jj" => {
                let flag = if arg.contains('g') {
                    Flag::Git
                } else {
                    Flag::Jj
                };
                if cli.flag.is_some_and(|f| f != flag) {
                    return Err("--git and --jj cannot be combined".into());
                }
                cli.flag = Some(flag);
            }
            "-C" => cli.dir = Some(value("-C")?),
            "--config" => cli.config = Some(value("--config")?),
            "-h" | "--help" => {
                return Ok(Cli {
                    command: Command::Help,
                    ..cli
                });
            }
            "status" | "doctor" | "guard" if command.is_none() => {
                command = Some(match arg.as_str() {
                    "status" => Command::Status,
                    "doctor" => Command::Doctor,
                    _ => Command::Guard,
                });
            }
            _ => return Err(format!("unknown argument: {arg}\n(mado --help lists them)")),
        }
    }
    cli.command = command.unwrap_or(Command::Status);
    Ok(cli)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Cli, String> {
        parse(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_options_and_commands() {
        assert_eq!(args(&[]).unwrap().command, Command::Status);
        assert_eq!(args(&["-g"]).unwrap().flag, Some(Flag::Git));
        assert_eq!(args(&["--jj", "-j"]).unwrap().flag, Some(Flag::Jj));
        assert!(args(&["-g", "--jj"]).is_err());
        let cli = args(&["-C", "/src/mado", "--config", "c.toml", "--git", "guard"]).unwrap();
        assert_eq!(cli.dir, Some("/src/mado".into()));
        assert_eq!(cli.config, Some("c.toml".into()));
        assert_eq!(cli.command, Command::Guard);
        assert_eq!(args(&["doctor"]).unwrap().command, Command::Doctor);
        assert_eq!(args(&["doctor", "-h"]).unwrap().command, Command::Help);
        assert!(args(&["-C"]).is_err());
        assert!(args(&["doctor", "guard"]).is_err());
        assert!(args(&["--frobnicate"]).is_err());
    }
}
