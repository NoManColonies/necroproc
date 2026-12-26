![the necroproc logo — the boot splash](docs/assets/logo.png)

# necroproc

*necro*mancer + *proc*ess. A necromantic process manager: raise, pin, and
banish processes from one grimoire.

> **AI-built:** every line here was written by an AI coding agent under
> human direction, and every change was reviewed and committed by hand —
> [the full story](#ai-disclosure) is at the bottom of this file.

## What it's for

A wrapper that organizes the processes of local development. Declare each
one — the command, its required environment, the directory to spawn from —
and, where it makes sense, **presets**: named variants of the same process,
like `npm run dev` while working locally versus `kubectl port-forward` while
pointed at staging. Declare what depends on what (`api` needs `postgres` and
`redis`; the dev server needs `nginx`), and pinning bootstraps the closure:
`necroproc pin api` raises postgres, redis, and `api` in order, each gated
on its dependencies actually being up.

From there the daemon keeps the horde honest:

- **Crashes are witnessed, not lost.** The corpse holds its place until you
  revive it — one key in the UI, one verb on the CLI, or a batch rite for
  every corpse at once.
- **Failed swaps are holds, not reverts.** A preset swap keeps the new
  preset regardless of outcome: if its dependencies never came healthy,
  the swap lands as a `deps-failed` hold (the new deps kept, the old
  process killed) and a plain restart runs the retry cascade — flipping
  the failed deps, then raising.
- **Context switches are preset swaps, not edits.** Re-pin onto another
  variant and the process respawns with it.
- **Restarts are in-place** — same screen, same scrollback, a fresh attempt
  number — and **unpinning releases** a process only when nothing else
  still needs it. Batch releases are tolerant: `unpin a b c` releases
  what it can (a name that isn't pinned just skips), and only a batch
  that could release nothing fails, naming its targets.

No more terminal-tab archaeology or a hand-rolled bootstrap script: one
daemon holds the whole horde, and every window you open sees the same
truth.

## Getting started

On macOS (Apple Silicon or Intel), install the prebuilt binary with Homebrew
starting with the 0.6 release:

```sh
brew install NoManColonies/tap/necroproc
```

To build from source:

This project use Rust 1.100.1 pinned via `rust-toolchain.toml` (rustup should
fetch this automatically)

> `just` command can be installed from [https://github.com/casey/just]

```sh
# Install on host machine - `necroproc` command become available
just install
```

Or an installation without `just`

```sh
RUSTFLAGS="-C target-cpu=native" cargo +stable install --path .
```

First run: seed the config. `necroproc` reads it from `--config` when
given, else `NECROPROC_CONFIG` when set, else `./necroproc.yaml`, else
`~/.config/necroproc/necroproc.yaml` — and a missing slot kills the
daemon's boot, so a verb against a virgin machine refuses fast with the
slot named and the seed taught: `processes: []` alone is a valid
grimoire, and `examples/necroproc.yaml` plus the JSON Schema
(`necroproc schema`) are the worked examples.

## How it works

A **daemon** owns your processes — it summons each one into its own
pseudo-terminal, keeps the child's full screen and scrollback, restarts it,
kills it through a stop ladder, and broadcasts every byte and every lifecycle
transition. **Clients** — a CLI and a terminal UI — are pure views: they talk
to the daemon over a Unix domain socket and never touch process state
themselves. Many windows can watch the same horde at once and see the same
truth.

```
                 ~/.necroproc/daemon.sock (HTTP + SSE over UDS)
   ┌────────────┐   ┌────────────┐   ┌────────────┐
   │ necroproc  │   │ necroproc  │   │ necroproc  │      clients: views only
   │  (the UI)  │   │   tail/dump│   │   pin/...  │
   └──────┬─────┘   └──────┬─────┘   └──────┬─────┘
          └────────────────┼────────────────┘
                     ┌─────┴──────┐
                     │  daemon    │   owns every child, every PTY,
                     │ (axum+UDS) │   every screen, every transition
                     └──┬───┬───┬─┘
                   pty1 pty2 pty3 …   the children (any command)
```

## In action

Every clip records the repo's own example grimoire — the processes are all
`poltergeist`, so the demos run on a plain dev box (`just record` re-renders
them from the tapes in `tapes/`: vhs to WebM, ffmpeg to frames, `img2webp`
packing the lossless WebP — the logo up top one settled still, the word
static; every boot and goodbye elsewhere stays off-camera).

The dashboard, stacked: pinning `api` raises its whole dependency closure,
and pinning `bad-dependency` — whose own dependency dies ten seconds in —
flips it to a deps-failed hold, live on the table.

![the dashboard](docs/assets/demo-dashboard.webp)

The monitor: the process dropdown aims `api`, the pin's walk names the
resolved set as an ownership tree, the stdout flows, the unpin releases.

![the monitor](docs/assets/demo-monitor.webp)

The CLI: the first status auto-summons the daemon (the throbber walks while
it boots), `pin api` raises the closure, the status shows the colored tree,
the unpin releases.

![the CLI](docs/assets/demo-cli.webp)

The continuous check: `api`'s healthz route blacks out every ten seconds,
and the monitor page catches the state flip — degraded, then recovered.

![the healthcheck](docs/assets/demo-healthcheck.webp)

## Demo

Trying it out without installing anything with (`just cargo run -- …`; 
the examples below show all the verbs):

> This require [Devcontainer CLI](https://github.com/devcontainers/cli)

```sh
just dev                                                            # Start devcontainer

just cargo run -- --config examples/necroproc.yaml pin api          # start `api` and auto-raises its dependency closure
just cargo run -- --config examples/necroproc.yaml pin --categories service  # pin by category — each resolves to its members
just cargo run -- --config examples/necroproc.yaml status           # the dependency tree: pins, states, presets
just cargo run -- --config examples/necroproc.yaml describe         # processes and tasks in Markdown
just cargo run -- --config examples/necroproc.yaml describe api     # one process's description alone
just cargo run -- --config examples/necroproc.yaml                  # the terminal UI
just cargo run -- --config examples/necroproc.yaml tree             # the standalone tree-view — the dependency tree alone
just cargo run -- --config examples/necroproc.yaml tabular          # the standalone table — the full catalog with its stat columns
just cargo run -- --config examples/necroproc.yaml tail api         # follow a child's live PTY output
just cargo run -- --config examples/necroproc.yaml dump api         # current screen, ANSI-colored (--history adds the scrollback)
just cargo run -- --config examples/necroproc.yaml attach api       # the child's screen, fullscreen — the wheel scrolls back, q quits
just cargo run -- --config examples/necroproc.yaml revive           # revive every crashed process and hold in one pass
just cargo run -- --config examples/necroproc.yaml unpin api        # release the pin (kill process only when nothing holds it)
just cargo run -- --config examples/necroproc.yaml config verify    # is the edited config valid? is anything pending?
just cargo run -- --config examples/necroproc.yaml config apply     # accept the pending changes
just cargo run -- --config examples/necroproc.yaml config discard   # throw the pending change away (file untouched)
just cargo run -- --config examples/necroproc.yaml config rescan    # re-scan for config change — rescue a discarded pending
just cargo run -- --config examples/necroproc.yaml shutdown         # release every pin, let children exit, and stop daemon
```

The category aim: `pin --categories service,database` (comma-delimited) resolves
each category against the daemon's respected config — every process whose
`categories` membership carries it — and pins the members in one swarm (the
reply and the progress stream name the RESOLVED set). `unpin --categories`
releases the same way. The law: names and categories are exclusive —
positional names beside the flag refuse the mix (the daemon refuses it
regardless of how the request arrives); `--preset` seats only on the
SINGLE-NAME pin — a multi-name or `--categories` pin IGNORES it and speaks
the drop (one stderr line names the dropped flag; no single preset can be
known to fit every process, so each member arms its own default instead).
A category declared nowhere
AND a category nobody joined both refuse the verb, the category named: the
operator aimed and hit nothing.

The config verbs and `shutdown` are daemon-bound: with no daemon running they
do nothing (one probe, no auto-summon — a themed note, exit 0). `config
verify` is the exception: without a daemon it judges the local config file
alone with the same loaders a daemon boots by — a broken file's verdict
prints verbatim and exits non-zero, so `config verify` is scriptable
pre-flight. With a daemon it reports the pending state's three faces:
nothing pending, a change awaits (the digest), or the pending change is
invalid (the loader's verdict verbatim, exit non-zero). `config apply`
prints the applied digest and the diff's classes (`released`/`restarted`/
`added`); `config rescan` re-runs the daemon's config scan on demand — the
rescue when the last pending change was discarded by accident (the same
pending, the same digest, appliable again).

`describe [NAME]` prints the daemon's current catalog as Markdown on stdout.
It starts a daemon if needed and reflects synced config changes. Each
`## name` appears under one of two headings:

- `# Processes` lists processes by name, with their prose, `Pin` and
  `Unpin` commands. Each explicit `### preset` has its own `--preset`
  pin command.
- `# Tasks` lists tasks in declaration order with `Exec`, `Abort` and
  `Inspect` commands. `Parameters` shows each positional argument's kind
  and any default. In `necroproc exec migrate <db> [table] [files...]`,
  `db` is required, `table` is optional and `files` takes the remaining
  values. Supply values in order, without the brackets.

Commands appear as written, alongside dependencies, categories and secret
names where present. Prose is verbatim. Empty sections and absent bullets
are omitted. A NAME selects one process or task under its heading. An
unknown name prints one error line and exits non-zero. An empty catalog
prints nothing and exits 0.

`status` draws the forest from one snapshot: every pinned process a root (the
pin glyph, config order), unpinned strays beside them with the explicit
`unpinned` word. A process with explicit presets grows bracketed preset rows —
`[development]` — each carrying its own dependencies beneath, all of them,
running or not; the row the process is running wears `· selected` (cyan) and
the row a bare pin would raise wears `· default`. A dependency shared by
several contexts that holds presets or dependencies of its own draws once,
top-level behind a dim separator; every other repeat of a name stays the bare
one-liner (an unknown name carries a dim `unknown process` tail). The header
line tallies the health digest. A NAME focuses the view: the chosen process's
closure alone — the single root, the omitted side silent — while the header
still tallies the whole catalog; an unknown name refuses.

The walk verbs — `pin`, `restart`, `revive` — stream their walk.
On a terminal the walk draws as a tree on stderr: one throbber per affected
process (nested when an affected process depends on another), the
dependency closure beneath as live rows — name · preset · state · pid, fed
by the daemon's lifecycle hub — every bar carrying the walk's stage word
(`waiting-kill`, `waiting-spawn`, …) and spinning the walk's face — one
roll per walk among three themed glyph arcs under `--nerd-font` (a
circle, a battery, an outlined clock), every face spinning cyan while it
turns; the default keeps the plain four-stroke spinner in the same cyan.
At the conclusion the bar swaps its glyph for the verdict's terminal —
green success, red failure, the plain column's own `✔` / `𐄂` pair — and
STAYS: a throbber that landed keeps speaking, the receipt lines printing
beneath it on stdout; a walk that fails keeps the failed process's line
frozen at the red terminal and the verdict exits non-zero. Piped to a
file or CI, the same verbs degrade to plain dim lines — the wire's own
stage words — with stdout untouched either way.

Config search order: `--config PATH` → `./necroproc.yaml` → the XDG config
dir's `necroproc.yaml`. On a machine with no config file anywhere in that
search, a client verb refuses the auto-summon and names the missing slot
instead: the daemon must read a config at boot, and the error teaches the
seed — `processes: []` alone is a complete (empty) grimoire — with
`examples/necroproc.yaml` and `necroproc.schema.json` as the worked
examples. Seed the slot and the next verb raises the daemon on it.
Environment overrides: `NECROPROC_SOCKET`,
`NECROPROC_ROWS`, `NECROPROC_COLS` (server side, layered over `[server]`);
`NECROPROC_GLYPHS`, `NECROPROC_RING_CAPACITY` (client side);
`NECROPROC_CONFIG` (the config search's middle rung — the flag beats it,
it beats the file search); `NECROPROC_SPLASH_DWELL` (milliseconds — the
boot splash's stay, riding over its default; the demo tapes' knob). The
splash is optional: `--skip-intro`, or `ui.skip_intro: true`, boots
straight to the page. An
env file can be seeded beneath the env layer with `--env-file`
(repeatable).

Runtime artifacts live in `~/.necroproc/`: `daemon.sock`, `daemon.pid`,
`daemon.log`.

## Config

YAML, validated against `necroproc.schema.json` (`cargo run -- schema`
re-emits it for a YAML LSP mapping). Three sections — `server`, `ui`,
`processes` — plus `categories` and `includes`; the search order is
`--config PATH` → `NECROPROC_CONFIG` → `./necroproc.yaml` → the XDG
config dir's `necroproc.yaml`. The full reference — every field, the
env-expansion law, the hook liturgies, the pending-apply ledger —
lives in [`CONTRIBUTING.md`](CONTRIBUTING.md). The shapes every config
grows from:

### A single process

```yaml
processes:
  - name: web
    cmd: npm run dev
    cwd: ./web
    env_files: [./web.env]
    summary: The frontend dev server.
    description: Vite on 5173 — the describe verb speaks this prose back.
```

Pin it, restart it, swap it — the daemon holds the process's seat for
its whole life. The prose fields (`summary`, `description`) are the
process's own words: they ride verbatim into `necroproc describe`. On
the shorthand route they ARE the implicit default preset's prose;
beside explicit presets each preset carries its own.

### The dependency stack

```yaml
categories: [database, service]

processes:
  - name: postgres
    cmd: postgres
    categories: [database]
    check:
      log: { pattern: "ready to accept connections" }
  - name: redis
    cmd: redis-server
    categories: [database]
    check:
      port: { host: 127.0.0.1, port: 6379 }
  - name: api
    cmd: ./api
    categories: [service]
    depends_on: [postgres, redis]
    check:
      http: { url: "http://127.0.0.1:8080/healthz" }
```

`necroproc pin api` raises the whole closure in dependency order — a
dependent's gate opens only when its dependency is `alive` AND its check
has passed: up is not ready.

A preset (or implicit-default process) marked `deferred: true` inverts
that startup order: parents skip it in their dependency gate, `pin`
returns as soon as the pinned root settles, and the deferred process
starts only after every dependee currently raising it resolves
(regardless of outcome) — while keeping normal lifecycle ownership,
degradation on crash, and auto-recovery on revival. Deferred processes
cannot participate in dependency cycles.

### Two environments, one process

```yaml
processes:
  - name: api
    default_pin_preset: development
    env_files: [./api.env]         # both lives share the process-level file
    presets:
      - name: development          # the local app, deps and all
        cmd: ./api
        env: { PORT: "8079" }
        depends_on: [postgres, redis]
      - name: staging              # the same slot, aimed at a tunnel
        cmd: kubectl
        args: [port-forward, svc/api, "8079:80"]
        env: { PORT: "8079" }
        summary: The tunnelled staging variant.
```

Both lives bind the same port, so a consumer never cares which is up.
The context switch is a preset swap:
`necroproc pin api --preset staging`.

### The file-watch dev loop

```yaml
processes:
  - name: web
    cmd: ./bin/serve
    env_files: [./web.env]   # watched — a settled edit restarts in place
    watchs:
      - ./etc/nginx.conf     # any declared stream joins the same watch
```

Every `env_files` entry and every `watchs` entry is watched: a settled edit
restarts the process in place (`spawn #N (file-change)`), the fresh
attempt re-reading the file — same screen, same scrollback, the dev
loop closing itself.

### The checked service

```yaml
processes:
  - name: api
    cmd: ./api
    check:
      http:
        url: "http://127.0.0.1:8080/healthz"
        frequency: "300ms"     # the probe never stops asking
```

A readiness `check` gates dependents; give it a `frequency` and it
guards for life: a failed probe degrades the process (`alive →
degraded` — running but unwell, every action still legal) and a passing
probe self-recovers it, no operator action.

The runnable twin of every shape lives in `examples/necroproc.yaml`,
aimed at `poltergeist` — the repo's own test spirit — so the whole
forest runs on a plain box; `examples/*.env` holds the env-file shapes.

### How the environment resolves

Every child runs on a ladder of environment layers, resolved fresh at
each spawn — nothing cached, so an apply or a hot-reloaded file is
already in at the next attempt. From the floor up:

**The daemon's environment.** Whatever the daemon's own process
carries, plus the **server layer** — the `[server]` section's
`env_files` (a list) and `env` (a map). The layer is daemon-wide:
every process, preset, and hook builds on it. Its relative file paths
anchor at the root config's directory (the section is root-only), and
`$PWD` inside its values reads that same directory. Its values
overwrite the inherited ones; what it does not name survives. The
files are watched too: a settled edit hot-reloads the layer in place —
nothing restarts, nothing pends, the next attempt reads the new bytes.
A missing required file, or a malformed one, fails the load (boot,
`config verify`, a pending parse) — never the running daemon.

**The opening.** Before any of a process's own layers load, `PWD` is
set to the directory of the config file that declared the process (an
included file counts as its declarer), and `DAEMON_PWD` to the
daemon's working directory — both overwriting whatever the
environment carried in. `$PWD` in your fields reads the declaring
directory until a declared `cwd` rewrites it; `$DAEMON_PWD` always
names the daemon's.

**The process's own layers.** Two shapes, one ladder:

- *The shorthand* (no `presets`): a declared `cwd` expands first —
  and rewrites `PWD`, so the layers after it read the child's
  directory — then the process's `env_files`, then its `env` map. A
  relative `env_files` entry anchors at the `PWD` of its moment: the
  declared cwd's directory when there is one, the declaring file's
  otherwise.
- *Explicit `presets`*: the process-level `env_files` and `env` open
  the walk — anchored at the declaring file's directory (the process
  level has no `cwd` of its own here) — then the preset's `cwd`
  (which rewrites `PWD` for the rest), then the preset's own
  `env_files` and `env` map.

Values inside a map expand **sequentially**, in declaration order —
`DEF: "$ABC/456"` sees `ABC`, and a later entry referencing `DEF`
gets the expanded value. `cmd` and `args` expand last, against the
child's finished environment; a declared `cwd` is where the child
actually runs.

**At load time.** A static entry — no `$VAR` in it — is
existence-checked when the config loads, at the same place the walk
will read it: a typo fails the daemon start or `config verify`, not
every later spawn. A `$VAR`-bearing path rides unchecked (the
variable may legitimately be unset for this boot); its failure lands
at spawn, the variable named. An `optional: true` entry excuses a
missing file; a malformed one fails whatever `optional` says.

**Watched.** Every resolved `env_files` path joins the per-process
watch beside the `watchs` entries: a settled edit restarts the
process in place (`spawn #N (file-change)`), the fresh attempt
re-reading the file — same screen, same scrollback.

**The hooks.** Pre-spawn and postmortem hooks speak the same law — a
hook's base is the daemon's environment with the process's own layers
folded in — and the birth walks (`pre_spawn`, `before_init`) may load
their own secrets: a hook sees exactly what IT declares, never the
process's. The walk-by-walk reference, hooks included, lives in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

**The secrets.** A process — or one of its presets, or a birth-walk
hook — declaring `secrets` names keychain entries (stored with the
`secret` verbs) and the env vars their values arrive as. The read
happens at raise time, the LAST stroke of the environment: after
every layer above and the hooks' env bequests, right before the exec.
A secret's value wins a duplicate silently, and it is never an
expansion base — a field naming its variable refuses the attempt with
the variable named, because the variable joins no environment any
field reads. A name the keychain does not hold refuses the raise, the
secret named. Nothing is cached: the keychain is asked afresh at
every attempt, so a rotated value is picked up by the next raise, and
the child's copy dies with it.

`env_file:` still reads — as the deprecated alias for a one-entry
`env_files:` — but the list is the form to write.

### Secrets

The `secret` verb family manages the values processes hold — the OS
keychain keeps them under necroproc's own service name, and nothing of
them lands in the tree, the config, or a state file. The verbs are
daemon-less: no daemon rises, no socket is touched, and the values
never ride the wire.

- `necroproc secret create NAME` stores a value. On a terminal it is
  typed once and never echoed, and the buffer that held it is wiped
  when the command ends; from a pipe the piped bytes are the value
  (read to EOF, one trailing newline trimmed). An existing name asks
  before overwriting on a terminal; a piped overwrite needs
  `--force`.
- `necroproc secret delete NAME` removes it — a missing name warns
  and exits clean.
- `necroproc secret list` prints the stored names, one per line,
  sorted.

The keychain is the platform's own: the login Keychain on macOS, the
freedesktop Secret Service on Linux (the dev rig runs one —
`just keyring-unlock` wakes it; docs/development.md tells the story).
Processes, presets, and birth-walk hooks declare `secrets` to inject
these values into their environment at raise time — [how the
environment resolves](#how-the-environment-resolves) tells the law.

## The protocol

Everything a client can say or hear is documented in
[`docs/protocol.md`](docs/protocol.md) — the REST verbs, the SSE streams and
their event payloads, the separator banners children see at the edges of
their attempts, and the geometry rules. The deeper story:

- [`docs/architecture.md`](docs/architecture.md) — how the daemon works:
  grimoire, metadata, supervisor, spawn, watcher, server, TUI.
- [`docs/laws.md`](docs/laws.md) — the invariants the code is built around.
- [`docs/development.md`](docs/development.md) — toolchain, gates, testing
  conventions, and how to work on the horde.
- [`CONTRIBUTING.md`](CONTRIBUTING.md) — the config reference and the
  TUI manual: every field, every keybind, every dialog.

## AI disclosure

This repository is the product of an AI-assisted development process, and
it says so here in full:

- **Who wrote what.** Every line of code, test, config example, and document
  — including this README — was written by an AI coding agent (OpenCode,
  running GLM) working in a terminal on the author's machine. The design was
  directed by a human, feature by feature, with rulings made mid-flight.
- **Who committed.** The agent never runs `git commit`. Every change was
  reviewed as a diff, run through the gates, and committed by hand.
- **How quality held.** Every change passed the same ritual: nightly rustfmt
  canonical, clippy at zero warnings, the full test suite green three times
  back-to-back — and the tests earn trust through experiments (disable the
  fix, watch the test starve, restore).
- **What that means for you.** Read the docs and comments as the agent's
  voice, checked by human review; run the suite yourself before you trust
  it; treat nothing as vetted beyond what the gates and your own eyes
  cover.

## License

MIT — see [LICENSE](LICENSE).

