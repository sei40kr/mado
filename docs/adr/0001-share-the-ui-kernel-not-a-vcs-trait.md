# Share the UI kernel, not a VCS trait

mado drives two backends, git and jj, from one binary, but does not unify them behind a common `status`/`log`/`diff` trait. Only the UI kernel is shared (Pane, Section, keymap, transient, input, theme, the event loop); each backend owns its own port, Command set, buffers, and ops. Many concepts exist on one side only (the index, stashes, the operation log, change ids), and the same key means different operations (`s` stages in git and squashes in jj), so a common trait would bend toward a lowest common denominator.

## Considered Options

- **A common Vcs trait**: shared buffers need only one implementation, but one-sided concepts either get forced into the trait or escape through downcasts.
- **Turn [rugit](https://github.com/sei40kr/rugit) and [rujutsu](https://github.com/sei40kr/rujutsu) into libraries and have mado depend on both**: the UI kernel stays duplicated, and carrying state across a `g t` switch has to cross crate boundaries.
