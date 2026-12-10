# Changelog

## 0.2.0 — 2026-12-10

The first tagged release. There is no earlier release to break: 0.1.0
predates this ledger and was never tagged, so nothing here is a
breaking change — the tree simply stands, whole. The wire's stability
is a statement of intent, not a semver guarantee yet: the DTOs and the
SSE frames do not break without a version bump, and the promise's
teeth are `necroproc.schema.json` plus its two guard tests (the
byte-for-byte match, every `$ref` resolves).

*necro*mancer + *proc*ess: one daemon raises a horde of PTY processes;
CLI and TUI clients ride the same wire and never touch process state
themselves. What the tree holds, era by era:

### The core — raise, pin, banish

One config (the grimoire) declares the processes. Pinning selects each
process's preset and raises the dependency closure in a gated
topological start; every death lands in `Crashed` awaiting a mark,
with `revive` kicking every corpse in one pass. A lost dependency
degrades rather than crashes; banish is a declared entry with a valid
outcome. Restarts run in place, and the async watchdog owns the retry
cascade on the shared legs, speaking `restarting` and
`swapping-preset` on the wire.

### The wire

HTTP/1.1 and SSE over a Unix domain socket. A client that finds no
daemon raises one: the connect ritual probes on a doubling, jittered
backoff, re-execs the daemon detached, and a boot death is diagnosed
as its own error — the absent config slot named, the seed taught —
while a genuinely absent daemon burns the honest retry window. A
version mismatch between client and seated daemon warns (never gates).
Every control verb carries an SSE face: one watch per operation, the
conclusion payload IS the reply. The JSON Schema (`necroproc schema`)
is generated from the DTOs and pinned by the guard tests.

### The healthchecks

Pluggable pre-spawn gate probes — the log-line watch, the survival
timeout, http, port, uds — refuse a spawn naming their probe; the
continuous family (the poller, tcp, uds) holds the `Degraded` state
live. One degraded dialect speaks both truths (`degraded health` /
`degraded deps`), and durations humanize across the config.

### Continuity

`snapshot_file` dumps and restores a screen across restarts (content
only — counters stay honest to this daemon). The inline env resolver
expands `$VAR` against the boot env, anchors env files, and keeps one
resolution law for spawn and wire. The lifecycle hooks run `pre_spawn`
(the runner, the env bequest, the `PreSpawnFailed` reason) and
`post_kill` (the walk after death).

### Config hot-reload

The config ledger watches the file and holds a pending digest;
`config verify/apply/discard/rescan` judge and move it (the family
probes without summoning — `verify` judges the file alone). The apply
diff releases removals, restarts execution changes in place, installs
additions, and retargets every connected client with the receipt.
`includes` compose configs from parts; registries live per file with
categories (`--categories` on the control verbs, daemon-side
resolution); the file-change watchdog restarts watchs under its grace;
the `watchs` field watches any stream at both config levels.

### The TUI

Every session opens on the splash. The dashboard holds the tree, the
table, and the monitor pane: a category sidebar beside the tree with
its quick pin/unpin, the three-column dashboard past 180 columns, the
tab/arrow focus cycle, the category selector dialog, the page
transition's pager slide, the `?` keybind hint dialog, and the corner
chrome (logo and version). The operations registry runs the verb
throbber with its summary dialog (`o operation`). Config apply and
discard dispatch on the keypress itself; `c rescan` rescues an
accidental discard. Preset mentions render bracketed (`[default]`)
across every surface. The bare windows — `tree` and `tabular` — ride
alone, coexisting with the full window.

### The CLI

`pin`/`unpin` (names or categories, presets, the parallel pin swarm,
the tolerant batch unpin), `restart`, `revive`, `status`, `tail`,
`dump` (`--history` prepends the scrollback), `attach` (the minimal
ratatui viewer — the wheel scrolls back, `q` quits), the `config`
family, `schema`, `shutdown`, and the `daemon` verb. Bare `necroproc`
IS the TUI; `--config`, `--nerd-font`, and `--ring-capacity` are
global flags. Children hear the separator grammar (`spawn #N
(preset)`) at the edges of their attempts.

### The project face

MIT licensed. `just` centralizes the project commands; the release
profile tunes the shipped binary; `poltergeist` — the controllable
test spirit — makes crashes, hangs, and winsizes exercisable on a
plain box; and the 1,000-line file law's guard test walks the tree on
every suite run.
