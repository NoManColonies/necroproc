# Changelog

## 0.7.1 — 2026-12-28

### Fixed

- Every connected TUI closes when the daemon finishes shutting down,
  whether shutdown starts in another window, from the CLI or by
  SIGINT. Full windows show the goodbye screen; bare windows close
  silently.
- `workspace.cwd` expands `$NAME` and `${NAME}` using the daemon's
  environment, then `server.env_files` and `server.env` in order.
  `$PWD` uses each file's directory, even for inherited workspaces.
  `$$` writes a literal dollar. Undefined variables fail validation.
  If a server env-file edit moves a workspace, the new directory
  takes effect on `config apply`.

## 0.7.0 — 2026-12-27

The sixth tagged release — the workspaces release. A grimoire can
now gather several projects under one daemon, each with its own
directory and names. The CLI knows which workspace you are standing
in, the dashboard groups the horde, and the monitor lets you unfold
the context around a search result.

### Breaking changes

- `/` is reserved for workspace qualification and is no longer
  accepted in process or task names.
- Members of a named workspace acquire `workspace/name` identities.
  This includes pin keys, `NECROPROC_PROCESS` and names on the wire.
- A workspace's `cwd` becomes the base for relative process and task
  paths. Review relative paths when introducing a workspace.
  Includes and server settings retain their file-relative base.

### Workspaces

- A grimoire can declare a workspace with a name and an optional
  working directory. An unnamed root belongs to `default`.
- Different workspaces can reuse process and task names. Dependencies
  and conflicts can cross workspace boundaries.
- The CLI resolves bare names against the closest enclosing workspace
  directory. A tie prompts once for the entire command. Explicit
  `workspace/name` arguments always select their named workspace.
- The dashboard and bare table group processes by workspace, with
  collapsible groups.
- `GET /workspaces` exposes the active workspace directories.
  The client retains compatibility with 0.6 daemons.

### Tasks

- `describe` now includes tasks, their commands, positional
  parameters, dependencies, categories and secret names.

### Terminal interface

- Click a numbered scrollback search separator to reveal up to
  three more rows of context. Adjacent results merge when they meet.
  Position numbers follow the expanded boundaries.
- Search separators are dim and highlight in bold cyan on hover.
- Overflowing dialogs gain draggable scrollbars embedded in their
  borders. Clicking the track pages through the content.
- Other scrolling views gain floating, draggable scrollbars that
  disappear after two seconds of mouse inactivity. They consume
  no layout space and stay out of terminal captures.

### CLI

- Interactive prompts move from dialoguer to inquire. Type to
  filter lists, use the arrow keys to move, Enter to confirm and
  Escape to cancel.
- Confirmations accept yes or no followed by Enter. Enter alone
  declines.
- Secret entry remains hidden and uses a dedicated buffer that
  is wiped on drop. Piped input retains its existing behavior.

### Maintenance

- Refresh dependencies and improve recovery when process sampling
  cannot initialize.
- Isolate Ghostty's build from the repository's release tags,
  fixing the source-build failure encountered with 0.6.

## 0.6.0 — 2026-12-26

The fifth tagged release — the tasks release. A grimoire can now
declare work that finishes: a task borrows its dependencies, runs
to completion and gives them back. The secret vault splits into
namespaces; the owner can seal a running configuration and spare
each subsequent raise its authentication dialog; the monitor learns
to search its scrollback; and necroproc finds its way onto Homebrew.

### Breaking changes

- The secret vault moves to version 2, one keychain credential per
  namespace. A version 1 vault reads as `default` and migrates on
  the first write to that namespace. The new credential is read
  back and verified before the old one is removed. Older binaries
  cannot read the new accounts — stop older writers and upgrade
  the daemon before rotating secrets.
- `secret export` writes version 2 JSON and transfers one namespace
  at a time. `secret import` still accepts version 1 documents,
  placing their entries in `default`.
- The tree view gains named `processes`, `tasks` and `shared`
  sections. Output parsers that depend on the old separators must
  move.

### Tasks

- `tasks` is a new top-level list in the grimoire. A task is a
  short-running command with its own pseudo-terminal, environment,
  secrets, hooks and terminal history. A successful exit leaves it
  `done`. Only one instance of a named task can run at a time.
- `necroproc exec NAME` runs a task, forwards terminal input and
  streams its output. `necroproc abort NAME` stops it;
  `necroproc inspect NAME` prints its latest terminal trail and
  follows the run if it is still alive.
- A task takes `before_init` and `post_cleanup` hooks. The startup
  hook gains the stdout routing available to a process's
  `pre_spawn` hook. When the last startup hook pipes its output
  into the child's stdin, the pipe closes after the last byte —
  the child can read to EOF. The same holds for processes.
