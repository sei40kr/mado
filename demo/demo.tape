# The README's demo. Run demo/record.sh, not vhs directly: the tape
# expects the repository and environment demo/setup.sh builds.

Output docs/demo.gif

Set Shell "bash"
Set FontFamily "JetBrains Mono, DejaVu Sans Mono"
Set FontSize 16
Set Columns 120
Set Rows 32
Set Padding 16
Set Framerate 20
Set TypingSpeed 120ms

Hide
Type "PS1='\w $ ' && cd ~/lumen && clear" Enter
Sleep 500ms
Show

# jj status: walk down to a file and unfold its diff.
Type "mado" Sleep 300ms Enter
Sleep 2s
Type "jjjjj"
Sleep 600ms
Tab
Sleep 2.5s
Tab
Sleep 500ms

# The log, through its transient, then back.
Type "l"
Sleep 1.2s
Type "l"
Sleep 2.5s
Type "q"
Sleep 600ms

# A transient with the command it will run.
Type "r"
Sleep 2.5s
Escape
Sleep 600ms

# Switch to git: point stays on lumen/build.py.
Type "gt"
Sleep 3s

# Fold hunks, then files: unstaged and staged changes with their diffstat.
Type "zm"
Sleep 400ms
Type "zm"
Sleep 2.5s

# The guard blocks a git commit and names the jj operation to use.
Type "c"
Sleep 3s

Type "q"
Sleep 1s
