# Protocol

Everything a client can say to the daemon and hear back. Both halves —
server (`wire` serialization) and client (`rpc` parsing) — share the DTOs in
`src/wire/`, so the halves cannot drift.

## Stability

The wire holds a versioned promise: the DTOs and the SSE frames do not
break without a version bump. The teeth are `necroproc.schema.json` —
emitted from the DTOs by `necroproc schema` — and its two guard tests:
one compares the committed file against a fresh schema byte-for-byte,
the other resolves every `$ref`. A wire change that skips the schema
regen fails the suite. The promise is a contract stated at the release,
not a semver guarantee — the version is its unit.

## macOS owner approval

With an unsealed config the daemon asks the device owner before a pin or preset swap, a manual
restart, a batch revive, task execution, or a config apply **only if** the
plan can consume secrets or start a process with a nonempty `seals`
list. It checks the destination preset, proposed
configuration, dependencies that may start and hooks that can run.
Inactive presets and dependencies merely observed do not count. The same
rule covers plain and streamed socket requests. The native dialog
precedes the HTTP success response and covers the named batch. A new
command asks again. Cancellation, refusal, or unavailable UI returns
Forbidden; a changed plan returns Conflict. Neither starts hooks, changes
pins, retires a child, or consumes the pending configuration.

Boot, internal watchdog recovery, settled `watches` and `env_files`
events, and unsealed sync-only applies skip the dialog. A dependency edit can
start a secret consumer without restarting its parent. A request cannot
claim an internal origin. A watched configuration edit follows the
same apply rule. Silent plans are revalidated too.

`config seal` asks the owner to approve the running configuration.
The macOS TUI uses the same seal and unseal routes when the operator
clicks the footer indicator. A broken seal reads `Config open`.
A pending change or error returns 409 before authentication. Until
`config unseal`, a broken seal or daemon exit, pins, preset swaps, manual restarts and
revives, plus task execution, skip the owner dialog. Pending edits and discards leave the
seal intact. Every apply of a valid pending change asks once, even
when nothing restarts. Success seals the new composition; refusal
leaves the change pending. Secret exports and overwrites retain their
own approval requirements. A change to a file or directory covered by
`seals` restores ordinary operation prompts. Applies still require
approval while the seal is broken. Only `config seal` restores the
bypass. A change to a covered path alone creates no pending config.

The references, approve and restart routes accept `?namespace=prod`.
Omission selects `default`. Encode the name and namespace separately;
`namespace/name` is the display form in `/describe` outside `default`.
Upgrade the daemon before rotating namespaced secrets: older daemons
can ignore the query and return readers of the same name in `default`.

For a secret overwrite with restarts, `POST /secrets/{name}/approve`
takes the sorted, deduplicated list of active readers. For multiple
replacements the body is `{"names":["a","b"],"targets":["api","web"]}`.
An import covers one namespace. The query on both routes selects that
namespace for every name in the batch. Both lists are unique and sorted.
The first name and its namespace anchor both routes;
the targets are the union of the names' active readers. The daemon checks
the list against its own references and asks for approval before the CLI
writes to Keychain. The response is an opaque, short-lived byte array.
The CLI sends that array as the body of `POST /secrets/{name}/restart`
after the write. The daemon consumes it, rechecks the plan, and streams
progress with a `revive` batch receipt. An expired, reused, or mismatched
approval fails. A failure after the write leaves the new value stored.
The value never crosses the socket.

## Transport

HTTP/1.1 over a Unix domain socket: default `~/.necroproc/daemon.sock`,
overridable by `NECROPROC_SOCKET` or `server.socket` in the config. Bodies
are JSON (`serde_json`); SSE frames carry `data:` lines only. Clients use
`reqwest` pinned to the socket; there is no TCP listener.

