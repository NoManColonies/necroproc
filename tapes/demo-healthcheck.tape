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
Set Columns 85
Set Rows 29
Set Padding 0
Set Framerate 30

Env NECROPROC_CONFIG "examples/tape-recording.yaml"
Env NECROPROC_SPLASH_DWELL "0"
Env NECROPROC_GLYPHS "ascii"

Hide
Type "necroproc pin api" Enter
Sleep 6s
Type@0ms "necroproc --process api" Enter
Sleep 200ms

Show
Sleep 10s

Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "necroproc shutdown" Sleep 300ms Enter
Sleep 6s
