# Architecture

How necroproc works. The one-sentence model: a daemon owns children and
their pseudo-terminals; clients are views that render the daemon's facts.
Everything else is this model applied relentlessly.

## The module map

Mono-crate, folders as modules, one `lib.rs` so the bins and `tests/` import
the crate; `main.rs` is a thin clap dispatcher (client verbs / `daemon` /
`schema` — bare `necroproc` IS the TUI). Layers, bottom-up, no cycles:

```
util · entity → error → config + schema + wire → supervisor → server → daemon
                                      client side: wire/util → rpc → cli · tui
```

- `util/` — the bottom. Paths (XDG config dir, the `~/.necroproc` runtime
  layout), time (ISO-8601 via `jiff`), logging plumbing, signal wrappers
  (the crate's only `libc` call sites). Never imports upward.
- `entity/` — structures, no registry: name newtypes (`ProcessName`,
  `PresetName`), `State`, `ProcessInstruction`, `CrashReason`,
  `ProcessMetadata` (below), `ProcessHandle` (+ its `Drop` teardown), the
  pump's termination ticket.
- `error/` — snafu enums per area (config / spawn / daemon / client / tui /
  forest). necroproc's own errors are snafu-only; `anyhow` appears solely as
  an opaque source carrier for `portable-pty`'s un-re-exported error type.
- `config/` — raw YAML DTOs (serde + schemars), the composer (the
  `includes:` walk: per-file anchoring, include-once by canonical path,
  workspace validation, the qualified name→file map), normalize into entity
  instructions, env resolution (`${VAR}` in values, env files, dotenvy),
  envy layering of `NECROPROC_*` over `[server]`, validation (dependency
  targets across the composition; cyclic dependencies are allowed and
  marked on the union graph, while cycles containing any `deferred: true`
  process are refused at normalize time). `necroproc.schema.json` is
  generated from these DTOs. The schema marks two accepted list aliases
  as deprecated: `watchs` for `watches` on processes and presets, and
  `env_filters` for `env_whitelist` on processes, presets and hooks.
  Using both spellings in one mapping is a duplicate field error.
  Beside the daemon's yaml lives the
  client's own settings file (`config/setting.rs`): the `[ui]`
  section's fields transplanted whole into their own TOML document
  (`necroproc-setting.toml` — the same field names, the same DTO),
  the setting page's write target — the page the file's front door
  (the draft edited in place, the save writing the file whole, the
  ear taking the rest). The setting
  path rides the config path's own resolution — the `--setting`
  flag forces outright, `NECROPROC_SETTING` names the file beneath
  it, the config's sibling the inference (both files live in the
  same directory). The DETECTION LAW: the file's presence is the
  whole switch — present, it owns the client's whole face and the
  yaml's `[ui]` moves nothing (no per-field merging, ever; its
  missing fields read their defaults, and a present-but-unparsable
  file warns once and reads defaults — a cosmetic preference never
  fails a client); absent, the yaml's `[ui]` still speaks the
  legacy read. The migration prompt: a boot whose yaml carries the
  section while the file is absent asks after the first paint —
  confirming writes the file (the yaml keeps its dead weight, byte
  for byte) and the offer stands until the file exists — and the
  file's own ear answers a hand-made file the same way: the prompt
  retires the moment the file exists. The file is LIVE under the
  TUI (`tui/setting_watch.rs`): the resolved setting path watched
  for the window's life, every settled edit re-read from disk and
  applied per field with no confirmation and no pending — the theme
  through the palette's machinery (the mode re-resolved through the
  source chain, the session's picks cleared: the file is the truth
  the moment it changes), the glyphs and the ring capacity through
  their chains (the remembered flag and the env above them), the
  intro skip a boot-only knob; an unparsable file speaks the
  footer's note and the session keeps its last-good face (the ear
  stays alive — the fixing edit applies when it settles), a removal
  the same note. The CLI verbs watch nothing — each invocation
  reads fresh. The daemon never reads the file, never validates it,
  never interprets it as configuration. The daemon watches composed
  config members, server env files and explicit `seals` paths. A
  sibling settings edit creates no pending configuration.
- `wire/` — the HTTP DTOs shared by both sides: requests, responses, the
  SSE event names and payloads (`wire::sse`). Sits just above `entity` so
  server and rpc never import each other.
