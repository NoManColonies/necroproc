# Contributing

The contributor's entry point: the reference lives here, the ritual
lives in the docs. How to work on the horde — toolchain, the gate
ritual, the testing conventions — is
[`docs/development.md`](docs/development.md); the invariants the code
is built around are [`docs/laws.md`](docs/laws.md); how the daemon
works is [`docs/architecture.md`](docs/architecture.md).

The ritual in one breath: every cargo invocation rides the dev container
(`just cargo …` is the door; the rig is the Dev Containers standard, the
committed `.nvmrc` pins the CLI's node); `just cargo +nightly fmt` is
canonical; clippy runs at zero warnings across all targets; no `.rs` file
grows past 1,000 lines (a guard test walks the tree); and every change runs
the full suite green — three back-to-back on the day — before it commits.
The agent never runs `git commit`: every change is reviewed as a diff
and committed by hand. The full story is the README's
[AI disclosure](README.md#ai-disclosure).

Build the two binaries and run the battery:

```sh
just dev                # bring the rig up (exec auto-starts it too)
just cargo build --release   # necroproc + poltergeist, in the rig
just cargo test         # the full battery, in the rig
just install            # both binaries onto your PATH — the one host-native cargo face
```

### The nvim attach (global, per-project decision)

nvim stays host-native; the container carries no editor. With
`mrcjkb/rustaceanvim`, the attach is one dynamic `cmd` in the GLOBAL
config — the decision is per buffer's project, so no `.nvim.lua` and no
per-repo override: a project that carries a `.devcontainer/devcontainer.json`
and finds the `devcontainer` CLI on the PATH attaches through the door;
every other project attaches natively. Lazy's `init` (which runs before
the plugin loads) is the sanctioned home:

```lua
-- ~/.config/nvim — the rustaceanvim spec's init, or before it loads
vim.g.rustaceanvim = {
  server = {
    cmd = function()
      local path = vim.api.nvim_buf_get_name(0)
      local root = path ~= "" and vim.fs.root(path, { ".devcontainer", "Cargo.toml" }) or nil
      if root
        and vim.uv.fs_stat(vim.fs.joinpath(root, ".devcontainer", "devcontainer.json"))
        and vim.fn.executable("devcontainer") == 1
      then
        return { "devcontainer", "exec", "--workspace-folder", root, "rust-analyzer" }
      end
      return { "rust-analyzer" }
    end,
    -- Optional: save-fmt with the gate's seat — the pinned stable's
    -- rustfmt refuses this tree's unstable rustfmt.toml options, so
    -- the nightly formats (RA reads rustfmt.toml from the project root).
    default_settings = {
      ["rust-analyzer"] = {
        rustfmt = {
          overrideCommand = { "rustup", "run", "nightly", "rustfmt", "--edition", "2024" },
        },
      },
    },
  },
}
```

The same-path mount keeps rust-analyzer's file URIs identical to the
host buffers, so diagnostics, jump-to-definition, and rename land on
real files. Third-party definitions land the same way: the cargo home
rides a repo-local bind (`.cache/cargo-home`, gitignored) at the same
container path, so the registry's sources are host paths and a
definition into a crate opens like a workspace one does (a named
volume's path exists only in-container — the host opened the URI and
found a blank page; that is why BOTH toolchain homes now live inside
the workspace: `CARGO_HOME` points at `.cache/cargo-home` and
`RUSTUP_HOME` at `.cache/rustup-home`, under the project root
(gitignored), so the registry's sources, the toolchains themselves,
and the rust-src tree are host paths — a definition into a crate or
into `std` opens like a workspace one does. The initialize seeds the
cargo home's `bin/` with the image's rustup proxies at every `up` —
rustup's self-update check demands `$CARGO_HOME/bin/rustup` exist,
and a workspace dir starts empty.
`devcontainer exec` auto-starts the rig when it
is down.
The CLI rides the nvm-selected PATH — `nvm alias default 26` makes it
visible to every editor. The consent is the project's own
`.devcontainer/` directory: no rig, no door, no difference.

For nvim-lspconfig setups instead of rustaceanvim, the same decision
lives in a git-ignored `.nvim.lua` exrc (nvim's `vim.secure` trust
prompt is the consent):

```lua
-- .nvim.lua  (git-ignored; per-checkout, per-person)
require("lspconfig").rust_analyzer.setup({
  cmd = { "devcontainer", "exec", "--workspace-folder", vim.fs.root(0, "Cargo.toml"),
          "rust-analyzer" },
})
```

## The demo tapes

The README's clips render from the tapes in `tapes/` — one `.tape` per
clip, each self-contained: a private `HOME` (the tape's own daemon,
never anyone else's runtime), the example grimoire aimed at by
`NECROPROC_CONFIG` (no flag, no path on screen), the scenario, the
quit, the daemon shutdown. `poltergeist` must be built (the example
config spawns nothing else), the installed `necroproc` must carry the
changes the tapes show (`just install` — the host face; the tapes run
host-native beside `vhs`), and `vhs` (+ its `ttyd` backend) does the
rendering.

Re-record ritual: edit the tape → `just record` (vhs renders every
tape to WebM, ffmpeg cuts the frames, `img2webp` packs the lossless
WebP into `docs/assets/` — the logo tape alone lands a single PNG
still, the word in it possibly mid-tear: the band is part of the
look — the WebM never lands, and every tape's
private daemon takes the pid-file SIGINT so a recording never strands
one) → commit the assets beside the tape. One tape alone: `vhs
tapes/demo-dashboard.tape`, the convert step by hand, and the same
SIGINT to its daemon's `daemon.pid`. The clips are the README's
proof — a changed boot, dashboard, monitor, CLI, or check behavior
owe their clip a re-record in the same change.

Below, the two reference blocks: the config, then the terminal UI.

## The config reference

YAML, validated against `necroproc.schema.json` (checked into the repo;
`just cargo run -- schema` re-emits it for a YAML LSP mapping). Five sections
plus the split key:

- `server` — `socket`, `rows`, `cols`, `scrollback`: the daemon's endpoint
  and every process screen's birth geometry (24×80 floors stand beneath).
  Plus THE SERVER LAYER (122): `env_files` (a list — a path or a
  `{path, optional, prefix}` spec; the `env_file` alias deprecated) and `env`
  (the ordered map) — the daemon-wide env layer every process's own
  layers load beneath, resolved fresh at every spawn/ending/watch
  resolution. A RELATIVE entry anchors at the ROOT config's directory
  (the section is root-only — one anchor for every process), and a
  value's `$PWD` reads that same directory; the section's values
  OVERWRITE inherited ones, what it does not name survives. A missing
  required entry or a malformed one fails the LOAD (boot, `config
  verify`, a pending parse) — and, broken later, the walk where it
  stands, never the daemon; the files are WATCHED and a settled edit
  hot-reloads the layer (every watcher re-targets, nothing restarts).
  A change to a workspace base also creates a pending config.
  ROOT-ONLY: an included file declaring `[server]` (or `[ui]`,
  `[integration]`) refuses —
  the daemon must stay visible to the client's discovery peek.
- `ui` — `glyphs` (`nerd-font`/`ascii` — under `nerd-font` the throbbers
  roll among three themed glyph arcs (a circle, a battery, an outlined
  clock), one face per walk, every face spinning cyan while it turns and
  wearing the verdict's terminal at the conclusion, and the pin marker
  takes the Nerd thumbtack; `ascii` keeps the plain spinner with its own
  `✔` / `𐄂` terminal pair and the `*` pin. The lifecycle state glyphs
  ride NO
  theme — `●` alive/degraded, `◉` crashed/deps-failed, `○` banished,
  `◌` idle, and the in-flight states throbbing `○`↔`◉` — one static,
  themeless set every surface speaks). Styled circles, including the
  settings selector's disks, are bold and retain any dim styling.
  `ring_capacity` (the TUI
  logging window's line budget), `skip_intro` (the boot splash's
  switch — false by default; the `--skip-intro` flag overrides it),
  `theme` (the per-mode theme names — a `default` leaf naming the
  boot's mode (`system` derives it from the operating system's
  appearance, asked once at boot through the `dark-light` crate,
  an unreadable machine boots dark; `light` and `dark` pin it;
  the `NECROPROC_THEME_DEFAULT` env overrides the leaf), plus a
  `light` and a `dark` leaf,
  each a theme name from the TUI's roster for its mode; read ONCE
  at boot, no hot-reload, and a name off the roster reads the
  mode's default — a cosmetic preference never fails a client; the
  daemon validates the structure but never renders with it).
- `integration` — the clients' optional integrations. `herdr.enabled`
  (false by default): when the TUI runs inside a Herdr pane, it
  reports itself an agent through the pane's own door — the forest
  folds to one of Herdr's agent states (`blocked` while a crash or a
  deps failure needs a hand, `working` while anything is in motion —
  a walk in flight or a background operation running; a running
  service is not progress — `idle` at rest, running or parked) with
  a short summary phrase riding beside it, and quitting releases the
  pane. `herdr.app.enabled` (false by default, a sibling leaf —
  either door opens alone): when the TUI runs inside a herdr-core
  terminal, it speaks the same rolled-up word into the terminal
  itself as OSC 7501, the Program Status Protocol — motion reads
  `working` with a share of the forest riding `progress`, a crash
  reads `error` with the summary phrase riding base64 `msg`, rest
  reads `idle`, and a door a config apply closes mid-session says
  `clear` once; the door carries no goodbye, the program's exit
  being core's own clear. The section is validated by the daemon but
  acted on by the TUI alone; read fresh at every poll, so a config
  apply flips either door without restarting anything; outside the
  pane or the core terminal it names, enabled or not, a door reports
  nothing.
- `workspace` — an optional mapping with a required `name` and optional
  `cwd`. For example, this file defines `ops/api` and `ops/db`:

  ```yaml
  server:
    env: {PROJECT: services}
  workspace: {name: ops, cwd: '${PROJECT}'}
  processes:
    - {name: api, cmd: ./api, depends_on: [db]}
    - {name: db, cmd: ./db, cwd: database}
  ```

  Here `api` runs in `services` and `db` in `services/database`, both
  relative to the file. A process, preset or task with `cwd: .` or no
  `cwd` uses the workspace directory. Absolute paths and quoted `~` or
  `~/…` paths keep their own anchors. Without a workspace `cwd`, relative
  paths resolve from the file that defines the member.

  `workspace.cwd` expands `$NAME` and `${NAME}` once. `$$` writes a
  literal dollar. The daemon starts with its environment (real values
  win over `--env-file` seeds, first seed wins), then applies the root
  `server.env_files` in order and `server.env` in declaration order.
  Later server values win. Server `$PWD` starts at the root config
  directory. In the workspace expression `$PWD` means each file's own
  directory, even for inherited settings, and `$DAEMON_PWD` means the
  daemon's working directory. Member settings cannot supply variables.
  Missing names fail validation even for an empty workspace. Offline
  `config verify` uses the client's environment. Use path values here:
  `GET /workspaces` exposes the resolved directories.

  The workspace directory is the base for every relative path inside
  `processes` and `tasks`: `cwd`, `env_files`, `watches`, `seals`,
  `snapshot_file` and each hook's `cwd`. A `$VAR` path is expanded first;
  a relative result resolves against the workspace directory and an
  absolute one stands. `includes` and the `server` section are not
  affected and keep the file's own directory. Watches and env files
  relative to a working directory follow the effective `cwd`. A relative
  hook `cwd` starts there and the hook's own env files start in the hook
  directory.

  The root may always omit `workspace`. Either **all included files**
  declare one, including nested files, or **none** do. In the latter
  case they inherit the root's workspace. Files declaring the same
  name, including the root, merge only if their settings match as
  written. Two declarations without `cwd` match; each file keeps its
  own directory as the fallback. `default` and `current` are reserved
  workspace names. Workspace, process and task names must be nonempty
  and cannot contain `/`.

  In `depends_on` and `conflict_with`, `db` and `current/db` both
  mean the current workspace's `db`. Use `ops/db` to reach that
  workspace from anywhere, or `default/db` for the implicit workspace.
  Dependencies can cross sibling files. Unknown targets fail validation.

  Use `necroproc pin ops/api` or `necroproc exec ops/job` on the
  command line. From a workspace directory or its descendants, `pin api`,
  `exec job` and `--process api` select the closest enclosing workspace.
  The unnamed root counts as `default` at the root file's directory.
  A tie prompts once for all bare names. In scripts, qualify names to
  avoid ambiguity. Outside every workspace, bare names select the root
  unless an include declares a workspace, in which case a prefix is
  required. Use `default/api` for an unnamed root's `api`, which still
  appears as `api` in the catalog. `current/` is only valid in config references.
- `tasks` — short commands started by `necroproc exec NAME`. Each task
  requires `name` and `cmd`. Optional fields: `args`, `parameters`, `cwd`, `env`,
  `env_files` (`env_file`), `env_whitelist` (`env_filters`),
  `strip_env_prefixes`, `secrets`, `seals`, `categories`, `depends_on`, `before_init`
  and `post_cleanup`. Other fields, including `presets`, `check`, `watches`,
  `pre_spawn`, `postmortem`, `on_restart` and `on_healthy`, are rejected.
  Names are unique across tasks and processes in each workspace. Categories must be declared
  in the same file. The tree filters tasks by these labels; category
  commands select processes only. Paths and
  environment expansion follow process shorthand. Env files are read
  afresh on each run; edits leave a running task alone.
  `exec` starts the task's PTY at the caller's terminal size, or at
  24 rows by 80 columns when no terminal is available.
  When stdout goes to a pipe or file, `exec` prints plain daemon banners
  and preserves the task's and hooks' own terminal codes. The daemon
  keeps the styled banners for `inspect`.

  `necroproc exec NAME [VALUE…]` appends positional values after `args`.
  Declare `parameters` in this order:

  ```yaml
  parameters:
    - {name: target, spec: required}
    - {name: mode, default: fast}
    - {name: filter, spec: optional}
    - {name: flags, spec: wildcard}
  ```

  Names must be unique within a task. Required and defaulted entries can
  mix in the first group. A `default` implies `spec: optional`. Each
  entry takes the next value, even an empty string. When values run out,
  defaults apply, plain optional entries disappear and missing required
  entries fail. A single final wildcard takes all remaining values.
  Without it, surplus values fail.

  Put `--` before a dash-leading value, as in `necroproc exec test web
  fast smoke -- --watch`. Each value stays one argument. `exec` passes
  values and defaults literally, including `$NAME`, `${NAME}` and `$$`.
  Your shell can still expand `"$NAME"` before calling `exec`; use
  `'$NAME'` to pass the literal text. Fixed `args` keep their usual
  environment expansion.

  `depends_on: [db, cache]` names processes in the task's workspace.
  Tasks cannot be dependency targets. `exec` starts missing dependencies
  at their dependency presets and waits for readiness before `before_init`.
  The same deferred ordering applies as for processes. After cleanup,
  the daemon releases the task's handles even on failure or abort.
  A pin or another holder keeps a shared process running.

  Task `before_init` hooks accept the same `stdout_piped_to` settings as
  process `pre_spawn`: `screen` (default), `env_bequest` for `KEY=VALUE`
  lines passed to later hooks and the task, or `stdin` to feed the next
  hook. When the LAST hook uses `stdin`, its output is the task's whole
  stdin: a pipe that closes behind the value, so the task reads it once,
  untrimmed and with a real EOF. `exec` then forwards nothing from the
  terminal; its ctrl-c still stops the task. Task `post_cleanup` and
  process `before_init` remain screen-only.

  Only one run per name can be active. `exec` forwards stdin unless the
  last hook pipes it, and returns
  the child's exit code. Closing it stops the task, as does `necroproc
  abort NAME`. `necroproc inspect NAME` prints the latest terminal history
  and follows an active run. Starting again replaces the history.

  ```yaml
  tasks:
    - name: test
      cmd: cargo
      args: [test]
  ```
- `processes` — the forest. Each process: `name` (required), `cmd`, `cwd`,
  `args`, `env`, `env_files`, `env_whitelist`, `strip_env_prefixes`, `watches`, `stop_timeout`, `depends_on`, `categories`, `check`,
  `snapshot_file`, `summary`, `description`, `secrets`, `seals`, and
  `presets` — named spawn variants (`args`/`cmd`/`cwd`/`env`/`env_files`/`env_whitelist`/`strip_env_prefixes`/
  `watches`/`depends_on`/`check`/`summary`/`description`/`secrets`/`pre_spawn`/`postmortem`) selectable at pin time.
  **Compatibility:** `watchs` and `env_filters` are read aliases for
  `watches` and `env_whitelist`. Each mapping accepts either spelling
  of a field, never both. Loading leaves the file alone. Serialization
  and the schema use only the canonical names.
  The top-level `env_files` is EVERY process's (122, rule 4 fallen):
  beside explicit `presets` the list rides each preset's instruction —
  its relative entries start at the workspace directory or, if unset,
  the declaring file's directory, before entering the preset `cwd`. The other launcher
  shorthand fields still refuse beside explicit `presets`. The
  top-level `env_whitelist` rides the same law (the env layers'
  exemption): legal beside explicit `presets`, every preset's
  instruction carries it — THE UNION with the preset's own list
  governs. The top-level `strip_env_prefixes` rides the same law —
  THE UNION with the preset's own list governs there too.
  A `cwd` (the process's, or a preset's own) may ride the tilde —
  written QUOTED (`cwd: "~"`; a bare `~` is YAML's null, judged as no
  `cwd` at all) it expands against the home directory, with `$HOME`
  its twin reading the layered env — so a process that does not care
  where it runs still declares a stable anchor. Durations (`stop_timeout`,
  every check's `timeout`) speak one vocabulary: bare numbers are
  seconds, humanized strings (`"500ms"`, `"2m"`) the same words.
  `default_pin_preset` / `default_dep_preset` name which preset a pin
  picks versus which a dependency-role spawn picks; with no explicit
  presets the process has one implicit `default` preset. The prose
  pair `summary`/`description` is the describe surface's voice — the
  config author's words, riding verbatim (`necroproc describe` speaks
  them back): process-level they ARE the implicit `default` preset's
  prose; beside explicit `presets` they refuse (the same shorthand
  law as `cmd`), each preset carrying its own. Every
  `env_files` entry a process declares — process-level and across its
  presets, required or `optional` — is WATCHED (resolved to its
  expanded form — a RELATIVE path anchored under the `PWD` the chain
  holds at the entry's position (the declared `cwd`'s resolution,
  else the config's own directory),
  an absolute or `~` path as written — never a literal `$VAR`): a
  settled edit to a file feeding the selected preset of a
  running process restarts it in place (`spawn #N (file-change)`, the
  fresh attempt re-reads the file at raise; rapid edits land one
  restart), while a file feeding only unselected presets does nothing
  until the next swap or summon reads it naturally. The `watches` list
  — process-level ⊕ the SELECTED preset's — joins the same watch (the
  dev loop's declaration: watch the app's own config; an edit restarts
  the app under the same `file-change` voice). A `watches` path that is
  a DIRECTORY is watched whole: every file under it, at any depth,
  joins the watch, and a change anywhere under it — an edit, a child's
  coming or going — restarts, while a no-op rewrite and an empty
  directory restart nothing; nothing is excluded, so a process writing
  into its own watched tree restart-loops. Every relative `watches`
  path — file or directory — anchors against the process's own `cwd`
  (resolved as the spawn resolves it; undeclared, the daemon's own
  directory). A preset swap
  re-targets the watcher onto the new selection's `watches`; editing
  the `watches` field itself is a config sync — no restart, the
  watcher re-targets onto the fresh set. A deleted file
  restarts nothing — the failure surfaces at the next raise, through
  the spawn-failure family (a vanished tree root the same way).
  `seals` lists files and directories at process and task level, never
  in a preset. For example,
  `seals: [./launch.sh, ./scripts]` covers the script and the entire
  directory. Paths expand like process-level `watches`, using each
  preset's or task's effective working directory. On macOS a nonempty
  list requires the same owner approval as `secrets` — for a task, at
  `exec`. `config seal` records every preset's and task's paths,
  including missing paths and idle processes.
  A content change, deletion or creation breaks the seal until you run
  `config seal` again. Editing the list or its files causes no restart
  on its own. `watches` and `env_files` keep their usual restart rules.
  `snapshot_file`
  is PROCESS-level — one screen snapshot per process however many
  presets it declares; relative paths use the workspace or config directory;
  the screen dumps there at shutdown and RESTORES from it at the next
  boot (a file without the dump separator is warned and skipped — a
  snapshot is runtime data, never worth failing a boot over).
  `pre_spawn` is a PER-PRESET list of hook scripts run in order
  before EVERY raise of that preset (summon, restart, revive,
  preset-swap respawn — every raise re-walks the liturgy; a preset
  swap swaps the liturgy), on the process's screen between
  the daemon's stamped separators. Each hook execs exactly its
  `{cmd, args}` (a hook needing shell context invokes the shell
  itself — the daemon never wraps, never sources), with its own
  optional `cwd` (absent: the process's resolved cwd), `env`,
  `env_whitelist` (THIS hook's own delivery gate — the process-level
  law verbatim, ITS OWN LIST: the process's never reaches a hook;
  the hook's own `env` map rides past it (the gate sits between the
  files and the map), the process's maps riding its base staying
  under the list; the gate rides at the build's end, so the hook is
  diffed against the env it was SENT),
  `strip_env_prefixes` (THIS hook's own cut — the process-level law
  verbatim, ITS OWN LIST: the process's never reaches a hook; the
  cut rides at the build's end right behind the gate, the deltas so
  far AND the hook's own `env` map's names standing — the hook's own
  map riding past its own cut (the cut sits between the files and
  the map, its own FILE's names taking it), the bequest never cut —
  and the diff reads the env SENT under the cut names),
  `env_files` (the list loads in order, its layers shaping the hook's
  execution only; each entry a path or a `{path, optional, prefix}` table —
  `optional: true` excuses a file that does not exist, nothing else;
  an entry's `prefix` renames at load — every variable the file
  defines joins under prefix + its own name, and under no other;
  the hook's own `cwd` expands FIRST of its layer — against the
  spawn-time base, the deltas and the context vars, never against the
  hook's own layers; a RELATIVE result anchors at the `PWD` the hook
  inherits (the process's effective directory, never the config dir)
  — and a RELATIVE path anchors against the hook's
  EFFECTIVE `cwd` — its resolved one, else the process's (the
  chain's `PWD`)), and
  `timeout` (bare or humanized; absent: unbounded — the deadline
  group-kills a hung hook and the raise crashes as `pre_spawn_failed`).
  A birth-walk hook may also declare `secrets` — its OWN references
  (`{name, env}` tables with optional `namespace`, defaulting to
  `default`), read fresh at the hook's own spawn and handed
  straight to its env: a hook sees exactly what IT declares, never
  the process's list. An empty field, or a reserved env var (`PWD`,
  `DAEMON_PWD`, the `NECROPROC_*` facts), refuses the config at
  load; a TEARDOWN hook (`postmortem`, `post_cleanup`) carrying
  `secrets` refuses too — the ending loads nothing.
  A hook with `stdout_as_env_bequest: true` declares its stdout the
  env bequest: parsed tolerantly as env lines (`KEY=VALUE`,
  `export KEY=VALUE`), diffed against the env the hook was sent, and
  only the DELTAS bequeathed — hook N sees hook N−1's deltas, and the
  deltas OVERLAY the expanded, agg'ed env maps (the config's env
  layers stand beneath; the delta rides on top; no deltas: the base
  rule untouched). THE ORDER (134): the final env map — the layers
  AND the deltas together, the `PWD` rewrite, the `TERM` default —
  then THE DELIVERY GATE, then the secrets. The bequeathed names
  STAND whatever the list says (the bequest bypasses the gate);
  every other name is under it.
  Every hook's own fields go through the same env
  expansion process as any other instruction — the full layered agg,
  its own `env`/`env_files` joining last. Unflagged hooks echo both
  channels and parse nothing. `stdout_piped_to: stdin` hands a hook's
  stdout to the next hook's stdin — and, on the LAST hook, to the
  process itself as the whole of its stdin: a pipe that closes behind
  the bytes, so nothing echoes, no terminal line cap trims them and
  the read meets a real EOF (the process's screen and its ctrl-c path
  stay the terminal's). Any hook failure — non-zero exit,
  the script refusing to spawn, its timeout — crashes the WHOLE raise
  as `pre_spawn_failed`, revivable (a revive re-walks the hooks).
  `postmortem` is the SAME shape at the SAME layer — the preset's
  postmortem liturgy (the process-level form is the implicit-default
  shorthand; beside explicit presets it is the same shorthand
  conflict) — run in order after every WITNESSED death while that
  preset held the slot: a crash the death poll reaps, a kill ladder's
  ending, a healthcheck verdict — never a transition (a restart or
  preset swap is not a death, and walks nothing). The walk starts right after the
  death banner, with the state already landed — nothing a hook does
  can move it — and its context vars gain `NECROPROC_DEATH_REASON`
  (the banner's own words: `exited (code 7)`, `unpin`,
  `healthcheck-failed` — quote the reference in shell scripts; the
  words carry spaces). A failure here only WARNS: the walk continues
  to the next hook and the lifecycle state is untouched. At shutdown
  the walks run inside the settle — kill ladders, walks, at-rest,
  snapshot dump — so a `snapshot_file` capture carries the walk's
  lines.
  The launcher fields expand inline env references: `cmd`, every `args`
  element, `cwd`, and every `env_files` entry path may carry `$VAR` / `${VAR}`
  (`$$` escapes a literal `$`), expanded when the attempt SPAWNS by THE
  ENV-RESOLVING LAW — the expansion and load order, `A -> B` meaning B
  overrides A:
  - WITHOUT explicit presets (the shorthand): the daemon env loads ->
    the SERVER LAYER folds (122: `[server] env_files` in order — a
    RELATIVE entry anchored at the ROOT config's directory, a value's
    `$PWD` reading that same directory, an entry's `prefix` renaming
    at load as everywhere — then `[server] env`, the
    section's values overwriting inherited ones) -> the chain OPENS
    (`PWD` at the declaring config's directory, `DAEMON_PWD` at the
    daemon's own) -> the `cwd` expands FIRST -> the `env_files` list
    expands and loads IN ORDER (each entry: path first, then
    contents, one at a time; an entry's `prefix` renaming every name
    its file defines, the prefixed form the only one defined) -> the `env` map expands and loads ->
    `cmd` -> `args` -> `watches` -> THE DELIVERY GATE (the declared
    `env_whitelist` retains the FINAL env map — the layers, the hooks'
    bequeathed deltas, the `PWD` rewrite, the `TERM` default: a name
    the WHOLE of which matches a pattern delivers, every other
    dropped; ABSENT IS EVERYTHING, `[]` IS NOTHING; the bequeathed
    names STAND whatever the list says, AND SO DO THE `env` MAPS'
    OWN NAMES — the gate sits between the files and the maps, the
    declared maps riding past it; a process-level list
    unions with the preset's own) -> THE CUT (the declared
    `strip_env_prefixes` rename the map's names ON THE WAY OUT — a
    name beginning with a listed prefix delivers as the REMAINDER,
    cut once (several matching prefixes: the longest), the remainder
    never re-tested, a cut leaving nothing leaving the name
    standing; ABSENT AND `[]` ARE ONE FACT — no cut; the cut SITS
    BETWEEN THE FILES AND THE MAP — the `env` maps' own names STAND
    WHOLE whatever the list says, a cut never landing on a declared
    or bequeathed name (its pair dropped, the standing value
    standing); the bequeathed names STAND uncut, and a cut WINS a
    born UNDECLARED name of its remainder, silently; the
    process-level list unions with the preset's own;
    the gate above read the ORIGINAL name) -> THE SECRETS' STROKE (the declared
    `secrets` keyed by `(namespace, name)`, default namespace `default`,
    read once per referenced namespace before birth hooks,
    independently once per hook that declares secrets — the LAST env pairs, after
    every layer above and the hooks' env bequests: a value wins a
    duplicate silently, is never an expansion base (a field naming its
    variable refuses, the variable named), and a name the keychain
    does not hold refuses the raise; THE UPDATE'S BATCH rides the same
    truth — `secret create` on an existing pair (`-n` selects the namespace)
    probes the daemon (no summon, no retry) for the readers and offers
    the batch restart: the excluded rests (idle / banished / crashed /
    deps-failed, read at query time) filtered client-side, one walk
    per process, the restart verb's own rite per name in order and
    failing fast; `--restart` assumes yes, a terminal is asked (the
    default no), a pipe prints the list and skips; nothing listening
    or an old daemon leaves the dim note and the update standing — the
    fresh read at the raise is what turns the rotation).
    On macOS an overwrite requires device owner approval before the
    write, even with a sealed config. When the user chooses restarts the daemon approves the
    batch and overwrite together; `--force` and `--restart` do not
    bypass the native dialog. An incompatible restart endpoint
    refuses the batch before the write.
  - WITH explicit presets: the daemon env loads -> the SERVER LAYER
    folds (the same rung) -> the chain OPENS -> the process
    `env_files` expand and load IN ORDER (122, rule 4 fallen: the
    top-level list rides BOTH shapes again, its relative entries
    anchored at the DECLARING file's directory — the `PWD` the
    second stroke wrote; the process layer has no `cwd` of its own
    under presets; an entry's `prefix` renaming at load, as always) -> the process `env` map expands and loads -> the
    preset's `cwd` expands FIRST of its own layer -> the preset's
    `env_files` expand and load in order (the prefix renaming at
    load, as always) -> the preset's `env` map ->
    the preset's `cmd` -> `args` -> `watches` -> THE DELIVERY GATE
    (the union of the process-level list and THIS preset's own, the
    shorthand's law) -> THE CUT (the union of the process-level list
    and THIS preset's own, the shorthand's law — the `env` maps' own
    names standing whole, the map never cut) -> THE SECRETS' STROKE
    (THIS preset's list, the shorthand's law — isolated at the
    preset's site; the process-level shorthand list never merges
    into it).
  - The HOOKS walk the same law one layer deeper: after the process
    (or preset) layers, the hook's `cwd` expands first of its layer
    (against the base, the deltas and the context vars — never against
    the hook's own layers; a RELATIVE result anchors at the `PWD` the
    hook inherits — the process's effective directory, never the
    config dir), then the hook's `env_files` in order (the prefix
    renaming at load, as always), then the
    hook's `env` map, then the hook's `cmd` and `args`; at the
    build's end THIS hook's own `env_whitelist` retains the hook's
    delivered env (ITS OWN LIST — the process's never reaches a
    hook; absent is everything; the hook's own `env` map rides past
    the list — the process's maps riding its base stay under it; a
    hook under a list loses
    `NECROPROC_*` unless it names them, its `args` still having
    expanded against the whole agg) and THIS hook's own
    `strip_env_prefixes` rename the retained env (ITS OWN LIST — the
    deltas so far AND the hook's own `env` map's names standing, the
    hook's own map riding past its own cut (the cut sits between the
    files and the map — its own FILE's names taking it, the bequest
    never cut); the gate read the
    ORIGINAL name) — the hook is diffed against the
    env it was SENT under the cut names, so only names its list
    allowed can be
    bequeathed, and a hook echoing its own cut env bequeaths
    nothing; a
    birth-walk hook's own `secrets` join at ITS spawn — the last
    pairs the hook is given, read fresh from the keychain (a read
    failure is the hook's spawn-failure shape, the secret named).
    A hook
    without a `cwd` runs where the chain's `PWD` points — the
    process's effective cwd. (A hook's base is the process agg — the
    server layer resolved ONCE per walk, never twice.)
  The chain's own variables (121): `PWD` opens at the config file's
  directory that declared the process — the preset's and the hooks'
  are that same file — and `DAEMON_PWD` at the daemon's own working
  directory (the real one, never an inherited export; a failed read
  injects none and a field naming it refuses, the variable named).
  Both ride every walk, delivered to every child and hook; `$PWD`
  named in a config before this item's meaning is `DAEMON_PWD`'s now.
  The `cwd` step's product is the walk's anchor and its `cd`: a
  `cwd` naming a variable only its OWN layers define refuses the
  attempt (the variable named) — the fix: the variable belongs to the
  daemon's env (the SERVER LAYER beside it — `[server] env` or a
  server file), or (a preset's `cwd`) to the process `env` map, or
  the path is written absolute. A declared `cwd` rewrites `PWD`
  before the layers load, so `$PWD` in every later layer and field —
  a file value, a map value, an arg — names the child's own
  directory; `cwd: "$PWD/…"` itself reads the OPENING (`PWD` is
  already the config dir when the step runs — the rewrite follows the
  expansion), and `cwd: "$DAEMON_PWD/…"` names the daemon's. The
  tilde rides `cwd` too: written
  QUOTED (`cwd: "~"`; a bare `~` is YAML's null) it expands against
  the home directory, with `$HOME` its twin expanding like any
  `$VAR`. An `env_files` list loads IN ORDER at its layer position —
  each entry's path expands before its contents load (a file cannot
  feed its own path), a later file's value standing over an earlier's
  for one key; each entry is a path or a `{path, optional, prefix}` table,
  `optional: true` excusing a MISSING file (nothing else — a file
  present but unreadable, or a malformed one, fails whatever
  `optional` says); an entry's `prefix` renames at load — every
  variable the file defines joins under prefix + its own name, and
  under no other (the raw name is never defined, so a sibling line
  referencing it refuses, the variable named; the prefix itself is
  literal). A RELATIVE path anchors against the `PWD` the
  chain holds at the entry's own position — `cwd: .` keeps the file
  beside the config. THE FALLBACK (121, rule 4): a layer without a
  `cwd` — process, preset or hook — runs where that `PWD` points
  once its own files and map have loaded, whoever wrote it: the
  opening, an earlier cwd step, or the layer's OWN `PWD` write
  (`env: {PWD: <a directory>}` moves every cwd-less layer after it
  and the child — the directory must exist, the standing
  `WorkingDir` refusal); a DECLARED `cwd` is its layer's truth, the
  map's write feeding expansions only. The files' VALUES expand in
  LINE order against the layers
  above them (a reference to the same layer's `env` map refuses: the
  map joins after the files). An undefined variable fails the attempt
  with the variable named — no empty expansions, no pass-throughs; a
  restart re-runs the expansion. The env maps expand too: each value
  resolves SEQUENTIALLY in declaration order (shell-style) —
  `DEF: "$ABC/456"` resolves against ABC's value, and a later entry
  referencing DEF gets the expanded one; a reference to a key defined
  later in the same map refuses, and the child receives the resolved
  strings. Status and the TUI show the config's `$VAR` form, not the
  resolved strings.
  `env_whitelist` is THE DELIVERY GATE: a list of regular expressions
  a delivered name must match — a name the WHOLE of which matches
  any pattern reaches the child's env, every other dropped.
  ABSENT IS EVERYTHING (a bare `env_whitelist:` is YAML's null): no
  gate, the map byte-for-byte what the layers resolved; `[]` is a
  gate admitting NOTHING. A LIST ONLY — a bare pattern refuses the
  parse, and so does a pattern the regex engine refuses, the
  pattern and the engine's words after it, at the parse's own
  position; the patterns compile AS THE CONFIG READS (an apply's
  fresh parse compiles again — nothing compiles at a delivery). The
  gate is a DELIVERY fact, never an expansion one: the plan, every
  field's expansion and the watcher read the whole env — a filtered
  name still feeds a `$VAR` reference, and no field refuses over a
  dropped one. THE GATE SITS BETWEEN THE FILES AND THE MAPS: the
  inherited env, the server layer, every FILE, `PWD`, `DAEMON_PWD`,
  the `TERM` default — all under the list; the declared `env` maps
  (the process-level one and the preset's own — a hook's own map
  at its seat) ride past it beside the bequeathed names and the
  secrets. The list sees the PREFIXED names (the
  `env_files` `prefix` renames at load; the gate decides at
  delivery). Editing a process-level or a running preset's list is
  an execution change — the attempt restarts in place; a hook's own
  list is a config sync.
  `strip_env_prefixes` is THE CUT: a list of literal prefixes a
  delivered name sheds — a name BEGINNING with a listed prefix is
  delivered as the REMAINDER, cut once (several listed prefixes
  matching one name: the longest; the list's order never matters),
  the remainder never re-tested, a cut leaving nothing leaving the
  name standing. ABSENT AND `[]` ARE ONE FACT — no cut. THE ORDER:
  the cut rides right behind the `env_whitelist` gate — the gate reads
  the ORIGINAL name — and THE CUT SITS BETWEEN THE FILES AND THE
  MAP: the `env` maps' own names (the process-level one and the
  preset's own — a hook's own map at its seat) STAND WHOLE whatever
  the list says, a listed prefix inert on them and a cut never
  landing on them (a pair cut toward a declared or bequeathed name
  is DROPPED, the standing value standing), beside the bequest and
  the secrets which ride past it (the bequeathed names stand, a
  secret's env name stands, and a born UNDECLARED name of some
  remainder is overwritten — the cut wins, silently). The cut is a
  DELIVERY fact, never an expansion one: the plan, every field's
  expansion and the watcher read the whole env under the ORIGINAL
  names — `$APP_X` in `cmd` resolves as written. The list sees the
  PREFIXED names (the `env_files` `prefix` renames at load; the cut
  decides at delivery). Editing a process-level or a running
  preset's list is an execution change — the attempt restarts in
  place; a hook's own list is a config sync.
- `categories` — the file's own category registry, a list of names in
  declaration order: the grouping vocabulary its processes may join
  (bulk actions select by it). Each process may also carry a
  `categories` list — its memberships, process-level only (presets
  carry none). Pure metadata: nothing here changes a spawn, a watch,
  or a restart, and the daemon never serves it to clients. The laws:
  a process may only name categories declared in its OWN file's
  registry, even when files share a workspace. The refusal names the process, the
  category, and — where the category lives elsewhere — that file too.
  At composition the per-file registries union in walk order (each
  list in declaration order), and a repeated category is IGNORED, the
  first declaration keeping its seat — categories are labels: twice
  declared is once declared.
- `includes` — other config files composed beneath this one, each a
  full config whose `processes` and `tasks` join their catalogs, recursively: a list
  of paths, relative ones anchored against the DECLARING file's own
  directory (a nested file's includes anchor beside the nested file,
  never the root; a workspace `cwd` does not reach them), `~` expanding,
  `$` refusing (includes are literal paths, no env expansion). Each file
  composes ONCE, so cycles break free silently; a missing include refuses
  the boot naming includer and included. Relative `cwd` and `snapshot_file`
  paths use the workspace directory where the file has one, else the
  declaring file's directory. Watches and working-directory
  relative env files follow the effective `cwd`, including a workspace
  fallback, or the chain's `PWD` when neither is set. A repeated process or task
  name within a workspace, or a repeated preset name within a process,
  fails with the prior declaring file. `server`, `ui` and `integration`
  stay root-only.

The daemon watches its config file AND every file its composition
includes (each beside its parent dir, and the watch set re-targets
when an apply changes the composition). A saved edit to ANY member
becomes the PENDING change — the composite digest fingerprints the
whole composed set, so an include's edit is as much a change as the
root's — the SSE `config_changed` event
announces it (the TUI's footer note names the keys), `GET
/config/pending` reports it (`none` / `pending {digest}` / `error
{message}` — a broken composition is a pending ERROR, the daemon
unaffected), and LAST ONE WINS: rapid saves leave one pending, the
newest.
Acknowledging is deliberate: `a` in the TUI or `POST /config/apply`
accepts it (the response echoes the digest), `d` or `POST
/config/discard` throws it away (the file on disk stays exactly as
you wrote it). The TUI sends the request immediately. On macOS,
`config seal` authenticates the running composition once for pins,
preset swaps, restarts and revives. Apply or discard pending edits
before sealing. While sealed, every apply asks for owner approval and
seals the applied composition on success. `config unseal` and daemon
exit clear the seal. Secret export and overwrite still ask.
On macOS, clicking the footer's `Config open` or `Config sealed` label
uses the same commands. Only sealing asks for owner authentication.
In the TUI the pending note OWNS THE KEYBOARD: while
it is up, `a` and `d` are the only keys that answer — every other
keybind is swallowed and the note cannot be dismissed any other way
(ctrl-c alone keeps its reflex). Discarded by accident? `c` rescans
once the note is gone: the daemon re-reads the config and the SAME
pending re-derives — the note rises and the gate closes again (the
discard never moves the no-op gate's baseline; only the apply does).
Applying runs THE DIFF over the
catalog, keyed by process NAME: a process you REMOVED is RELEASED
surgically (unpinned, killed under the grace it was born under, its
`tail` ends); a name you ADDED is INSTALLED fresh `Idle` (pin it when
you want it); a kept process's EXECUTION change (`cmd`, `cwd`,
`args`, `env`, `env_files`, `env_whitelist`, `strip_env_prefixes`, `secrets`,
or a changed workspace `cwd` in the file that declares it) in the running preset restarts it
IN-PLACE — `spawn #N (config-apply)`, the screen persists, followers
stay — while a continuous healthcheck's cadence change just TURNS THE
WATCH (the pid never moves; a stale `degraded` clears); grace
windows, hooks, latch checks, and role defaults sync silently (the
next raise speaks them). The response and a lifecycle event carry the
same `{released, restarted, added}` diff. The birth law holds — a
live attempt's own death edge (its kill grace, its postmortem
requiem) speaks what it was BORN under until it ends. THE SERVER
SECTION'S OWN LAW (122): the `[server] env_files` and `env` keys are
the daemon-wide env layer. An env-only edit that leaves workspace
bases unchanged applies with an empty diff. A settled server env-file
edit refreshes child environment reads and re-targets process watchers
immediately. If it changes a workspace base, the daemon stages the new
config. CLI scope, task directories and running processes keep the old
base until `config apply`, which restarts running members of each moved
file. An invalid base stages an error. What remains of "cannot
hot-reload" is the socket and the geometry (they cannot move
mid-flight) — warned and applied to the stored copy only.

Every composed file passes the deprecation registry's lint at load —
deprecated keys, and instructions with no declared or inherited `cwd` — taught at the
daemon's boot (one warn per sighting) and by `config verify` on both
faces, never refusing. The cwd-less teaching names the fallback (it
runs where `PWD` points — this file's own directory unless a layer
above rewrites it) and suggests the declarations: `.` pins the
config's own directory, `"~"` (quoted) or `$HOME` for a process that
does not care where it runs. The deprecated-key table's row:
`env_file` is deprecated — write `env_files:` with the path as its
one item (a list; each entry a path or `{path, optional, prefix}`); the
old key beside the new one refuses the config (the alias shares
its field's slot, serde's own `duplicate field` words).

A preset's `check` is its readiness test: the spawn gate holds the
dependents until every dep is `alive` AND its check has passed — up is
not ready (a process still binding, still migrating, still printing its
banner does not open its dependents' gates). The methods are `log`, a
substring the attempt's output must grow; `timeout`, the survival
proxy — still running at the deadline is ready; `http`, the
daemon-side probe — the daemon GETs the URL and readiness is the
expected status answering; `port`, the connect probe — a bare
TCP connect succeeding means someone is listening; and `uds`, the
Unix-socket connect probe — the path must ACCEPT the connect (a
socket file can outlive its listener, so existence alone never
opens a gate):

```yaml
processes:
  - name: postgres
    cmd: postgres
    check:
      log:
        pattern: "database system is ready to accept connections"
  - name: migrations
    cmd: ./migrate
    check:
      timeout: "30s"
  - name: api
    cmd: ./api
    check:
      http:
        url: "http://127.0.0.1:8080/healthz"
  - name: cache
    cmd: ./cache
    check:
      port:
        host: 127.0.0.1
        port: 6379
  - name: worker
    cmd: ./worker
    check:
      uds:
        path: /tmp/worker.sock
```

A check is attempt-scoped and latched — once it passes it stays passed
for that attempt's life, and a restart re-evaluates from scratch. The
pass is also the `rising → alive` transition itself: a checked attempt
executes as `rising` (alive means READY, not merely executing), and the
summary carries `health: pending` until the check passes. Every method
carries a `timeout` — the verdict window (default 10s; durations speak
one vocabulary, bare numbers are seconds — `10` — and humanized strings
`"10s"`, `"500ms"`, `"2m"` say the same thing) — a check
that has not passed within it is the DAEMON's verdict, and the daemon
ends the attempt itself — the death banner reads
`crashed #N (healthcheck-failed)`, the process lands `crashed`, and the
waiting dependents' gates refuse on the corpse (no burning their own
gate window on theater). The corpse is revivable like any other. Absent
`check`, `alive` is ready — byte-for-byte the old behavior.

### Continuous checks — `degraded`

Give a probe method a `frequency` and it never stops asking:

```yaml
  - name: api
    cmd: ./api
    check:
      http:
        url: "http://127.0.0.1:8080/healthz"
        frequency: "300ms"
```

The first pass still opens the gates (the latch is the entry) — and the
probe keeps re-asking at that cadence for the attempt's whole life. A
failed probe DEGRADES the process: the state rides `alive → degraded`
(yellow — running but unwell) with `health: failed` in the same stroke,
while the pid stays put: not a death, no banner, every action (kill,
restart, unpin, preset swap) still legal exactly as when alive. The
next passing probe self-recovers it — `degraded → alive`, `healthy`
again, no operator action. One failed probe degrades and one passing
probe recovers — no hysteresis. In the watch, the `timeout` doubles as
the per-probe bound: an ask that exceeds it is a failed probe (which
degrades); during the latch it stays the verdict window. Zero
`frequency` is refused — a zero cadence is a hot loop, not a schedule;
`log` and `timeout` stay edge-triggered forever and refuse
`frequency`. A degraded dep is not healthy, so a pending gate over it
keeps waiting — and opens on its self-recovery. Each landed transition
speaks a separator line in the process's own dump — `degraded` where it
soured, `recovered` where it came back — so a flap reads as alternating
boundaries right in the output.

See `examples/necroproc.yaml` for a working forest, and `examples/*.env` for
env-file shapes.

## The terminal UI

Every session opens on the **splash** — unless `--skip-intro` (or the
config's `ui.skip_intro`) skips it, in which case the page is the
first paint behind a bare wash of the same dark purple-grey. The
splash is the window's first paint, on
the glass while the daemon connection runs underneath it. The title
stands in the user's own block-glyph sculpt — `necro☠proc`, eight
rows, no border of any kind, floating centered and bold on the
screen, each word shaded through its own fixed grainy ramp (light
purple falling to slate for `necro`, aged bone for the skull, grey
for `proc`: one shade a row, the lighter grain floating up the band,
the darker sinking down it, the speckle frozen), the whole screen
behind it washed in a dark purple-grey. The splash is still but for
the boot line and the word's own TV de-sync: on a fixed schedule —
a pure function of the frame tick, no randomness, every boot
playing the same tears — a band of one or two adjacent rows slips
one cell left or right and wears plain, magenta, cyan, or negative
for one frame, the word standing whole again between tears; the
dwell is three seconds, so the opening act (seven tears, all four
filters) plays inside it. One row of air below the word, centered, it throbs on
the crate's shared beat — `Making local development awesome
again...` — and
one row of air above the word, centered, the subtitle names the
beast: `The terminal process manager`. The
page the session boots
to replaces it
as soon as the dwell has passed and the snapshot has landed — the
splash delays nothing; a daemon that never answers yields it at once
and the error prints on the ordinary terminal.

One animation rides the pages: the **swap dissolve**. When the
monitor's chosen process changes — the dropdown's pick, the menu's
`view output` (arriving on the pane, so it goes instant), a released
process's re-aim — the panel's body dissolves away over a fixed
hundred milliseconds (`tachyonfx`'s `dissolve_to`, a fixed-seed
random blank order that only grows) while the new process's screen
stands behind it. The frozen body is the glass's own truth (captured
after the last paint), re-stamped every frame and eaten in real time
— a redraw burst never fast-forwards it; the two rule rows, the
strip, the horde line, and the footer stay put; a tab flip or a
resize drops the whole state (the panel was not visibly swapping);
a second swap while one flies supersedes it, never queues.

Every surface wears the **theme**: one palette home (`tui/theme.rs`)
speaks in roles — nothing outside the module names a raw color. The
roster rides beside the laws in `theme/palettes.rs`: the launch pair
leading (`dracula`, `dracula-light`) and the curated Ghostty
families following — `gruvbox-dark`/`gruvbox-light`, `nord`,
`tokyo-night`, `catppuccin-mocha`/`catppuccin-latte`, `kanagawa`,
`rose-pine`/`rose-pine-dawn`, `everforest-dark`/`everforest-light`,
`one-dark`/`one-light`, `flexoki-light`, `github-light` — each cut
from its family's published theme (the surfaces the family's own
background ramp, the accents its own RGB), the config's leaves and
the dialog's rows saying these exact words. The pairing face: set
the terminal to the family's theme and necroproc to the same-named
preset, and chrome and child agree. The
whole page washes in the splash's backdrop (the dark purple-grey the
bare boot word stands on), and every section that renders its own floor
recesses one shade darker onto the panel's tint — the monitor's
output pane, the dashboard's two halves (rows striped a breath
lighter, the cursor row lit above them), the floating dialog glasses
— so the page reads as a field and the panels as objects on it. The
output pane's colors stay the child's own: its ANSI output passes
through whole, only a default background landing on the panel's
floor.

Two landing screens under one tab strip — the ` NECROPROC ` logo
block leading the row in the theme's own inversion (the brand's
purple floor, the page's wash for its bold letters — identity
chrome, no
click target), then `[1] dashboard · [2] monitor:
<aimed>`, the active tab lit, every label a click target, `1`/`2`
selecting directly. A switch is a slide, not a teleport: the two
pages share one axis and the camera eases between them for a bounded
flick — the flight's landing band composes the arriving page whole,
so no departing cell ever lingers at the glass's edge — the strip,
the summary line, and the footer stay anchored
above the composition, both pages render live through the flight,
switching again mid-slide reverses from wherever it is, and the
arriving page re-syncs on landing. Without `--process` the window
opens on the **dashboard**; `--process <name>` keeps the aimed
landing. Above both
pages a borderless summary line speaks the whole world at a glance in
glyphed buckets — `● 2 alive · ○↔◉ 1 in-progress · ◉ 1 crashed · ○ 3
idle` — indented to the block titles' column (four cells, the line
the rules' words align to), each bucket wearing a bold glyph beside its regular-weight count
and the bucket's own color (green, the throbber's cyan, red, dim),
only the non-empty ones spending cells; the in-flight glyph walks its
two frames while a walk holds the stage. Behind the world's own
buckets rides the background throbber — the walk-throbber itself, the
progress dialog's rolled spinner face (the crate's single throbber,
its glyph in the face's cyan while it turns) —
turning beside `N Pending background task(s)`, the operations
registry's in-flight count as every window hears it
(`/sse/operations`): it appears the moment an operation registers,
rolling a fresh face for each new session (the count rising from
empty — overlapping tasks share the session's face), pluralizes
honestly, and vanishes — glyph and label alike — the
moment the list empties. It is passive chrome: no keybind, no
interaction, a glance's signal that the daemon is working. The
crashed report lives HERE — the strips below stay bare.

**The dashboard** splits the screen. The tree starts with a dim
`── processes ──` heading. The `── tasks ──` section follows the process
roots when tasks are visible. Tasks appear in name order and nest their
live dependencies using the same rules as processes. Promoted process
branches come last under `── shared ──`. All headings extend to the
same width. The operation dialogs use the process and shared headings.

A task appears on its first run. The row shows the state and live PID.
Success leaves `○ NAME · done`; failures keep their reason. An aborted
task leaves the tree when it stops. The sidebar filters tasks by their
own categories. With tree focus, `r refresh` clears finished rows in
every window, including rows hidden by the filter. The wide tree's
bottom rule offers a clickable `r refresh` while results are available.
`necroproc inspect NAME` still reads the trail. The next execution
replaces it and brings the row back.

The process portion of the living tree shows
every configured process except `Idle` and `Banished`, the corpses
(`Crashed`, `DepsFailed`) included: they are revivable, their deps are
held. The tree speaks ownership. Every pinned process roots beside
every process nothing holds; a dependency answers to one owner (it
nests whole beneath it) or to many (a shallow row under each, the
process itself promoted to the top level behind a dim separator —
when it holds a living closure of its own; a shared leaf stays
exactly where it is referenced). A world with no pins and no shared
dependencies nests to the full depth. The block centers
in its half — one pad for every row (the nesting's left edge stays a
left edge), and vertically too while the tree fits; the scroll takes
over the moment it doesn't. A pinned process's name wears the
palette's pin glyph as a suffix, in the pin vocabulary's blue — the
tree's rows and the monitor's rule line both; the table carries the
glyph in its own first column instead (blank when unpinned), the
name beside it bare.

**The category sidebar** rides the tree half's left edge whenever the
window is at least 120 cells wide — its own top rule (`categories`,
bold under the focus, the word at the house seat with air its only
chrome), the registry's rows beneath it on the monitor pane's
recessed floor, the column one seamless panel running to the tree's
edge: `<no filter>` first, then every declared category in the
registry's
resolved order, each with its member count beside it (`name · N`, the
count dim). The column's width is the widest row's own plus the
hover's reserve, floored at the title's own minimum and capped, so a
wide registry truncates honestly before it eats the tree; the column's
PRESENCE is a function of width alone, so the dashboard's geometry
never shifts under a config apply, and an empty registry is one row —
the lone `<no filter>`. The seat IS the filter: the seated row wears
the table's gutter mark (a single yellow `>`, no tail), the arrows
walk it (wrapping over `<no filter>` included) and the filter follows
at once — no Enter step; a click in the column seats the row the same
way, and the pointer's row wears the cyan `>`/`<` pair only while it
hovers there. The column's bottom row floats the focused quick verbs
— `p pin · P unpin`, the words alone with no border grammar — present
only while the column is focused over a real category (a modal hides
them, `<no filter>` empties them): `p` pins every member of the
seated category, `P` unpins them, each asking through the confirm
glass like every control verb (`pin "cat"?` / `unpin "cat"?`, the
cursor born on cancel) and the confirm walking QUIETLY — no progress
dialog; the dashboard is the quiet law's page, the rows speak the
walk as the marks flip, and a refusal rides the footer note. (On the
table half `p` keeps its row meaning — the pin
toggle's confirm; the focus repoints the key.) The filter's reach: the table
renders the seated category's members only (the walk, the Enter menu,
the quick verbs, and the click mapping address the visible rows —
hidden rows are unaddressable), and the tree re-roots over the
filtered law — unselected processes lose their testimony (their holds
count nothing), a pin roots only where the category selects it, an
in-filter orphan nothing holds roots alone above the separator, and
an unselected pin behaves unpinned: nesting whole under its single
holder, or shallow under many and promoted behind the separator when
it holds a living closure — the one relocation, costing exactly the
separator (the block's head trades against the root row, the closure
riding both sides). The filter never prunes inside a kept
tree — inner dependencies render wherever the walk reaches them — and
a selected pin never promotes at all: its closure already lives in
its own root row. The
narrowed halves mark themselves (their rules name the active
category in the caret's yellow — the tree's the table's mark
verbatim) so neither masquerades as the world, and the
chrome counts stay global — the filter is a view, not the world.
Crossing below 120 cells resets the filter to `<no filter>` (an
invisible filter is a trap), and an applied config re-fetches the
registry — a refresh that removes the seated category resets with it.

The dashboard table and `necroproc tabular` group qualified names
under `▼ workspace` markers in name order. The arrow occupies the pin
column. Workspace and process names align in the name column, with the
workspace prefix omitted from process rows. Bare processes appear in
that order without a marker. Click a marker or press `Enter` on it to
collapse (`▶︎`) or expand (`▼`) the group. Right-click selects the
marker. A marker is dim at rest, yellow when selected and cyan under
the pointer. Groups start open and remember their state across tabs.
Search and the category filter show only groups with matching members.
Categories span workspaces.

The bottom half shows the
FULL catalog (the rested and never-summoned included): gutter · pin ·
name · preset (`—` unselected) · state · pid · uptime · runs (the first run
plus every restart — the never-spawned Idle exempt, its bare restart
count standing) · cpu · memory ·
disk (the accumulated read/write pair, `5.3MiB/1.2GiB`) · hover-end —
ratatui's own table widget. Below 90 cells of table width, disk and
its gap disappear first. The remaining columns keep one cell per gap
down to 75 cells. Disk returns at 90, even with long names or presets.
Each fact has a fixed budget, with the surplus spent by a
ladder when the width holds more than the minimum: the name and the
preset lift toward their widest catalog text first (content before
air — a long name or a long preset finally shows whole when the
width holds it), the gaps' second cell rides only behind both
contents (one cell per gap, then two, never more), and the name
absorbs the remainder; the widths are measured over the whole
catalog, so a scroll never reflows the columns; the rows striped
between two greys, each stripe one
continuous band over the darker base — and A STATE CHANGE RIPPLES
ITS ROW: the dashboard sights its own paint (the first paint seeds
silently, an arrival ripples on, a released name is forgotten), and
a changed state ripples its row tinted toward the new state's
colour (green alive, cyan the five `*-ing` states, yellow degraded
and deps-failed, red crashed, the comment grey the quiet and dying)
— the table's whole stripe rippling from the MIDDLE out (the ring
both ways), the tree's TEXT only from its LEFT edge (one front
travelling rightward, the intensity falling as it goes; the
centered words, the nesting indent on the wash), the tip rising at
the origin five frames to the 0.6 peak then the front leaving one
sketch cell a frame (the tip falling 25‰ a cell, the ripple
spending itself in ≈385ms), the ripples STACKING and the newest
tent winning where tents share a column, never a blend. AND A ROW
THAT LEAVES THE TREE IS BACKSPACED AWAY: the leaving row HOLDS ITS
LINE while its text is erased from the right, one cell every 5ms
(the length the row's own — a 21-cell row takes 105ms), the line
shutting on the backspace that takes the last cell (the row is
never shown empty) and the rows below closing up then. Each paint
updates the leaving line's position so the backspace follows it
as rows above close and the tree recenters. The frozen
text is the row's LAST PAINTED face, the nesting indent never
erased, the erasure the clock's own (a redraw burst cannot
fast-forward it, a stalled terminal drops the steps it missed); a
seated category's SWITCH is silent — the tree re-roots at once, no
leaver born, none still flying surviving it — while a real
departure under a seated filter still backspaces; the bare tree
plays the same law through the same body. The last three columns are
joined by name against the daemon's telemetry stream, `—` wherever no
live child answers, and the table's top rule reads TITLE-ALONE — the
bare title, the tree rule's exact shape, at any width and over any
horde (resting, running, or empty; the stream is the columns' source
alone, the rule spending nothing from it).
Up/Down walk the table's **selection cursor** — the chosen row
speaking the gutter's yellow `>` over its untouched stripe (no
inverted bar — the chooser's own mark), the walk WRAPPING: a step
past either edge lands on the opposite end, so a held key keeps
circling the catalog, the
view scrolling past it to keep it seated — and the POINTER hover
speaks the gutter's cyan `>` and the row-end's cyan `<` (hover wins
the gutter when it rests on the selected row; motion off the rows
clears the seat — pure sight, it seats nothing). `Enter` opens the
selected row's
**verb menu**: a small glass naming the process, offering exactly what
its state allows (`view output` always; pin/unpin by the pin bit;
`presets` only where the row's catalog holds two or more — a chooser
of one has nothing to choose; `restart` where the daemon's gate would
take it; `revive` —
the global batch rite — only on the corpses; a walk in motion sees the
view alone). `j`/`k` and the arrows walk the menu, `1`–`9` jump to a
row, `Enter` dispatches, `Esc` closes. The menu's verbs fire
**quietly** — no progress dialog rides them: the tree above is the
progress view (its in-flight rows throbbing the walk), the log page
(`3`) carries the stages, and a refusal still speaks the footer
note. `view output` is the one verb that opens a surface — the pane
itself.

**The confirm glass** is the deliberate step between a bare keybind
and its wire: every control verb a bare key can fire opens a small
glass asking its question first — `p` (`pin "name"?` / `unpin
"name"?`), the sidebar's `p`/`P` (`pin "cat"?` / `unpin "cat"?` over
the seated category), `r` (`restart "name"?`), `R` (`revive every crashed process?`), and `s` (`shut down the daemon?`) — offering
exactly two rows, `confirm` / `cancel`, with the cursor **born on
cancel**, so the bare Enter is always the safe close and firing takes
the walk plus the Enter. The config verbs ask nothing: `a`/`d`
dispatch on the keypress itself (the pending note already names the
keys; the 409 refusal still speaks through the note, apply is
reversible — a newer edit re-pends — and discard never touches the
file). The chooser's whole face rides along (the
yellow arrow, the hover wrap, the row clicks, the keys' hint); `Esc`
and the cancel row are its closers. The dispatch maps each action
back to the exact flow its bare key built — the batch rite keeps its
screen scoping (quiet on the dashboard, the monitor's dialog loud),
and the pending-config note owns the keyboard while it is up: `a`/`d`
are the only keys that answer, every other keybind swallowed. Menu- and
picker-dispatched verbs ask nothing — a dialog dispatch is already
deliberate. The `s` confirm is the goodbye: on its confirm row the
goodbye page rises — the whole frame the lockdown glass, row one the
title in the rules' grammar with the throbber leading the walked
sentence, the tree's body below draining as the daemon lays the world
to rest — every key and every mouse event dead while it stands,
ctrl-c alone keeping its reflex. The reply's arrival breaks the loop
through the farewell frame (the page the glass's last sight), the
shell restores, and the CLI's exact finish line prints on the
ordinary terminal — `daemon shut down`, or the released-pin count
when the goodbye cost. A failed POST lifts the page: the footer
speaks the refusal and the keys return.

When another window, the CLI or the daemon's own Ctrl-C starts shutdown,
the same page opens in every full window that receives the announcement.
Those windows print the finish line when the lifecycle stream ends
cleanly. If the stream fails, the page lifts and the footer reports
the error. A window that requested shutdown or restart still waits for
its own reply.

When a chooser, keybind catalog, operations summary or walk dialog
overflows, a scrollbar appears in its right border. The thumb shows
how much of the content is visible and meets the corner at either end.
Drag it with the left button to scroll, or click above or below it to
page one view. Both gestures leave the chooser cursor in place.

**The mouse answers the dialogs**: a **left click** on a dashboard
row seats the cursor (the half's focus follows — the keys answer the
row the click chose), a **right click** seats it and opens the verb
menu directly, the below-last-row glass seats the last row, and the
tree half stays click-inert (the wheel is its whole mouse). The
menu's glass **seats at the row that opened it** — the keyboard's
seat is the selected row's own strip — sliding up just enough to fit
when the row sits near the floor. Every chooser answers a click on
one of its rows as that row's **choice** (the dropdown's pane switch,
the picker's pin, the menu's verb, the confirm's choice — the quiet
laws included); the
glass's chrome is not a row. And **motion** is the hover's whole
story: the row under the cursor wraps `> row <` in the working cyan —
sight only, seating no cursor, dispatching nothing — and clears the
moment the cursor leaves the rows. And the **wheel** moves the open
chooser's CONTENT — the glass's stored window stepping three rows a
notch under a steady cursor (the keys own the cursor; a drifted-out
choice HOPS onto the nearest in-view row on the first arrow — the row
comes to the viewport, the window never rewinding), clamped at both
ends by the glass's own budget, wherever the pointer sits (a modal
owns the mouse as it owns the keys); the hover FOLLOWS the wheel (the
arm re-hit-tests at the wheel's own cell, the cyan carets tracking
the row now under the pointer); the dropdown's window rides its
searched set, in search mode too (the arrows' own route), and the
confirm glass is immune — no window to scroll, its notch swallowed
and inert, the seat never budged off `cancel`. And the close is a
**global rule**: a
press outside ANY modal's glass — chooser, progress dialog —
dismisses it, the click consumed (Esc's mouse twin; the walk dialog
closes aborting nothing). The dim is the rule's visual half: while a
dialog floats, every cell outside its glass recedes to the theme's
one dim voice — foreground and background overridden, `DIM` riding
the conventions stack, the words' bold/italic/underline riding
through untouched and no word repainted (the patch dims in place) —
and everything dimmed answers the click that closes. The glass's own
speech keeps its faces, and the world underneath keeps beating — a
menu up over an in-flight tree still throbs, dimmed.

The full TUI reserves 17 cells immediately left of the version for a
cyan icon and label. A broken seal reads `Config open`. The indicator
stays visible under dialogs. Outside macOS it always reads `Config open`
and ignores clicks. Bare windows omit it.

**The hints answer the mouse too**: every keybind hint is a click
target and a hover surface — the footers, the table rule's
`↑/↓ select · enter menu`, the pane rule's verbs, the sidebar's
floating verb row, every chooser
glass's corner, the log page's rule. A click on a leg fires that
keybind through the **real dispatch** (a click on `t theme` opens the
selector, the dashboard focus leg's `→` cell flips the focus, `r restart` meets
its confirm glass — every law riding free); a **grouped leg** splits
per key (`↑/↓ select` clicks `↑` and `↓` separately, `tab/←/→ focus`
clicks each of its three keys — the slashes and the
label inert); and **motion** over a leg bolds it — colors and width
untouched — clearing off it.

**The monitor** is a chosen process pane (live PTY render through a real
terminal emulator) wrapped in chrome: the horde strip (one row per
process, states and uptime), the chosen process's rule line (a pinned
name wearing the pin suffix there — the pinned fact's home on this
pane), a state-adaptive keybinding footer that only advertises verbs
that can currently work (`q quit · tab procs · z
freeze · L logs · ? hint · s shutdown · c rescan · g category` — the global chrome plus the
monitor's dialog key; the batch rite only where a
census exists AND the row holds the line — the full batch line is 97
cells, a narrower row yields it whole — and the
budget-yielding legs when the row can't hold the line, the `?
hint` leg claiming FIRST so the scarcest cells go to it (an 80-col
row holds the hint and yields the category dialog), the
` v{version} ` block reserving its cells at the row's right edge
first so a leg that only fit by borrowing the corner's cells drops
before the corner ever moves), and the output panel's
bottom rule carrying the chosen
process's OWN verbs at its bottom-left slot — `space presets · p
pin|unpin · r restart · / search`, each leg keeping its state-adaptive gate (the
presets leg only where the chosen's catalog holds TWO OR MORE presets
— a chooser of one has nothing to choose), the
scroll word (`live tail` / `history ↑ N`) keeping the right — the
footer not repeating the rule's words: `space presets` is the
chosen's own hint, advertised where its gates live. During scrollback
search the pane shows only `/ search` and, when the results overflow,
`↑/↓ scroll`. The dashboard's
footer speaks ONE line on both halves — its navigation (`q quit ·
tab/←/→ focus · L logs · ? hint · s shutdown · c rescan`) plus the same batch leg — the
table's own rule carrying the halves' differences (`↑/↓ select ·
enter menu` over the focus and the cursor, the SEATED ROW's quick
verbs behind them — `space presets` leading the pair where the
seated catalog holds a choice (the monitor
rule's own face), `p pin`/`p unpin` by the bit, `r restart`
uniform over the gate states, an at-rest row hiding the leg — each
leg its own gate) so the footer repeats nothing; the
menu carries the selected row's
verbs (the `presets` row among them where the row's catalog holds
two or more — every state's reachability, a choice to make —
its Enter re-raising the chooser over the same row), so the
monitor's chosen-pane keys stay unadvertised there.
THE FOOTER TELLS THE TRUTH UNDER A MODAL: while a modal owns the
keyboard, the row advertises only what still answers — a toggleable
modal keeps its own closing key's leg (the dropdown `tab procs`, the
picker `space presets`, the catalog `? hint`), a non-toggleable one
(the verb menu, the category dialog, the progress dialog, the
confirm glass) blanks the
row whole, and the in-panel hints hide by the same law — the table
half's `↑/↓ select` / `enter menu` slot AND the monitor pane's
chosen-verb slot while any modal is up (the pane's rule runs bare to
its scroll word; the toggleable kinds' closing legs speak from the
footer alone).
Every hint on every surface renders the same template: `<key>
<action>` with the key white, the action dim, the `·` separators dim
— and every selector glass (the process dropdown, the preset picker,
the verb menu, the confirm glass) names its own map at its bottom border's right corner:
`↑/↓ select · enter select · esc close`, the category dialog its own
three (`p pin · P unpin · esc close` — the dialog's dispatch is its
own keys, Enter plays no part), and the log page's widget rule names
its own two (`↑/↓ scroll · G tail` — the wheel and the motions stay
unadvertised, the silence is theirs).

On the monitor, `/` freezes the chosen pane immediately. The yellow
query follows the title on the top rule. Type a substring to search the
whole capture, including history. ASCII letters ignore case; other
characters match exactly. Each hit appears in inverse video with three
rows of context on either side. Touching or overlapping ranges merge.
Each dim `@@@` rule shows the distance from the captured tail to the
context row beside it. The numbers update as the block expands. Hover
over a numbered rule to see the entire line in bold cyan. Left-click anywhere
on the opening rule to reveal up to three older rows, or on the closing
rule for up to three newer rows. Repeat to reveal more. When two blocks
meet, their inner rules disappear and the outer positions remain.
At either edge of the capture, `@@@ end` stays dim
and ignores clicks. The rules work while typing and after `Enter`.
The bottom rule shows the match count and scroll offset. The footer
hides its shortcuts while typing and shows only `z freeze` after `Enter`.
Editing the query or resizing rebuilds the sections from the same
capture and returns to the newest match. Scroll up for older results.
An empty query shows the original
viewport and does not scroll. The live pane keeps receiving output.

Each dashboard half and the category sidebar have their own floating
scrollbar. The wheel scrolls the
surface under the cursor (the sidebar's rect routed first) — SEATED
OR NOT, one law: the offset steps, the cursor and the focus
untouched (the keys own the cursor; a wheel-drifted seat HOPS onto
the nearest in-view row on the first key that moves it — the row
comes to the viewport, the scroll never rewinding), the hover
following the wheel (re-hit-tested at the wheel's own cell) — `↑/↓`
scroll the focused tree half (the table half's `↑/↓` walk its visible
selection instead, the keys' settle parking the view on the walked
row; the sidebar's `↑/↓` walk the
seat, the filter following), and the dashboard's own cycle — `Tab`
and `→` ride the forward sequence (Tree → Table → Categories where
the sidebar renders, the two-stop toggle below its width gate), `←`
and `Shift+Tab` the reverse (Categories → Table → Tree, the same
toggle below the gate, whose reverse is itself): the arrows opposite
each other exactly as the tab pair is. The footer speaks the
forward gear as one grouped leg (`tab/←/→ focus`); the dropdown
is monitor-scoped.

**The tree, bare** — `necroproc tree` opens the dashboard's tree view
alone: no strip, no horde line, no table, no rules — the centered
block over the whole glass minus one row, with its own footer below
it in the rules' own grammar (`─══ q quit · ↑/↓ scroll ══─`
with `R revive` for failed processes and `r refresh` for finished tasks
— the chrome dim, the legs the
hint template's, every leg a click target, hover-bold riding, the
budget yielding legs while the chrome holds the row); a row that
leaves backspaces away exactly as the dashboard's tree speaks it
(the same body, the same 5ms cell, the switch silent everywhere). The raise is
reduced: the snapshot and the lifecycle stream only — no pane
subscriptions, no stats, no aim — so a bare client coexists with a
running full TUI like every CLI verb. On a shutdown announcement both
`tree` and `tabular` keep their display, ignore keys and mouse except
for Ctrl-C, and close silently when the stream ends cleanly.
The keys are the widget's own
table: `↑/↓` and the wheel scroll, `q`/`Ctrl-c` quit, `r` clears finished
task rows, `R` the revive
and `a`/`d` the config verbs (dispatching on the
press, no confirm glass — the batch rite walks
quietly — the
tree IS the progress view); everything else is swallowed — no pages,
no `s`, no monitor keys. The verb menu has no way in (no table, no
selection). A refused refresh appears in the footer until the next key.
Other refusals go to the ring. A pending config change names itself in
the diary, and the modals float intact — the outside-click dismiss,
the chooser clicks, and the corner hints all ride.

**The table, bare** — `necroproc tabular` opens the dashboard's table
view alone on the same machinery: the header and the full catalog
over the whole glass minus one row (the columns computed over the
whole body's width by the dashboard's ONE `columns` law — the
same 90-cell disk threshold, surplus ladder and name floor), its own footer
below it in the rules' own grammar — `─══ q quit · ↑/↓ select ·
enter menu · p pin · r restart · L logs ════════─`, the legs GATED
(the select leg over
a catalog
to walk, the menu leg over a cursor, the row verbs behind them — the
pin by the bit, the restart uniform over the gate states — `R revive`
over corpses: the
keybind-table law), every
leg a click target. The raise is the tree's reduced one, grown by
the stats stream (`/sse/stats` — the stat columns need the
telemetry; the tree never subscribed). The keys: `↑/↓` walk the
selection cursor (wrapping both ends, the view following the seat),
`enter` opens the walked row's verb menu, `space` raises the
walked row's presets chooser where the row's catalog holds two or
more presets — the same glass the monitor's pane
raises, bound to the row's name, its glass SEATED on the row — and
`p`/`r` the seated row's
quick verbs — the same confirms the dashboard raises, the walk QUIET
(the bare window is a Dashboard face; no dialog rises over the
table) — the wheel scrolls the content seated like unseated (one
law: the offset steps, the seat and the focus untouched, the hover
following the wheel's own cell — the keys own the cursor, a
wheel-drifted seat hopping onto the nearest in-view row on the
first arrow), and the
table's full reactive mouse set rides — the hover's cyan marks, a
left click seating the cursor, a right-click opening the context
menu where it lands. `q`/`Ctrl-c` quit; `L`/`R` ride as in the tree,
and `a`/`d` dispatch their config verbs on the press (the bare
window never gates — the wire shape is the plain one); everything
else is swallowed.

| Key | Action |
|---|---|
| `1` / `2` (or a strip click) | dashboard / the aimed monitor (global) |
| `Tab` on the monitor | process dropdown (toggles; live — rows repaint while it's up; the query narrows the rows, never the glass — the height holds the live catalog's own) |
| `←/→` on the monitor | cycle the chosen pane through the catalog — the neighbor in the table-and-dropdown's world order, WRAPPING both ends (nothing chosen: `→` claims the first, `←` the last; a one-process catalog is a no-op); unadvertised on the footer — the surplus key, like the wheel |
| `Tab` / `→` forward, `←` / `Shift+Tab` reverse — on the dashboard | cycle the focus: Tree → Table → Categories where the category sidebar renders (≥120 cells; below it the two-stop toggle, whose reverse is itself); the tree keeps its scroll, the table its walk, and under the sidebar the arrows move the seat (the filter following; the sidebar owns no Enter) |
| `space` | preset picker modal (toggles; monitor, on the chosen pane — the centered chooser; also the dashboard's table half and the bare tabular, on the SEATED row — the same chooser bound to the row's name, its glass SEATED on the row's own screen line, and the swap walking quietly where the table is the progress view; the verb menu's `presets` row re-raises it over the same row) — over a catalog of TWO OR MORE presets only: a chooser of one has nothing to choose, the key inerts wherever the seated catalog holds less |
| `p` | pin / unpin — names the toggle's current action, and its confirm glass asks after the process (`pin "name"?` / `unpin "name"?`) before the wire (monitor, on the chosen pane, hinted at the output panel's bottom-left slot; also the dashboard's table half and the bare tabular, on the SEATED row — the same confirms, the walk quiet where the table is the progress view) |
| `r` | Focused dashboard tree or bare tree: refresh finished tasks across all windows. Monitor, focused dashboard table or bare tabular: confirm an in-place restart on the chosen process. Restart bounces a live or degraded process, revives a crashed process, or retries failed dependencies. Idle and banished rows hide the restart hint. |
| Click the config icon or label | Toggle the seal on macOS. A dialog, pending config decision or shutdown blocks the toggle. |
| `g` | category dialog — the monitor's category selector (monitor-scoped: the dashboard's category face is the tree-side filter, the bare windows unmapped). The glass fetches `GET /categories` fresh at every open — rows `name · N`, the corner `p pin · P unpin · esc close` (arrows wrap, a click seats, Enter inert); `p` closes the glass and pins the seated category, the loud walk naming the RESOLVED member set; `P` releases it settle-whole — no dialog, the ring lines speaking. An empty registry speaks the footer note instead of a dead glass |
| `R` | batch rite — the revive: kick every crashed corpse and deps-failed hold — its confirm glass asks (`revive every crashed process?`) before the wire (global; only advertised when failed processes exist — the walk is quiet on the dashboard, its tree the progress view; the monitor rises the dialog) |
| `a` | config apply — accept the pending config change (global; dispatches on the keypress; macOS asks for owner approval on every sealed apply; the DIFF runs: removals released, additions installed, execution changes restarted in-place, continuous watches turned). While the pending note is up it owns the keyboard: `a`/`d` are the only keys that answer, each dispatching on its own press |
| `c` | config rescan — the watcher's stroke on demand: the daemon re-reads the config and re-derives the pending state (global; dispatches on the keypress). The rescue for an accidental `d`: the discard never moves the no-op gate's baseline, so re-observing the same bytes re-derives the SAME pending — the note rises and the gate closes again. Nothing pending: the footer speaks `config ok — nothing pending`. A pending or invalid verdict rides the `ConfigChanged` event's own prose. Under the pending note the key is swallowed (the gate names `a`/`d` only); the bare windows never map it — they keep no notes, the stroke would be invisible |
| `d` | config discard — throw the pending config change away (global; dispatches on the keypress — no confirm glass; the file on disk is untouched) |
| `3` / `H` / `L` | the pages: `3` lands the log page (the client's own ring — the world's third stop), `H`/`L` cycle all three wrapping both ends |
| `o` | the operation summary — every in-flight operation from the registry, one section each: the verb and its targets heading the section's own throbber (turning while the walk runs, wearing the verdict's terminal glyph once it lands), the affected set as the ownership tree (the dep closure nested, shared deps shallow under each holder), a rule-fill separator between sections. A section that concludes while the dialog is open keeps its terminal and stays until the glass closes — the close is the flush, the next open seeding the in-flight set alone; the empty registry refuses with a footer note (global) |
| `s` | Confirm daemon shutdown (`confirm` / `cancel`, initially cancel). The goodbye page opens here and in every full window that hears the announcement. The tree drains while input is locked except for Ctrl-C. This window prints the finish line on reply; the others print it on clean stream end. A failed request restores input and reports the error in the footer. |
| `↑/↓` on the log page | Scroll one row, `PgUp`/`PgDn` one page, `G`/`End` to the live tail. New lines leave a detached view in place. The wheel and floating scrollbar also scroll the log. |
| `↑/↓` on the dashboard | Move the table cursor through workspace markers and visible processes, wrapping at either end, or scroll the focused tree. The selected row has a yellow `>`. Hover shows cyan `>` and `<` without moving the cursor. The table hints show `enter collapse` or `enter expand` on a marker. A process shows `enter menu`, `p pin` or `p unpin`, plus `space presets` and `r restart` when available. A modal hides the table hints. |
| `Enter` on the dashboard table or bare tabular | Collapse or expand the selected workspace. On a process, open the verb menu: view output, pin, presets or restart as available. |
| `/` on the monitor | Search frozen scrollback; `←/→` move the caret, `↑/↓` or dragging the floating thumb scrolls results. Click a numbered `@@@` rule outside the thumb to expand its side by up to three rows. `Enter` keeps the page and ends editing. `Esc` clears fresh typing or a standing page. Reopen with `/` and `Esc` leaves an unedited query standing. Changing processes closes search; changing tabs keeps it. |
| `z` | Print the visible monitor pane or committed search results on the main screen for selection. The floating scrollbar stays out of the hardcopy. Enter returns to the monitor. |
| `?` | the keybind catalog — the active page's every keybind and its action, grouped by surface, one read-only glass a quarter of the screen wide (the keys left-aligned in the page's one key column — its width the page's widest key — the actions and the flanked `── header ──` separators meeting at its shared edge, the separator the theme's primary voice; `esc close` always; `↑/↓ scroll` and the right-border scrollbar appear only when the catalog overflows; the wheel scrolls it too; a row click is inert — the rows are words, not verbs; the footer blanks under it). The listing is the canonical, unconditional face — `R revive` always, `p pin/unpin` the slash-joined form — where the footers keep their state gates and yield order (`? hint` claims FIRST in every page footer's budget: a constrained row drops every other leg ahead of it). All three full-window pages speak the key — and the key toggles its own glass (`?` again closes it, every other key staying swallowed under it); the bare windows stay unmapped-and-unhinted; any other modal and the config gate swallow it |
| Drag the scrollbar | Scroll an overflowing dialog. Left-click the track above or below the thumb to page up or down. |
| Mouse motion, clicks or wheel inside a scrollable body | Show a floating `┃` over the last column of the dashboard tree, table or sidebar, bare tree or tabular, log, live monitor pane or search results. Only one thumb shows at a time. It hides after two seconds of mouse inactivity. Keys neither reveal it nor extend that time. |
| Drag the floating thumb | Hold the left button to scroll without moving the selection. The thumb stays visible during the drag. Cells above and below it keep their usual actions. At the bottom of the monitor or log, the thumb marks the live tail. |
| wheel | Reveal the floating thumb and scroll the monitor's history or search results three rows per notch, or scroll the dashboard surface under the pointer. The cursor and focus stay put; hover follows the rows. An open chooser takes the wheel and scrolls three rows per notch. Confirm dialogs ignore it. |
| left click / right click on a dashboard row | seat the cursor on the clicked row / seat it and open its verb menu (the tree is click-inert) |
| click on a chooser's row | that row's choice — the dropdown's pane switch, the picker's pin, the menu's verb; the category dialog is the one seating-only chooser (its verbs are its own keys — the click seats the cursor, the glass stays) |
| mouse motion over a chooser's row | the wrap's sight — the hovered row wraps `> row <` in the working cyan, seating nothing, dispatching nothing; off the rows it clears |
| click on a hint leg | the leg's keybind through the real dispatch — the confirm glasses and the quiet laws riding free; a grouped leg splits per key (`↑/↓`, `up/down`), its slash and label inert; motion over a leg bolds it, clearing off it |
| click outside any dialog | dismiss it — the click consumed (Esc's mouse twin; the walk dialog closes aborting nothing) |
| `↑/↓`, `j`/`k`, `1`–`9`, `Enter`, `Esc` | navigate / select / jump / dispatch / close modals (the walk and the digits answer in the verb menu) |
| `q` / `Ctrl-c` | quit |

Pin, restart, and the batch rite stream their walk — from the
monitor's keys a **progress dialog**
rises as soon as the daemon names the operation's targets — the
affected set rendered as the dashboard's ownership tree (name · preset ·
state · pid rows re-rooted name-sorted, the dependency closure nested
beneath its holders, a dep held by two affected roots shallow under
both and its own closure rising behind a separator — and the whole
world speaking: an un-summoned dep shows its `idle` row from the first
beat and flips live as the walk raises it, a restart of a corpse still
shows the corpse), live while the walk runs with a throbber riding its border — and
still live after: the conclusion swaps the throbber to the verdict's
terminal glyph (green success, red failure) and disarms the pulse, the rows
keeping on tracking the hub. The bottom border hints the one key (`esc close`). `Esc`
closes it at any time and aborts nothing. (The dashboard verb menu
dispatches the same walks quietly — its tree is the progress view —
and so do the table's ROW verbs: the dashboard's and the bare
tabular's `p`/`r` walk quietly, the seated row throbbing its own
walk, and the preset swap too — the seated chooser's Enter walks
quietly there, the loud dialog staying the monitor's face of the
rite; the dashboard's own batch key too: `R` walks quietly there.)

Terminal resize: the focused window claims the daemon's **resize seat** and
becomes the geometry's holder — its window (minus chrome) becomes every
child's new screen size, and every other window mirrors its panes to stay
faithful. The seat has one holder at a time; when the holder goes away the
seat is freed and the next claimant picks it up.
