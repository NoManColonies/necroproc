# The CLI demo — every verb from the ordinary terminal, each on a
# cleared screen: the first status auto-summons the daemon (the
# throbber walking on stderr while it boots), `pin api` raises the
# whole dependency closure, a status shows the alive tree, the unpin
# releases it, the shutdown ends the daemon. Self-contained: a private
# HOME (the tape's own daemon, never anyone else's), the config
# pointed at the example grimoire by the env rung (no flag, no path
# on screen), ASCII glyphs for the mono font.

Output docs/assets/demo-cli.webm

Require necroproc

Set Shell "bash"
Set FontSize 16
Set Width 820
Set Height 520
Set Padding 0
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-cli"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_GLYPHS "ascii"

Ctrl+L
Type "necroproc status" Sleep 400ms Enter
Sleep 5s
Ctrl+L
Type "necroproc pin api" Sleep 400ms Enter
Sleep 5s
Ctrl+L
Type "necroproc status" Sleep 400ms Enter
Sleep 3s
Ctrl+L
Type "necroproc unpin api" Sleep 400ms Enter
Sleep 3s
Ctrl+L
Type "necroproc shutdown" Sleep 400ms Enter
Sleep 2s
