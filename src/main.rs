use mado::git::guard;
use mado::{cli, config, detect, doctor, git, jj};

mod clipboard;
mod kitty;
mod tui;

use std::io::{Write, stdout};

use anyhow::Result;
use crossbeam_channel::RecvTimeoutError;

use mado::app::{Action, AppEvent, Session, Setup, warnings_toast};
use mado::jj::op::Revset;

fn main() -> Result<()> {
    let cli = match cli::parse(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(e) => {
            eprintln!("mado: {e}");
            std::process::exit(2);
        }
    };
    if cli.command == cli::Command::Help {
        print!("{}", cli::HELP);
        return Ok(());
    }
    let mut cwd = std::env::current_dir()?;
    if let Some(dir) = &cli.dir {
        cwd = cwd.join(dir);
    }
    let repo = detect::find(&cwd);
    let choice = detect::choose(repo.as_ref(), cli.flag);

    let config_path = cli.config.clone().or_else(config::config_path);
    let (cfg, mut warnings) = config::load(config_path.as_deref());
    if let Some(path) = &cli.config
        && !path.is_file()
    {
        warnings.push(format!("config: cannot read {}", path.display()));
    }
    let config_shown = config_path
        .as_deref()
        .map(|p| (detect::display_path(p), p.is_file()));

    match cli.command {
        cli::Command::Guard => {
            let source = match &config_shown {
                Some((path, true)) => path.clone(),
                _ => "defaults".into(),
            };
            print!("{}", guard::report(&cfg.guard, &source));
            return Ok(());
        }
        cli::Command::Doctor => {
            let (jj, git) = (jj::cli::version(), git::cli::version());
            warnings.extend(version_warnings(repo.as_ref(), &jj, &git));
            print!(
                "{}",
                doctor::render(&doctor::Report {
                    repo: repo.as_ref(),
                    jj,
                    git,
                    flag: cli.flag,
                    choice,
                    config: config_shown,
                    guard: &cfg.guard,
                    warnings: &warnings,
                })
            );
            return Ok(());
        }
        cli::Command::Status | cli::Command::Help => {}
    }

    let (Some(repo), Ok(choice)) = (repo, choice.clone()) else {
        eprintln!("mado: {}", choice.err().unwrap_or_default());
        std::process::exit(2);
    };
    let (jj, git) = match &repo {
        detect::Repo::Git { .. } => (Ok(String::new()), git::cli::version()),
        detect::Repo::Jj { colocated, .. } => (
            jj::cli::version(),
            if *colocated {
                git::cli::version()
            } else {
                Ok(String::new())
            },
        ),
    };
    warnings.extend(version_warnings(Some(&repo), &jj, &git));

    let mut theme = config::theme(&cfg, &mut warnings);
    let git_keys = config::git_keymaps(&cfg, &mut warnings);
    let jj_keys = config::jj_keymaps(&cfg, &mut warnings);
    let log_revset = cfg
        .log_revset
        .as_deref()
        .and_then(|r| match Revset::parse(r) {
            Ok(r) => Some(r),
            Err(e) => {
                warnings.push(format!("config: [jj] log_revset: {e}"));
                None
            }
        });

    // The terminal answers the query as input, so ask before the input
    // thread starts reading.
    let mut images = kitty::detect().map(kitty::Transmitter::new);
    theme.graph_image = images.is_some();

    let (tx, rx) = crossbeam_channel::unbounded::<AppEvent>();
    let input_paused = tui::spawn_input_thread(tx.clone());

    let setup = Setup {
        repo,
        tx,
        theme,
        scrolloff: cfg.scrolloff.unwrap_or(3),
        wrap: cfg.wrap.unwrap_or(true),
        wide_symbols: cfg.wide_symbols,
        git_keys,
        jj_keys,
        log_revset,
        guard: cfg.guard,
    };
    let mut session = match Session::open(setup, choice) {
        Ok(session) => session,
        Err(e) => {
            eprintln!("mado: {e}");
            std::process::exit(1);
        }
    };
    if let Some(toast) = warnings_toast(&warnings) {
        session.toast(toast);
    }

    let mut tui = tui::Tui::enter(input_paused)?;
    let result = run(&mut tui, &mut session, &rx, images.as_mut());

    if let Some(images) = &mut images {
        stdout().write_all(&images.clear())?;
    }
    tui.exit()?;
    result
}

fn run(
    tui: &mut tui::Tui,
    session: &mut Session,
    rx: &crossbeam_channel::Receiver<AppEvent>,
    mut images: Option<&mut kitty::Transmitter>,
) -> Result<()> {
    loop {
        let terminal = &mut tui.terminal;
        let frame = terminal.draw(|f| session.draw(f))?;
        if let Some(images) = images.as_deref_mut() {
            let mut escapes = kitty::cell_size().map_or_else(Vec::new, |c| images.resize(c));
            escapes.extend(images.frame(frame.buffer));
            if !escapes.is_empty() {
                let out = terminal.backend_mut();
                out.write_all(&escapes)?;
                out.flush()?;
            }
        }

        // Wait for an event; while something animates, only until its next
        // frame.
        let first = match session.tick_interval() {
            None => Some(rx.recv()?),
            Some(wait) => match rx.recv_timeout(wait) {
                Ok(ev) => Some(ev),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            },
        };
        if first.is_none() {
            session.tick();
        }
        // Coalesce whatever else is queued before redrawing.
        for ev in first
            .into_iter()
            .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        {
            if !step(ev, tui, session, images.as_deref_mut())? {
                return Ok(());
            }
        }
    }
}

/// Apply `ev`, taking the actions that need the terminal here; `false`
/// once it says to quit.
fn step(
    ev: AppEvent,
    tui: &mut tui::Tui,
    session: &mut Session,
    images: Option<&mut kitty::Transmitter>,
) -> Result<bool> {
    match ev {
        AppEvent::Action(Action::Quit) => return Ok(false),
        AppEvent::Action(Action::Copy(text)) => {
            if let Err(e) = clipboard::copy(&text) {
                session.set_message(format!("copy failed: {e}"));
            }
        }
        AppEvent::Action(Action::Suspend) => {
            // Leaving the alternate screen may drop its images; send them
            // again after.
            if let Some(images) = images {
                tui.terminal.backend_mut().write_all(&images.clear())?;
            }
            tui.suspend()?;
            session.run_editor();
            tui.resume()?;
        }
        ev => session.update(ev),
    }
    Ok(true)
}

/// Warnings for the tools `repo` uses that are older than mado is tested
/// with.
fn version_warnings(
    repo: Option<&detect::Repo>,
    jj: &Result<String, String>,
    git: &Result<String, String>,
) -> Vec<String> {
    let uses_jj = matches!(repo, Some(detect::Repo::Jj { .. }));
    let uses_git = repo.is_none_or(|r| {
        !matches!(
            r,
            detect::Repo::Jj {
                colocated: false,
                ..
            }
        )
    });
    let mut out = Vec::new();
    if uses_jj && let Ok(v) = jj {
        out.extend(doctor::version_warning("jj", v, doctor::MIN_JJ));
    }
    if uses_git && let Ok(v) = git {
        out.extend(doctor::version_warning("git", v, doctor::MIN_GIT));
    }
    out
}

/// Standard base64 (with padding). Small and pure so OSC 52 needs no crate.
fn base64_encode(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::base64_encode;

    #[test]
    fn base64_matches_known_vectors() {
        // RFC 4648 test vectors exercise all padding cases.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
