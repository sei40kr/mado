# mado

A Magit-style terminal UI for git and jj in one binary. It succeeds [rugit](https://github.com/sei40kr/rugit) (git) and [rujutsu](https://github.com/sei40kr/rujutsu) (jj).

![mado opens a colocated repository in jj, shows the log and the rebase transient, then switches to git with g t](docs/demo.gif)

## Screenshots

| jj | git |
| --- | --- |
| ![Status: a file's diff unfolded, with changed words lit](docs/screens/jj-status.png) | ![Status in a colocated repository: the guard's band, unstaged changes with word diff](docs/screens/git-status.png) |
| ![Log: graph, conflict and bookmark chips](docs/screens/jj-log.png) | ![Log of all branches with graph lanes](docs/screens/git-log.png) |
| ![Rebase sheet: what each scope moves, and the command it will run](docs/screens/jj-rebase.png) | ![Branch sheet under the guard: blocked actions dimmed, with the jj operation to use](docs/screens/git-branch-guard.png) |
| ![Operation log: where u undo returns](docs/screens/jj-op-log.png) | ![Discard asks in a dialog that names what is lost](docs/screens/git-discard.png) |

## Install

With Nix:

```sh
nix run github:sei40kr/mado              # run without installing
nix profile install github:sei40kr/mado  # install into your profile
```

To build from source with Cargo, use the toolchain in the dev shell:

```sh
nix develop -c cargo build --release    # the binary is target/release/mado
```

mado runs the `git` and `jj` it finds on your `PATH`.

## Usage

```sh
mado                 # open the status buffer of the repository you are in
mado -g              # use the git backend, also in a colocated repository
mado -j              # use the jj backend
mado -C ~/src/app    # run as if started in ~/src/app
mado --config FILE   # read FILE instead of the default config file
mado doctor          # show the detected backends, their versions and the config file
mado guard           # show what the git backend may do in a colocated repository
```

### Backend detection

mado opens the nearest repository at or above the current directory. A `.jj` directory selects the jj backend. Otherwise a `.git` selects the git backend.

A colocated repository has `.jj` and `.git` side by side, so both backends can drive it. It opens in jj unless you pass `-g`. In a git repository without jj, `-j` exits with a hint to run `jj git init`. In a jj repository without git, `-g` exits with a hint to run `jj git colocation enable`.

### Switching backends

In a colocated repository, `g t` switches the running session to the other backend. Point stays on the same file, change, or commit. If the thing at point has no counterpart there, the same kind of buffer opens with point at the top, and a toast says so. If that kind of buffer does not exist in the other backend, the status buffer opens.

Outside a colocated repository, `g t` does not switch. A toast gives the reason and the command that sets the repository up for the other backend: `jj git init` or `jj git colocation enable`.

### The guard

In a colocated repository jj owns HEAD and the refs, so the git backend runs behind a guard. Operations that would break jj's view of the repository do not run, for example commit, checkout, rebase, merge, reset, stash, and force push. A toast names the jj operation to use instead. Reading, staging, fetch, push without force, and creating branches and tags stay allowed.

`mado guard` prints the full list. [ADR 0002](docs/adr/0002-guard-git-operations-in-colocated-repos.md) explains the choices. You can loosen the guard under `[git.colocated]` in the config file.

### The log graph

In kitty and other terminals that speak the kitty graphics protocol, the log draws its graph as images. Lanes are smooth lines, and no rows of graph alone sit between commits. In the jj log the working copy is a ring, a conflict a dot in the conflict color, an immutable revision a diamond, and elided revisions a dashed lane. mado asks the terminal at startup. Where it gets no answer, as inside tmux, the graph is drawn in text.

## Keys

Each backend keeps the keymap of its predecessor: the git backend uses rugit's keys and the jj backend uses rujutsu's. The same key can mean different things. For example, `s` stages in git and opens the squash transient in jj.

These keys work in both backends:

| Key | Action |
| --- | --- |
| `j`, `k` | Move down, up |
| `TAB` | Fold or unfold the section at point |
| `RET` | Visit the thing at point |
| `/` | Search |
| `l` | Open the log transient |
| `g r` | Refresh |
| `g t` | Switch backend |
| `$` | Open the process log, which lists every git and jj command mado ran |
| `?` | List the bindings in the current buffer, with the command names the config file takes |
| `q` | Close the buffer, or quit from the last one |

A transient opens as a bottom sheet that shows the command it will run.

## Configuration

mado reads `$XDG_CONFIG_HOME/mado/config.toml`, or `~/.config/mado/config.toml` when `XDG_CONFIG_HOME` is unset. `--config FILE` reads another file. Each invalid entry becomes a startup warning, and the rest of the file still applies.

Shared settings sit at the top level. Key bindings for one backend go under `[git.keys.<buffer>]` or `[jj.keys.<buffer>]`, where `<buffer>` is a buffer name or `global`:

```toml
scrolloff = 3
theme = "tokyo-night"    # the built-in preset
ascii = true             # draw ASCII in place of box drawing and shape symbols
wide_symbols = true      # the font draws ↑ ● ✓ and icons two cells wide (Iosevka, non-Mono Nerd Fonts)

[colors]                 # theme roles, layered over the preset
diff-add = "green"

[keys.global]            # commands both backends have
"g R" = "refresh"
"z w" = "wrap"           # wrap long diff lines or cut them; no key by default

[git.keys.status]        # git only, in the status buffer
"X" = "discard"

[diff]
wrap = false             # cut long diff lines at the edge with › (default true: wrap them)

[git.colocated]          # the guard
guard = "warn"           # "strict" (default) | "warn" | "off"
allow = ["commit"]       # operations opted back in

[jj]
log_revset = "ancestors(@, 12)"

[jj.keys.op-log]         # jj only, in the operation log
"R" = "op-restore"
```

The git buffers are `status`, `log`, `revision`, `refs`, `process-log`, and `rebase-todo`. The jj buffers are `status`, `log`, `revision`, `diff`, `op-log`, `op-show`, and `process-log`. [`src/theme/mod.rs`](src/theme/mod.rs) lists the color roles.

## Implementation status

Which features each backend has. Open an area to see its features.

✅ implemented · ❌ not yet · — nothing to compare

<details>
<summary>Views</summary>

| Feature | git | jj |
| --- | --- | --- |
| Status buffer | ✅ | ✅ |
| Recent commits in the status buffer | ✅ | ✅ |
| Stashes in the status buffer | ✅ | — |
| Unpushed and unpulled commits in the status buffer | ❌ | — |
| Log with graph | ✅ | ✅ |
| Log filters: limit, author, message, revset | ✅ | ✅ |
| Log limited to paths | ❌ | ❌ |
| Reflog | ✅ | — |
| Revision buffer: message, details and diff | ✅ | ✅ |
| Diff menu over revision ranges and paths | ❌ | ✅ |
| Word diff | ✅ | ✅ |
| Change the number of diff context lines | ❌ | ✅ |
| Wrap or cut long diff lines | ✅ | ✅ |
| Blame / annotate the lines of a file | ❌ | ❌ |
| Show a file at a revision, and step to the previous or next revision that touched it | ❌ | ❌ |
| List of branches or bookmarks, remotes and tags | ✅ | ❌ |
| Bookmark sync state against each remote | — | ❌ |
| Evolution log of a revision | — | ✅ |
| Search | ✅ | ✅ |
| Process log | ✅ | ✅ |
| List the bindings in the buffer | ✅ | ✅ |
| Copy the value or revision at point | ✅ | ✅ |

</details>

<details>
<summary>Changes</summary>

| Feature | git | jj |
| --- | --- | --- |
| Stage and unstage a file, hunk or line | ✅ | — |
| Stage or unstage everything | ✅ | — |
| Discard the changes at point | ✅ | ✅ |
| Commit | ✅ | ✅ |
| Amend or extend the last commit | ✅ | — |
| Reword a commit message alone | ❌ | ✅ |
| Fixup and squash commits | ✅ | ✅ |
| New change, or insert one before or after a revision | — | ✅ |
| Make a revision the working copy (`jj edit`) | — | ✅ |
| Split a revision | — | ✅ |
| Split options: parallel, message, destination, paths | — | ❌ |
| Absorb changes into ancestors | — | ✅ |
| Absorb options: source, destinations, paths | — | ❌ |
| Duplicate a revision | — | ✅ |
| Duplicate onto, after or before a revision | — | ❌ |
| Abandon or drop a commit | ✅ | ✅ |
| Restore files from another revision | — | ✅ |
| Revert a commit | ✅ | ✅ |
| Edit metadata: author, dates, change id | — | ✅ |
| Cherry-pick | ✅ | — |
| Reset | ✅ | — |
| Rebase | ✅ | ✅ |
| Interactive rebase with a todo list | ✅ | — |
| Merge | ✅ | ❌ |
| Stash, apply, pop and drop | ✅ | — |
| Stash to a branch, show a stash | ❌ | — |
| Pick hunks, lines and files inside mado for split, squash, restore and absorb | — | ❌ |
| Edit descriptions in place in the log | — | ❌ |
| Simplify parents | — | ❌ |
| Edit a revision's content in a diff editor (diffedit) | — | ❌ |
| Arrange revisions (`jj arrange`) | — | ❌ |
| Act on immutable revisions (`--ignore-immutable`) | — | ❌ |
| Sign and unsign commits | ❌ | ❌ |
| Apply patches, format-patch, `git am` | ❌ | — |
| Bisect | ❌ | — |
| Notes | ❌ | — |
| Subtree | ❌ | — |

</details>

<details>
<summary>Files</summary>

| Feature | git | jj |
| --- | --- | --- |
| Add a path to `.gitignore` | ❌ | — |
| Untrack, rename or delete a file | ❌ | — |

</details>

<details>
<summary>Conflicts</summary>

| Feature | git | jj |
| --- | --- | --- |
| List conflicted files | ✅ | ✅ |
| Continue, skip or abort a rebase, merge, cherry-pick or revert | ✅ | — |
| Resolve a conflict by taking one side | ❌ | ❌ |
| Three-way merge view and conflict-marker navigation | ❌ | ❌ |

</details>

<details>
<summary>Operations</summary>

| Feature | git | jj |
| --- | --- | --- |
| Undo and redo | — | ✅ |
| Operation log | — | ✅ |
| Show an operation | — | ✅ |
| Restore to an operation | — | ✅ |
| Revert an operation (`jj op revert`) | — | ❌ |
| Operation diff | — | ❌ |

</details>

<details>
<summary>Branches, bookmarks and tags</summary>

| Feature | git | jj |
| --- | --- | --- |
| Create, rename and delete | ✅ | ✅ |
| Check out a branch, or spin off a new one | ✅ | — |
| Move a bookmark to a revision | — | ✅ |
| Advance a bookmark (`jj bookmark advance`) | — | ❌ |
| Track and untrack remote bookmarks | — | ✅ |
| Forget a bookmark | — | ✅ |
| Configure a branch and prune stale ones | ✅ | — |
| Create and delete tags | ✅ | ✅ |
| Move a tag | — | ✅ |

</details>

<details>
<summary>Remotes</summary>

| Feature | git | jj |
| --- | --- | --- |
| Fetch | ✅ | ✅ |
| Fetch from a chosen remote, bookmark or tag | ✅ | ❌ |
| Pull | ✅ | — |
| Push a branch or bookmark | ✅ | ✅ |
| Push the change at point under a new bookmark | — | ✅ |
| Push tags | ✅ | — |
| Push all bookmarks, a revision's bookmarks, or to a chosen remote | — | ❌ |
| Add, rename and remove remotes, set their URLs | ✅ | ❌ |
| Import and export git refs | — | ❌ |
| Clone or init a repository | ❌ | ❌ |
| Gerrit upload | — | ❌ |
| Pull requests and issues | ❌ | ❌ |

</details>

<details>
<summary>Workspaces and worktrees</summary>

| Feature | git | jj |
| --- | --- | --- |
| Add | ✅ | ✅ |
| Delete or forget | ✅ | ✅ |
| Move or rename | ✅ | ✅ |
| Update a stale working copy | — | ✅ |
| Copy the root path | — | ✅ |
| Switch to another workspace or worktree | ❌ | ❌ |
| Remove a workspace with its directory | — | ❌ |
| Sparse checkout | ❌ | ❌ |

</details>

<details>
<summary>Other</summary>

| Feature | git | jj |
| --- | --- | --- |
| Switch backend in a colocated repository (`g t`) | ✅ | ✅ |
| Guard against operations that break jj | ✅ | — |
| Submodules | ✅ | — |
| Git config variables | ✅ | — |
| Run any git or jj command | ❌ | ❌ |

</details>

## Supported versions

mado is tested with jj 0.48.0 and git 2.56.1, the versions in the flake's nixpkgs. With an older jj or git, mado still runs. `mado doctor` shows a warning, and so does a toast at startup.

## Development

```sh
nix develop                                # or direnv: toolchain, cargo-insta, sccache, mold
cargo build
cargo test
cargo insta review                         # accept or reject changed snapshots
cargo clippy --all-targets -- -D warnings  # must stay at 0 warnings
nix fmt                                    # treefmt: rustfmt + nixfmt
nix flake check                            # package, clippy, tests, pre-commit hooks
```

[`GLOSSARY.md`](GLOSSARY.md) defines the terms the code uses. [`docs/adr/`](docs/adr/) records the design decisions.

### Refreshing the demo GIF and screenshots

After a UI change, re-record `docs/demo.gif` and `docs/screens/`:

```sh
nix develop -c demo/record.sh
```

The script builds the release binary and rebuilds the demo repository in `target/demo` from scratch. Then [`demo/tape.py`](demo/tape.py) plays [`demo/demo.tape`](demo/demo.tape) and [`demo/screens.tape`](demo/screens.tape), written in [VHS](https://github.com/charmbracelet/vhs)'s tape language, in kitty on an Xvfb, each on a fresh copy: kitty draws the log graph's images, which VHS's terminal does not. Recording needs Linux. [`demo/setup.sh`](demo/setup.sh) fixes the names, dates, and jj seeds, and keeps your own git and jj config out, so every run produces a repository with the same ids. It prints the operation id, the commit ids, and an index hash, so you can compare two runs.

To look around the demo repository, run `nix develop -c demo/setup.sh bash`, then `cd ~/lumen`.

## License

MIT, as declared in `Cargo.toml`.