- `depends_on` lets a task borrow processes. The daemon raises
  missing dependencies, reuses living ones and waits for readiness
  before running the task. The handles survive through
  `post_cleanup` and are released on every exit, including an
  abort or a disconnected executor. A process nobody else holds
  goes down with the task. Tasks cannot depend on other tasks.
- `parameters` declares positional arguments for
  `necroproc exec NAME [VALUE]…`. Required, optional and defaulted
  parameters are filled in declaration order; a final wildcard
  takes the rest. Values follow the configured `args` and pass
  through literally, without environment expansion. Use `--`
  before a value beginning with a dash.
- The task's terminal takes the caller's dimensions, falling back
  to 24 rows and 80 columns without a terminal. Redirecting the
  executor's stdout strips colour from the client's banners.
- Tasks join the tree from their first run. A running task shows
  its process dependencies; a finished task keeps its outcome
  until `r refresh` dismisses finished results across clients.
  Refresh leaves running tasks and their terminal history alone.

### Namespaced secrets

- `secret create` and `secret delete` take `-n NAME`
  (`--namespace NAME`). The same secret name can hold different
  values in different namespaces. Omit the namespace to use
  `default`.
- A secret reference gains `namespace`:
  `{ name: db, namespace: prod, env: DB_PASS }`. A process, task
  or hook can draw from several namespaces, reading each requested
  vault once per attempt. Rotation matches both the namespace and
  the name.
- Each namespace has its own 64 KiB keychain budget. The first
  create opens it; deleting its last entry removes it.
  `secret list` shows names outside `default` as `namespace/name`.
- `secret export` can select a namespace with `-n` or ask at a
  terminal. Import takes its destination from the document.

### Configuration seals

- On macOS, `necroproc config seal` asks the owner to approve the
  running configuration. While the seal holds, pins, preset swaps,
  manual restarts, revives and task executions skip the owner
  dialog. Secret exports and overwrites keep their own approval
  requirements.
- A pending configuration change or error refuses the seal.
  Editing a sealed configuration leaves the running one sealed;
  applying the change asks for approval even when nothing needs
  restarting. A successful apply seals the new configuration.
- `seals` is a list of files and directories on a process or task.
  A change to a covered path breaks the seal and restores the
  ordinary authentication prompts. It does not itself request a
  restart — list the path in `watches` for that. Only an explicit
  `config seal` restores a broken seal.
- `necroproc config unseal` drops the seal. The seal lives in
  memory and ends with the daemon.
- The TUI footer shows `Config sealed` or `Config open` beside the
  version. Click the indicator to toggle it on macOS. Every
  connected client sees the change.

### Terminal UI

- `/` on the monitor freezes a copy of the scrollback and opens
  search. Matches are highlighted in their original output, with
  three rows of context on either side. Nearby matches share a
  section; the newest results are in view first. Resizing
  recomputes the sections against the same frozen capture while
  the live process continues writing.
- The Unicode state circles are bold.
- The dashboard yields its disk column when the table has fewer
  than 90 cells to spend. Disk sampling and telemetry continue.

### Fixes

- A departing row could outlive its old position in a shrinking
  tree and panic the renderer during daemon shutdown. The
  departure animation now follows the surviving rows and stays
  inside the drawing buffer.

### Distribution

- necroproc is available through Homebrew on Apple Silicon and
  Intel Macs: `brew install NoManColonies/tap/necroproc`.
- Each release carries a portable macOS binary for each
  architecture and a `SHA256SUMS` manifest. Both binaries link
  only to system libraries. The native `just install` build
  remains available for a machine-specific build.

## 0.5.0 — 2026-12-22

The fourth tagged release — the secrets release. A secret lives in
the OS keychain behind a `secret` verb family and reaches a process,
a preset or a hook through one `secrets` list, read fresh on every
attempt; the environment chain gains a file `prefix`, a name
whitelist and a prefix cut; and the client gets a face of its own —
a theme roster with light and dark modes, a settings file with its
own page, a log page, and a report to a Herdr pane. The daemon's
dependency gate learns to speak, to count a degraded dependency as
ready, and to stay out of an in-place restart's way; processes can
declare each other exclusive with `conflict_with`; banners wear a
time zone; and a screen clear no longer has to cost the scrollback.

### Breaking changes

- The process and preset key `watchs` is renamed `watches`. The old
  spelling still reads, as an alias; both spellings in one mapping
  are a duplicate field error. Only `watches` is written back.
- An `env_files` entry table now refuses unknown keys: a typo in
  `optional` or `prefix` fails the parse, naming the key and the
  line, where it was silently ignored before. A table without
  `path`, or an entry of neither shape, refuses too.
- `POST /pin` answers 409 where it used to report success. A
  process mid-walk refuses before anything is declared (`app is
  swapping to b — ask again when the walk lands`), and a swap whose
  `on_restart` hook fails answers `pin failed: …` instead of
  streaming a success frame.