- `supervisor/` — the horde's keeper: `grimoire` (the registry + pin set +
  prune cascade + world geometry), `forest` (dependency closure, the
  topological plan the populate phase walks, the health gates, pin
  validation), `spawn` (env-resolution call, PTY open,
  separator banners), `pty_alloc` (the PTY open behind a
  transient-failure retry — the platform's pty table flinches under
  load (`ENXIO`, fork pressure's `EAGAIN`/`ENOMEM`), and a raise that
  dies there never began, so the ask repeats before the first banner
  paints; real refusals surface at once), `hooks` (the liturgies'
  runner — the
  preset's `pre_spawn` walk before every raise and its `postmortem`
  walk after every witnessed death; `on_restart` gates commanded
  restarts and `on_healthy` runs when an attempt first becomes ready;
  plain-pipe hook execution between
  the separators, the env-bequest contract),
  `pump` (the per-attempt screen writer thread),
  `watcher` (the per-process watchdog: the command marks' drains —
  the kill, the one walk's restart/swap/retry voices, the raise —
  plus the death poll and the kill ladders), `progress` (the verb progress streams'
  emitter: one broadcast channel per operation, a walk clone writing
  each stage as it passes the seam — the grimoire's validation, the
  forest's dep gates, the spawn's pre-spawn liturgy and attempt
  window, the watcher's kill ladder — and the terminal carrying the
  verb's own reply; `None` is the plain POST face, byte for byte
  yesterday), `stats` (the daemon-wide telemetry sampler: ONE task, a
  2-second tick, refreshing exactly the live children in its private
  `sysinfo` table and marking the grimoire's `StatsFrame` watch —
  cpu% is an interval average, so sampling happens on a cadence, never
  inside a read handler; the frame is the horde's own facts — cpu,
  memory, disk — the machine-wide link carrying no per-process
  public API and the frame speaking nothing for it; if table initialization
  fails, the sampler warns once and retries every two seconds without
  publishing a frame; no watchdog — the sampling loop is infallible, its
  `JoinHandle` observed, its staleness client-visible through
  `sampled_at_ms`).
- `server/` — the axum router over the UDS listener: REST handlers, SSE
  streams (`/sse/output`, `/sse/events`, `/sse/stats`, `/sse/operations`
  — the sampler's latest-value telemetry, the operations registry's
  feed), the output tape beside them (`/stream/{name}/output` — the
  same bytes as `/sse/output`, raw octet, no base64, one quiet-window
  lag law over both faces), the resize seat — and the control verbs'
  two faces: the plain
  POST's JSON reply and, under `Accept: text/event-stream`, the walk's
  progress stream (the walk task owns the emitter, the relay renders the
  frames, the terminal ends the body). The batch rite's streamed face
  tracks the walks it kicked (the corpse rites as tasks, the flipped
  holds settled on their state watches — the cascades' emitters ride the
  command through the grimoire's per-name slot); the single restart's
  streamed face follows its hold's cascade the same way, the rite's
  walk riding the emitter parameter. Every streamed face registers into
  the operations registry after its verb's validation passes, handing
  the registry a second receiver on the emitter's channel — the tap:
  the entry carries the id, the kind, the affected set, the latest
  stage, and the registration's stamp, every stage forwards onto the
  feed, and the terminal concludes — broadcast once, the entry gone,
  the issuer's own face unchanged byte for byte. The registry is
  exclusive to the progress faces: a verb registers on the face that
  broadcasts `WalkProgress`, the verbs without one reply directly
  exactly as always.
- `daemon/` — boot: config load, socket bind, auto-summon re-exec (a client
  finding no daemon re-executes `necroproc daemon` detached), signals,
  graceful shutdown — and the config watcher (`daemon/config_watch.rs`):
  the daemon watches its resolved config path; every settled edit lands
  as THE pending config (last one wins; a broken file is a pending
  ERROR, verbatim) and announces `ConfigChanged` on the lifecycle hub.
  THE TWO WATCHES, named apart: the daemon's is pending-then-apply
  (a settled edit waits for the acknowledge), and it never gains the
  client's setting file — the TUI's own watch over that file
  (`tui/setting_watch.rs`, beside the config module's prose) is the
  auto-apply ear, no confirmation, no daemon involvement.
  The boot also raises the stats sampler beside the server (one
  task, boot to shutdown).
  The per-process watchables live in `supervisor/file_watch.rs`:
  one watcher task per HANDLE —
  the supervision
  family's shape, spawned at `materialize` beside the child watchdog
  thread and self-retiring on `Banished` like the healthcheck
  probes do (every death path lands there; no abort lever exists to
  forget) — watching every `env_files` entry the process declares at
  its RESOLVED form (a relative path anchored under the `PWD` the
  chain holds at the entry's position — the declared `cwd`'s
  resolution, else the config's own
  directory; an absolute or `~` path as written) plus its `watches`
  lists (process-level ⊕ the
  SELECTED preset's; a preset swap's selection move re-targets the
  watcher) and re-deriving the set whenever the apply
  syncs the view (the metadata's watch generation tick) or the
  selection moves. A `watches` path that is a DIRECTORY is watched
  WHOLE — one recursive kernel request, every file under it at any
  depth — its digest the whole subtree's fold; every RELATIVE
  `watches` entry — file or directory alike — anchors against the
  process's effective `cwd` (the declared resolution, else the
  chain's `PWD` — 121's fallback). The same walk resolves `seals`
  against the process environment for every preset. Only the daemon's
  config watcher follows these paths, even while the process is idle.
  The kernel's
  overflow word — the Rescan notice that carries no path — is
  answered by looking at the disk: every entry re-read, the first
  warranting change restarting once. A settled
  change classifies by the restart classification per family — a file feeding the
  selected preset
  of a RUNNING process restarts in place under the `file-change`
  voice (detached; the fresh attempt re-reads at raise), anything
  else is a note.
- `rpc/` — the client transport: reqwest over `unix_socket`, JSON calls with
  per-call timeouts, hand-rolled SSE parsing (head + `data:` frames), and the
  connect ritual's two guards — the summon pre-flight (the config judged by
  the boot pipeline before anything execs) and the boot-death watch
  (`try_wait` per retry tick, one final probe before declaring the death).
  The ritual's probe parses the daemon's self-named version off the same
  `/health` answer and the client compares it against its own: any
  divergence — a different version, or none named (UNKNOWN is divergence)
  — gets a face, never a gate. The CLI verbs print a yellow warning
  teaching the remedy as two commands (`shutdown`, then the current
  command again — the socket-selecting `--config` inlined when one was
  passed) and proceed; the TUI opens a boot dialog whose `restart` shuts
  the stale daemon down and re-initializes the client (the fresh summon
  launches the upgraded binary, so the re-init lands matched) and whose
  `cancel` ignores the warning. `shutdown` is the one verb that never
  warns — the warning never gates its own remedy. The check runs at
  boot only, never mid-session.
- `cli/` — the verbs plus themed output (`anstyle` semantic roles adapted to
  the terminal by `anstream` — honors `NO_COLOR`/`CLICOLOR`/`TERM=dumb`,
  strips codes when piped). `glyphs.rs` is the themed chrome — two
  columns (ASCII default, Nerd Font behind `--nerd-font`) over the pin
  marker and the spinners: one rolled face
  (`throb::roll`, std-seeded, no dependency) per walk, the nerd column
  offering three themed fill-and-drain arcs where ASCII offers the one
  plain cycle — every face spinning cyan while it turns (the
  unification law: one pending color for every face), and each face
  carrying its own terminal pair — the glyphs a concluded walk swaps
  in place, success green and failure red, never leaving. The
  LIFECYCLE glyphs are themeless — a static set every column and
  surface speaks (`●` alive/degraded, `◉` crashed/deps-failed, `○`
  banished, `◌` idle; the in-flight states throb `○`↔`◉` where a
  surface animates and rest on `○` where it doesn't), each glyph
  bold in styled output, retaining any dim effect and
  riding its state word's class color (glyph and word agree — the
  crashed law), and the error prefix follows crashed to `◉`.
  `progress.rs` is the streamed verbs' progress
  face: plain dim lines under a pipe; on a terminal the walk's tree on
  stderr — one throbber per validated target (nested per the dep edges
  among them), the dependency closure beneath as static rows fed by the
  lifecycle hub. A repeat is a frozen `name ↩` row; the bar or first
  live row keeps the facts. An unknown dependency reads
  `name · unknown process`. The stages annotate every bar together.
  The connection throbber uses the walk's spinner. `indicatif` renders
  the plan on stderr, mirroring the TUI dialog. The `secret` verbs keep the
  OS keychain behind local faces — the store installed at the verb's
  head, the value never on the wire — with the update's one
  daemon-bound tail: an overwrite probes the daemon (no summon), asks
  it who reads the secret, and offers the batch restart (the excluded
  rests filtered at query time, one walk per process, the walks
  failing fast on the rolled face). The `secrets.rs` module beside
  the server's handlers is the describe law again: a pure walk over
  the CURRENT config plus the grimoire's states, the route its thin
  JSON face.
  On macOS with an unsealed configuration the daemon uses a fresh LocalAuthentication context with
  `deviceOwnerAuthentication` once per pin, preset swap, manual restart,
  batch revive or configuration apply that can consume secrets or
  start a process with a nonempty `seals` list.
  It checks references on the incoming process, `pre_spawn` and any
  `before_init` hooks that will run, without opening the vault.
  Config validation rejects nonempty `secrets` on `on_restart`,
  `on_healthy`, `postmortem` and `post_cleanup` so these hooks never
  trigger a later vault prompt.
  Dependencies that may start count; live dependencies merely observed
  do not. A mixed batch gets one prompt before any target changes.
  Secret-free plans still undergo the same validation. Touch
  ID and password entry stay with macOS. The daemon snapshots the
  targets and their selections, releases supervisor locks, asks the
  owner, then checks the plan again before any hook or process change.
  Refusal, unavailable UI, and stale approval stop the operation.
  Boot, watchdog recovery, unsealed sync-only applies and the daemon's own
  `watches` or `env_files` events skip authentication. File restarts
  still run `on_restart`.

  `config seal` uses the same owner policy. The daemon refuses a pending
  change or error before opening the dialog. A seal covers pins, preset
  swaps, manual restarts and revives. Secret export and overwrite still
  require approval, and the Keychain retains its own access controls.
  Every sealed apply asks once, including an empty diff. `config unseal`
  removes the grant without a dialog. A plan relying on a withdrawn
  grant fails its commit check.

  The CLI asks locally before overwriting a secret without restarts.
  With restarts the daemon approves the overwrite and its reader batch
  together, before the CLI stores the value. A short-lived, single-use
  ticket ties the subsequent restart to that plan. This policy governs
  necroproc operations; login Keychain access controls still govern
  other readers.
- `secret/` — macOS login Keychain and Linux Secret Service each hold
  one credential per namespace under service `necroproc.vault`. The account
  is `default:<namespace>`, including `default:default`. Each version 2
  document has a top-level `namespace` and a flat `secrets` map. A mismatch
  between account and document refuses the read. The same name can hold different
  values in different namespaces. `secret create` and `secret delete`
  accept `-n NAME` (`--namespace NAME`), defaulting to `default`.
  The first create opens the namespace. Deleting the last entry removes
  a non-default account. An empty `default` account stays in place to
  prevent legacy credentials from resurfacing.
  `secret list` sorts the displayed names: bare in `default`, otherwise
  `namespace/name`. This spelling is for display only. Use `-n` to select
  a namespace, even when the name itself contains a slash.
  Each namespace has its own 64 KiB limit for the encoded document, including
  escaping. An oversized update fails before the store is touched.
  Writers serialize per OS user, read again under the lock and update
  the credential in place to preserve access controls. An overwrite
  fails if the value changed during confirmation. The lock file holds
  no data.

  A reference such as `{name: db, namespace: prod, env: DB_PASS}` selects
  one exact pair. Omitting `namespace` selects `default`. Each process
  attempt reads each referenced namespace once before birth hooks.
  Each hook independently reads each namespace it declares once.
  A snapshot spanning several accounts can observe separate write times.
  Without references there is no read. A rotation during a hook can
  reach a later hook while the process still gets its original snapshot.
  The daemon keeps only the store handle between attempts. `secret list`
  reads every namespace. Keychain can prompt separately per account. The OS
  controls prompts and **Always Allow** for the executable; that choice
  never approves a restart.

  The raw JSON, decoded values and serialization buffer are wiped on
  drop. Only requested values survive validation, through injection
  into the command. This cannot wipe copies made by the OS, parser,
  command builder or child. Children can disclose their environment
  through their own output.

  **Migration:** Stop older writers and upgrade the daemon first.
  Version 1 vaults and import files place every name in `default`.
  Reading or exporting a version 1 vault leaves it unchanged. The first
  write to `default` stores version 2 at `default:default`, reads it back
  and compares the full result before removing the old `default` account.
  Writes elsewhere leave version 1 alone. Older binaries cannot read
  the new accounts. Only `default` can fall back to version 1 or legacy
  entries, and only when the newer credential is absent.

  For legacy credentials (one account per secret, all in `default`),
  run `necroproc secret migrate`. With no vault, the command reads all
  `necroproc` accounts (each may prompt), writes once, reads back and
  compares the entire result. It immediately removes verified matching
  originals. Older binaries lose access; downgrading does not restore
  them. No legacy entries is a successful no-op. A failed write or
  verification leaves originals intact; the vault may already be active.
  Check access and retry. With a vault, migration only retries cleanup,
  reporting unmatched or undeletable names without importing them.

  Only confirmed default vault absence permits legacy reads or deletes.
  A missing name, access denial, invalid data or unknown version never
  triggers fallback. On a legacy installation, interactive `secret create`
  in `default` offers migration before asking for a value or confirmation.
  For migration, overwrite and restart, type `y` or `n` (or `yes` or
  `no`) and press Enter. Enter alone means no. Declining migration
  stops creation. Piped input requires explicit migration
  first, even with `--force`. Fresh installations create a vault directly.

  **Transferring secrets.** `necroproc secret export` asks for a namespace
  when more than one exists. `-n NAME` (`--namespace NAME`) skips that
  question. Discovery uses account metadata. The picker reads only the
  selected namespace and shows its sorted names on stderr, all unchecked.
  Both lists show seven rows per page. Type to filter by case-insensitive
  substring and use Up and Down to move. In the secrets list, Space
  toggles a name, Right selects exactly the matching names and Left
  clears the selection.
  Enter confirms.
  Escape, an empty selection or an empty store produces no JSON.
  The command reads the selected values again after confirmation.

  `necroproc secret export --export API_KEY TOKEN` skips the picker
  and never reads stdin. Use this form when stdin or stderr is not a
  terminal. You can repeat `--export`; each exact name appears once.
  Positional names also work. Explicit names select `default` unless
  `-n` specifies another namespace. Without a terminal you must give
  names even with `-n`. Both forms write one **plaintext** UTF-8
  document to stdout. Protect any saved copy. One name uses the same
  format as several:

  ```json
  {"version":2,"namespace":"prod","secrets":{"API_KEY":"example","TOKEN":"sample"}}
  ```

  On macOS each export asks for Touch ID or the system password once,
  before reading values. Keychain can ask separately. Export reads
  legacy entries without migrating them. A missing name or denied
  request produces no JSON.

  Pipe JSON to `necroproc secret import` or use `necroproc secret import
  --file secrets.json` to keep the terminal available for prompts.
  Values retain all newlines. Input is limited to 512 KiB; the encoded
  merged vault must fit in 64 KiB. Each import or export covers exactly
  one namespace. Import takes its destination from the document. A nested
  namespace map or multiple documents are invalid. The namespace and
  secret names must be nonempty and free of control characters. Duplicate
  names refuse the entire import.

  Stop older writers first. After validation, import into `default`
  automatically migrates a legacy-only store and removes verified
  originals, even with piped input. This migration stands if an
  overwrite is declined. An existing vault takes precedence.
  Confirm each replacement or pass `--force` (required for piped
  overwrites). macOS still requires owner approval. The CLI rechecks
  every imported name before one write, preserving unrelated entries.
  `--restart` restarts active readers of replaced names once per
  process. Without it, a terminal offers the restart and a pipe skips it.
- `tui/` — the ratatui scrying glass, one responsibility per file: `mod.rs` is
  the thin face (the tour, the `run`/`run_tree`/`run_tabular` entries — the two-stage
  boot: the
  alternate screen rises first, the splash holds while the connect
  and the monitor's raise run underneath, and a failed ritual yields
  the splash and restores the shell before the error reads — the
  resize-seat ritual),
  `splash.rs` the boot stage (the first paint: `necro☠proc` in the
  user's own block-glyph sculpt — eight rows, 53 columns, composed
  once per session from an ASCII token table, no pasted glyphs —
  standing BARE on the glass, centered, no border of any kind, every
  inked cell bold; each word shades through its own fixed ramp —
  light purple falling to slate for `necro`, aged bone for the
  skull, grey for `proc` — one shade a row and a hand-approved grain
  over it: four buckets of nine drawn off the row's shade by a hash
  of the cell's coordinates, the lighter grain floating up the band,
  the darker sinking down it, the speckle frozen and pinned cell for
  cell by the tests; the splash is still but for the boot line's
  throbber and the word's own TV de-sync — a pure schedule of the
  frame tick (no RNG, no state: every boot plays the same tears)
  slips a band of one or two adjacent rows one cell left or right
  for one 100ms frame, the band wearing plain, magenta, cyan, or
  negative — Dracula's pink and cyan tinting the cells' own shades,
  the negative reading the word's ramp upside down — the word
  standing whole again between tears: the first tear guaranteed
  500ms in, a quarter of the ticks after that, the dwell three
  seconds so the opening act (seven tears, all four filters) plays
  inside it; the whole
  screen behind the word washed in one dark purple-grey backdrop
  const; one row of air below the word, centered, the boot line — the
  session's own throbber (the crate's rule: the face rolled once per
  walk, one pulse per the shared `throb::STEP` even though the
  splash's frames run faster) beside `Making local development
  awesome again...`, and
  one row of air above the word, centered, the subtitle
  (`The terminal process manager`); THE
  LAW: the splash delays nothing — dismissing only when the dwell
  has elapsed AND the snapshot landed, a dead daemon yielding it at
  once — and the stage has TWO FACES: with the intro skipped
  (`--skip-intro` / `ui.skip_intro`) the first paint is the page
  wash alone, one draw, the boot awaited with no frame beat, no
  dwell read, no face rolled, the failure gate the same door),
  `theme.rs` the palette — the one home for every color the
  interface speaks: consumers name ROLES (the page wash, the panel
  floor, the alive green) and the module alone decides what each
  looks like, so a re-theme revises one file — the roles live on a
  RUNTIME palette behind the same names, resolved at boot from the
  client's layered theme read (the setting
  file detected owns it, the yaml's `ui.theme` the legacy read
  beneath; the boot's
  mode resolved through the source chain — the
  `NECROPROC_THEME_DEFAULT` env first, then the read's `default`
  leaf, `system` asking the operating system's
  appearance once through the `dark-light` crate, dark the chain's
  fallback; the machine's ask lands beside the snapshot, the
  session's starting STATE — two pinned modes,
  light and dark, each with its own roster of named palettes, and
  the system state, the mode FOLLOWING the operating system's
  appearance instead of pinning one (its carried answer adopted at
  the state's entry; its entries a boot whose source leaf reads
  `system`, the setting page's radio choice, and the live ear's
  re-resolve of a hot `theme.default: system`; the strip's corner
  wears the state's own mark `𝐀` while it stands, a manual flip
  leaving it to the displayed mode's opposite — the state
  re-entered only through its three doors) —
  the curated cuts data-homed in `theme/palettes.rs` beside the
  laws, the launch pair the dark seat `dracula` and the family's
  light cut `dracula-light` leading and the Ghostty families
  following (gruvbox, nord, tokyo-night, catppuccin, kanagawa,
  rose-pine, everforest, one, flexoki, github — each cut from its
  family's published theme, the terminal wearing the same family's
  theme completing the pairing); an absent section or a name off
  the roster
  reads the mode's default — a cosmetic preference never fails a
  boot; a yaml config apply mid-session re-themes nothing, but the
  setting file's live ear re-resolves the whole read on a settled
  edit (the file the one mid-session voice from disk; the mode's
  chain re-run, `system` re-asking the machine) — the session's
  palette movers are the setting
  page's theme fields (a stepped palette previewing in the WHOLE
  FRAME while the cursor stands on the row — one breath per frame,
  restored at the departure — and, while the field's selector pane
  stands, the WALKED OPTION speaking in the frame's breath; the
  value landing only through the pick and the save), the radio
  fields (the glyph face, both palettes, the mode — each opening
  its selector pane on space: a section right of config, the `│`
  bar in the dim face between, the options the selectable list with
  the walked option's yellow gutter and the current choice's filled
  disk, the first option anchored to the field's own row; the pick
  stamps the draft, the mode's pick the live move through the
  session's doors with the leaf stamped behind it; `←`/`h` close the
  standing pane unlanded, `→`/`l` on a radio field's row open it
  (the focus moving right on the open), `esc` closes unlanded), the
  mode flip
  (the strip's corner glyph — the sun while light, the moon while
  dark, the state's own mark while following — its click and the
  `0` key the same toggle; the move PERSISTS: the leaf written into
  the setting file directly, no glass — the file's truth restated
  whole with the leaf stamped, or the winners' document
  materializing when no file stands (the first flip on a bare boot
  borns the file), a present-but-unparsable file declining the
  write; the other
  mode's theme re-resolves from the boot snapshot or its default,
  the session's own picks remembered per mode), and the file's
  stroke (the snapshot swapped whole, the session's picks cleared —
  the file overrides the session's flips at that instant; a flip's
  own write echoes through the ear and lands the same state,
  idempotent) — the
  brand voice a
  named role beside the ramp it steps from, the corner blocks'
  inversion its one helper — the whole page
  washing in the active palette's backdrop, the sections (the output pane,
  the dashboard halves, the dialog glasses) recessing one shade
  darker onto the panel's floor, the stripes re-cut to the same
  family; the child-output converters (`glass_color`, the pane's cell
  mapping) are the one exception — translation, not taste,
  `monitor/swap.rs` the swap sweep — the pages' ONE animation: the
  chosen process changing sweeps the panel's body to the new
  process's screen — rows converting top → bottom, each row's colors
  washing OUT to the backdrop and the fresh row's colors washing IN
  from it (6ms a leg, the stagger starting the next row's wash as
  the previous fades in — a 19-row body flies ≈120ms, tachyonfx's
  lerps over the same buffer, fixed-seed rng so every pin is the
  session's own), the rules untouched; the CANVAS is the one body
  truth — the sweep's seed is the glass as the last quiet paint left
  it, every frame's draw paints the real fresh body, and the canvas
  stamps back over it (monotone alpha: a redraw burst cannot
  fast-forward the wash) — behind the newest front the truth is the
  glass's own: a row whose wash-in is done is RELEASED, the draw's
  live paint standing and the canvas following it (a delta the child
  printed mid-flight shows the frame it landed), rows still washing
  keeping their captured snapshot (the 4ms frame beat is a stored
  deadline in the driver, re-derived after each draw, one heal beat
  past the end so the fresh body paints in a world gone quiet); a
  second swap
  while one flies does NOT kill it — it STACKS a layer (the new
  front starts at the top row immediately, the glass converging to
  the newest body row by row), a tab flip or
  a resize drops the state whole, and a swap with nothing visibly
  changing (same name, unknown name, the boot aim, the menu's
  arrival) goes instant,
  `window.rs` the render loop (the GLOBAL arms — input, lifecycle,
  note, control verbs, the setting file's ear (its strokes: an
  apply lands per field with no dialog, a failure or a removal
  speaks the footer note and keeps the face) — ONE driver arm for the active screen — the
  goodbye page forcing the dashboard's arms while it stands — and
  the pager's slide tick (the flight's frame beat; the completion
  lands the ARRIVAL — the incoming driver re-syncs from the current
  summaries, the pager retiring — while the flight re-arms the tick
  per step); the shutdown settle composes the goodbye and breaks the
  loop through the farewell frame, the goodbye page the glass's last
  sight, the line landing on the ordinary terminal after the shell
  restores),
  `window/lifecycle.rs` handles lifecycle frames. A clean stream end
  closes a window that heard the shutdown announcement from elsewhere.
  Otherwise the arm retires and the window stays open.
  `shutdown.rs` the goodbye page — the lockdown glass the shutdown
  confirm or the daemon's announcement raises (the whole frame the page alone: the title in the
  rules' grammar, the throbber leading the walked sentence — the
  carousel's third tenant — and the tree's body below draining as
  the daemon lays the world to rest; every key and mouse event dead
  while it stands, ctrl-c alone keeping its reflex; a failed goodbye
  lifts the page),
  `bare.rs` the bare windows (`necroproc tree` and `necroproc
  tabular` — the dashboard's halves alone: no strip, no horde line,
  no rules, the body-only render over the whole glass minus one
  footer row (the tabular's columns through the dashboard's ONE
  `columns` law, including the 90-cell disk threshold), in the rules' own grammar (`─══ q quit · ↑/↓ scroll ·
  L logs ════════─` in the tree, `R revive` joining over corpses;
  the tabular's legs GATED — the select leg
  over a catalog, the menu leg over a cursor, the row verbs behind
  them (`space presets` leading the pair where the seated catalog
  holds a choice, `p pin`/`p unpin` by the
  bit, `r restart` uniform over the gate states) — the chrome dim, the
  legs the hint
  template's, every leg a click target); the reduced raise (the
  `/processes` snapshot and the lifecycle stream only — no panes,
  no output subscriptions, no aim, no resize seat — a bare
  client coexists with a running full TUI; the TABULAR boot grows
  the stats stream beside the raise, the stat columns' telemetry,
  the tree's stream born retired), the loop keeping the
  full window's bones (the redraw watcher, the tick, the lifecycle
  sync, the throb beat, the control verbs' settles) while the
  chrome-only arms drop — no note carousel, no config gate, no swap
  sweep, no freeze, no pages, a refusal speaking the RING ONLY —
  and the widget's own key table (`q`/ctrl-c quit, the arrows their
  kind's verb — the tree scrolls, the table walks the selection with
  19's wrap —, `enter` the tabular row's verb menu, `space` the
  walked row's presets chooser where the row's catalog holds two or
  more presets (the same glass, bound to the row's
  name, SEATED on the row), `p`/`r` the
  seated row's quick verbs (the same confirms, the walk quiet — the
  window is a Dashboard face), the wheel
  scrolling the content seated like unseated (the offset steps, the
  seat/focus untouched — the keys own the cursor: a wheel-drifted
  seat hops onto the nearest in-view row on the first arrow, the
  hover following the wheel's own cell), `R` the
  revive, `a`/`d` the config
  confirms —
  everything else swallowed; a modal up rides the shared remap
  whole, the verb menu having no way in the tree), the tabular
  table's full reactive mouse set riding the shared dispatch (the
  hover, the click's seat, the context menu — the body's geometry
  speaking the header-only bare law),
  `driver.rs` the screen drivers (the monitor's ring wake, beat,
  throb, and the swap sweep's frame beat; the dashboard's stats
  stream, beat, the tree rows' throb, and the ripple's and the
  leaver's frame beats
  — derived at the dashboard render's tail, one `now` serving
  sight, wash and beat
  — swapped by the
  active tab, the hidden side's futures never built, its state
  persisting the round-trip), `herdr.rs` the Herdr integration (the
  optional masquerade: the process summaries fold to Herdr's agent
  words, the change-only report and the summary token ride the
  pane's CLI detached, the quit releases — silent unless the config
  enables it AND the pane env speaks), `herdr_app.rs` the Herdr App
  door (the same rolled-up words spoken again as OSC 7501 into the
  terminal for herdr-core's App — the sibling flag opens it, the
  core terminal's env gates it, the write is one sequence to
  stdout, a mid-session gate shut says clear once, the exit says
  nothing — silent unless both its halves speak),
  `logs.rs` the log page — the world's third landing screen (`Tab::Logs`,
  the strip's `[3] log`, `3`/`H`/`L` riding the same ring): the ring's
  whole render site, the diary's seat moved here from the retired modal
  (the end-anchored offset, the seen/view ledger, the settle running in
  the render), the severity filter — four checkboxes on their own strip
  above the bordered body, the walked box underlined on the label's own
  cells (no characters move for the seat) and the pointer's box bold in
  the working cyan (the hover's voices riding beside the underline on
  coincide), space toggling, the mouse
  routing a click through the render-written rects (a click IS the
  space on the box it chose), the gate hiding rows at render (the
  record stays whole; TRACE riding Debug's box), the monitor's rule
  grammar carrying the title and the
  widget's own hints, the plain chrome footer,
  `setting.rs` the setting page — the world's fourth landing screen
  (`Tab::Setting`, the strip's `[4] setting`, `4`/`H`/`L` riding the
  same ring): the client's settings file on a face — the DRAFT
  (born from the file's values when the file exists, else the
  resolved winners; re-born at every arrival) editing the glyph
  face, the ring capacity (its own edit seat — digits and
  backspace, the close validated, a bad value keeping the
  last-good and speaking the footer note), the light and dark
  palettes, and the intro switch, the whole block centered both
  axes (the tree body's own law), the walked row's caret in the
  gutter, the hovered row wrapped in the cyan pair (the dialogs'
  own sight); the radio fields' selector panes right of config (the
  glyph face, both palettes, the mode — the `│` bar in the dim face
  between, the options the selectable list anchored to the field's
  own row, the pick stamping the draft, the mode's pick the live
  move, `→`/`l` the radio rows' open, `←`/`h` and `esc` the close);
  the
  theme fields breathing
  the stepped palette whole-frame while the cursor stands on the
  row, the walked option speaking while a theme field's pane
  stands; `enter` ALWAYS the save (the confirm glass carrying the
  draft's whole document, the write the page's only landing, the
  ear taking the rest), `r` the reset (the built-in defaults, the
  file and the session untouched); the retired theme dialog's
  successor — `t` maps nothing, the page speaks both families,
  `dashboard.rs` the landing screen's
  model and halves (the membership predicate, the root rule,
  the table's stats join on ratatui's own `Table` widget — the
  table's own width determines disk visibility on every render.
  `dashboard/workspace.rs` builds the table entries after filtering.
  The full and bare tables share this list for rows, cursor movement,
  hover, actions and hints. Fold state belongs to the dashboard driver.
  Below 90 cells the header and rows omit disk, reducing the base
  with one cell per gap to 75. Sampling and stats frames retain both
  counters. The surplus goes to name content, preset content, the
  gaps' second cell, the remainder to the name — content before
  air, the facts measured over the whole catalog so a scroll never
  reflows the header, `rows.rs` the table's pure row builders (the
  header, the stats join, the marks, the stripes) one fn for every
  caller that speaks the table's vocabulary —,
  `ripple.rs` a state change ripples its row: the paint's own sight
  diffs the summaries against the last-seen states (the first paint
  seeding silently, an arrival rippling on, a released name
  forgotten), a changed state rippling its row tinted toward the
  new state — the table's whole stripe from the middle out (the
  ring both ways), the tree's text only from its left edge (one
  front travelling rightward, the intensity falling as it goes) —
  the sketch's tent the integer law (the swell five frames to the
  600‰ peak, the tip falling 25‰ a cell, twenty-four painted
  frames on the 16ms beat, the stretch mapping the table's
  half-width and the tree's text extent to twenty sketch cells),
  the ripples stacking and the newest
  tent winning where tents share a column, the wash at the body
  renders' tails —,
  `leaver.rs` a row that leaves the tree is backspaced away: the
  sight inside the body render diffs the fresh named rows against
  the last paint's held list (the first paint seeding silently, a
  line off the glass leaving silently, the promoted block's
  separator dropping at once), a leaving line birthing a ghost —
  its last painted line frozen — whose text is
  erased from the right one cell every 5ms (the length the row's
  own, the frame the clock's, the paint that finds the ghost spent
  shutting the line so the row is never shown empty), the seated
  category's switch silent (no leaver born, none still flying
  surviving it) while a real departure under a seat still
  backspaces. The hold walks the old slots and records each ghost's
  index in the new list as it places the line. The strip and the
  line use that same index, scroll and vertical padding on each
  paint; the backspace skips cells outside the buffer.
  The selector's law: the gutter column leading with the keyboard
  selection's yellow `>`, the mouse hover's cyan `>` and row-end's
  `<` (hover winning the gutter when they coincide), the
  `PANEL_SELECT` backdrop retired — a selected row keeps its
  stripe —, the tree's
  centered block — its in-flight rows throbbing `○`↔`◉` on the
  driver's counter, the shared row face's own beat, `tree.rs` the
  ownership law over two named memberships — the dashboard's
  `Living` (the never-summoned and the laid-to-rest render nowhere)
  and the dialogs' `All` (the whole story: an `Idle` dep renders
  where the walk touches it, a corpse's restart still shows the
  corpse) — (the ledger counting member holds — an excluded
  referent counting nothing —, the roots the unreferenced beside
  the pinned, the walk nesting a single-referent child whole and
  stopping shallow at a pinned or held-by-many child, the shared
  owners with a member closure of their own promoting to the top
  level under the dim `shared` heading, the walked set the cycle
  defense). A reference wears a dim `↩` after the name, before the
  pin if present (`db ↩ * · alive`). The root or promoted block head
  stays clean even when a reference appears above it. A shared leaf
  without a block stays clean on its first row in display order.
  The tab strip,
  the per-half scroll, the table half's selection cursor, its click
  hit-test, the pointer's table hover riding the same hit-test, the
  net rule's gate on a running horde —, the halves' split
  DETERMINISTIC (explicit arithmetic — the tree the top floor-half,
  the catalog the rest — no solver ambiguity on an odd height: the
  geometry the render writes back is the geometry every frame
  speaks, the seat arithmetic never flickering; past 180 columns the
  panels leave the stack for three columns — sidebar · tree · table,
  left to right, each full height, one dim seam dividing tree from
  table (the sidebar's own retired — its panel runs seamless to the
  tree's edge, the rule's air the only chrome and the floor grown
  over the rule row and across the cell the tree still pays), the
  rest after the sidebar's budget split half
  tree / half table with the tree taking the floor and the table the
  odd cell — the recorded areas keeping the hover, the wheel, and
  the clicks exact across every face), the halves' rules
  speaking the house grammar with the titles riding bare (the
  grammar's
  `══ ` and ` ` their whole air — the word at column 4, the horde
  line's indent), the tree's ONE
  rule carrying the scroll needle in its tail slot (the bottom
  border retired, the needle winning over the `═` body at narrow
  widths) and the filter's mark in the facts slot — the table's
  verbatim (the caret's yellow naming the seated category after the
  title, `tree · web`, bare `tree` over `<no filter>` — the mark
  both narrowed halves' own, the grammar's narrow cascade retiring
  it at tight widths), and the table half's bottom rule two-slotted: its hint
  legs (`↑/↓ select` / `enter menu` over the focus and the cursor,
  the SEATED ROW's quick verbs behind them — `space presets`
  leading the pair where the seated catalog holds a choice (the
  monitor rule's own face), `p pin`/`p unpin`
  by the bit, `r restart` uniform over the gate states, an at-rest
  row hiding the leg — each gated on its own verb and the table's
  own focus) truncating first at the left edge, the
  needle keeping the right —),
  `keys.rs` the keybinding table (the keys' dispatch — the verbs,
  the modal remaps, the confirm glasses, the quiet laws; the mouse
  dispatch lives beside it in
  `mouse.rs`: `float.rs` checks the visible floating thumb before page
  clicks, including search expansion. It uses the last frame's body
  rectangles and scroll positions. A left drag writes an absolute
  offset and preserves selection. The terminal owner applies a live
  pane seek in queue order alongside incoming output. Release, another
  press, a page change or a modal ends the grab. Mouse activity inside
  an overflowing body sets one absolute two-second deadline. The full
  and bare loops wait on it once; a held thumb suspends that wake.
  Keyboard input and redraws leave the deadline alone.
  A left press on a dialog scrollbar takes precedence over
  row clicks and dismissal. A track press pages one viewport toward the
  pointer. A thumb press records the row within the thumb on the dialog
  itself. Dragging maps that row back to a clamped scroll offset, even
  outside the dialog, and leaves the chooser cursor in place. Release,
  another press or replacing the dialog ends the grab. The row clicks
  seat the cursor, the right button opens the verb menu, a press on
  a chooser's row fires that row's choice, a motion on a chooser's
  row — inside the glass's band, both axes gating (the glass rides
  centered, its y band spanning the screen: the column alone tells
  beside from on) — is the hover's sight (it seats nothing,
  dispatches nothing) and over the dashboard's table maps the
  hovered row through the same hit-test (the cyan marks' seat; off
  the rows — either axis, the pane sharing screen rows with its
  neighbors in the wide face — it clears) — and after the chooser
  rows, the HINTS' arms: the
  motion's hint hover addressing the leg under the pointer (a cell
  is row or hint, never both) and a left press on a recorded hint
  target firing the leg's keybind through the REAL dispatch — a
  synthesized key event fed to [`keys::handle_key`], every law
  riding free —, the log filter's arms beside them: a motion over a
  checkbox seating the filter's hover (the bold cyan's sight) and a
  left press on a box walking the cursor to it and flipping it (the
  click IS the space on the box it chose) — a modal owning the
  clicks as it owns the keys —, a press outside ANY
  modal's glass dismisses it, and every bare control verb (`p` `r`
  `R` `a` `d` `s`) pauses at the confirm glass before its wire — the
  dispatch mapping each action back to the exact flow the bare key
  built (the row verbs — the dashboard table half's and the bare
  tabular's `p`/`r` over the SEATED row, the monitor's over the
  chosen pane — riding the quiet law's tab split with the batch
  rite, and the preset swap's chooser with them: quiet where the
  table is the progress view, the loud dialog the monitor's face,
  the chooser's OWN name dispatching — the raiser's referent, never
  the monitor's chosen at Enter time), the config gate's own glass
  answering through the gate), `pager.rs`
  the page axis' slide: the screen switch's flight — one offset
  easing (tachyonfx's smooth step), the flight's band the two pages
  ADJACENT (the axis' order speaking the direction alone — the pan
  one width, a long jump never walking the middle page's empty
  seat), the camera rounding once so the two pages' slices tile the
  band and sitting at the incoming seat within the landing band —
  the flight's last frames compose the outcome whole, no departing
  cell lingering at the glass's edge where the easing's tail would
  park it (the commute mirrored, any flip target continuing from
  the rendered glass); the re-switch flips the
  target and mirrors the clock (the symmetric easing landing the
  offset exactly where it stands), the arrival re-syncs the incoming
  driver, and the render composes both pages LIVE beneath the
  anchored chrome (each page paints at its own true width, the
  camera blitting the slices — each slice its OWN clean buffer, the
  pages never rendering into the shared frame: a page's unpainted
  cells hold air, never the other page's cells, the landing
  pixel-identical to the frame before it), `view.rs`
  the widget drawer (strip — the brand block's ` NECROPROC `
  leading the row, the tabs' click rects shifted past its cells —,
  horde — its summary line indented to
  the titles' column, the truncation budget following —, screen
  branch — the settled glass rendering the active page whole, the
  flight composing both at the camera's offsets, the hints answering
  nothing mid-flight —, footers — the
  page-aware compositions of the hint template, a fixed 17-cell cyan
  seal indicator on all four pages, and the version block
  trailing the row's right edge on a reservation no leg borrows (a
  leg that only fit by the corner's cells drops first, the loop's
  carousel clock walking the same window); under a modal the
  footer tells the truth — a toggleable modal keeps its own
  closing key's leg, a non-toggleable one blanks the row, and the
  in-panel hints hide by the same law (the dashboard's table slot
  and the monitor pane's chosen-verb slot — the pane's rule runs
  bare to its scroll word)),
  `hint.rs` the keybind vocabulary: one template everywhere a key
  meets its words — `<key> <action>`, the key span white, the action
  span dim, the `·` separators dim — the footers, the panel rules'
  hint slots (the monitor's chosen verbs at the output panel's
  bottom-left, the table half's legs each gated on its own verb and
  the table's own focus — `↑/↓ select` where it owns the focus,
  `enter menu` where it owns the focus and the cursor sits, the
  row's quick verbs behind them — `space presets` leading the
  pair where the seated catalog holds a choice, `p pin`/`p unpin`
  by the bit, `r restart` uniform over the
  gate states), the
  walk dialog's `esc close`, and every selector
  glass's full map at its bottom border's right corner
  (`↑/↓ select · enter select · esc close` — the glass growing to
  hold it), the log page's widget rule (`↑/↓ scroll · G tail`)
  riding its bottom border's left slot, all speak it — and the template
  speaks MOUSE: every hint site records its legs' clickable targets
  at render (the sinks' one arithmetic — a single-key leg clicks
  whole, key and words alike, a grouped leg splits per key with the
  slash and the label inert, a leg the budget cut records nothing),
  the session keeps the rects and the motion's hover address (the
  leg's spans bolding — colors and width untouched), and the walk
  dialog's `esc close` stays the one sight-only hint,
  `session.rs` the window's application state (the goodbye page's
  seat among it — its stored wake the carousel's third tenant),
  `note.rs` the footer-note carousel (one machine, three tenants —
  the footer's refusal, the strip's warning, the goodbye page's
  sentence), `capacity.rs` the ring-capacity
  knob, `intro.rs` the intro knob (the flag-over-config resolution of
  the splash's switch, `resolve_intro` beside `resolve_capacity`),
  `monitor/` the daemon mirror (`mod.rs` the raise, the panes on
  their owner's seat, and the verbs' READY futures — the shutdown's among them (`POST
  /shutdown`, its reply's arrival the settle); `switch_to` the one
  pane re-point (the dropdown's Enter and the arrows' catalog ring
  cycle ride it alike — the same-name guard, the aim re-claim, the
  swap sweep), `stream.rs` the control verbs' stream
  pump — the futures detach at `validated`, the tail task speaks the
  stages into the ring and fires the dialog's conclusion watch;
  `render.rs` the rules, spans, scroll, and strip — the strip
  suffixing a pinned name with the palette's pin, the same face the
  tree and the table wear; the horde summary's glyphed buckets
  (`●`/`○↔◉`/`◉`/`○` in bold spans beside the counts and words,
  each pair sharing its color, the in-flight frame off the
  world's shared throb tick); the bottom border two-slotted — the
  chosen's hint legs truncating first at the left edge, the scroll
  word keeping the right; the table half's slot hiding whole under
  a modal — the keys it names answer the modal),
  `logs.rs` the log page (the ring's render site — the scroll seat
  where the diary's laws moved, the severity filter's strip and its
  view-only gate, the top rule naming the capacity, the
  bottom rule carrying the widget's hints and the scroll word),
  `setting.rs` the setting page (the draft's render site — the
  centered block, the walked row's seat, the theme fields' breath,
  the mode row reading the session's state, the standing selector's
  pane right of config, `render.rs` the body's own paint),
  `modal/` the modal kinds (`glass.rs`
  the chooser glasses' shared geometry (the content-fit size and the
  keys' hint;
  the searchable dropdown's TWO FLOORS — the width's, the regular
  corner's measure the search mode's shorter legs never collapse,
  and the height's, the live catalog's own count a standing query
  never shrinks: the mode opens and the query narrows inside the
  standing shape)
  and the dialog glass's face. When rows overflow, the right border
  doubles as a scrollbar, including both corners. `glass::Scrollbar`
  scales the thumb by visible rows over total rows and maps the scroll
  offset to the remaining track, rounding to the nearest cell. The
  thumb uses the theme's brand foreground on the panel background.
  It joins the top or bottom rail at either end and stays bright when
  the rest of the border dims. Floating scrollbars share this geometry
  with the viewport height equal to the track height. The tree, table,
  sidebar, bare views, log and monitor record their data rows after
  clamping. The log, live pane and search results count from the tail,
  so their offsets reverse for both painting and dragging. The final
  pass overlays only the thumb in the last column, leaving widths,
  wrapping and row budgets intact. The monitor saves the swap image
  first; the terminal grid, search capture and hardcopies stay clean.
  The hybrid border has doubled sides
  `║` over single rails `─`, the corners `╓ ╖ ╙ ╜` no `BorderType`
  preset speaks, speaking DIM: a post-render walk over the glass's
  perimeter dims the face's own glyphs alone, the speech riding the
  frame (the title's prose, the hint's white keys) keeping the faces
  it spoke, and a second post-render walk dims the FIELD — every
  cell of the frame the glass does not cover patched in place to
  the one dim voice (fg/bg overridden, `DIM` riding the conventions
  stack, the standing decorations never removed, no word repainted,
  the glass's own cells never walked), one site in the kinds' shared
  render entry dimming for all seven kinds and all three faces, the
  throb underneath still beating dimmed, the dim the visual half of
  the outside-click law (everything dimmed answers the click that
  closes); one const and one walk each, every dialog riding both
  (the splash stands frameless — not a dialog, and retired before
  any can rise)),
  `rows.rs` the
  row builders — the verb menu's state-aware verdict and the
  modals' click-served glasses included; every chooser glass naming
  its keys at the bottom border's right corner, the glass fitted to
  hold the hint; the CONFIRM glass among the kinds — one deliberate
  act, two rows, the cursor born on cancel, the bare keybinds'
  reusable pause before the wire; the KEYBIND CATALOG (`?`) among
  them — `catalog.rs` the static listing, each full-window page's
  every keybind grouped by surface, the canonical unconditional
  words (the listing is the law: it never derives from the live
  hint machinery, the footers keeping their state gates and yield
  order — `? hint` claims FIRST in both footers' budget, the
  scarcest cells going to the hint leg); the one read-only chooser —
  a quarter of the screen wide, no cursor, no hover, no dispatch, a
  row click inert — the
  keys left-aligned in the page's ONE key column (its width the
  page's widest key, the actions meeting at its shared edge), the
  sections' headers flanked by the dialog rail (`── header ──`,
  the theme's primary voice) at that shared column — the separator
  never measuring, never filling the width — the arrows working the
  scroll seat when the
  content overflows the screen (the corner advertising the scroll
  only while it exists), Esc closing, the outside-click
  dismissing, `?` itself toggling the glass closed (the
  modal-toggle family's law — Tab the dropdown, space the picker,
  `t` the theme selector, `?` the catalog — every other key swallowed under
  it), all three pages speaking the key, the bare windows
  unmapped-and-unhinted, every other modal and the config gate
  swallowing it), `progress.rs` the verb
  progress dialog
  (the streamed verbs' rows — the dashboard's ownership tree over
  the affected set through the thin adapter, the dialogs' wider
  membership riding — the same `↩` on reference rows, the same clean
  block heads, live from the synced summaries
  throughout, the conclusion swapping the border title's throbber to
  the verdict's terminal glyph — one face rolled from the palette's
  spinner set per dialog-open, its cyan riding the glyph's span while
  it turns, [`cli::throb`]'s tick → glyph pulse walking it),
  `term.rs` the pane decode, `freeze.rs` the
  hardcopy, `pane.rs` a pane on the client's seat. Every pane is a
  terminal on ONE owner's seat (`screen/terminals.rs`: a thread a client
  owns the terminals and hands each frame an owned window,
  `screen/window.rs` — pulled by the draw when the pane changed since
  the last), and `tui-term` renders that window through its trait
  seam, implemented for the crate's own cell: no engine rides in
  through the renderer; where the pane is bigger than the child's grid
  (a viewer whose window is bigger than the resize seat holder's — the
  child keeps the holder's geometry), a blank cell in the default
  colours answers past the viewport, so the renderer's pre-paint wipe
  never bares the terminal default through the pane's margin.
- `bin/poltergeist.rs` — the test spirit.

## Workspaces

The composer validates workspace declarations before inserting names
into the shared process and task map. An undeclared file inherits the
root's workspace. All included files must agree on whether they declare
one. A repeated declaration must match the first one's settings as
written. The composer records each file's anchor: its workspace `cwd`,
resolved against the file, where one is set, else the file's own
directory. Normalization hands that anchor to every process and task
the file declares as the instruction's `config_dir`, and the spawn
applies it to each relative path after `$VAR` expansion, so a variable
holding an absolute path stands. A member with no `cwd` under a
workspace `cwd` carries `.` and runs at the anchor. `includes` and the
root-only sections keep the file's directory. Hooks, watches, seals and
env files relative to a working directory follow their enclosing
directory, which stands under the anchor. A changed anchor is a restart
change for every running member of that file. The normalized instructions
carry the effective settings into execution, reload and sealing.

For `workspace: {name: ops, cwd: '$PWD/$PROJECT'}`, the composer first
resolves the candidate root's server layer once. It starts with the
seeded daemon environment, then folds `server.env_files` and `server.env`
in order. Server `$PWD` starts at the root config directory. The workspace
expression sees each file's own `$PWD`, including in an inherited
declaration, and the daemon's working directory as `$DAEMON_PWD`.
Expansion precedes tilde handling and relative path resolution. Literal
paths and escaped dollars require no server walk. Missing variables
fail validation before execution.

The ledger fingerprints each dynamic anchor beside its file's YAML,
including inherited anchors with no directory row. Boot and reload use
the same read for the digest and instructions. The watcher follows server
file paths derived from earlier files. An edit refreshes ordinary child
environment reads immediately; a changed base waits for apply. Unrelated
env values leave the digest unchanged. Reconciliation detects repairs
even when the YAML stays unchanged.

`ProcessName` holds `workspace/name` for an explicit workspace and
`name` for the implicit `default`. Pins, task runs, hooks' `NECROPROC_PROCESS`
and the dependency graph use this identity. `config/workspace.rs`
resolves local edges and qualified references, and supplies the request
rules shared by daemon handlers and client filters. `cli/workspace.rs`
qualifies bare arguments from `GET /workspaces` before those rules run.
The composer records distinct directories from declarations and the
implicit root, including empty workspaces. Apply replaces this list
alongside the catalog. The directory list and request settings on
`ResolvedConfig` are excluded from the execution seal.
Category declarations remain file-local and the merged registry is global.

## Short-running tasks

`config/task.rs` accepts a flat command and the two bookend hooks.
Composition checks names against both catalogs within the workspace. Normalization uses
the process shorthand rules with the declaring file as the path base.
Normalization also checks parameter names, defaults and order. The exec
handler fills the declared parameters before admission, approval and
claiming the run. It appends values and defaults to a copy of the task's
`args`, quoting each dollar for the launcher's single expansion pass.
The child receives literal parameters while fixed `args` expand against
the child's environment. A refused argument count preserves the previous
trail.
`supervisor/grimoire/tasks.rs` keeps the latest run per task outside
the process catalog. This excludes tasks from pins, stats, process
events and process snapshots. Tasks have no file watcher.

The TUI reads `GET /tasks` after subscribing to lifecycle events and
again on sync. A run publishes `task_state` at the state change so short
runs preserve each transition. The registry publishes the outcome after
cleanup and dependency release, under the same lock used by refresh.
`POST /tasks/refresh` dismisses finished outcomes across all windows.
Each dismissal emits `idle` and keeps the run for inspection. A fresh
claim clears the dismissal.

The dashboard, bare tree and shutdown page share the `processes`,
`tasks`, `shared` layout. Only `processes` is unconditional. The task
list filters by category name independently of process membership.
Visible tasks contribute their run's direct dependency roots to the
same reference counts and traversal as processes. Once the registry
releases those roots, the cached outcome owns no branches.
Process plans pass an empty task slice. Headings have no owner and
disappear immediately. Task rows backspace on departure and animate
in flight. Only process changes trigger ripples. With tree focus the
wide dashboard advertises `r refresh` on its bottom rule when finished
results exist. The bare tree offers the same action in its footer.

`server/tasks.rs` checks approval against the current configuration
and claims a slot under the same apply lock as process selection.
Each claim creates a fresh `ProcessMetadata`, parser and input channel.
The run stays `summoning` while it acquires and gates its dependencies.
Gate refusal ends the run as `deps-failed` before any task hooks run.
`supervisor/watcher/task.rs` runs `before_init`, raises the child,
drains its output and runs `post_cleanup`. The final screen query
orders the exit notification after the last banner. `cli/task.rs`
forwards stdin only for `exec`; `inspect` subscribes and snapshots
the current run without claiming its geometry.

Task `before_init` uses the instruction's `pre_spawn` list internally
to share stdout routing and secret checks. Banners and failures retain
the `before-init` label. When the last startup hook of a process or a
task pipes its stdin, the child is spawned with a pipe there
(`pty_alloc::exec_with_piped_stdin`: the crate's command and pre-exec
ritual, stdin aside); the feed thread writes the hook's bytes and
drops the writer, so the read meets EOF. For a task the executor's
input channel is never drained; the exec reply says so in
`x-task-stdin`, so the CLI takes no raw mode and forwards nothing. A
task's `seals` join the daemon seal through `config::seal::resolve`.

Applying an edit changes the next run. Removal cancels the active run
and retires its slot after cleanup. New names start idle. The daemon
holds all trails in memory within the configured scrollback budget.

## ProcessMetadata — the per-process record

One `ProcessMetadata` per configured process. It holds:

- `state`: a `watch` channel of `State` — the command marks
  (`Summoning`, `Restarting`, `SwappingPreset(preset)`, `RetryingDeps`,
  `Dying`) and the stable landings (`Idle`, `Rising`, `Alive`,
  `Degraded(reason)`, `Crashed(reason)`, `DepsFailed`, `Banished`). Born
  `Idle`, metadata-only; the graph slot exists whether or not the
  process has ever spawned. A flip to a mark IS a command: the node's
  own watchdog consumes it and the landing state is the reply.
- `selection`: a `watch` channel of `Option<PresetName>` — which preset's
  instruction is live. `None` means unselected, not not-running.
- `presets` plus the default-pin / default-dep preset names.
- `screen`: a `screen::Screen` handle — one libghostty-vt terminal at
  the world's current geometry with its scrollback budget, owned by one
  thread a process and reached through a bounded request channel. This
  is the process's stored screen truth — the source for dumps, attach
  snapshots, and the TUI pane.
- `output_tx`: a `broadcast` channel of raw output chunks. Every byte that
  enters the screen also fans out here.
- `attempts`: the completed-attempt counter (restarts).
- `last_death`: the ending the daemon witnessed, in the banner's own
  vocabulary — the twin record of the death banner (a revive does not erase
  it; a refusal notice without an ending does not replace it).
- `deferred_gate` + `deferred_permits`: per-incarnation `Semaphore` +
  `Notify` barrier holding a `deferred: true` process until every dependee
  raising it resolves (reset on `banish()`), plus the dependee's ledger of
  held permits released on settled outcome or strictly after `banish()`.
- The banner voice: the daemon sends each dim separator line through
  screen + fan-out in one message to the screen's owning thread — the
  line's middle token names the
  attempt's preset in brackets (`[development]` — the operator's own
  line). Spawn uses the incoming instruction; other banners use the
  current selection (the default-pin preset when nothing is selected);
  `resize_screen` takes the new grid and speaks the resize boundary.

`ProcessHandle` is the live side: the child pid, its PTY master, the kill
channel, the pump's done-ticket. Its `Drop` enqueues the teardown — kill is
a two-phase enqueue (fully synchronous claim, then the per-process watcher
thread performs the blocking signal ladder), because `Drop` cannot await.
All actions treat `Dying` as non-actionable.

## The state machine

The state watch IS the command channel: every commanded change — the
kill, the restart, the preset swap, the retry, the raise itself — is a
MARK, the caller's flip is the whole command, the process's own
watchdog is its executor, and the landed state is the reply. The
watchdog drains the marks by priority per wake — `dying` preempts
everything, then `restarting`, `swapping-preset`, `retrying-deps`,
`summoning` — beside a second channel of fire-and-forget PTY work that
never claims a state (the raise's child handoff, the healthcheck
verdict, the resize fact) and its own death poll. ONE walk serves the
whole restart family: the `restarting` mark and the
`swapping-preset(name)` mark — the payload IS the target preset —
share the restart hook, closure installation, kill under the birth
grace, health gate and raise. A named retirement splits closure
installation around the kill and cleanup.

The state vocabulary, one table:

| Family | States | Reading |
| --- | --- | --- |
| Command marks (the `*-ing` shapes) | `summoning`, `restarting`, `swapping-preset(preset)`, `retrying-deps`, `dying` | a flip is the whole command; transient by definition — each drive lands a stable state |
| The rising phase | `rising` | an attempt executing toward its check verdict; an in-place walk's raise passes back through it |
| Stable states | `idle`, `alive`, `degraded(reason)`, `crashed(reason)`, `deps-failed`, `banished` | where every walk lands; the shapes clients act on |
| Task endings | `done`, `crashed(reason)`, `banished` | successful exit, failure or signal, cancellation; each permits a fresh run |

`idle` is the birth pad and NOTHING RESTS THERE: the metadata is born
`Idle` — a configured fact, not a running one — and nothing ever
returns; a death lands `banished` or `crashed`, a refused gate lands
`deps-failed`, and a fresh raise re-claims from `idle` or `banished`,
whichever the node stands in.

The flow: `idle → summoning → rising → alive`, death to
`crashed(reason)` (needs user action) or `banished` (intentional —
unpin, stop, prune; a pin may re-summon later), `dying` as the
transient kill-in-flight. THE RETENTION LAW adds the failed shape:
`deps-failed` — the healthy-deps gate refused — and the node KEEPS its
selection and its closure's deps, marked and retryable, until unpin,
exactly like a corpse. The clause covers a refused birth AND a killed
life: a pin whose closure could not come up, and a preset swap (or a
config apply replacing a vanished preset) whose walk killed the live attempt under the birth grace
and then found the fresh closure refusing — the old attempt is gone,
the hold stands in its place, and the retry cascade is the way out.

THE PIN LAW: an identical pin keeps the armed preset even mid-walk.
Other pins refuse while the root restarts, swaps or dies. A summoning,
rising or retrying root accepts only its raise target. The route checks
the whole request before approval, reservation or stream registration;
each walk checks again before declaring. A refusal leaves the pin,
selection and closure untouched and emits no `pinned` event.
The preset-selection verb plans the whole closure first
(validation errors fire before anything applies), then DECLARES — the
registry record and its `pinned` event speak at the population stroke,
the glyph flipping while the closure still raises (a whole-closure
raise can take seconds, and the mark must not lag the decision). The
declaration is not a transaction: the record stays through a failed
walk — the pin decision stands, and the user unpins explicitly — and
the record's handle slot fills THE SAME STROKE when an instantiation
already exists (the swap shape's live root, a corpse, a hold — the
pin's keep-alive claim must be physically true the instant
`is_pinned` reads true, or a co-holder's release mid-walk drops the
last strong ref and the Arc's drop IS the kill: a pinned node would
die mid-swap, its closure cascading free behind it). A handle the
walk CONSTRUCTS (the fresh raise) fills the slot at the landing; an
idle or banished root needs no keep-alive. An identical
re-pin reads the
early record and no-ops mid-walk instead of racing a second walk. A
kill landing `banished` before the pin completes — an unpin racing the
pin — is the settle hold's user-dropped exit: the walk concludes
cleanly, the resolved preset still the reply, and the record's removal
is the user's unpin speaking, never the walk's.
THE ARMING SWEEP AND THE SWARM: the explicit `--preset` seats only on
the single-name aim — a multi-name or category pin drops the flag (no
single preset can be known to fit every process), and before any walk
starts every targeted name resolves its own preset: a pinned name
keeps its armed preset (a bare re-pin never re-configures a pinned
process's preset — the explicit single-name `--preset` is the only
preset-change gesture), an unpinned name arms its `default_pin_preset`,
duplicates dedupe. The armed walks then run CONCURRENTLY, the streamed
frames interleaving by root, and the law is RIDE TO END: a walk's
refusal never stops its peers — the landed stay pinned (the
declaration's own law) — and the verb fails only when something
refused, the aggregate naming every refused root with its verdict.
THE BATCH RELEASE IS TOLERANT: the unpin's walk attempts every aimed
name whole — a stranger refuses the whole request first (the frozen
404, nothing released) — a not-pinned target skips (never in the
reply), the request succeeds when at least one target released, and
only a batch that released nothing fails, the aggregate naming every
held target in the request's order. Each release lands at rest, and
the tolerance lives in the daemon's walk — every client inherits it.
THE PRESET IS KEPT once the swap passes `on_restart`. If the target
disappears or the hook refuses, the running selection and PID stay put.
The pin returns to the running preset only if it still names the refused
target; an unpin stays released. The request reports the failure and
another pin retries the swap. The walk captures the birth grace before
the flip, so every kill walks what the attempt was born under. A swap
whose gate refuses still keeps the new preset, kills the previous
attempt under the captured grace, and lands the hold.

When the incoming closure names a retiring peer in `conflict_with`, the
walk wires live and in-flight dependencies first. The old attempt stops
and runs its retiring cleanup while the old dependencies are still
available. The walk then releases the dropped edges and waits for the
named peers to reach `banished` before starting **any** missing dependency
or the new root. Other dropped peers exit independently. A kill preempts
the wait; the single 60-second limit logs a warning and lets the walk
continue. A quiet `depends_on` edit follows the same order without
stopping the parent. Without a named retirement, dependency startup
can still overlap shutdown.

Fresh raises (including dependencies), swaps and preset drift retry
each crashed or held direct dependency on its existing handle before
waiting for readiness. A same-preset pin on a crashed or held root
commands that root's retry, whether or not it already has a pin.
Live dependencies, including degraded ones, are reused.

THE RETRY CASCADE: the `retrying-deps` mark drives it — flip ONLY the
unsatisfied direct deps (`crashed`/`deps-failed`; healthy ones are
never touched) and RE-ACQUIRE the closure before the gate: a
`banished` dep or a never-raised idle one is constructed and raised
fresh by the parent's initialization (THE BANISHED-DEP LAW — a
`banished` dep NEVER counts as `deps-failed`), and an acquisition
meeting a dep mid-`dying` (an old shape's prune still walking its
ladder) waits the ladder out (bounded) and re-raises it fresh. Then
the gate (ready `alive` or `degraded`, terminal deps refusing fast), then the
raise via the standard machinery (dispatched onto the runtime — the
evaluators need it). A refused gate restores `degraded deps` if the
original child is still running. Its PID and uptime survive, and the
watchdog can clear the mark when its dependencies recover. Otherwise
the gate lands `deps-failed`; a failed raise lands `crashed`. These
terminal states propagate refusal up the chain — no timers, no auto-retry: the watchable
states are the only command channel, and a kill (the unpin's `Dying`
claim) preempts a running cascade before any raise. Crash reasons: `exited
(code)` (any self-exit; no auto-respawn), `spawn-failed` (bad env file, cmd
not found, PTY open failure), `restart-failed`, `dependency-died` (direct
dependencies only — transitive dependents stay `Alive`),
`pre_spawn_failed` (a hook in the preset's `pre_spawn` liturgy failed —
the walk runs before every raise, plain-pipe, own process group, its
banners on the process's screen; a flagged hook's stdout is the env
bequest, its deltas overlaying the config env layers, never
displacing them). THE POSTMORTEM WALK: every witnessed death (a crash,
a kill ladder's ending, a healthcheck verdict, or a dependency gate
refusal after retirement) runs the selected preset's `postmortem` hooks
right after its death banner. A refused swap uses the new preset over
the old attempt with `NECROPROC_DEATH_REASON=deps-failed`. A restart
that reaches its raise skips postmortem. The banner's reason travels as
`NECROPROC_DEATH_REASON` in the hook env; a hook failure warns and
the walk continues — the lifecycle state is untouched. At shutdown
the walks sit inside the settle (ladders → walks → at-rest →
snapshot dump), so snapshots carry their lines.

`on_restart` runs before the retiring attempt stops and before the
new attempt's `pre_spawn`. It uses the incoming preset and streams
both channels to the screen. A hook failure refuses the restart and
restores the prior state, leaving a running attempt in place.
A refused swap keeps the running preset; pinning the target again retries the hooks.
Manual restarts, revives, execution-changing config applies (including
secret-reference edits), preset restarts, and watched file edits all
use this gate.

`on_healthy` runs once per attempt, after the initial check passes
or immediately after a successful spawn with no check. The
attempt becomes ready without waiting for the hooks. Each hook's
completed stdout and stderr publish in one screen operation. The
monitor and `attach` preserve that frame through parsing, so a draw
or process output cannot split it. Failures warn and continue;
`failure_mode: abort` stops the remaining hooks. Later health
recoveries do not rerun them.

THE CONFIG LEDGER:
On macOS the optional seal lives in daemon memory under the ledger lock.
It records the canonical paths and composite FNV-1a checksum of the root
and its includes from the same bytes used to build the running config.
This checksum identifies the composition; it provides no protection
against deliberate collisions. Separately, `seals` records each distinct
resolved file or tree using the file watcher's content digest, including
absence. The daemon checks settled events and rechecks before granting
a bypass. A changed entry breaks the grant until explicit sealing.
An apply preserves retained baselines and records newly declared paths.
Pending edits and discards
leave the seal alone. An approved apply updates the seal together with
the running config. Every daemon starts unsealed.

The ledger publishes `config_seal_changed` under its lock, in mutation
order. A watcher retarget alone emits nothing. On macOS, the full TUI
subscribes before reading `sealed` from `/health`, then follows events
from all clients. The footer sends the same two POSTs as the CLI. A late
receipt cannot override a newer event. Other platforms show an inert
`Config open` indicator.

The daemon holds CURRENT + PENDING under one lock
(`config/reload.rs`); a file event lands the pending (last one wins,
broken files verbatim); apply runs THE DIFF over the catalog keyed by
NAME (`Grimoire::apply_diff`) — removals RELEASED surgically (unpin,
ladder, metadata gone; the catalog MUTATES under its RwLock, the
weak-map law unchanged), additions INSTALLED fresh-Idle (never
auto-pinned; a kept dependent's added dep raises them), kept processes
classified (a pure decision function the walk shares, so the facts
spoken and the actions taken can never disagree): execution changes in
selected-and-running presets restart IN-PLACE — ONE walk for every
swap voice, the pin verb's and the apply's alike, consumed by the
node's own watchdog from its mark (the pin verb flips
`swapping-preset(name)` — the payload IS the target, a same-preset
mark refused without a walk; the apply seats the plan and flips
`restarting`, the fresh body re-derived for the moved preset).
Apply announces the selection before the flip; pin announces it after
the restart hook passes. Both capture the old grace before rewriting.
The walk replaces the keep-alive edges, even for an empty closure.
It normally starts missing dependencies before killing the old attempt;
the named-peer wait defers those starts until after cleanup and pruning.
Only a swap or preset drift waits at the dependency gate, which accepts
ready `alive` or `degraded` dependencies. A standing preset's execution
edit, file change, manual bounce or corpse revival starts missing
dependencies but neither retries failed ones nor waits for readiness.
The new child can therefore run as `degraded(dependency)`. The reverse
`deferred` wait still applies. Preset drift compares names, independently
of the `before_init` hook comparison. The fresh attempt starts with
the grace from the synced instruction.
After the restart hook passes, landings follow the retention table:
the gate refused — the new deps are KEPT (the deps vec is the
keep-alive), the node marks `deps-failed`, and any abandoned deps
still held prune after the mark; a raise failure leaves the preset kept and the
node `crashed`. The pin record follows the selection on every path —
the record's truth is what is CHOSEN),
continuous watches turn over
(the probe task's abort handle rides the handle's `probe` slot),
`depends_on` arcs move under the sole-holder latch, and the
sync-only family (`deferred`, `stop_timeout`, `screen.clear_on_start`, `screen.preserve_scrollback`,
`snapshot_file`, the latch check,
the hooks, `default_*_preset`) updates without a restart. The selected
preset's `deferred` flag moves on the live selection before apply replies.
The running attempt keeps its birth hooks and stop timeout. The response and a
`config_applied` event carry the same `{released, restarted, added}`
diff — and the REPLY DOES NOT WAIT THE WALKS: classification,
installs, and releases are synchronous; the walks KICK DETACHED (the
batch rite's law — a failed walk leaves a revivable corpse); the
clients re-target on the event (the TUI's `refresh_world`: released
panes leave, added panes warm, the chosen re-aims only if
released). The TEMPO governs every kill: kill-with-old (the birth
capture), raise-with-new. Discard keeps the disk. Every raise is a
new birth: restart/revive/summon re-derive from the synced views, so
a manual restart speaks the new body — the kill half still walks the
birth grace (the two-tempo).

The DEGRADED loop hangs off `Alive`: a continuous check (`frequency` on
one of the three probe methods — `http`, `port`, `uds`) whose probe
fails moves `Alive → Degraded(check)` — running but
unwell, yellow in the palette, the health fact `failed` in the same
stroke — and the next passing probe moves `Degraded(check) → Alive`
(self-recovery). Degraded is NOT death: same pid, no banner, no
cascade, every action whitelisted exactly as `Alive`'s, and the death
paths (`Dying`/`Crashed`) land from it exactly as from `Alive` — the
poller retires at the `Dying` move, so a recovery never resurrects a
dying attempt. No hysteresis: one failed probe degrades, one passing
probe recovers. The probe's guards are strict: a pass recovers ONLY
the check cause (never a dead dependency) and a fail never overwrites
the dependency cause with the check cause. Each landed transition
speaks its separator line — `degraded` where it soured, `recovered`
where it came back — the grammar's one mid-attempt voice.

## Pins, dependencies, and the forest

### Start conflicts

`conflict_with` lists processes that block a new start or a switch
to the preset declaring the list. It defaults to `[]`. Put it on a
process for the implicit default, or on individual named presets.

```yaml
processes:
  - name: local
    cmd: local-server
    conflict_with: [proxy]
  - name: proxy
    cmd: proxy-server
  - name: tunnel
    presets:
      - name: shared
        cmd: shared-tunnel
      - name: exclusive
        cmd: private-tunnel
        conflict_with: [proxy]
```

One declaration blocks both start orders: while `local` runs, `proxy`
cannot start, and vice versa. Only the selected preset counts: `tunnel`
blocks `proxy` in `exclusive`, but not in `shared`.
For a peer that remains in the forest, only `idle` and `banished`
permit a start. Every other state blocks, including `crashed`,
`deps-failed` and `dying`. The daemon checks state, not PID or readiness.

`exec` checks new starts in the task's dependency closure against each
other, active processes and pending reservations. It has no force option.
Both `pin` and `config apply` check the forest the request leaves.
A swap replaces the root's edges and reuses active dependency selections.
Apply uses the incoming bodies and removes deleted processes and their
pins. A peer this request retires no longer blocks in either direction:
if `a` alone holds `b`, `a` can switch from depending on `b` to
conflicting with it. A pin on `b` or a surviving `c → b` still blocks
the switch. A concurrent request's reservation or unfinished shutdown
also blocks it.

Conflict names resolve like dependencies: bare names and `current/name`
select the local workspace, and `workspace/name` selects a named peer.
A conflict neither starts a peer nor creates a dependency
edge. Each possible root preset and its transitive dependency presets
must be able to run together: a conflict anywhere within that plan
is a configuration error, even between siblings. Alternative presets
are checked separately.

The daemon checks the whole batch, including newly starting dependencies
and starts already admitted by concurrent requests. A reused dependency
can block a new start in either direction. Existing conflicts between
reused processes do not block an unrelated start. Neither
an idempotent pin nor a restart, revive, retry or file-triggered restart
rechecks the existing selection. Editing just the list is a config sync:
running processes keep their PIDs and the next start or swap uses the new
rules. A refused start returns HTTP 409. `POST /pin?force=true` allows
coexistence for that request only and leaves peers running.

### Dependency planning

Task `depends_on` edges target processes by workspace. `plan_task` starts
the forest walk at these edges, preserving live selections and choosing
`default_dep_preset` for fresh processes. The daemon publishes selections
before acquisition. Processes and tasks share `acquire_edges` and
`walk_gate`, including deferred dependencies. Readiness gates startup
only: a later dependency crash leaves the task running.

Each run holds direct handles through `post_cleanup`. Its direct
dependencies join the ownership roots for as long as it holds them,
without creating pins or adding the task to the process catalog. Every
exit, including gate refusal, abort and disconnect, removes those roots,
restores ownership and releases the edges. The daemon waits for the
solely held direct processes to stop before reporting the exit code.
Their watchdogs release descendants through the usual prune cascade.

Pinning is the raise verb: selecting a preset for a process and starting its
whole dependency closure. The closure rises BREADTH-PARALLEL — each node
the moment its own direct deps are ready. For `Alive`, readiness means
not merely executing: a checked process stays `Rising` while its check is
pending, the pass being one of five methods — `log` (a pattern in the
output feed), `timeout` (survival to the deadline), `http` (a status
answering), `port` (a TCP connect landing), `uds` (a Unix-stream connect
landing — the connect, never a stat: the exists-but-deaf trap). A
never-passing check is the daemon's verdict: the attempt ends
`healthcheck-failed`. A probe method with a `frequency` never stops
asking: the first pass opens the gates AND starts the watch — a failing
probe degrades (`Degraded`, health `failed`, the pid stays put), a
passing one self-recovers. Both `Degraded` causes open the spawn gate
even with a failed check. Only the dep-watchdog's recovery scan needs
every direct dependency back in `Alive`.
A preset marked `deferred: true` inverts startup ordering: parents skip it
in `walk_gate`, `pin` / `run_pin` pre-claim `(dependee, deferred_dep)`
permits across planned closures before kicking roots, `pin` returns once
the root settles without waiting on deferred deps, and the deferred
process waits on its `DeferredGate` (no 30s timeout; preempted on `Dying`)
alongside its own non-deferred dep gate before raising.
The next gate decision and permit claim use the applied `deferred` value.
A walk already in progress finishes with its captured body; announcing
that body preserves the applied flag for subsequent walks.
Unpinning releases — the
process dies only when nothing else holds it (a dependency role held by
another pinned process keeps it alive). When a pin ends and its auto-raised
dependencies are no longer wanted, the prune cascade reaps them (each
announced as `Pruned`). Admission projects this same cascade from
the cut edges: a dependency held only by a retiring owner retires
with it, transitively. A path from a surviving pin or a proposed
start keeps it alive, including weak cycle edges that ownership
restore promotes.

Restart is in-place — the `restarting` mark,
the node's own walk consuming it: kill-if-live under the birth grace,
then a fresh attempt with a new attempt number; from `Crashed` it
revives — and from `degraded(check)` it bounces exactly as from `Alive`; from
`deps-failed` or `degraded(dependency)` the verb is the
RETRY COMMAND — an atomic flip to `retrying-deps`, and the process's own
watchdog running the cascade
(flip unsatisfied deps, re-acquire the closure, gate, raise); the plain face replies at the
flip, while the streamed face seats its emitter in the grimoire's
per-name slot before the flip and settles on the hold's state watch —
the landed state the verdict, the emitter speaking the cascade's stages. The batch rite sweeps every
failed process in one daemon pass — `Crashed` corpses through the
revive rite, `deps-failed` holds through the retry command — each its
own detached walk.

The lost-dependency verdict lives with the per-process watchdogs, not
with a relay: each node's watchdog runs a DEPENDENCY WATCH — a
companion task born and buried with it — holding one subscription per
direct dep of the ACTIVE selection (never frozen at subscribe time:
the selection watch re-derives the set on every apply — dropped edges
release, added edges open AND re-consult once, and a sitting
dependency mark recovers when the current set holds no dead dep). A
dep landing `Crashed(_)` or `DepsFailed` — the death set, the swap
abort's kill included — flips the live self to
`Degraded(dependency)`; a dep's own degradation is NOTHING (the stop
is structural: one hop per node, a dependent never reacts to a mere
degradation). Every flip writes IN the watchdog's frame — the task is
the mutex — guarded and idempotent (replays bump nothing), command
states untouched. The recovery is the companion's other half: every
direct dep reading `Alive` again flips the mark back, landing per the
attempt's current health fact (`alive`, or `degraded(check)` while
the continuous check is still failed) — no walk, the child never
died. The state-to-hub relay is the SSE voice only: every `State`
transition still fans out to `/sse/events`, and the verdicts about
who lost a dependency belong to the nodes themselves.

## The screen truth

One libghostty-vt terminal per process is the single stored truth, owned
by one thread (`src/screen/`): the binding's types never cross a thread,
so the attempt's pump thread hands every child byte to the owner over a
bounded channel — the owner parses it, then fans the same bytes out to
subscribers, one message per chunk — and the hand-off is bounded: a
screen that falls behind stalls the pump exactly where an inline parse
would, so the child sees its PTY fill. A late subscriber gets a snapshot
rendered from the screen, then live bytes, with no gap: the subscription
is one message on the same queue, taken in order (the laws in
[`laws.md`](laws.md) pin this). The scrollback is a BYTE budget
(`scrollback_capacity`), never a line count — the engine prunes history a
page at a time and re-wraps it at every resize, so the lines a budget
holds move with the content and the width. The supervisor speaks
separator banners at the edges of an attempt — spawn, death, resize —
through the same screen + fan-out, so a dump or an SSE follower sees the
daemon's narration inline
with the child's own output.

Daemon screen banners use UTC by default. Set `server.timezone` to an
IANA time zone to display local time:

```yaml
server:
  timezone: Asia/Bangkok
```

For example, `2026-12-21T11:05:34Z` appears as
`2026-12-21T18:05:34+07:00`. The offset follows daylight saving time
at the instant of each banner. Applying a change affects the next banner
on every screen, preserves existing rows and keeps processes running.
Removing the field restores UTC. An invalid zone fails validation.
Child output and the child's `TZ` are independent of this setting.

The spawn separator marks each new attempt.
By default, the previous output stays visible. To clear the viewport
on each start except for a specific preset:

```yaml
processes:
  - name: api
    screen:
      clear_on_start: true
    presets:
      - name: dev
        cmd: ./api
      - name: debug
        cmd: ./api
        args: [--debug]
        screen:
          clear_on_start: false
```

An empty `screen: {}` inherits the process setting. The incoming preset
controls the clear, including on a preset swap. A setting-only apply
keeps the current PID and display; the next spawn uses the new setting.
After birth hooks, the daemon moves the primary screen's contents into
scrollback through the last nonempty row. The spawn banner starts at
the top left. Scroll up after a restart to see the previous output and
older history, subject to `server.scrollback_capacity`.
An attempt that fails before the banner leaves the display intact.

To keep output when the **child** clears its own screen, set
`screen.preserve_scrollback: true`. This works independently of
`clear_on_start`. Both default to `false` and inherit separately from
the process unless a preset supplies an explicit `true` or `false`.
Applying either setting takes effect on the next attempt.

On the primary screen, a full clear moves visible output into history
within `server.scrollback_capacity`, and a request to erase saved lines
is ignored. The child still controls cursor placement. Partial and
selective erases and alternate-screen output pass through unchanged.

The continuous watch is the
one mid-attempt voice: each landed degradation speaks `degraded` and each
self-recovery speaks `recovered` through the same grammar, so a dump
shows the flap boundaries inline with the child's output.

The clients seat their own terminals on the same engine the same way:
one owner thread a client (`screen/terminals.rs`) holds every terminal
— each monitor pane, `attach`'s viewer — and nothing above it names the
engine. A pane hands the owner its bytes over a bounded channel and asks
it for a frame only when the pane changed since the last; the answer is
an OWNED window (`screen/window.rs`) — the child's grid copied into
plain data with the scroll seat beside it — which the renderer, the
freeze page and the bench all read, so no frame takes a lock and the
terminal never crosses a thread.

Monitor search captures a second terminal in one owner message. The
engine encodes the live terminal and decodes it with compressed history,
an unlimited scrollback budget and the original viewport. Client terminals
track up to 64 KiB of unfinished input from birth. If the snapshot cannot
represent an unfinished sequence, the footer and log report the refusal.
Later feeds reach only the live terminal. A query change or resize runs
native search on the clone and copies inclusive screen coordinates before
the next mutation. Closing search or switching processes frees the clone.

For snapshot processes the persistence spans the DAEMON's own restarts:
at grimoire construction (before the daemon answers anything) each
configured `snapshot_file` that exists is replayed into the fresh screen
and the restore edge speaks after it — the first dump or TUI pane of a
new boot already holds the previous life. A file without the dump
separator (the snapshot's signature) is warned and skipped: a snapshot
is runtime data, never worth failing a boot over. The restore brings back screen
content only — attempt counters and `last_death` stay fresh.

## The server surface

Axum on a Unix domain socket (default `~/.necroproc/daemon.sock`;
`NECROPROC_SOCKET` or config). REST verbs for pin/unpin/restart/status/dump/
geometry/shutdown and task listing, refresh, execution, input, abort and inspection; three SSE streams: the lifecycle hub (`/sse/events`),
per-process output (`/sse/output/{name}`), and the resize seat claim
(`/sse/resize-seat`) — plus the output tape (`/stream/{name}/output`),
the per-process output as raw octet bytes, one quiet-window lag law
over both output faces. The full surface — endpoints, events, payloads,
the separator grammar, geometry rules — is [`protocol.md`](protocol.md).

Each process or task has its own **resize seat**. The daemon is the
lock: a claim is a held SSE stream (granted → the token arrives as the first
event; held → the claim refuses). The holder's window — minus the client's
own chrome — is posted to `/resize` with the token echoing back; the daemon
resizes the named process's screen and live PTY (TIOCSWINSZ + SIGWINCH to the
child's process group) and broadcasts `Resized`, which every window mirrors
into its own panes. Dropping a process holder's stream frees the seat and
broadcasts `ResizeSeatFreed`; the next claimant picks it up. Geometry is
child-sized: the TUI subtracts its chrome rows, a raw `tail` subtracts
nothing. Without a terminal, `tail` and the TUI skip the process resize
seat. `exec` always claims the task's own seat before starting the run.
It sends the caller's terminal size or, if unavailable, 24 rows by 80
columns. This sets the task's initial PTY size independently of the
daemon's boot geometry and leaves dependency processes unchanged.

## The clients

- **CLI verbs** — pin, unpin, restart, revive, status (the
  dependency forest), tail (follow live output; `--history` prepends the
  stored screen; claims the seat when it has a terminal), dump, attach
  (the minimal viewer: a local terminal on the client's seat fed by the
  same output stream, tui-term's `PseudoTerminal` fullscreen, no chrome
  — the wheel scrolls the terminal's history, `q`/ctrl-c quits; no
  seat, no stdin forwarding), exec, inspect, abort, schema, shutdown. One discovery rule: a
  client finding no daemon re-executes `necroproc daemon` detached, handing
  its own terminal size down as the default geometry rungs — but only
  after the summon pre-flight judges the config file by the boot
  pipeline (a boot-fatal fault refuses the exec, the verdict verbatim),
  and the connect ritual watches the child so a boot that dies before
  serving fails fast with the log-pointing line. A daemon that answers
  outranks its on-disk file.
- **TUI** — ratatui chrome around a tui-term pane rendering the chosen
  process's pane. The horde strip carries every process's summary; modals
  cover the process dropdown (live — its rows repaint from the synced
  summaries while it is up, the cursor anchored by name), the preset picker
  (a snapshot of the catalog, the RAISER's own name riding in the
  variant — the monitor's chosen pane centers it, the dashboard's
  seated row and the bare tabular's walked row seat it on their row
  with its x centered in the raising panel's band (the menu alike —
  a glass hugs its own pane in the wide face, the stacked faces'
  band being the screen) —
  the COUNT the gate: a catalog below two presets never opens it and
  every raise path no-ops through its fallthrough —
  and the verb menu's `presets` row (pushed only where the row's
  catalog holds two or more — the menu never advertises what cannot
  work) re-raising it over the same row) — the wheel scrolling the
  open chooser's STORED WINDOW wherever the pointer sits (three rows
  a notch, clamped at both ends by the glass's own budget, the
  cursor holding — the keys own it; the confirm glass immune, no
  window to scroll),
  and the tracing diary (a
  bounded ring, wrapped rows, wheel and key scrolling, freeze); the footer
  speaks only the verbs that can currently work, and refused verbs answer
  with their reason. When a verb cannot be spoken (the daemon refused a
  preset swap mid-scroll), the picker's footer note walks a carousel: the
  note scrolls a window at a time, breathing at both ends, latest note wins.
  The monitor's `/` input shares the catalog's editing and Escape behavior.
  Its results merge touching three-row context ranges in chronological
  order. The viewport starts at the tail and counts rows up from there.
  Only visible rows become cells; the renderer and `z` read the same grid
  of colored context, inverted hits and dim position rules. Hovering over
  a numbered rule paints the full row in bold cyan. The frozen grid and
  hardcopy keep the dim style, as does `@@@ end`.
- **The Herdr integration** — an opt-in masquerade: when the TUI runs
  inside a Herdr pane (the pane environment Herdr hands every
  process) and `integration.herdr.enabled` stands in the config, the
  window reports itself an agent through the pane's own CLI door —
  no Herdr change, no PR, no release wait. The synced process
  summaries and the operations registry fold to Herdr's agent words —
  a crash or a deps failure anywhere reads blocked (a user must
  decide), a walk in flight or a background operation reads working,
  a forest at rest — parked, running, or empty — reads idle (a
  running service is not progress; once the motion ends, the word
  falls back), and the word leaves only on change: the same word
  twice is silence. A
  short summary phrase rides the pane's metadata token (the crashes
  counting with the deps failures, then the degraded, then the
  in-flight walks, the good case one word), renewed with every state
  report under a short TTL, so nothing outlives the TUI. Every
  report spawns the herdr CLI detached — short timeout, output
  discarded, failures ignored, only the latest report queued — never
  a slowdown for the window; the quit sends the release before the
  goodbye, so the pane clears at once (a crashed TUI falls to
  Herdr's shell-prompt safety net). The flag reads fresh at every
  poll — a config apply flips the integration without restarting
  anything; disabled, the tree never says Herdr's name; enabled
  outside a pane, a silent no-op. A second door rides beside it:
  `integration.herdr.app.enabled`, a sibling flag, speaks the same
  rolled-up word into the terminal itself as OSC 7501 — the Program
  Status Protocol herdr-core's App reads — whenever the TUI runs
  inside a core terminal (the id herdr-core hands the terminal in
  the environment). One rollup, two encoders: rest rides as `idle`,
  motion as `working` with a share of the forest not at rest on
  `progress`, a crash or a deps failure as `error` — the protocol's
  honest failure word — with the summary phrase riding base64
  `msg`. This flag reads fresh at every poll too, and a door a
  config apply closes mid-session says `clear` once, so the App
  drops the record at once; the door carries no goodbye — the
  program's exit is core's own clear. Either door opens alone: a
  nested terminal (a core terminal inside a Herdr pane, or the
  reverse) fans out to both; enabled outside a core terminal, a
  silent no-op.
- **attach** — the minimal viewer: raw mode + the alternate screen, a
  local terminal on the client's seat seeded by the same snapshot, live
  chunks feeding it, tui-term's `PseudoTerminal` fullscreen with no
  chrome — the wheel scrolls the terminal's history, `q`/ctrl-c leaves. No
  seat, no stdin forwarding — the viewer stays read-only to the child.

## Graceful shutdown

`necroproc shutdown` (or `POST /shutdown`): every pin is released, running
tasks are aborted and counted in the settle check, children
exit through the stop ladder, and the daemon exits. The watcher writes
Ctrl-C to the retiring attempt's PTY master, just as a terminal does.
With normal terminal settings the foreground group receives `SIGINT`;
in raw mode the application reads the byte itself. A failed write logs
a warning without sending a substitute signal. Even a blocked write
cannot extend `stop_timeout`: if the child still lives when grace ends,
the watcher sends `SIGKILL` to its process group. Restarts use the same
ladder. Hooks run on pipes and keep their own signal ladder.
The cascade's TAIL is the
snapshot dump: each process with a configured `snapshot_file` that was
summoned at least once writes its screen to the file — atomically
(hidden tmp sibling + rename, so a crash mid-write leaves the previous
snapshot intact), never-summoned processes write nothing, and the dump
edge speaks its separator (`dumped to snapshot`) through the screen and
the fan-out — pumped through the screen like any banner, so the file's
stamp row sits in the flow with its own dim bytes, the viewport's
emptiness trailing it. Both goodbye
triggers (ctrl-c and `POST /shutdown`) walk the same once-guarded path,
so exactly one dump happens either way.

`server/repose.rs` counts the pins once at the start of that path and
broadcasts `shutting_down` before stopping tasks or marking processes
`dying`. Concurrent shutdown requests share the same count and settle.
The daemon never waits for a window to acknowledge the event.

Every full window that hears the announcement opens the goodbye page.
The bare `tree` and `tabular` windows lock input and keep their normal
display. A clean lifecycle stream end after the snapshot dump closes
these windows. Full windows print the CLI's finish line using the
announced count; bare windows close silently. A stream failure restores
input and reports the error in the full window's footer or the bare
window's log. A missed announcement leaves the window open.

The window's own goodbye rides the same settle: the shutdown confirm
raises the goodbye page — the lockdown glass whose title walks its
sentence beside the throbber while the tree's body drains below — and
the reply's arrival is the settle, the page the glass's last sight
before the shell restores. A failed goodbye lifts the page: the
footer speaks the refusal and the keys return. The version dialog's
restart takes the same page, its settle's mark turning the ending
into the boot's re-run instead of the goodbye.

## poltergeist

The controllable test spirit — `--stdout-text/--stderr-text` streams on
timers, `--crash-after`/`--exit-after` deaths with `--exit-code`,
`--panic`, `--read-stdin` (proves the daemon's `/dev/null` wiring),
`--ignore-int` and `--ignore-term` (report the corresponding signal but ignore it),
`--winsize-at-boot` (prints the tty's geometry at birth). Its receipts are
how E2Es watch the resize machinery from the child's side.