A client that finds no daemon raises one: the connect ritual probes
`/health` on a doubling, jittered backoff, and on the first failed probe
re-executes `necroproc daemon` detached with the discovered config file.
The raise is guarded twice: the summon pre-flight judges that file with
the boot pipeline — a config the daemon's boot would die on is named
verbatim, exit non-zero, nothing exec'd (summon-gated: a running daemon
outranks its on-disk file) — and the boot-death watch `try_wait`s the
child per retry tick, so a daemon that exits before serving fails fast
with `the daemon exited during boot — see ~/.necroproc/daemon.log` (one
final probe first, so the loser of two racing summons reads the bind
refusal as the rival's win and connects).

Errors are non-2xx statuses with an `ApiError` body:

```json
{ "error": "the process was never summoned" }
```

## REST endpoints

For CLI process and task arguments, including `--process`, the client
fetches `GET /workspaces` once if any name lacks `/`. It compares its
working directory with each returned directory, canonicalizing paths
where possible and otherwise collapsing `.` and `..` lexically. The
closest matching directory (self or ancestor) supplies the prefix for
all bare names. A missing member never triggers a second choice.

If multiple workspace names share that directory, the client asks once
in name order, before opening a TUI or starting any action. Typing
filters by case-insensitive substring and preserves name order. Up and
Down move the highlight, Enter chooses and Escape cancels. Both stdin
and stderr must be terminals. Cancellation or a noninteractive tie
fails with the directory, choices and `<workspace>/<name>` syntax.
A directory miss or a 404 from a daemon without this route leaves
the original operands intact. The following rules apply after this step.

`GET /processes` and `GET /describe` both carry `root_workspace`
(a string, `default` for an implicit root) and `workspace_required`
(true when included files declare workspaces). A client reading a 0.6
response without these fields matches names literally. `status NAME`,
`describe NAME` and `--process NAME` use the same rules as the daemon:

- `workspace/name` selects the qualified identity. `default/name`
  selects a bare identity. `current/` is reserved for config references.
- When `workspace_required` is true, a bare operand fails even if a
  bare identity exists. Otherwise a bare operand selects the root workspace.
- Encode names as a single path segment or query value, for example
  `GET /processes/ops%2Fapi/output`. JSON requests use `ops/api`.
  Responses and events carry catalog identities, including bare names
  for the implicit workspace. A client targeting a bare row when a
  prefix is required sends `default/name`. Long-lived streams use this
  explicit spelling even when optional so a reconnect after config
  apply still targets the same process. Resize grants and release
  events identify the process by its catalog name.

`GET /describe` returns `processes` and `tasks` alongside these fields. Processes
are sorted by name. Tasks follow declaration order. Clients treat a missing
`tasks` field from a 0.6 daemon as an empty list and filter both lists
locally for `describe NAME`.

Each `TaskDescription` contains `name`, the unexpanded `command` (`cmd`
and static `args` joined with spaces), `parameters`, `depends_on`,
`categories` and `secrets` (keychain names only). Positional parameters
appear in declaration order with `name` and `kind` (`required`, `optional`
or `wildcard`). An optional parameter with a default includes the `default`
string. For example: `{"name":"schema","kind":"optional","default":"public"}`.

| Verb & path | Body | Reply |
|---|---|---|
| `GET /health` | — | `HealthFrame { version, sealed }` — liveness, daemon version and whether an intact seal covers the applied config. Missing `sealed` defaults to false. A missing version reads as UNKNOWN and triggers the mismatch check. |
| `GET /processes` | — | `ProcessesSnapshot` — every process's `ProcessSummary` |
| `GET /tasks` | — | `TasksSnapshot { tasks }` — name-sorted `TaskSummary { name, state, pid, categories, depends_on }` rows. `depends_on` lists the run's direct process dependencies until release, then `[]`. Never-run tasks are `idle`; dismissed outcomes are omitted. |
| `GET /workspaces` | — | `WorkspacesResponse { workspaces }` — one `WorkspaceSummary { name, cwd }` per distinct workspace and absolute directory in the active config, sorted by name then directory. The daemon expands `cwd` before resolving it against the declaring file's directory, the default when omitted. An unnamed root contributes `default` at its directory. |
| `POST /tasks/refresh` | — | 204 after dismissing all finished successes and failures, including `deps-failed`. Returns 409 if none remain. |
| `GET /categories` | — | `CategoriesResponse` — the respected config's merged registry, one `CategorySummary { name, members }` per category in the registry's resolved order (walk order, first declaration keeping its seat); `members` lists the processes whose memberships carry the category, in the catalog's name order (the same list a category pin walks), so the counts DERIVE from the members. A declared-but-unmembered category is a row with an empty `members` — the verb refusals (below) do not apply here; the reply is a read, not an aim |
| `GET /describe` | — | `DescribeResponse` — the catalog's self-description: one `ProcessDescription` per process, in the resolved map's own order (name-sorted). The top-level `summary`/`description` are the implicit default preset's when the process declares no explicit presets (the shorthand's prose), else the `default_pin_preset` preset's (the variant a bare pin raises) — present whenever that preset declares either, a fallback deliberately duplicating its per-preset section. Top-level `command`/`depends_on` ride ONLY for an implicit-default process; `command` is the launch line AS WRITTEN (`cmd + " " + args.join(" ")`, inline `$VAR` references intact — the expansion happens at spawn time). `presets` carries the EXPLICIT presets only — an implicit-default process serves an empty vec (its facts spoke at top level); each `PresetDescription { name, summary?, description?, command, depends_on, deferred }` is the variant's own facts (`ProcessDescription` also carries top-level `deferred` for implicit-default processes). A pure read of the CURRENT config: sync included, nothing running required |
| `GET /screen` | — | `ScreenGeometry` — the world's current `rows`/`cols` and its `scrollback_capacity` (the scrollback budget in bytes; the clients seat it as is — the daemon's engine is theirs) |
| `GET /processes/{name}/output` | — | the ANSI-colored dump of the current screen; `?history=true` prepends the stored scrollback (the whole stored screen — `dump --history`'s shape) |
| `GET /tasks/{name}/exec` | optional `framed=true`, repeated `arg=` in order | Missing required or surplus values return 409. Gate process dependencies, start one run and stream its output. The response header `x-task-input` grants input to this run; `x-task-stdin` is `executor`, or `hook` when the last `before_init` hook pipes the task's stdin to EOF and the executor's bytes have no way in. |
| `POST /tasks/{name}/input` | `x-task-input` and streamed bytes | 204 on completion. A missing run, wrong grant, second writer or hook-piped stdin returns 409. |
| `POST /tasks/{name}/abort` | — | `AbortTaskResponse { state, stopped }` after cleanup; `stopped` is false when already at rest. |
| `GET /tasks/{name}/trail` | — | Latest terminal history followed by live bytes until this run ends. |
| `POST /processes/{name}/restart` | — | `RestartResponse` — restart in place without waiting for dependencies, killing the old child if live. On `deps-failed` or `degraded(dependency)`, flip to `retrying-deps` and repair the closure first. The plain reply predicts the next attempt; the stream reports the settled verdict. |
| `POST /processes/revive` | — | `ReviveResponse` — every failed process kicked in one pass: `Crashed` corpses through the revive rite, `deps-failed` holds through the retry command, each its own detached walk |
| `GET /secrets/{name}/references` | — | `SecretReferencesResponse` — the rotated secret's readers: one flat row per (process, preset) whose instruction's top-level `secrets` list declares the requested namespace and name, each row `{ process, preset, state }` carrying the process's CURRENT state, read at query time (a multi-preset process yields one row per referencing preset), the rows sorted preset-major, name-sorted within. The hooks never answer — they live outside the forest, their secrets read at their own run; a name nobody declares is an empty list, never a refusal (the keychain's truth is not the daemon's to check) |
| `POST /pin` | `PinRequest { names, preset?, categories? }` — names and categories are exclusive (both non-empty refuses); `categories` names entries of the respected config's registry, each resolving to its member processes in the catalog's name order, an unknown category AND a declared-but-unmembered one refusing the verb with the category named. The explicit `preset` seats ONLY on the single-name aim — a multi-name or category pin drops it (no single preset can be known to fit every process), and the arming sweep resolves every targeted name its own preset instead: a pinned name keeps its armed preset (a bare re-pin never re-configures it — the explicit single-name `--preset` is the only preset-change gesture), an unpinned name arms its `default_pin_preset`, duplicates dedupe; an unknown preset on the aimed name refuses whole before anything arms | `PinResponse` — per-name outcomes (the RESOLVED set); the armed walks run CONCURRENTLY and RIDE TO END: a walk's refusal never stops its peers, the landed staying pinned (the pin declaration's own law), and the verb fails only when something refused — the aggregate naming every refused root with its verdict. Pins the dependency closure, each node gated on its own direct deps. The pin is DECLARED on entry: the registry record and its `pinned` event speak at the walk's population stroke — the glyph flips while the closure still raises — and the record is not a transaction: a failed walk's declaration stands (the user unpins explicitly). A mid-walk kill landing `banished` — an unpin racing the pin — concludes the walk cleanly, the resolved preset still the reply |
| `POST /unpin` | `UnpinRequest { names, categories? }` — the same exclusive aim, the same resolution, the same named refusals; every aimed name must exist — a stranger refuses the whole request (the frozen 404) before any pin moves | `UnpinResponse` — the released names; the batch walk is TOLERANT: a not-pinned target skips (never in the reply), the request succeeds when at least one target released, and only a batch that released nothing fails — the aggregate naming every held target with its verdict, in the request's order. Each release lands at rest (the kill ladder walked, the child reaped); death only when nothing else holds the process |
| `POST /resize` | `ResizeRequest { process, rows, cols, token }` | `ResizeResponse` — the seat holder sets the named process or task's geometry |
| `GET /config/pending` | — | `PendingConfigResponse` — the pending state: `none`, `pending {digest}`, or `error {message}` (the loader's verdict verbatim) |
| `POST /config/apply` | — | `ApplyConfigResponse { digest, diff }` — the acknowledge: the pending swaps into CURRENT and the DIFF is classified — removals released, additions installed, the kept walks KICKED DETACHED (the reply does NOT wait a walk's gates and ladders; the walks answer with their own banners and lifecycle events); the applied composition's files become the watcher's watch set; 409 with nothing appliable pending |
| `POST /config/discard` | — | `DiscardConfigResponse` — the pending is thrown away, the files on disk untouched; 409 with nothing pending |
| `POST /config/seal` | — | `SealConfigResponse { digest }` — macOS only; 403 if the owner declines, 409 for a pending change or stale approval |
| `POST /config/unseal` | — | `UnsealConfigResponse {}` — macOS only; idempotent, no dialog |
| `POST /config/rescan` | — | `PendingConfigResponse` — the watcher's scan re-run on demand (the watcher's own body, minus the debounce; the `ConfigChanged` announcement fires like any settled edit): the POST-scan pending state — the rescue when the last pending change was discarded by accident (the same composition re-derives the same digest; what the daemon respects stays silent `none`) |
| `POST /shutdown` | — | `ShutdownResponse` — announce `shutting_down`, release every pin, let children exit, then reply with the announced count and exit |

The client verbs over these endpoints (`necroproc config verify/apply/
discard/rescan/seal/unseal`, `necroproc shutdown`) share the daemon-bound law: one
probe, no auto-summon — with no daemon running, apply/discard/rescan/
seal/unseal/shutdown do nothing (a themed note, exit 0), while `verify` falls back to
judging the local config file alone with the boot pipeline (a broken
file's verdict verbatim, exit non-zero). The 409 refusals render as the
daemon's own words. Outside macOS, `seal` and `unseal` refuse before
probing the daemon and exit non-zero. Both routes are absent there.

### Task streams

Send one percent-encoded `arg` per value, for example
`?framed=true&arg=two%20words&arg=&arg=--watch`. The empty value counts.
The daemon fills `parameters` in declaration order, appending the result
after fixed `args`. Values and defaults are literal; `$NAME`, `${NAME}`
and `$$` pass through unchanged. A final wildcard consumes any remaining values.
Argument count errors precede approval and leave the last run intact.

Refresh affects every client. It preserves running tasks and terminal
history. `trail` and `abort` still read the latest run. The next `exec`
restores the listing. A task's categories come from the current config;
the members returned by `/categories` remain processes only.

`exec`, `inspect` and `abort` can summon the daemon. On macOS, `exec`
checks the task, its `before_init` hooks and the process dependencies it
will start or retry for secret use and seal requirements.
`inspect` and `abort` never prompt. A task stays outside process listings.
Unknown task names return 404; a process name or a second execution
returns 409. An idle task's trail reads `NAME has never run`.

While dependencies start, the run is `summoning`. A refused dependency
gate ends the stream with `deps-failed` and exit code 1 before task
initialization. Every run releases its dependencies before sending the
exit frame. Shared and pinned processes stay up.

`necroproc exec` claims `/sse/resize-seat?process={name}&task=true`
and posts `/resize` before starting the task. It holds the stream for
the run and repeats the size probe on SIGWINCH. A direct task execution
request without a resize seat uses the daemon's boot geometry.
An interactive executor forwards raw input, including Ctrl-C.
For a pipe, EOF sends the terminal's canonical end-of-file control bytes.
The grant is single-use and expires with the run. Dropping the execution
body stops the child. The read-only trail takes no seat and dropping it
leaves the run alone. Each run replaces the previous terminal.

Execution streams raw octets by default. The CLI requests `framed=true`
to distinguish an exit status from arbitrary PTY bytes. Each data frame
starts with a four-byte big-endian length. Zero length introduces a
single exit-code byte. The CLI writes only data to stdout and fails if
the stream ends before the exit frame. Each daemon banner occupies a
complete data frame. When stdout is redirected, `exec` strips terminal
codes from frames matching the stamped task banner format. The wire
and stored trail retain the original styling.

### Start conflicts

`GET /tasks/{name}/exec` checks new dependency starts before opening
the stream. A `conflict_with` refusal returns HTTP 409 and leaves the
previous trail intact. Task execution has no force override.

`POST /pin` keeps an identical live or in-flight pin. A same-preset pin
on a crashed or `deps-failed` root starts a retry, whether already pinned
or held by another process. A different preset starts a swap. Other requests refuse
while a root restarts, swaps or dies. A summoning, rising or retrying
root accepts only its raise target. Both faces return plain HTTP 409
before approval or registration: `app is swapping to b — ask again when
the walk lands` (also `restarting`, `summoning`, `rising`, or `retrying
its dependencies`), or `app is dying — ask again when it lands`.
Retry after landing. A swap that loses its target or fails `on_restart`
restores the running preset on a still-held pin. The plain 409 and the
stream's `failure` frame carry the same reason, for example
`pin failed: app: on-restart #1 failed (exit 127)`. Pinning again retries
the hook. A later dependency gate refusal keeps the new preset.

`POST /pin` and `POST /config/apply` check new starts and destination
presets, including new dependencies, before any mutation or SSE header.
One `conflict_with` declaration on either selected preset blocks both
start orders. Both routes account for processes the request removes
or releases through the dependency cascade. A swap that drops the last
edge to a conflicting peer can proceed. Another pin, a surviving
dependency path, or a concurrent start reservation still blocks it.
A peer another request is stopping blocks until `banished`.
A blocking peer returns HTTP 409 with an
`ApiError` such as `conflict_with: api (prod) blocked by local, proxy`.
The `conflict_with:` prefix distinguishes this from stale approval.
The CLI and TUI display the refusal without retrying.

`?force=true` skips this check for the entire request. Omitting `force`
or setting it to `false` enforces the check. Force does not stop peers,
change future requests, override invalid configuration, waive owner
approval or skip dependency gates.

## The verb progress streams

The streamed control verbs — `POST /pin`, `POST /processes/{name}/restart`,
`POST /processes/revive` — have two faces. The plain POST holds
until the walk concludes and replies the JSON DTO, exactly as always. The
same POST with `Accept: text/event-stream` streams the walk instead: the
daemon answers `200` + `text/event-stream` at once, each `data:` frame
carries one `WalkProgress` event (named `progress`), and the walk runs in
its own task — a client dying mid-walk never interrupts it, the reply DTO
lands as the terminal frame (`{"success": <the reply DTO>}`), and a walk
that fails ends the stream with `{"failure": {"node": …, "reason": …}}`
naming the process that actually failed (a dependency of the targets when
a closure node fell), the verdict verbatim.

THE REGISTRY LAW: every streamed face registers into the operations
registry (`GET /sse/operations` below) — the entry inserts only after the
verb's initial validation passes, so a refused task (an unknown name, zero
candidates) replies its plain HTTP error and the registry never hears of
it. The registry taps the same progress channel — every frame the issuer's
stream hears, the feed hears too — and the conclusion broadcasts there
once, the entry leaving the snapshot at that stroke. Membership rides the
face: a verb registers on the face that broadcasts `WalkProgress`, and a
verb that gains one later joins by the same law; the verbs without one
(unpin, apply, discard, rescan, shutdown) reply directly, exactly as
always.

The frames follow the `State` dialect: the walk's stages are bare
hyphenated strings, and the payload frames are objects. `validated` is the
one stage with a payload — the operation's DIRECTLY-AFFECTED set, each
target carrying the preset its walk arms (the pin swarm's per-name
resolution; `preset: null` on the preset-less verbs — the restarted
name — beside it, for a `deps-failed` hold, the affected closure its
cascade will flip — the kicked corpses and holds), so a client can
render the operation's rows
before anything waits. Every target's dependency closure rides the
snapshot's dep edges, never this stream: the closure's own spawns,
checks, and hooks merge into the target's single dep stage
(`waiting-healthy-deps` — or `waiting-new-deps` for a preset swap's fresh
closure), spoken when the walk ENTERS the closure (its first member about
to raise) and reported once no matter how deep the closure runs — so a
client acting on the walk's first move sees the whole of the wait. The
per-process truth stays with the lifecycle stream.

Per verb (the full walk; a walk that reuses or skips a stage simply
omits its frame — a stage only names a wait the walk actually sat in):

- `pin`: `validated` → `waiting-healthy-deps` → `waiting-pre-spawn` →
  `waiting-spawn` → `success`.
- `restart`: `validated` → `waiting-kill` → `waiting-postmortem` →
  `waiting-pre-spawn` → `waiting-spawn` → `success`. On a `deps-failed`
  hold the verb is the retry command (the flip) and the stream follows
  the cascade it starts: `validated` (the target beside the deps its
  cascade flips) → `waiting-healthy-deps` → the target's own raise
  stages → the terminal, shaped by the hold's landed state — `success`
  when the hold settles alive, `failure` naming the target with the
  settle watch's verdict otherwise: a gate refusal, a corpse, or the
  preempt — a concurrent kill's claim flips ANY state (the walk's own
  transients included), the bounded ladder lands `banished`, and the
  verdict says so in its own words (a concurrent kill owns the ending;
  never "still retryable" — the prior shape is gone).
