//! The part of the screen every piece implements (ADR 0003): it owns the
//! state it shows and the keys it takes, and draws itself into the area its
//! parent hands it.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Rect;

use crate::theme::Theme;
use crate::ui::keymap::KeyPress;

pub trait Component {
    /// What a key this component takes tells its parent.
    type Msg;

    /// `Ignored` passes the key on to the next component.
    fn handle_key(&mut self, _key: &KeyPress) -> Handled<Self::Msg> {
        Handled::Ignored
    }

    /// How soon it must be drawn again without input: a spinner, a toast's
    /// expiry.
    fn next_frame(&self, _now: Instant) -> Option<Duration> {
        None
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme);
}

/// What a component did with a key.
pub enum Handled<M> {
    Ignored,
    Consumed,
    Emit(M),
}
