# mado

A Magit-style terminal interface onto a repository, driven through either git or jj. It succeeds [rugit](https://github.com/sei40kr/rugit) (git) and [rujutsu](https://github.com/sei40kr/rujutsu) (jj).

## Repository and backends

**Backend**:
The version control system mado currently drives the repository through: git or jj. Each backend has its own buffers, commands and key bindings.
_Avoid_: mode, git mode, jj mode, VCS

**Colocated repository**:
A repository that both backends can drive, because a jj repository and a git work tree share the same directory.
_Avoid_: hybrid repo, mixed repo

**Backend switch**:
Changing the **Backend** of a running session while keeping **Point** on the corresponding thing in the other backend. Only possible in a **Colocated repository**.
_Avoid_: toggle, mode switch

**Guard**:
The policy that blocks git **Backend** operations which would break jj's view of a **Colocated repository**, pointing to the jj operation to use instead.
_Avoid_: lock, protection, safe mode

## Screen

**Buffer**:
One full-screen view of the repository, such as status, log, revision, operation log or process log, built as a tree of **Sections**.
_Avoid_: pane, page, screen

**Section**:
A foldable, nestable region of a **Buffer** that stands for one thing in the repository: a file, a hunk, a commit, a change, an operation.
_Avoid_: block, node

**Point**:
The cursor position in a **Buffer**; commands act on the **Section** at point.
_Avoid_: selection, focus

**Mode**:
The kind of **Buffer** in front (STATUS, LOG, …) or the input state (INPUT, PICK, SEARCH, CONFIRM), named in the bottom bar's pill after the **Backend**, as in "GIT STATUS". Never the **Backend** itself.
_Avoid_: state, view

**Transient**:
A menu of switches, options and actions for one command family (commit, rebase, push, …), opened by a key and shown as a bottom sheet over the **Buffer**.
_Avoid_: popup, dialog, menu

**Picker**:
A fuzzy-filtered list from which the user chooses one candidate, such as a branch, bookmark or revision.
_Avoid_: selector, completion

**Prompt**:
A one-line free-text input at the bottom of the screen, such as a new branch name.
_Avoid_: minibuffer, input box

**Process log**:
The **Buffer** that records every git or jj command mado has run, with its output.
_Avoid_: command log, history
