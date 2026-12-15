# Build the screen from components that own their state

Every part of the screen is a `ui::component::Component`: the buffer's pane, the bottom bar, the top bar, each bottom sheet, the confirm dialog, the help overlay, the toasts, and each backend as a whole. A component owns the state it shows and the keys it takes, and draws itself into the area its parent hands it. A part with no state of its own, such as the bottom bar, is a component too, built each frame from what it borrows; one concept covers the whole screen. The backends' `App`s keep only their buffer stack, what they read from the repository, and the components they show; no overlay state lives in an `App`.

```rust
pub trait Component {
    /// What a key this component takes tells its parent.
    type Msg;
    /// `Ignored` passes the key on to the next component.
    fn handle_key(&mut self, key: &KeyPress) -> Handled<Self::Msg> { Handled::Ignored }
    /// How soon it must be drawn again without input: a spinner, a toast's expiry.
    fn next_frame(&self, now: Instant) -> Option<Duration> { None }
    fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme);
}
```

A component tells its parent what happened through `Msg`; `Msg` is an associated type so a kernel component, such as a prompt, can carry a backend's own action without the kernel importing a backend (ADR 0001). What a backend tells the session (quit, switch backend, raise a toast, copy to the clipboard, hand over the terminal) travels as an `Action` on the event channel, from wherever in the backend it happens, as the ratatui component template's `action_tx` does.

The event loop stays on threads and one crossbeam channel: the workers run git and jj synchronously, so an async runtime would add `spawn_blocking` and nothing else.

## Consequences

- ESC reaches the backend before the toasts. A backend ignores an ESC nothing in it takes, and the toasts close then; an open search now clears before the toasts close, where before the toasts closed first.
- The ESC that closes the toasts also clears the bottom bar's message, as any key the backend sees does.

## Considered Options

- **The ratatui component template as is** (one `Action` broadcast to every component, keys mapped to `Action`s, tokio): a single `Action` enum would have to name both backends' operations, against ADR 0001.
- **Components only for parts with state, plain widgets for the rest**: fewer types to build per frame, but two concepts for one screen.
