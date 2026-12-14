# The opening logo — the README's first paint, not a demo: ONLY the
# splash, the boot typing and the ending hidden, the visible window
# the bare word on its dark field (the word is static — the grain
# frozen — so `just record` cuts the WebM to ONE settled frame). The
# dwell rides
# NECROPROC_SPLASH_DWELL long enough to outlast the recording, so the
# dismissal lands hidden too. ASCII glyphs so the boot line's throbber
# spins in the mono font. Frame sized up for air around the word; the
# output padding is zero. The ending Ctrl+C's the TUI and shuts the
# daemon down from the shell, hidden — the keys queue behind the
# splash (it polls no events; the dwell outlasts the recording), so
# the tail holds the tape open past the dwell's expiry, past the quit,
# and past the banish ladder.

Output docs/assets/logo.webm

Require necroproc

Set Shell "bash"
Set FontSize 24
Set Columns 62
Set Rows 14
Set Padding 0
Set Framerate 60

Env NECROPROC_CONFIG "examples/tape-recording.yaml"
Env NECROPROC_SPLASH_DWELL "20000"
Env NECROPROC_GLYPHS "ascii"

Hide
Ctrl+L
Type "necroproc" Sleep 600ms Enter
Sleep 3s
Show
Sleep 3900ms
Hide
Ctrl+C
Sleep 500ms
Ctrl+L
Type "necroproc shutdown" Sleep 300ms Enter
Sleep 14s
