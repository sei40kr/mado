# mado

A Magit-style TUI for git and jj in one binary, written in Rust (ratatui). It succeeds [rugit](https://github.com/sei40kr/rugit) (git) and [rujutsu](https://github.com/sei40kr/rujutsu) (jj); both are archived once mado reaches parity with them.

- Vocabulary: `GLOSSARY.md`. Use its terms (Backend, never "mode", for git/jj).
- Decisions and why: `docs/adr/`.
- Screens: the [design canvas](https://claude.ai/artifact/WTdjqoeWDcr22xk96AMaRf). Build what it shows.

## Commands

```sh
nix develop                                # or direnv: toolchain, cargo-insta, sccache, mold
cargo build
cargo test
cargo insta review                         # accept or reject changed snapshots
cargo clippy --all-targets -- -D warnings  # must stay at 0 warnings
nix fmt                                    # treefmt: rustfmt + nixfmt
nix flake check                            # package, clippy, tests, pre-commit hooks
```

## Where the code comes from

- rujutsu is the base. Take its architecture as is: the event loop, section trees, the keymap trie, typed `MenuDef<S>` transients, and the port/adapter split with a fake for tests. Its jj port comes over whole. The screen is built from components instead (ADR 0003).
- rugit's git operations are ported into the same shape: a git port, a CLI adapter, a fake. Where rugit's copy of a shared module (section, pane, keymap) diverged from rujutsu's, compare the two and keep the fix.
- One crate. Only the UI kernel is shared; each backend owns its port, commands, buffers and ops (ADR 0001). The UI kernel never imports a backend.

## Scope of v0.1

Parity with rugit and rujutsu, plus everything on the design canvas: backend detection, `-g` / `-j`, the `g t` backend switch, `mado doctor`, `mado guard`, bottom-sheet transients, diffstat bars, word diff, graph lanes, toasts, the picker preview, the search scroll track.

Not in it, by decision: persisted state (no last-used backend per repository, no saved transient defaults), `rugit` / `rujutsu` command aliases, reading rugit's or rujutsu's config, the `` ` `` key for the process log.

## Behaviour decided outside the code

- **Detection**: `.jj` → jj, else `.git` → git. A colocated repository opens in jj unless `-g` is given.
- **Backend switch (`g t`)**: point carries over to the same file, change or commit. With no counterpart, the same buffer kind opens at the top (status if that kind does not exist there) and a toast says so. Outside a colocated repository it does not switch; a toast gives the reason and a hint.
- **Guard**: ADR 0002. A block runs nothing and shows a toast naming the jj operation to use.
- **Keys**: each backend keeps its predecessor's keymap. mado adds `g t`; the process log is `$` in both backends.
- **Bottom bar**: one pill names the Backend and the Mode, as in `GIT STATUS`, coloured by backend (git blue, jj purple in tokyo-night). The buffer name in the top bar is not coloured.
- **Config**: `$XDG_CONFIG_HOME/mado/config.toml`. Shared settings sit at the top level (`scrolloff`, `theme`, `[colors]`, `[keys.global]` for commands both backends have); backend keys go under `[git.keys.<buffer>]` / `[jj.keys.<buffer>]`, the guard under `[git.colocated]`. Invalid entries become startup warnings, never errors.
- **Versions**: the minimum supported jj and git are the versions the integration tests pass against: the flake's nixpkgs (jj 0.48.0 and git 2.56.1 when this was written). Older versions get a warning from `mado doctor` and at startup, never a refusal.
- **Word diff**: computed with the `similar` crate.

## Testing

- Write snapshot tests with insta wherever the expected value is a screen or a large structure: rendered buffers (draw with ratatui's `TestBackend`, snapshot the buffer as text), flattened section trees, transient menus, parsed command output, and the command lines adapters build.
- Review every changed snapshot with `cargo insta review` before accepting it, and commit the `.snap` files beside their tests. The crane source filter keeps `.snap` files, so `nix flake check` runs them too.
- Integration tests drive the real `git` and `jj` binaries, one module per operation, as rujutsu's do. The devshell and the crane test check put both on `PATH`.

## Invariants (from rujutsu; keep them)

- No hardcoded colours in build or render code: every colour is a named role on `Theme`.
- Parsers, patch builders, section trees and panes stay free of I/O.
- Command lines exist only in the CLI adapters; the rest of the code speaks the ports' types.
- Reads never write: git reads pass `--no-optional-locks`, jj reads pass `--ignore-working-copy` (except the snapshotting working-copy read). A read that writes re-triggers the file watcher.
- `App::update` and `App::dispatch` are routers: every arm is a one-line delegation.
- Every part of the screen is a `Component` that owns the state it shows (ADR 0003). An `App` holds its buffers, the repository's state and its components; overlay state does not go on an `App`.
- Trees are rebuilt, never mutated, and swapped in through `Pane::replace_tree`, which keeps folds and point.
