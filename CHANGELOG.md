# Changelog

## 0.4.0 — 2026-12-17

The third tagged release — the environment release. A process's
environment becomes a chain the config can speak about: env files as
a list with an optional entry, the daemon's own `[server]`
environment, and `PWD` / `DAEMON_PWD` riding every spawn, hook and
watch walk. Cycles and deferred dependencies enter the graph, the
boot splash becomes optional, and the terminal engine under every
screen changes twice — measured each time. The wire only grows:
`/describe`, the per-preset status tree, and a raw-byte output route
beside the SSE one. The committed `necroproc.schema.json` speaks
every field and frame this release adds.

### Breaking changes

- `env_file` field relative path now anchor against declared `cwd`, if any. 
  Otherwise, fallback to declared config directory
- New auto-injected `$PWD` and `$DAEMON_PWD` resolved from `cwd`, if declared,
  config directory and daemon's current working directory respectively
- Explicit `cwd` is now used to resolve same-layer relative path definitions.
  Likes `env_file` / `env_files` / `watchs` / and `cmd`. It is recommanded
  to set `cwd` even if the process/preset doesn't use them
- Hooks now fallback to process/preset `cwd` definition if not explicitly
  defined

### Config

- `env_files` is a new list field on processes, presets and hooks.
  Each entry is a path or a `{ path, optional: true }` table. Files
  load in order and a later file's value wins for a key; an optional
  entry whose file is missing is skipped, a malformed one fails.
  `env_file` remains as a deprecated alias — naming both keys in one
  block refuses.
- `[server]` gains `env_files` and `env` fields: the daemon's own
  environment, inherited by every process and hook and resolved fresh
  at every spawn, hook run and watch expansion. Server-relative env files
  anchor at the root config's directory.
- Cyclic `depends_on` edges are allowed: a dependency that
  transitively reaches its own process is marked cyclic (visible on
  the wire) and the start gate skips it instead of refusing the
  config.
- A preset can be marked `deferred: true` (the process-level spelling
  is the implicit-default shorthand). A deferred dependency no longer
  holds its dependents at the start gate: the group opens first and
  the deferred process follows once the processes that depend on it
  have landed. A deferred process may not take part in a cycle.
- `ui.skip_intro` silences the boot splash, and the TUI takes
  `--skip-intro` on the command line.
- A `watchs` path that is a directory is watched whole: every file
  under it, at any depth, joins the watch implicitly, and any change
  under it is one settled change — one in-place restart under the
  same `file-change` voice.
- A process or an explicit preset declaring no `cwd` now warns — in
  the daemon's boot log and in `config verify` — that its relative
  anchors (like `watchs`) sit on a directory that can move with the
  daemon's own. A warning never refuses: `config verify` stays exit
  0.

### The wire

- Processes gain two prose fields, `summary` and `description`
  (preset fields — the process-level spelling is the implicit-default
  shorthand), and a new `/describe` route serves them.
- `status` prints every process's presets as child rows, each
  preset's own deps nested beneath, the running preset marked
  `selected` and the default-pin preset marked `default`;
  `status [NAME]` narrows the tree to the chosen process alone.
- A new output route, `GET /stream/{name}/output`, streams the raw
  byte tape over HTTP instead of SSE-encoded frames — the SSE route
  remains for compatibility, and the CLI and TUI adopt the new route
  and recover from a drop.

### The CLI

- `necroproc describe` prints a process's prose and the control
  commands that drive it.

### The TUI

- `/` opens a searchable catalog over the process table and the
  process dropdown
- Dialogs cap at a fixed height (`20` cells); Progress and Operations
  scroll inside their pane.
- The boot splash is redrawn: hand-drawn `necro☠proc` letterforms on
  grainy ramps, and a TV de-sync band that slips and discolours on a
  fixed schedule. It is optional (see `ui.skip_intro`).
- The mouse wheel walks the process table and every selector dialog;
  the wheel moves content while the keys own the cursor, with
  optimistic scroll both ways.
- Monitor page: the pane hides the child's cursor; behind the newest
  resize front the pane shows the live body; a state change ripples
  a row from the middle out, tinted toward its new state; a tree row
  that leaves is backspaced away.

### Under the hood

- One terminal engine: the daemon's screens and the TUI's panes now
  run on `libghostty-vt`, and vt100 has been dropped with its two 
  dependencies. The engine was benchmarked per scenarios at every
  step of the migration; the wire and the schema are unchanged.

## 0.3.0 — 2026-12-13

The second tagged release — a craft release. The lifecycle hooks
arrive whole, the config learns to warn about its own past, and the
TUI's hands sharpen: vim motion, the mouse, optimistic scroll. The
wire only grows — the schema's two guard tests rode every landing,
so the committed `necroproc.schema.json` already speaks every frame
this release adds.

### Lifecycle hooks

- Deprecated `stdout_as_env_bequest` in favor of `stdout_piped_to`
- New field inside `pre_spawn` and `before_init` hooks: `stdout_piped_to`.
  `stdout_piped_to` take either `screen` (the default value), `env_bequest`
  (equivalent to previously `stdout_as_env_bequest: true`), or `stdin` (
  pipe this hook output as stdin for the next one)
- New `before_init` hook that only run when process is started up from 
  `idle` or `banished` (also run when preset swapped). Unlike `pre_spawn`,
  `before_init` doesn't run during restart and revive from `crashed`
- New `post_cleanup` hook that only run when process is `banished` (also
  run when process is preset swapped). Unlike `postmortem`, `post_cleanup`
  doesn't run during restart and `crashed`
- New `failure_mode` field inside `postmortem` and `post_cleanup` hooks
  that tell hook what to do when it failed. The field take either `ignored`
  (default value. ignore failed hook and continue to next one) or `abort`
  (abort the next hook startup when this one failed. is isolated per scope,
  aborted `postmortem` hook won't abort `post_cleanup` hook)

### Config

- Daemon startup will now warn against a deprecated config options
- `config verify` verb will also split out warning against a deprecated config option

### The TUI

- New vim motion on both `dashboard` and `monitor` page. `shift + h` and `shift + l`
  can be used to navigate between dashboard and monitor page
- Vim motion also work with process table / category sidebar / monitor output
  as a navigation method. Also work inside selector dialogs
- Debug logging dialog keybinding moved from `shift + l` to `shift + d`
- Improved hint dialog keybinding descriptions
- New responsive layout when terminal width is less than `180` and height is less than
  `40`
- Dashboard page widgets now react to mouse activity. Also support cycling focus with
  arrow keys and vim motions
- Improved scrolling behavior with optimistic look-ahead scrolling
- Warning inside monitor page when current session failed to acquire resize seat
- Resize banner inside output screen now collapse into each others to avoid flooding 
  the screen
- New composable process switching effect inside monitor page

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