- `status` and the streamed verb trees mark a deduped row with a `↩`
  suffix on its name. The old `· (deduped)` and `↪ … (already drawn)`
  dialects are gone; output parsers must move.
- `last_death.reason` can read `deps-failed`; a client that does not
  know the word fails that summary.
- The TUI retires two keys: `D` (the log modal — the log is a page
  now) and `t` (the theme dialog — themes are edited on the setting
  page).

### Secrets

- `necroproc secret` is a new verb family, local to the machine: no
  daemon, no socket, no state file. `create NAME` takes the value
  from a hidden terminal prompt (typed once; the buffer is wiped
  when the command ends) or from a pipe, read to EOF. An existing
  name asks before an overwrite at a terminal and needs `--force`
  from a pipe; `--restart` then batch-restarts the living processes
  that read the secret, after the daemon is asked who they are.
  `delete`, `list`, `export`, `import` and `migrate` complete the
  family.
- The store is one versioned JSON credential in the OS keychain —
  the login Keychain on macOS, the Secret Service on Linux — with a
  64 KiB ceiling and a per-user file lock around every write. Values
  ride in zeroizing buffers and never appear in a log, an error or a
  wire frame. `secret migrate` folds the entries of an older layout
  into the vault.
- `secrets` is a new list on processes, presets and the `pre_spawn`
  and `before_init` hook entries: `{ name, env }` pairs. The value
  is read from the keychain at every raise, as the last stroke of
  the environment chain, so a rotated value is picked up without a
  restart of the daemon. A missing secret refuses the raise and the
  banner names it. A hook reads only its own secrets — and only
  those two hook lists take any: `on_restart`, `on_healthy` and the
  teardown hooks refuse the key at load.
- `secret export` writes the chosen secrets as plaintext vault
  JSON: bare, it opens a picker; `--export NAME...` skips it.
  `secret import` reads stdin or `--file`, validates the whole
  document, then merges once under the lock — `--force` replaces
  without asking (required from a pipe), `--restart` restarts the
  readers of what changed.
- On macOS, device owner authentication (Touch ID or the system
  password) guards every secret overwrite and export, and every
  daemon restart of a process that consumes a secret: a config
  apply, a manual restart, a revive, a preset swap. The prompt is
  decided from the declared references, never by reading the vault;
  an operation that touches no secret consumer stays silent, and a
  mixed batch asks once.

### Config

- An `env_files` entry can take a `prefix`: `{ path, optional,
  prefix }`. Every variable the file defines joins the environment
  as the prefix plus its own name, and under no other; the prefix is
  literal.
- `env_whitelist` is a new list on processes, presets and every hook
  list: regular expressions a delivered name must match whole. The
  gate sits between the env files and the `env` map — a bequeathed
  name, a name the same-level `env` map declares, or a secret rides
  past it. Absent or null means no gate; `[]` delivers nothing.
  Process and preset lists are a union.
- `strip_env_prefixes` cuts a prefix off a delivered name: the
  longest listed prefix the name begins with comes off, once. Names
  the same-level `env` maps declare stand whole, and the whitelist
  reads the name before the cut.
- `conflict_with` declares a process or preset exclusive with
  others; one declaration blocks both start orders. New starts and
  preset swaps refuse with 409 (`conflict_with: api (prod) blocked
  by local, proxy`). `?force=true` skips the guard for that one
  request; a running coexistence is never rechecked.
- `screen.clear_on_start` (process and preset, default `false`)
  moves the visible output into scrollback before every spawn
  banner instead of erasing it. `screen.preserve_scrollback`
  (default `false`, independent) does the same for the child's own
  full screen clears, and drops its scrollback erase on the primary
  screen.
- `server.timezone` names an IANA zone for the daemon's screen
  banners; the stamps read RFC 3339 at second precision. The default
  is UTC; an unknown zone refuses.
- `on_restart` and `on_healthy` are new preset-owned hook lists.
  `on_restart` runs on the incoming instruction before anything is
  retired and streams both channels to the screen; a hook that
  fails, exits non-zero or times out refuses the whole restart and
  the old child stays. `on_healthy` runs once per attempt at the
  first ready landing, without holding the state.
- `deferred` syncs through `config apply`: a change to the flag
  alone restarts nothing and takes effect at the next gate decision.
  An edit to `conflict_with`, `screen`, `server.timezone`, the two
  hook lists, or a hook's `secrets`, `env_whitelist` or
  `strip_env_prefixes` is a sync in the same way.
- `[ui.theme]` joins the yaml's `[ui]` — `light` and `dark` naming
  a theme, `default` picking `light`, `dark` or `system` — as the
  legacy seat; the client's settings file (under The TUI) is the
  live one.
