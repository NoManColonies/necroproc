# The splash demo — the boot's first paint, the purple ring spinning
# its clockwise gleam around the banner while the daemon comes up.
# Self-contained: a private HOME (the runtime paths all anchor there —
# the tape's own daemon, never anyone else's), the config pointed at
# the example grimoire by the env rung (no flag, no path on screen).

Output docs/assets/demo-splash.gif

Require necroproc

Set Shell "bash"
Set FontSize 20
Set Width 768
Set Height 336
Set Padding 12
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-splash"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_SPLASH_DWELL "8000"

Type "necroproc" Sleep 600ms Enter
Sleep 11s
Type "q" Sleep 800ms Type "necroproc shutdown" Sleep 400ms Enter
Sleep 2s
