# The dashboard demo — the stacked tree/table layout pinning `api`
# (its dependency closure — postgres and redis — raising through the
# gate) and `bad-dependency` (whose `crasher` dependency dies ten
# seconds in, flipping it deps-failed LIVE on the table). Ends on the
# daemon's own goodbye — the confirm glass, then the finish line.
# Self-contained: a private HOME (the tape's own daemon, never anyone
# else's), the config pointed at the example grimoire by the env rung
# (no flag, no path on screen), ASCII glyphs for the mono font. The
# table's walk cursor is born unseated — a Down seats row zero before
# the quick verbs answer. Every shell command clears first.

Output docs/assets/demo-dashboard.webm

Require necroproc

Set Shell "bash"
Set FontSize 16
Set Width 1000
Set Height 640
Set Padding 0
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-dash"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_GLYPHS "ascii"

Ctrl+L
Type "necroproc" Sleep 600ms Enter
Sleep 4s
Tab
Sleep 400ms
Down
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 4s
Down
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 14s
Sleep 2s
Type "s" Sleep 800ms Up Enter
Sleep 2s
