# The CLI demo — every verb from the ordinary terminal, each on a
# cleared screen: the first status auto-summons the daemon (the
# throbber walking on stderr while it boots), `pin api` raises the
# whole dependency closure (given room to finish before the next
# keystroke — its raise output keeps printing after the verb returns),
# a status shows the alive tree, the unpin releases it. The shutdown
# is hidden. Self-contained: a private HOME (the tape's own daemon,
# never anyone else's), the config pointed at the example grimoire by
# the env rung (no flag, no path on screen), ASCII glyphs for the mono
# font.

Output docs/assets/demo-cli.webm

Require necroproc

Set Shell "bash"
Set FontSize 24
Set Columns 70
Set Rows 12
Set Framerate 60
Set Padding 20
Set Margin 20
Set MarginFill "#674EFF"
Set BorderRadius 10

Env NECROPROC_CONFIG "examples/tape-recording.yaml"
Env NECROPROC_SPLASH_DWELL "0"
Env NECROPROC_GLYPHS "ascii"

Type "Pin process to start them up" Sleep 2s
Backspace@15ms 28 Sleep 400ms

Type "necroproc pin api" Sleep 400ms Enter
Sleep 8s

Ctrl+L
Type "Check for process status" Sleep 2s
Backspace@15ms 24 Sleep 400ms

Type "necroproc status" Sleep 400ms Enter
Sleep 2s

Ctrl+L
Type "Unpin to stop the process" Sleep 2s
Backspace@15ms 25 Sleep 400ms

Type "necroproc unpin api" Sleep 400ms Enter
Sleep 1s

Hide
Ctrl+L
Type "necroproc shutdown" Sleep 300ms Enter
Sleep 3s