- `pin --preset` (the preset swap): `validated` → `waiting-kill` →
  `waiting-postmortem` → `waiting-new-deps` → `waiting-pre-spawn` →
  `waiting-spawn` → `success` — the mark's walk kills the live attempt
  first (the previously-pinned order: kill, then the fresh closure's
  tempo — `waiting-new-deps` is the swap voice's own dep stage, spoken
  when the drive enters the fresh closure). This stage includes the
  wait for retiring peers named by the incoming closure, even when the
  new preset has no dependencies. The wait follows retiring cleanup
  and precedes the first fresh spawn. It expires after 60 seconds
  with a warning; the walk continues.
- `revive`: `validated` (the kicked set) → the walks' stages
  MERGED — the corpse rites' `waiting-pre-spawn`/`waiting-spawn`, the
  holds' cascades' single `waiting-healthy-deps` — then `success` with
  the kicked receipt once every walk lands. A batch that fails ends at
  the first failure's node; the remaining walks keep walking (the walks
  proceed independently, as ever).

`shutdown` and `unpin` stay plain POSTs (no stream, no operation row:
the unpin's reply lands at rest — each release's kill ladder walked,
the child reaped — and shutdown's reply arrives at the settle). One
operation is
one channel: every frame a walk writes reaches every reader of that
operation's stream, in order — but there is no registry to attach to a
stranger's operation; a stream belongs to its POST.

`ProcessSummary.cwd` carries the member's `cwd` as written. Under a
workspace `cwd` an omitted value is reported as `.`, the workspace directory.
A `ProcessSummary` is the fact sheet the wire law promises: `name`, `state`,
`health` (the current attempt's readiness verdict: `none` — no check
configured, the implicit default — `pending`, `healthy`, `failed`),
`pid` + `uptime_ms` (the live states only: `alive` and `degraded`),
`restarts`, `last_death` (the witnessed
ending, including `{"attempt":1,"reason":"deps-failed"}` when the
gate refused after ending attempt 1), `pinned`, `active_preset`,
`default_pin_preset`, `default_dep_preset`, `presets` (the picker's
catalog — each `PresetSummary { name, depends_on, deferred }`), `depends_on`,
`cyclic` (the direct deps participating in a cycle in the catalog's union
dependency graph), `deferred` (whether the active or default-pin preset is
a deferred dependency), `cwd` — the dependency/preset/deferred/cwd fields all
resolved to "what matters right now": the selected instruction's if a
preset is selected, else the default-pin preset's. `cwd` speaks the
CONFIG's vocabulary — as written, inline `$VAR` references and
relative forms intact; the expansion + anchoring happen at spawn
time, so the wire never claims a resolved value the config didn't
say.

### Readiness checks

A dependency in `alive` opens the spawn gate once its `check` passes.
Without a check, `alive` is ready immediately. Either `degraded` cause
also opens the gate. One method per check; the menu grows as the
methods land:

| method | shape | passes when |
|---|---|---|
| `log` | `log: { pattern: "…", timeout: "10s" }` | the attempt's output grows a line containing `pattern` |
| `timeout` | `timeout: "3s"` | the attempt survives `3` seconds — healthy at the deadline |
| `http` | `http: { url: "http://127.0.0.1:8080/healthz", status: 200, frequency: "300ms" }` | the daemon's GET of `url` answers `status` |
| `port` | `port: { host: 127.0.0.1, port: 5432, frequency: "300ms" }` | a TCP connect to `host:port` succeeds — someone is listening |
| `uds` | `uds: { path: /tmp/pg.sock, frequency: "300ms" }` | a Unix-stream connect to `path` succeeds — the socket is served |

The probes are the DAEMON's — the daemon asks the endpoint (the
localhost control plane; `http` speaks plain HTTP) and re-asks at the shared
probe interval while the window is open, so the pass lands on the
first conforming answer, not the first ask. `http` reads the STATUS
(default 200 — the wrong status, a refusal, or a hung endpoint keeps
the check pending); `port` needs only the CONNECT (a bare connect
proves someone is listening — the protocol above the port says
nothing the daemon could judge); `uds` is the same connect on a
Unix path — and it gates on the connect, never a stat, because a
socket file can outlive its listener (the exists-but-deaf trap:
existence alone never opens a gate); every connect/request is
bounded, so a black-hole address is a failed probe, not a parked
one.

