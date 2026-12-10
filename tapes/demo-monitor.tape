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
Set Width 880
Set Height 560
Set Padding 0
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-monitor"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_GLYPHS "ascii"

Hide
Ctrl+L
Type "necroproc" Sleep 600ms Enter
Sleep 1600ms
Show
Type "2" Sleep 800ms
Tab
Sleep 500ms
Enter
Sleep 600ms
Type "p" Sleep 600ms Up Enter
Sleep 5s
Type "p" Sleep 600ms Up Enter
Sleep 1s
Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "kill -INT $(cat ~/.necroproc/daemon.pid) 2>/dev/null" Sleep 300ms Enter
Sleep 6s
