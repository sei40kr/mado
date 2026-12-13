# A guard blocks git operations that would break jj in a colocated repository

In a colocated repository jj owns HEAD and the refs, so the git backend there runs behind a guard. Operations that touch nothing jj tracks are allowed: reading, index operations, fetch, push without force, and creating a branch or tag (jj imports them as bookmarks and tags). Discard is allowed after jj snapshots the working copy, so `jj undo` can bring it back. Operations that move HEAD, rewrite commits jj tracks, or edit refs jj owns are blocked: they do not run, and a toast names the jj operation to use instead: commit in every form, checkout, branch rename/delete/reset, rebase, merge, pull, cherry-pick, revert, reset, stash, force push, worktree and submodule. While `@` or `@-` has conflicts, everything but reading is blocked, because git tools misread jj's conflicts. jj would import any of these git changes at its next snapshot, but the result (a stale `@` duplicating the committed changes, divergent changes, rewritten bookmarks) is hard to predict, and the jj backend offers each operation safely.

The guard defaults to `strict`. `[git.colocated] guard = "warn"` runs them with a warning toast instead, `"off"` disables it, and `allow = [...]` opts single operations back in.

## Considered Options

- **Allow everything and only show a warning banner**: keeps the git backend whole, but makes it easy to tangle jj's view of the repository.
- **Allow reading, the index and a new commit; block everything else**: a commit on jj's detached HEAD leaves the old `@` holding the same changes, while fetch, plain push and new refs, which it blocked, are harmless to jj.
