# The README's screenshots, in VHS's tape language. Run demo/record.sh, not
# vhs: it plays the tape in kitty, on the repository demo/setup.sh builds.

Output target/demo/screens.gif

Set Shell "bash"
Set FontFamily "JetBrains Mono, DejaVu Sans Mono"
Set FontSize 16
Set Columns 120
Set Rows 32
Set Padding 16
Set Framerate 20
Set TypingSpeed 50ms

Hide
Type "PS1='\w $ ' && cd ~/lumen && clear" Enter
Sleep 500ms
# Screenshots capture only visible frames.
Show
Type "mado" Enter
Sleep 2s

# jj status with a file's diff unfolded.
Type "jjjjj"
Tab
Sleep 1.5s
Screenshot docs/screens/jj-status.png
Tab

# The log.
Type "ll"
Sleep 2s
Screenshot docs/screens/jj-log.png
Type "q"
Sleep 500ms

# The rebase sheet: what each scope moves.
Type "r"
Sleep 2s
Screenshot docs/screens/jj-rebase.png
Ctrl+G
Sleep 500ms

# The operation log.
Type "O"
Sleep 2s
Screenshot docs/screens/jj-op-log.png
Type "q"
Sleep 500ms

# Switch to git; let the toast expire.
Type "gt"
Sleep 4s
Screenshot docs/screens/git-status.png

# Discarding asks in a dialog that names what is lost.
Type "x"
Sleep 1s
Screenshot docs/screens/git-discard.png
Type "n"
Sleep 500ms

# The guard dims the branch actions that would break jj.
Type "b"
Sleep 1.5s
Screenshot docs/screens/git-branch-guard.png
Ctrl+G
Sleep 500ms

# The log of all branches, with graph lanes.
Type "lb"
Sleep 2s
Screenshot docs/screens/git-log.png
Type "qq"
Sleep 500ms
