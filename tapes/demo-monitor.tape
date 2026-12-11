# The monitor demo — page two, the process dropdown choosing `api`,
# a pin whose walk dialog rises (the monitor is not the table — the
# progress dialog plays), the stdout lines flowing, then the unpin.
# The boot is hidden past the splash's dwell and the shutdown hidden
# too; the actions run a beat apart (the pin keeps its wait — the
# raise needs the room). Self-contained: a private HOME (the tape's
# own daemon, never anyone else's), the config pointed at the example
# grimoire by the env rung (no flag, no path on screen), ASCII glyphs
# for the mono font. Every shell command clears first.

Output docs/assets/demo-monitor.webm

Require necroproc

Set Shell "bash"
Set FontSize 16
Set Columns 85
Set Rows 29
Set Padding 0
Set Framerate 30

Env NECROPROC_CONFIG "examples/tape-recording.yaml"
Env NECROPROC_SPLASH_DWELL "0"
Env NECROPROC_GLYPHS "ascii"

Hide
Type "necroproc --process api" Enter
Sleep 200ms

Show
Sleep 600ms
Type "p" Sleep 600ms Up Sleep 600ms Enter
Sleep 7s
Escape Sleep 5s
Type "p" Sleep 600ms Up Sleep 600ms Enter
Sleep 3s

Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "necroproc shutdown" Sleep 300ms Enter
Sleep 6s
