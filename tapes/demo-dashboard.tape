# The dashboard demo — the stacked tree/table layout pinning `api`
# (its dependency closure — postgres and redis — raising through the
# gate) and `bad-dependency` (whose `crasher` dependency dies ten
# seconds in, flipping it deps-failed LIVE on the table). The boot is
# hidden past the splash's dwell, so the first paint is the TUI
# itself; each pin then holds while the raise settles (3–5s); the
# goodbye is hidden too. Self-contained: a private HOME (the tape's
# own daemon, never anyone else's), the config pointed at the example
# grimoire by the env rung (no flag, no path on screen), ASCII glyphs
# for the mono font. The table's walk cursor is born unseated — a
# Down seats row zero before the quick verbs answer. Every shell
# command clears first.

Output docs/assets/demo-dashboard.webm

Require necroproc

Set Shell "bash"
Set FontSize 24
Set Columns 97
Set Rows 33
Set Padding 0
Set Framerate 60

Env NECROPROC_CONFIG "examples/tape-recording.yaml"
Env NECROPROC_SPLASH_DWELL "0"
Env NECROPROC_GLYPHS "ascii"

Hide
Type@0ms "necroproc" Enter
Sleep 100ms

Show
Tab
Sleep 400ms
Down
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 10s
Type "p" Sleep 600ms Up Enter
Sleep 2s

Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "necroproc shutdown" Sleep 300ms Enter
Sleep 6s
