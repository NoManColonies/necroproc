# The splash demo — ONLY the splash: the boot typing and the ending
# are hidden, the visible window is the card on its dark field, the
# ring's glow looping (the recipe trims the WebM to a whole number of
# sweep periods). The dwell rides NECROPROC_SPLASH_DWELL long enough
# to outlast the recording, so the dismissal lands hidden too. ASCII
# glyphs so the boot line's throbber spins in the mono font. Frame
# sized up for air around the card; the output padding is zero.

Output docs/assets/demo-splash.webm

Require necroproc

Set Shell "bash"
Set FontSize 20
Set Width 840
Set Height 600
Set Padding 0
Set Framerate 30

Env HOME "/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/nh-splash"
Env NECROPROC_CONFIG "examples/necroproc.yaml"
Env NECROPROC_SPLASH_DWELL "20000"
Env NECROPROC_GLYPHS "ascii"

Hide
Ctrl+L
Type "necroproc" Sleep 600ms Enter
Sleep 3s
Show
Sleep 12s
Hide
Type "q" Sleep 800ms Type "necroproc shutdown" Sleep 400ms Enter
Sleep 6s
