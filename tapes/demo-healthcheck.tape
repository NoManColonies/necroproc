# The healthcheck demo — `api`'s monitor page open while the
# continuous check plays: the healthz route blacks out every ten
# seconds for two, so the state flips healthy → degraded → healthy
# LIVE on the chosen pane. The closure raises SERIALLY — postgres,
# then redis, then `api`, one pin at a time with a settle between —
# so the checked process never boots in parallel with its deps (a
# simultaneous raise panics it under the load). The boot is hidden
# past the splash's dwell and the shutdown hidden too. The frame just
# enough for the output separator and the top title bar.
# Self-contained: a private HOME (the tape's own daemon, never anyone
# else's), the config pointed at the example grimoire by the env rung
# (no flag, no path on screen), ASCII glyphs for the mono font. The
# table's walk cursor is born unseated — a Down seats row zero; the
# cast sorts api, postgres, redis. Every shell command clears first.

Output docs/assets/demo-healthcheck.webm

Require necroproc

Set Shell "bash"
Set FontSize 16
Set Width 880
Set Height 560
Set Padding 0
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-health"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_GLYPHS "ascii"

Hide
Ctrl+L
Type "necroproc" Sleep 600ms Enter
Sleep 1600ms
Show
Tab
Sleep 400ms
Down
Sleep 400ms
Down
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 2s
Down
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 2s
Up
Sleep 400ms
Up
Sleep 400ms
Type "p" Sleep 600ms Up Enter
Sleep 5s
Type "2" Sleep 800ms
Tab
Sleep 500ms
Enter
Sleep 16s
Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "kill -INT $(cat ~/.necroproc/daemon.pid) 2>/dev/null" Sleep 300ms Enter
Sleep 6s
