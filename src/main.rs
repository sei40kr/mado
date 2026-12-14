use mado::git::guard;
use mado::{cli, config, detect, doctor, event, git, jj};

mod kitty;

use std::io::{Write, stdout};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use crossbeam_channel::RecvTimeoutError;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::ExecutableCommand;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use mado::app::{AppEvent, Session, Setup, warnings_toast};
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
    let input_paused = Arc::new(AtomicBool::new(false));
    event::spawn_input_thread(tx.clone(), input_paused.clone());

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

    // From here on the terminal is in raw mode; make sure panics restore it.
    install_panic_hook();
    enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;

    let result = run(
        &mut terminal,
        &mut session,
        &rx,
        &input_paused,
        images.as_mut(),
    );

    if let Some(images) = &mut images {
        stdout().write_all(&images.clear())?;
    }
    disable_raw_mode()?;
    stdout().execute(LeaveAlternateScreen)?;
    result
}

fn run(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    session: &mut Session,
    rx: &crossbeam_channel::Receiver<AppEvent>,
    input_paused: &Arc<AtomicBool>,
    mut images: Option<&mut kitty::Transmitter>,
) -> Result<()> {
    loop {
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
        match first {
            Some(ev) => session.update(ev),
            None => session.tick(),
        }
        // Coalesce whatever else is queued before redrawing.
        while let Ok(ev) = rx.try_recv() {
            session.update(ev);
        }

        if let Some(text) = session.take_clipboard_request()
            && let Err(e) = copy_to_clipboard(&text)
        {
            session.set_message(format!("copy failed: {e}"));
        }
        if session.wants_terminal() {
            // Leaving the alternate screen may drop its images; send them
            // again after.
            if let Some(images) = images.as_deref_mut() {
                terminal.backend_mut().write_all(&images.clear())?;
            }
            run_editor(terminal, session, input_paused)?;
        }
        if session.should_quit() {
            return Ok(());
        }
    }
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

/// Put `text` on the system clipboard. A real clipboard tool is preferred so
/// success or failure is observable via its exit status; over SSH, or when
/// none is installed or can reach its display server, we fall back to an
/// OSC 52 escape sequence (fire-and-forget, but works over SSH and in a bare
/// terminal — the terminal must have OSC 52 enabled, e.g. tmux
/// `set -g set-clipboard on`).
///
/// Returns `Err` only when an available clipboard tool fails; a missing tool
/// is not an error (we fall through to OSC 52).
fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    // In preference order: Wayland, X11, macOS.
    const TOOLS: &[&dyn ClipboardTool] = &[&WlCopy, &Xclip, &Xsel, &Pbcopy];
    if is_ssh() {
        return osc52(text);
    }
    let mut tool_error = None;
    for tool in TOOLS {
        if !tool.is_available() {
            continue;
        }
        match tool.copy(text) {
            Ok(()) => return Ok(()),
            Err(e) => tool_error = Some(e),
        }
    }
    // A tool was present but failed: report it rather than silently falling
    // back, so the failure is visible.
    if let Some(e) = tool_error {
        return Err(e);
    }
    // Nothing installed: best-effort OSC 52.
    osc52(text)
}

/// A program that copies text to the system clipboard.
trait ClipboardTool {
    /// Whether the tool can reach a clipboard.
    fn is_available(&self) -> bool;

    fn copy(&self, text: &str) -> std::io::Result<()>;
}

struct WlCopy;

impl ClipboardTool for WlCopy {
    fn is_available(&self) -> bool {
        is_set("WAYLAND_DISPLAY") && on_path("wl-copy")
    }

    fn copy(&self, text: &str) -> std::io::Result<()> {
        pipe_to("wl-copy", &[], text)
    }
}

struct Xclip;

impl ClipboardTool for Xclip {
    fn is_available(&self) -> bool {
        is_set("DISPLAY") && on_path("xclip")
    }

    fn copy(&self, text: &str) -> std::io::Result<()> {
        pipe_to("xclip", &["-selection", "clipboard"], text)
    }
}

struct Xsel;

impl ClipboardTool for Xsel {
    fn is_available(&self) -> bool {
        is_set("DISPLAY") && on_path("xsel")
    }

    fn copy(&self, text: &str) -> std::io::Result<()> {
        pipe_to("xsel", &["--clipboard", "--input"], text)
    }
}

struct Pbcopy;

impl ClipboardTool for Pbcopy {
    fn is_available(&self) -> bool {
        on_path("pbcopy")
    }

    fn copy(&self, text: &str) -> std::io::Result<()> {
        pipe_to("pbcopy", &[], text)
    }
}

/// Over SSH the tools would copy on the remote host, out of the client's reach.
fn is_ssh() -> bool {
    is_set("SSH_CONNECTION")
}

/// In a multiplexer server started before the desktop session, display
/// variables are unset and the tools that need them can only fail.
fn is_set(var: &str) -> bool {
    std::env::var_os(var).is_some_and(|value| !value.is_empty())
}

/// Whether a file named `bin` is in one of the `PATH` directories.
fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(bin).is_file()))
}

/// Run `bin` with `args`, write `text` to its stdin, and fail unless it exits 0.
fn pipe_to(bin: &str, args: &[&str], text: &str) -> std::io::Result<()> {
    use std::io::{Error, Write};
    use std::process::{Command, Stdio};
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Close stdin (drop) before waiting so the tool sees EOF.
    {
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin.write_all(text.as_bytes())?;
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("{bin} exited with {status}")))
    }
}

/// Write an OSC 52 clipboard escape sequence to the terminal.
fn osc52(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let seq = format!("\x1b]52;c;{}\x07", base64_encode(text.as_bytes()));
    let mut out = stdout();
    out.write_all(seq.as_bytes())?;
    out.flush()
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

/// Suspend the TUI and hand the terminal to the backend (jj may launch
/// $EDITOR or the configured diff editor), then restore and refresh.
fn run_editor(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    session: &mut Session,
    input_paused: &Arc<AtomicBool>,
) -> Result<()> {
    input_paused.store(true, Ordering::SeqCst);
    // Give the input thread time to finish its current poll window so it
    // cannot steal keystrokes destined for the editor.
    std::thread::sleep(std::time::Duration::from_millis(150));
    disable_raw_mode()?;
    stdout().execute(LeaveAlternateScreen)?;

    session.run_editor();

    enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    terminal.clear()?;
    input_paused.store(false, Ordering::SeqCst);
    Ok(())
}

fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = stdout().execute(LeaveAlternateScreen);
        original(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::{base64_encode, on_path};

    #[test]
    fn on_path_finds_only_installed_commands() {
        assert!(on_path("sh"));
        assert!(!on_path("no-such-command-on-any-path"));
    }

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
