# necroproc

*necro*mancer + *proc*ess. A necromantic process manager: raise, pin, and
banish processes from one grimoire.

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
   │   tui      │   │   tail/dump│   │   pin/...  │
   └──────┬─────┘   └──────┬─────┘   └──────┬─────┘
          └────────────────┼────────────────┘
                     ┌─────┴──────┐
                     │  daemon    │   owns every child, every PTY,
                     │ (axum+UDS) │   every screen, every transition
                     └──┬───┬───┬─┘
                   pty1 pty2 pty3 …   the children (any command)
```

## Build

Rust 1.100.1, pinned by `rust-toolchain.toml` (rustup fetches it on first
use). One crate, two binaries:

```sh
cargo build --release   # necroproc + poltergeist
```

`poltergeist` is the controllable test spirit — a process that streams,
crashes, ignores SIGTERM, or reports its winsize on demand. The repo's
example config spawns nothing but poltergeists, so everything is exercisable
on a plain dev box.

## Run

```sh
# terminal 1 — the daemon (foreground; tracing to the terminal)
cargo run -- daemon --config examples/necroproc.yaml

# terminal 2 — raise the horde
cargo run -- pin api          # pins `api` and auto-raises its dependency closure
cargo run -- status           # the dependency forest: pins, states, presets
cargo run -- tui              # the terminal UI
cargo run -- tail api         # follow a child's live PTY output
cargo run -- dump api         # whole stored screen, ANSI-colored
cargo run -- attach api       # raw full-screen render, no chrome
cargo run -- restart-crashed  # revive every crashed corpse in one pass
cargo run -- unpin api        # release the pin (dies only when nothing holds it)
cargo run -- shutdown         # release every pin, let children exit, exit
```

Config search order: `--config PATH` → `./necroproc.yaml` → the XDG config
dir's `necroproc.yaml`. Environment overrides: `NECROPROC_SOCKET`,
`NECROPROC_ROWS`, `NECROPROC_COLS` (server side, layered over `[server]`);
`NECROPROC_GLYPHS`, `NECROPROC_RING_CAPACITY` (client side). An env file can
be seeded beneath the env layer with `--env-file` (repeatable).

Runtime artifacts live in `~/.necroproc/`: `daemon.sock`, `daemon.pid`,
`daemon.log`.

## Config

YAML, validated against `necroproc.schema.json` (checked into the repo;
`cargo run -- schema` re-emits it for a YAML LSP mapping). Three sections:

- `server` — `socket`, `rows`, `cols`, `scrollback`: the daemon's endpoint
  and every process screen's birth geometry (24×80 floors stand beneath).
- `ui` — `glyphs` (`nerd-font`/`ascii`), `ring_capacity` (the TUI logging
  window's line budget).
- `processes` — the forest. Each process: `name` (required), `cmd`, `cwd`,
  `args`, `env`, `env_file`, `stop_timeout`, `depends_on`, and `presets` —
  named spawn variants (`args`/`cmd`/`cwd`/`env`/`env_file`/`depends_on`)
  selectable at pin time. `default_pin_preset` / `default_dep_preset` name
  which preset a pin picks versus which a dependency-role spawn picks; with
  no explicit presets the process has one implicit `default` preset.

See `examples/necroproc.yaml` for a working forest, and `examples/*.env` for
env-file shapes.

## The terminal UI

A chosen process pane (live PTY render through a real terminal emulator)
wrapped in chrome: the horde strip (one row per process, states and uptime),
the chosen process's rule line, and a state-adaptive keybinding footer that
only advertises verbs that can currently work.

| Key | Action |
|---|---|
| `Tab` | process dropdown (toggles) |
| `space` | preset picker modal (toggles) |
| `p` | pin / unpin — names the toggle's current action |
| `r` | in-place restart: bounce when alive, revive when crashed |
| `R` | batch rite: revive every crashed corpse (global; only advertised when corpses exist) |
| `d` | logging modal — the daemon's tracing diary |
| `↑/↓` in the diary | scroll a row at a time; `PgUp`/`PgDn` a glassful; `G`/`End` release back to the live tail |
| `z` | freeze the live pane to inspect its history (any key re-enters) |
| wheel | scroll the chosen pane through its history |
| `↑/↓`, `Enter`, `Esc` | navigate / select / close modals |
| `q` / `Ctrl-c` | quit |

Terminal resize: the focused window claims the daemon's **resize seat** and
becomes the geometry's holder — its window (minus chrome) becomes every
child's new screen size, and every other window mirrors its parsers to stay
faithful. The seat has one holder at a time; when the holder goes away the
seat is freed and the next claimant picks it up.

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