- `[integration.herdr]` and `[integration.herdr.app]`, each with an
  `enabled` switch (default off; a root-only section), turn on the
  TUI's report to a Herdr pane or a Herdr App core: one rollup —
  `idle`, `working` (anything in flight, a background operation
  included) or `blocked` (a crashed or `deps-failed` process).

### The wire

- `GET /secrets/{name}/references` answers who reads a secret: flat
  `{ process, preset, state }` rows, the state read at query time.
  An unknown name answers an empty list, never a refusal.
- `POST /secrets/{name}/approve` grants a single-use token for a
  secret's living readers; `POST /secrets/{name}/restart` takes it
  as the body and answers the restart batch's receipt. The value
  never crosses the socket.
- Every refused dependency gate leaves exactly one line on the
  process's own screen: `stopped #N (deps-failed)` when an attempt
  died for it, `spawn #M (reason) refused (landing)` when none did.
- The dependency gate counts a dependency ready when its attempt is
  live — `alive` or `degraded`, by either cause — instead of asking
  for its health; a still-rising dependency is bounded by a 30 s
  timeout. The gate rides the closure voices alone: `spawn`,
  `respawn`, a preset swap and a drifted config apply re-kick a
  crashed or held dependency and wait for it, while a manual
  restart, a revive, a file-change restart and an apply's execution
  change start at once and land `degraded deps` over a dead one.
- A retry refused with a live child in its frame lands back on
  `degraded deps` — same pid, uptime unbroken — instead of the
  `deps-failed` hold.
- `describe` lists a process's and a preset's secret names.
- The committed `necroproc.schema.json` speaks every field this
  release adds, and lists `watchs` and `env_filters` as deprecated
  aliases.

### The CLI

- `necroproc secret create`, `delete`, `list`, `migrate`, `export`
  and `import` (see Secrets).
- `--setting PATH` (or `NECROPROC_SETTING`) points the client at a
  settings file; the default is `necroproc-setting.toml` beside the
  resolved config.
- `status` marks a deduped row `name ↩`; the progress tree freezes
  `name ↩` too, and names an unknown process in words.
- `config verify` warns while the yaml still carries a `[ui]`
  section and no settings file exists.

### The TUI

- Four pages: `1` dashboard, `2` monitor, `3` log, `4` setting;
  `H` / `L` cycle them. The log is a page, not a modal —
  severity-styled rows, live at the tail, `↑/↓` and PgUp/PgDn to
  walk back, `G` to return. A filter strip of four boxes (Debug,
  Info, Warning, Error) rides above it: `←/→` walk, `space` toggles,
  a click does both. The view filters; the ring stays whole.
- The client owns a settings file, `necroproc-setting.toml`, beside
  the config: `glyphs`, `ring_capacity`, `skip_intro` and a
  `[theme]` table. Its presence is the whole switch — while it
  exists the yaml's `[ui]` is ignored, and a boot that finds a yaml
  `[ui]` and no file offers the migration after the first paint.
  The full window watches the file and applies each field live,
  with no dialog; a bad edit keeps the last good face and names the
  error in the footer. Flags and environment variables still win
  over it.
- The setting page edits that file: `↑/↓` select, `space`
  interact, `r` reset, `enter` save. A theme row opens a selector
  pane to the right whose walked option is previewed over the whole
  frame; `←` or `h` closes it. The mode row picks light, dark or
  system.
- Themes: nine per mode, `dracula` and `dracula-light` at their
  heads. `0` and the corner icon flip the mode and write the file
  directly — a first flip from a yaml `[ui]` carries the resolved
  values into the new file. `system` follows the machine's
  appearance, read once at boot.
- `s` locks the window: the shutdown page drains the living tree as
  each process rests, every key is dead but ctrl-c, and the window
  closes when the last one rests.
- With the Herdr integration enabled the TUI reports its rollup to
  the pane it runs in (through the `herdr` CLI) and to a Herdr App
  core (OSC 7501 on stdout), and releases the pane on quit.

### Under the hood

- One dependency gate: the second, unreached copy under the forest
  is gone, with its poller.
- Approval and the conflict check project the incoming edges over
  the live forest, so a dependency the request itself retires no
  longer blocks it.
- A bounded VT filter rewrites a child's screen clears before they
  are parsed, when `screen.preserve_scrollback` is on.
- The stop path writes Ctrl-C (`0x03`) to the retiring attempt's
  PTY master, as a terminal does; a failed write logs a warning and
  sends no substitute signal.
- New dependencies: `keyring-core` with the platform stores,
  `objc2-local-authentication`, `dialoguer`, `zeroize`, `regex`,
  `dark-light` and `toml`.
- The dev container gains a Secret Service (`just keyring-unlock`
  rebuilds its bus and keyring), and its cargo and rustup homes
  move under the repository's `.cache/` — recreate the container
  once (`docker rm -f necroproc-dev`, then `just dev`).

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