A check is attempt-scoped and latched (a restart re-evaluates) — and
the pass IS the `rising → alive` transition: a checked attempt executes
as `rising` with `health: pending`, and `alive` means ready. Every
method carries a `timeout` — the verdict window (default 10s;
durations speak one vocabulary: a bare number is seconds — `10` — and
the humanized string `"10s"`, `"500ms"`, `"2m"` says the same; the
EMISSION is always the humanized form) — a check
that has not passed within it is the DAEMON's verdict
`healthcheck-failed` — the attempt is killed, the death banner and the
`last_death` record speak `crashed #N (healthcheck-failed)`, and the
waiting dependents' gates refuse on the corpse without burning their own
window. The `timeout` method's window IS its pass — the check fires
exactly at the deadline, so the verdict can never draw first: a death
before the deadline is the crash path's ending, and the survival gate
never opens on a corpse. The corpse is revivable like any other. Absent
`check`, `alive` is ready.

### Continuous checks — `degraded`

Only the probe methods — `http`, `port`, `uds`, the complete menu —
go CONTINUOUS, and only when the check declares a `frequency` (same
duration vocabulary; zero is refused — a zero
cadence is a hot loop, not a schedule; `log` and `timeout` are
edge-triggered forever and refuse `frequency` structurally). The
latch is the ENTRY: the first success opens the gates AND starts the
watch — the probe keeps re-asking at that cadence for the attempt's
whole life. A failed probe (wrong status, refusal, a deaf or vanished
path, or an ask that
exceeds the `timeout` — the dual role: the window governs the latch,
the same value bounds each watch-probe) DEGRADES the attempt: the
state rides `alive → degraded(check)` and the health fact rides to
`failed` in the same stroke. The next passing probe SELF-RECOVERS it
(`degraded(check) → alive`, `healthy`). No hysteresis: one failed
probe degrades, one passing probe recovers. The continuous rule is
STRICTER than the latch rule: during the latch a deaf path keeps the
check pending (the child may merely be slow to bind), but in the
watch the same deafness is a failed probe — `uds`'s exists-but-deaf
trap degrades, and so does a plain unlink.

