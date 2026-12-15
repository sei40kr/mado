//! The terminal mado draws on: raw mode and the alternate screen, the
//! thread reading its input, and lending it to another program.

use std::io::{Stdout, stdout};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use crossbeam_channel::Sender;
use mado::app::AppEvent;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::ExecutableCommand;
use ratatui::crossterm::event::{self, Event};
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

pub struct Tui {
    pub terminal: Terminal<CrosstermBackend<Stdout>>,
    /// Set while another program owns the terminal.
    input_paused: Arc<AtomicBool>,
}

impl Tui {
    /// Take the terminal: raw mode and the alternate screen, which a panic
    /// gives back. `input_paused` is the flag the input thread obeys.
    pub fn enter(input_paused: Arc<AtomicBool>) -> Result<Self> {
        install_panic_hook();
        enable_raw_mode()?;
        stdout().execute(EnterAlternateScreen)?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        Ok(Self {
            terminal,
            input_paused,
        })
    }

    /// Give the terminal back.
    pub fn exit(self) -> Result<()> {
        disable_raw_mode()?;
        stdout().execute(LeaveAlternateScreen)?;
        Ok(())
    }

    /// Lend the terminal to another program ($EDITOR, a diff editor) until
    /// `resume`.
    pub fn suspend(&mut self) -> Result<()> {
        self.input_paused.store(true, Ordering::SeqCst);
        // Give the input thread time to finish its current poll window so it
        // cannot steal keystrokes destined for the editor.
        thread::sleep(Duration::from_millis(150));
        disable_raw_mode()?;
        stdout().execute(LeaveAlternateScreen)?;
        Ok(())
    }

    /// Take the terminal back after `suspend`; the next frame redraws it
    /// whole.
    pub fn resume(&mut self) -> Result<()> {
        enable_raw_mode()?;
        stdout().execute(EnterAlternateScreen)?;
        self.terminal.clear()?;
        self.input_paused.store(false, Ordering::SeqCst);
        Ok(())
    }
}

/// Spawn the terminal input reader. The flag it returns pauses it: while
/// set (an external $EDITOR owns the terminal) the thread does not touch
/// stdin at all.
pub fn spawn_input_thread(tx: Sender<AppEvent>) -> Arc<AtomicBool> {
    let paused = Arc::new(AtomicBool::new(false));
    let flag = paused.clone();
    thread::spawn(move || {
        loop {
            if paused.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            // Poll with a timeout so a pause request takes effect promptly.
            match event::poll(Duration::from_millis(100)) {
                Ok(true) => {
                    if paused.load(Ordering::SeqCst) {
                        continue;
                    }
                    let ev = match event::read() {
                        Ok(ev) => ev,
                        Err(_) => return,
                    };
                    let msg = match ev {
                        Event::Key(k) => AppEvent::Key(k),
                        Event::Resize(_, _) => AppEvent::Resize,
                        _ => continue,
                    };
                    if tx.send(msg).is_err() {
                        return;
                    }
                }
                Ok(false) => {}
                Err(_) => return,
            }
        }
    });
    flag
}

fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = stdout().execute(LeaveAlternateScreen);
        original(info);
    }));
}
