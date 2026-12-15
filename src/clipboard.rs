//! Copying to the system clipboard: through a clipboard tool where one
//! can reach it, else with an OSC 52 escape to the terminal.

use std::io::stdout;

/// Put `text` on the system clipboard. A real clipboard tool is preferred so
/// success or failure is observable via its exit status; over SSH, or when
/// none is installed or can reach its display server, we fall back to an
/// OSC 52 escape sequence (fire-and-forget, but works over SSH and in a bare
/// terminal — the terminal must have OSC 52 enabled, e.g. tmux
/// `set -g set-clipboard on`).
///
/// Returns `Err` only when an available clipboard tool fails; a missing tool
/// is not an error (we fall through to OSC 52).
pub fn copy(text: &str) -> std::io::Result<()> {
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
    let seq = format!("\x1b]52;c;{}\x07", crate::base64_encode(text.as_bytes()));
    let mut out = stdout();
    out.write_all(seq.as_bytes())?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::on_path;

    #[test]
    fn on_path_finds_only_installed_commands() {
        assert!(on_path("sh"));
        assert!(!on_path("no-such-command-on-any-path"));
    }
}