What `degraded` is NOT: not a death. The child keeps running (same
pid, `attempts` unchanged), no banner speaks, no cascade fires.
Death paths always win — a degraded attempt dies through the
existing watcher exactly as an `alive` one does, and a recovery
never resurrects a dying attempt. The whitelist: `degraded`
behaves EXACTLY like `alive` — kill (unpin release), restart (the
in-place bounce for the check cause; the deps-failed shape — the
re-kick — for the dependency cause), unpin, preset swap, resize:
all legal, same refusals otherwise. The spawn gate accepts both
`degraded(check)` and `degraded(dependency)` because the attempt is
still running, even when its health reads `failed`. A dependent can
start without waiting for recovery or restarting the dependency. No
protocol shape change rides any of this: `degraded` is a `State`
variant on the existing fan-out, and `failed` was already in the
health fact's vocabulary.

### The dependency degrade — `degraded(dependency)`

A direct dependency's death marks every live DIRECT dependent
`degraded(dependency)` — degraded, ALIVE: the same child keeps
running (same pid, `attempts` unchanged), no banner speaks, no walk
runs. The mark lands by each dependent's OWN watchdog (the
dependency watch), never by a relay cascade, and the stop is
STRUCTURAL: each node watches one hop only, so a dependent-of-a-
degraded-child stays `alive` — a degradation is not a death. The
trigger set is exactly the death set: the dep lands `crashed(_)` or
`deps-failed` (a hold is a dependency loss for every live
dependent — the swap abort's kill included). The check cause
overwrites to the dependency cause (the freshest verdict speaks);
every command state is untouched (the gate owns those); replays
bump nothing.

The recovery is the WATCHDOG's: the moment every direct dep of the
active selection reads `alive` again, the mark flips back — `alive`
when healthy, `degraded(check)` when the continuous check is still
failed (no flicker — the probe would only re-mark within one
interval). NO walk runs on recovery: the child never died, the mark
just follows reality — the no-auto-recovery rejection stays intact
(it forbids resurrecting CORPSES; nothing here spawns anything).
The probe keeps running over the mark on both causes — the child
runs — and its guards are strict: a pass recovers ONLY
`degraded(check)` (never a dead dependency), a fail degrades ONLY
from `alive` (never overwriting the dependency cause with the check
cause).

The wire: `degraded` carries its cause — `{"degraded": "check"} |
{"degraded": "dependency"}` — externally tagged beside the string
states; every client reading `state` sees WHY the child is unwell.
The spoken face is ONE vocabulary on every surface — the status
tree's rows, the TUI tree rows, the monitor's live strip, the
progress rows, and the dashboard table's cell all say `degraded
health` / `degraded deps` (the table's terse words ARE the global
words; no em-dash cause form — the crash keeps its
`crashed — <reason>` dialect).

### The sweep and the degrade

`revive`'s candidates match `crashed(_) | deps-failed` — a
degraded dependent drops out AUTOMATICALLY, and the mass-revival
story is restored for free: the sweep re-kicks the corpse, the
corpse lands `alive`, and every dependent's watchdog flips the mark
back — no verb touches the parents, the recovery IS the watchdog.
Fresh pins, dependencies raised for a parent, preset swaps and config
applies that replace a vanished preset retry crashed or held direct
dependencies before waiting for readiness. A failed retry can leave
the parent `deps-failed`. An in-place restart or corpse revival instead
starts missing dependencies without waiting and leaves existing failed
dependencies alone. A successful child over a dead dependency runs as
`degraded(dependency)`. Batch revive handles each corpse this way and
retries each hold.

For `restart`, a
`degraded(dependency)` target follows the `deps-failed` shape — the
retry cascade flips the dead direct deps into their own walks (the
re-kick), awaits the gate, raises. If the gate refuses while the child
is still running, the target returns to `degraded(dependency)` with
the same PID and uninterrupted uptime. The notice reads
`spawn #M (deps-retry) refused (degraded deps)`.

### Geometry and the resize seat

`GET /sse/resize-seat` is the claim. Granted, the stream's first event is
`granted` carrying the seat's token — the only delivery of the token
anywhere on the wire. Held, the claim refuses (409): one holder at a time.
The holder's window posts `POST /resize`; `rows`/`cols` are **child-sized**
(the window minus the client's own chrome — the TUI subtracts its four
chrome rows, a raw `tail` subtracts nothing), and `token` must echo the
grant: the wrong or missing token refuses (409). For a process, the
daemon updates its screen and live PTY and broadcasts `Resized`.
For a task, `exec` sends the terminal size or 24×80 if no terminal
answers. The daemon stores the size for PTY creation or resizes the
running task. Dropping the stream releases the seat. Only a process
seat broadcasts `ResizeSeatFreed`.

## The output tape

`GET /stream/{name}/output` is the process's output as raw bytes: the
answer is `200` `application/octet-stream` (chunked), open for the
daemon's lifetime, and the body IS the tape — no SSE fields, no
base64, no record header. With `?history=true` the body opens on the
snapshot render (the same bytes the SSE route base64s, under the same
no-gaps order) and then carries every live chunk verbatim, in pump
order; without the query it carries the live chunks alone. A consumer
that asked for history feeds the body to its terminal; a `tail`
writes it out. The route exists because the double encoding costs
CPU on both sides, not because the old one lies. An unknown process
refuses with the same 404 `ApiError` shape as every read route.

**The client's order**: clients open THIS route first. An older
daemon has no tape route — its absence is a bare 404 (an empty body,
where the daemon's own refusals always carry the `ApiError` JSON) —
and the client opens the SSE face instead, adapting its two events
into the same items.

**The recovery is the client's own**: a dropped body probes
`GET /health`. Answered — the client says so with a reset to its
consumer (a terminal is reset; a follower speaks the gap on stderr),
waits its connect backoff, and re-subscribes with the same history
flag. Unanswered — the stream ends, as it does when a re-subscribe is
refused for a name that is gone (the `ApiError` 404), or after three
re-subscribes that end before a byte (the goodbye race). The quiet
window is what makes the recovery cheap: the daemon has already
waited for quiet, so a re-subscription lands with the pump idle and
the client needs no calm-detection of its own.

**The quiet window** governs both output routes, one law: a lagged
subscriber (the 1024-chunk ring overflowed behind it) is never cut
mid-stream — the ring pushes what it still holds through, every pushed
payload restarts a 500 ms clock, and only 500 ms of true quiet ends
the body (cleanly, as the goodbye does; the goodbye outranks it). A
drop never lands in a flood, and a subscriber that never lags has no
window. On the SSE face an ended body reads to an old client as a
dark daemon; the recovery — a fresh subscription, landing with the
pump idle — is the client's own.

## SSE streams

### `GET /sse/output/{name}` — a process's screen

The older face of the output tape. It stands for two reasons: CLIENTS
older than the tape route (they speak `/sse/output` only), and
DAEMONS older than it (the client's fallback above — the tape route's
bare 404 sends a current client here). The quiet window governs it
too — one law, both faces.

1. `snapshot` — the screen + scrollback rendered (SGR runs and row
   separators only — CRLF, a trailing relative cursor restore: the
   dump's law, as `GET /processes/{name}/output` writes it),
   base64-encoded (standard alphabet, newline-free).
2. `output` — every live byte from then on, base64-encoded, the same stream
   the pump feeds the screen. Restart-immune: the new attempt's spawn
   separator arrives as bytes, not as a re-snapshot.

These frames decode to the same bytes the octet tape carries. `tail`
can write the raw tape directly. `attach` and the TUI feed complete
decoded frames to their terminals so a buffered hook dump stays one
parser operation.

### `GET /sse/events` — the lifecycle hub

One event name, `lifecycle`; the `data:` is a `LifecycleEvent` JSON:

| Variant | Payload | Meaning |
|---|---|---|
| `state` | `name`, `state` | a process left its previous state — every transition, including `summoning`, `crashed`, `banished` |
| `task_state` | `name`, `state` | a task changed state, or refresh dismissed its outcome (`idle`). Re-read `/tasks` for the current list. |
| `pinned` | `name`, `preset` | pin established (or preset-swapped onto a live root) — spoken at the declaration stroke, the walk's population beat, not the landing |
| `unpinned` | `name` | pin released |
| `shutting_down` | `unpinned` | The daemon announces shutdown once, before marking processes `dying` or releasing pins. `unpinned` counts pins at that instant. Both `POST /shutdown` and the daemon's SIGINT use this path. |
| `pruned` | `name` | an auto-raised dependency reaped by the prune cascade |
| `selection` | `name`, `preset?` | preset chosen / cleared / swapped |
| `resized` | `rows`, `cols` | the seat holder resized the world — every window mirrors its panes |
| `resize_seat_freed` | — | the holder went away; the seat is claimable |
| `config_changed` | `digest`, `kind` (`pending`/`error`), `message`? | the config file changed under the daemon — a new PENDING change exists (last one wins). Nothing runs on this event: the acknowledge is a deliberate apply (`a` in the TUI, `POST /config/apply`) or a discard (`d`, `POST /config/discard`). An `error` kind carries the loader's verdict verbatim — the daemon is unaffected |
| `config_seal_changed` | `sealed` boolean | Emitted on seal, unseal, apply with a seal record, and break. A broken record stays false across applies until explicit sealing. |
| `config_applied` | `diff` `{released, restarted, added}` | a pending change was APPLIED — the diff ran and the catalog moved. The SAME DTO the apply verb's response carried: every client re-targets from it (the TUI drops released subscriptions, warms added panes, re-syncs summaries; a `tail` on a released name meets its stream's end) — and every window's config gate lifts, the receipt speaking in the pending note's place |
| `config_discarded` | `digest` | a pending change was THROWN AWAY (the `d` key, `POST /config/discard` — ours or a rival's): the daemon keeps respecting the old config, the file on disk untouched. Every window lifts the config gate and retires the pending note — nothing is left to choose |

The announcement has no replay. A listening window locks on receipt
and closes when the lifecycle stream ends cleanly. A window that misses
the event or follows an older daemon stays open on stream end.
An initiating window waits for its own shutdown reply.

States serialize snake_case (`"idle"`, `"summoning"`, `"rising"`,
`"alive"`, `"done"`, `"deps-failed"`, `"retrying-deps"`,
`"restarting"`, `"banished"`, `"dying"`); the payload shapes as
one-key objects — `Degraded` as
`{"degraded": "check" | "dependency"}` (the check cause is the
continuous probe's verdict, the dependency cause the dep-watchdog's
landing) and `Crashed` as
`{"crashed": <reason>}` with reasons `exited` (carrying `code`),
`spawn-failed`, `restart-failed`, `pre_spawn_failed`
(a `pre_spawn` hook failed — non-zero exit, the script refusing to
spawn, or its `timeout` group-killing it; the raise never exec'd the
command, and a revive re-walks the hooks), and the swap mark as
`{"swapping-preset": "<preset>"}` — the walk's command carrying its
target. The wire `State` IS the
entity enum, not a mirror of it. The death banner's own words ride
the postmortem walk's hooks as `NECROPROC_DEATH_REASON` (screen-only —
the wire itself gains nothing).

### `GET /sse/resize-seat` — the seat claim

First event `granted`, payload `ResizeSeatGrant { token }`. The stream then
rides open and silent until the holder goes away — the server's drop of it
is the seat's release.

### `GET /sse/stats` — the telemetry stream

One event name, `stats`; the `data:` is a `StatsFrame` JSON:

```json
{
  "sampled_at_ms": 1733478000000,
  "processes": [
    { "name": "api", "pid": 4711, "cpu_percent": 12.5,
      "memory_bytes": 52428800, "disk_read_bytes": 1048576,
      "disk_written_bytes": 2097152 }
  ]
}
```

The daemon-wide sampler refreshes the live children every 2 seconds and
marks the stream's watch — `cpu_percent` is the average over the interval
between the sampler's previous tick and this one (a row's first sample is
an honest `0.0`), `memory_bytes` is resident memory, and
`disk_read_bytes`/`disk_written_bytes` are the accumulated reads and
writes since the attempt's start. Telemetry is
latest-value: subscribing hands the frame standing in the watch at that
instant (the empty boot frame before the first tick), then one frame per
tick — a slow reader skips to now instead of replaying stale samples.
The frame carries ONLY live rows, the same gate as a summary's `pid`
(`alive`/`degraded`): a corpse or a rested name has no row, and absence
is the `None`. `sampled_at_ms` makes a frozen stream distinguishable
from a quiet one. `GET /processes` stays untouched — lifecycle and
config facts at their own cadence; join frame ⊕ summaries by name (the
TUI's dashboard table is the in-house reader: its bottom half is that
join rendered).

### `GET /sse/operations` — the operations registry

The feed every client reads — issuer or not — for the walk-carried verbs'
stories. Two idioms composed: subscribing hands the SNAPSHOT first, then
per-change events. The subscription is the no-gaps kind: the receiver
attaches before the snapshot renders, so an event either predates it
(its fact is already in the snapshot) or follows it — nothing replays,
nothing is lost.

1. `operations-snapshot` — the in-flight list, JSON-encoded as an array
   of `OperationView`. The entry: `id` (a daemon-lifetime counter, never
   reused), `kind` (`restart` / `revive` / `pin`), `targets`
   (the affected set — the streamed face's `validated` payload), `stage`
   (the latest walk frame, in the streamed face's own vocabulary, never a
   terminal), `registered_at` (ISO-8601 UTC at second precision).
2. `operations` — every change, the `data:` an `OperationEvent` JSON:

| Variant | Payload | Meaning |
|---|---|---|
| `registered` | `operation` (`OperationView`) | an operation entered the registry — spoken only to subscribers attached while it can still be seen in the snapshot; the latecomer's face is the snapshot |
| `progress` | `id`, `stage` (a `WalkProgress` frame) | a walk stage landed — the frame verbatim, the issuer's streamed face's own words |
| `concluded` | `id`, `terminal` (the terminal `WalkProgress`) | the walk concluded — broadcast ONCE, the terminal the verb's reply DTO (`{"success": …}` or `{"failure": …}`); the entry leaves the snapshot at this stroke |

The view is the whole story a foreign client needs: the dialog re-roots
the `targets` under the ownership law (name-sorted — the unreferenced
first, then the pinned — an affected process nested under the affected
holder that names it), the closure rides `/processes`' dep edges, the
per-node truth stays with the lifecycle stream. A late subscriber sees
what is still running — the settled truth reads from `GET /processes`.
An issuer's own streamed face is unchanged byte for byte: the registry
taps the same progress channel, and two faces read it.

The TUI reads the feed for its chrome: the summary line's
`N Pending background task(s)` counts the registry, and `o` opens the
operation summary — one section per in-flight entry, the verb and its
targets heading the section's own throbber, the rows reading the same
synced summaries every other surface reads. A section that concludes
while the dialog is up keeps its terminal glyph and stays until the
glass closes; the close is the flush, the next open seeding the
in-flight set alone.

### The config ledger — pending, apply, discard, rescan (the hot-reload foundation)

The daemon watches its resolved config path. A file event re-reads,
parses, and validates — the result becomes THE pending state (last one
wins; rapid successive edits leave one pending — the newest). An
INVALID config is a pending state too (`error`, the message verbatim);
the daemon keeps running on the old config without interruption. The
same scan can be run by hand: `POST /config/rescan` re-runs the
watcher's stroke on demand — the rescue when the last pending change
was discarded by accident (the file on disk still speaks the new
config; the re-scan re-derives the same pending, the same digest, and
it is appliable again). A re-scan of what the daemon already respects
is silent — nothing pending, nothing announced.

For example, `workspace: {name: ops, cwd: '$PROJECT'}` reads the
daemon environment with `server.env_files` then `server.env` overrides.
Use path variables only: clients see resolved directories. A server
env-file edit refreshes child environments immediately. A changed
workspace base also produces `config_changed` and a pending digest, even
with identical YAML. An undefined variable produces a pending error;
apply returns 409. `GET /workspaces`, bare CLI selection and member
bases continue to use the applied config until a successful apply.

Each process's own files are watched too (one watcher per process
handle — born at its first raise, retired at banishment): every
`env_files` entry the process declares —
process-level and across its presets, required or `optional` —
watched at its RESOLVED form
(a RELATIVE path anchored under the `PWD` the chain holds at the
entry's position — the declared `cwd`'s resolution, else the config's
own directory; an absolute or `~`
path as written — the expansion inputs are the spawn path's; a config
apply that moves a resolved path re-watches the new set), and the same for the
`watches` lists — process-level ⊕ the SELECTED preset's — at both
config levels (a preset swap re-targets the watcher onto the new
selection's set; an unselected preset's list watches nothing). The
restart classification, verbatim: a settled edit to a file feeding the SELECTED preset of a
RUNNING process restarts in place without retrying or waiting for dependencies
under the `file-change` voice (the
fresh attempt re-reads the file at raise — env resolution is
spawn-time — so new values flow with no further machinery; the
retiring attempt that reaches the next raise records nothing in
`LastDeath`); a file feeding only UNSELECTED presets does nothing —
the next swap or summon reads it naturally. Rapid successive edits
fold to ONE restart (the debounce), and a DELETED file restarts
nothing — the failure surfaces at the next raise, through the
existing spawn-failure family; the watcher never crashes the daemon
over a missing file.

In the TUI the pending note owns the keyboard: while it is up, `a` and
`d` are the only keys that answer — every other keybind is swallowed
(the note cannot be dismissed any other way; ctrl-c alone keeps its
reflex). A window that boots into an EXISTING pending discovers it
through `GET /config/pending` — the reconnector's audience — and
opens gated.

Moving a process to another workspace removes its old identity and
adds the new one. Changing a workspace `cwd` moves the anchor of every
member its file declares and restarts each running one, including those
with absolute working directories. Tasks use the new base on their next
run. Members of other workspaces are untouched.

Apply runs THE DIFF over the catalog, keyed by process NAME, and each
class gets its runtime action:

- **Removed** (a name the new config drops): RELEASED — surgical:
  unpin, kill ladder (under the grace the attempt was born under),
  metadata gone. The catalog no longer speaks the name — a follower's
  stream ends (the source is gone), the TUI drops the subscription.
- **Added** (a name the new config brings): INSTALLED as fresh `Idle`
  — never auto-pinned, never started by the apply itself; a kept
  dependent's added dep raises it through the standard gated machinery
  when the arc moves.
- **Kept**: the view syncs (the new config's vocabulary), then the
  classification runs — an execution change (`cmd`, `cwd`, `args`,
  `env`, `env_files`, `env_whitelist`, `strip_env_prefixes`, `secrets`) in the selected-and-running preset RESTARTS
  IN-PLACE without a dependency gate (on reaching `spawn #N (config-apply)`, no death banner, no
  `LastDeath`; the screen persists, the tail stays, the pin survives);
  a vanished running preset re-derives BY ROLE (the pin default for a
  pinned root, the dep default for an unpinned one), retries failed
  dependencies and waits for readiness before raising; a
  continuous-rule change (`frequency` on http/port/uds) TURNS THE
  WATCH OVER — the attempt is byte-identical, a Degraded latch clears
  to `Alive` (the new rule never made the old verdict), and the
  turnover speaks `healthcheck turned over · <the new rule>`; a
  `depends_on` change moves the arcs under the sole-holder latch (a
  solely-held dropped dep dies; a co-held one survives; an added dep
  is claimed or raised gated). A `deferred` change is CONFIG SYNC:
  the selected preset's flag updates on `/processes` before the reply
  and governs the next dependency gate and permit claim. Other edits — `stop_timeout`,
  `screen.clear_on_start`, `screen.preserve_scrollback`, `snapshot_file`,
  the latch check, `pre_spawn`, `postmortem`,
  `default_*_preset` — is CONFIG SYNC ONLY: the layers update, the
  next raise speaks new. The TEMPO governs every kill: kill-with-old
  (the birth capture), raise-with-new.
- `[server]` changes are warned (the socket cannot move mid-flight)
  and stored wholesale.

The response AND a `config_applied` lifecycle event carry the same
`{released, restarted, added}` diff — name-level facts, the one
vocabulary, DECIDED before any walk fires. THE REPLY DOES NOT WAIT
THE WALKS: a swap whose new dependencies must be raised and latched
healthy answers its client immediately (the facts are spoken; the
walks land in their own time). THE RETENTION LAW governs every swap
outcome: the preset is KEPT REGARDLESS OF OUTCOME — the
announcement rides the DECISION (the chosen preset is named the
moment the walk validates, before any kill — the user is never left
guessing; the separator banner still waits for the raise attempt),
with the birth grace captured at that announce so the kill still
walks what the attempt was born under. A gate refusal lands the swap
as a `deps-failed` HOLD: the new deps are kept, the old attempt is
killed under the captured grace, the abandoned deps prune, and the
restart verb's retry cascade completes the arc later. THE
BIRTH LAW stands: a live attempt keeps its BIRTH
instruction at the death edge — its kill grace and its postmortem
requiem speak what it was born under until it ends, whatever the
applied config says. Discard throws the pending away — the file on
disk stays exactly as the user wrote it.

## The separator grammar

The daemon talks at the edges of an attempt, never inside one — with ONE
deliberate exception: the continuous watch speaks mid-attempt (see below).
Each banner
is one dim (SGR 2) line written through the screen and the fan-out:

```
─── 2026-11-30T12:52:01Z · [development] · <body> ───\r\n
```

The middle token is the attempt's PRESET — the same selection the summary
row carries, so the line cannot disagree with it. The raise separator
speaks the preset the attempt was raised under (after a preset swap, the
NEW one — selection strictly precedes the separator). A death banner
names the current selection. If a swap stops the old attempt but its
dependency gate refuses, the banner names the new preset.
An unselected edge — a resize boundary on an idle process — speaks the
default-pin preset.

With `screen.clear_on_start: true`, the daemon prefixes the spawn
line with `\x1b[22J\x1b[H` (Ghostty ED 22, home cursor). The controls
and stamped line reach the screen parser and live subscribers as one
message before child output. ED 22 moves primary-screen rows through
the last nonempty row into scrollback within the configured budget. Other
banners never carry the prefix. The default is `false`.

Separately, `screen.preserve_scrollback: true` changes child PTY bytes
on the primary screen before parsing and live delivery on both routes.
The daemon replaces `\x1b[2J` with `\x1b[22J` and drops `\x1b[3J`.
Cursor movements, partial and selective erases, alternate-screen bytes,
hooks and banners pass through unchanged. The default is `false`.

Bodies, all in the one vocabulary:

- Task completion: `done #N` on success, `stopped #N (abort)` on
  cancellation. Nonzero exits and signals use the usual crash words.
- Raising: `spawn #N (spawn | respawn | manual-restart | preset-swap |
  revive | config-apply | deps-retry | file-change)` — why this
  attempt exists, and its attempt number (`config-apply`: a config
  apply's in-place restart — an execution change in the
  selected-and-running preset, or a vanished running preset's role
  re-derivation; when reached, the raise banner is the sole
  boundary. `deps-retry`: the raise the retry cascade performs — a
  `deps-failed` hold's deps came up and the gate opened; one token
  for every raise the cascade executes, the triggering verb's own and
  the flipped deps' alike. `file-change`: a watched file changed
  under the running selection — an `env_files` entry or a `watches` path
  feeding the selected
  preset of a running process was edited; one token for the whole
  watchable family, the separator does not distinguish which file
  kind tripped it).
- Death, witnessed: `crashed #N (<crash words>)`, `stopped #N (unpin)`,
  or `stopped #N (deps-failed)` — the same ending as `last_death`.
- Refused dependency gate without a death: `spawn #M (<reason>) refused
  (<landing word>)`. M is the expected next attempt, not consumed by
  the refusal. This notice neither changes `last_death` nor runs hooks.
- Geometry: `resized to R×C` — spoken on the new grid, right after it takes
  effect, in the boot line's rows×cols order.
- Continuous transitions (the mid-attempt exception): `degraded` when a
  continuous check's probe fails and `recovered` when the next passing
  probe self-recovers it — one line per LANDED flip, never on a probe
  that moved nothing, so a flap reads as alternating boundaries and a
  steady state stays silent.
- Snapshot: `dumped to snapshot` — the settle ritual's tail, spoken for
  each process whose screen the shutdown just wrote to its
  `snapshot_file` (a config `snapshot_file` that was summoned at least
  once). The stamp rides the screen like any banner — it lands in the
  flow, the row right after the screen's last content — and the
  snapshot file's copy of the stamp row carries its own dim bytes
  (header and reset, never a continuation of the banner before it), so
  a tail or suffix replay reads the boundary dim on its own. The
  viewport's emptiness trails the stamp.
- Restore: `restored from snapshot` — spoken at GRIMOIRE CONSTRUCTION,
  after the restored content, so the previous life reads as
  everything-before-the-line. The screen-persistence rule spans daemon
  restarts for snapshot processes: the first `status` / dump / TUI pane
  of a fresh boot already holds the previous life, the process still
  `Idle` with fresh counters (the restore brings back SCREEN CONTENT only —
  `restarts` counts THIS daemon's attempts). A file that carries no
  dump separator is not ours: warned, skipped, the screen boots fresh —
  a snapshot is runtime data and never bricks the boot. Across a
  restart cycle the seam reads stamped on both sides — `dumped to
  snapshot` at T1, `restored from snapshot` at T2 — stacking honestly
  across further cycles.

A restart that reaches its raise uses the raise banner alone. If the
gate refuses after retirement, the state lands first, then the death
banner, then the selected preset's postmortem hooks. A self-exit still
awaiting the death poll during a retry gets only its own crash banner.

## Geometry rules

- The daemon stores child-sized geometry: what the child's PTY stands at,
  `rows`/`cols` in that order everywhere the daemon speaks (`resized to
  R×C`, `ScreenGeometry`, config keys).
- Birth geometry: config `server.rows`/`server.cols` (env
  `NECROPROC_ROWS`/`NECROPROC_COLS` layered over them), floor 24×80; the
  auto-summon re-exec passes the summoning client's terminal size down as
  `--default-parser-row`/`--default-parser-col` rungs.
- The seat holder's POST is the world's truth: every screen and every live
  PTY (TIOCSWINSZ + SIGWINCH to the child's group) takes it; the child then
  speaks its own receipt in its own dialect (poltergeist prints
  `winsize RxC` — with an `x`), while the daemon's boundary line keeps
  `×`.
- `GET /screen` and `Resized` always agree once a resize lands; a client
  that resizes its own window without holding the seat changes nothing but
  its own pane's render size.
