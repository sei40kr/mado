use mado::{config, detect, event};

use std::io::stdout;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::ExecutableCommand;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use mado::app::{AppEvent, Backend, Session};
use mado::git::cli::GitCli;
use mado::jj::cli::JjCli;
use mado::jj::op::Revset;

fn main() -> Result<()> {
    let cwd = std::env::current_dir()?;
    let choice = detect::parse_args(std::env::args().skip(1))
        .and_then(|flag| detect::choose(detect::find(&cwd).as_ref(), flag));
    let choice = match choice {
        Ok(choice) => choice,
        Err(reason) => {
            eprintln!("mado: {reason}");
            std::process::exit(2);
        }
    };

    let (cfg, mut warnings) = config::load();
    let mut theme = config::base_theme(&cfg, &mut warnings);
    config::apply_colors(&cfg, &mut theme, &mut warnings);
    let scrolloff = cfg.scrolloff.unwrap_or(3);

    let (tx, rx) = crossbeam_channel::unbounded::<AppEvent>();
    let input_paused = Arc::new(AtomicBool::new(false));
    event::spawn_input_thread(tx.clone(), input_paused.clone());

    let (backend, _watcher) = match choice {
        detect::Choice::Jj => {
            let jj = JjCli::discover(&cwd).context("cannot open the jj repository")?;
            let watcher = event::spawn_jj_watcher(tx.clone(), &jj.jj_dir);
            let mut keymaps = mado::jj::app::command::default_keymaps();
            config::apply_keys(&cfg, &mut keymaps, &mut warnings);
            let mut app = mado::jj::app::App::new(Arc::new(jj), tx, keymaps, theme, scrolloff);
            if let Some(revset) = cfg.log_revset.as_deref() {
                match Revset::parse(revset) {
                    Ok(r) => app.log_revset = Some(r),
                    Err(e) => warnings.push(format!("config: log_revset: {e}")),
                }
            }
            app.message = warnings.first().cloned();
            app.refresh();
            (Backend::Jj(app), watcher)
        }
        detect::Choice::Git => {
            let git = GitCli::discover(&cwd).context("cannot open the git repository")?;
            let watcher = event::spawn_git_watcher(tx.clone(), git.git_dir());
            // shortcut: git keys are not configurable yet; the config layout
            // for both backends' keys lands with the next phase.
            let keymaps = mado::git::app::command::default_keymaps();
            let mut app = mado::git::app::App::new(Arc::new(git), tx, keymaps, theme, scrolloff);
            app.message = warnings.first().cloned();
            app.refresh();
            (Backend::Git(app), watcher)
        }
    };
    let mut session = Session { backend };

    // From here on the terminal is in raw mode; make sure panics restore it.
    install_panic_hook();
    enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;

    let result = run(&mut terminal, &mut session, &rx, &input_paused);

    disable_raw_mode()?;
    stdout().execute(LeaveAlternateScreen)?;
    result
}

fn run(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    session: &mut Session,
    rx: &crossbeam_channel::Receiver<AppEvent>,
    input_paused: &Arc<AtomicBool>,
) -> Result<()> {
    loop {
        terminal.draw(|f| session.draw(f))?;

        let ev = rx.recv()?;
        session.update(ev);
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
            run_editor(terminal, session, input_paused)?;
        }
        if session.should_quit() {
            return Ok(());
        }
    }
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
