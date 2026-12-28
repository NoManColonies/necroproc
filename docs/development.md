# Development

How to work on the horde: toolchain, the gate ritual, testing conventions,
and the debugging idioms that the tree has already paid for.

## Toolchain

- Rust 1.100.1, pinned in `rust-toolchain.toml` — rustup fetches it on the
  first cargo command.
- Zig 0.17.1 builds the daemon's terminal engine: `libghostty-vt`'s sys
  crate, its `vendored` feature on, downloads the engine's release
  source (sha256-checked) and compiles it with the `zig` on PATH (the
  first build fetches the engine's packages — network, as cargo's own
  fetch needs it; the caches ride the rig's mounts). The rig's image
  carries it — the official aarch64 Linux tarball, its published
  sha256 checked. The engine's own build check refuses any other Zig
  minor, so the pin moves with the engine, at a seal. `just install`
  needs the same Zig on the HOST's PATH: the official tarball for the
  machine, which links against the current SDKs (the 0.15 line's did
  not — the reason the engine moved to 1.1.0 here). Each macOS release
  runner downloads its own official Zig archive and checks the SHA-256
  pinned in `.github/workflows/release.yml` against the bytes. Update
  both hashes from `https://ziglang.org/download/index.json` with the pin.
- **Formatting is nightly rustfmt** with `imports_granularity = "Item"`
  (`rustfmt.toml`): run `cargo +nightly fmt` after every change; `cargo
  +nightly fmt --check` must be canonical.
- Unix-only by design (PTYs, UDS, signals, TIOCGWINSZ); there is no
  portability layer to preserve.
- Mono-crate: folders as modules, one `lib.rs`, thin `main.rs`. New
  dependencies are scoped to the work at hand — nothing speculative.
- `#[global_allocator]` (jemalloc) is set in `main.rs` only — the daemon
  bin; `poltergeist` keeps the system allocator. Never in `lib`.

## The development container

Development cargo commands ride the dev container. The two macOS builds
run natively: `just install` and the release workflow.
The rig is the Dev Containers standard (containers.dev, the open
multi-vendor specification): `.devcontainer/devcontainer.json` is its one
source, driven by the `devcontainer` CLI (node rides nvm — the committed
`.nvmrc` pins the version; `nvm use` is the CLI's first breath; node is
the CLI's runtime alone).

- **The door.** `just cargo …` runs any cargo command in-container
  (`just cargo test --lib`, `just cargo +nightly fmt`); `just dev`
  brings the rig up by hand. `devcontainer exec` auto-starts the rig
  when it is down, so nothing guards the door.
- **The env law.** The container's environment is the image's ENV plus
  the rig's `containerEnv` — the CLI forwards no host environment.
  The door adds exactly one namespace by name: the host's
  `NECROPROC_*` variables ride along (`--remote-env`); everything else
  — secrets, proxies, toolchain overrides — stays on the host.
  Space-free values by house law (our own namespace).
- **The user face.** Every exec face runs as the non-root `rust` user
  (uid 1000) — the small committed Dockerfile creates it and seeds the
  rustup home rust-owned, so its named volume initializes that way;
  the runtime's bind mapping presents the workspace as owned by
  the container's own uid, so the user writes source files natively.
  The container itself starts as root only for the post-create; the
  fresh `target` volume is pre-owned host-side by the
  `initializeCommand` (a lifecycle script runs as the remote user, and
  only root chowns). The uid stays 1000 — nothing needs the host's.
- **The same-path mount.** The workspace bind-mounts at its own host
  absolute path (`${localWorkspaceFolder}` on both sides), so in-container
  file URIs match the host byte-for-byte; the caches survive container
  churn. BOTH TOOLCHAIN HOMES live inside that same-path bind:
  `CARGO_HOME` and `RUSTUP_HOME` (the containerEnv) point at
  `.cache/cargo-home` and `.cache/rustup-home` under the project
  root, so the registry's sources, the toolchains themselves, and
  the rust-src tree are host paths — an editor's jump-to-definition
  into a third-party crate OR into `std` opens the file instead of a
  blank page (a seat that exists only in-container hands the host a
  URI it cannot open). The post-create adds `rust-src` to the pinned
  toolchain — the standard library's sources, riding the sysroot.
  The initialize seeds the cargo home's
  `bin/` with the image's rustup proxies at every `up` (rustup's
  self-update check demands `$CARGO_HOME/bin/rustup`; a workspace dir
  starts empty; the image's own `/usr/local/cargo/bin` keeps a PATH
  seat and dispatches into the workspace rustup home). The nested
  `target/` and the keyrings stay named volumes — the hot build IO
  rides the volume, the source reads pay the bind. A mount-line
  change never recreates a running rig: the new mount lands on the
  rig's next recreation. The two retired volumes sit until hands
  `docker volume rm` them; a rustup home can migrate instead of
  re-fetching — one `docker run` copying the old volume into
  `.cache/rustup-home/`.
- **Toolchains.** `rust-toolchain.toml` rides the
  mount and rustup honors it inside; the post-create installs nightly
  rustfmt beside it (the fmt gate's tool) and clippy + rust-analyzer
  as the pinned toolchain's components — any editor's LSP finds its
  analyzer in-container. The container builds Linux ELF binaries.
  `just install` uses the host's `+stable` and tunes `necroproc` for
  this CPU. The macOS release runners use the pinned toolchain and
  portable CPU defaults. Gates, schema and tests stay in the container.
- **The strays stay inside.** The container's daemons and UDS sockets
  live in the container; nothing leaks to the host census. Git stays a
  host act. The container leaves `RUST_TEST_THREADS` unset so Rust
  uses the available parallelism. Recreate an older container to
  pick up this environment change.
- **The rig has a name.** The container is `necroproc-dev` and the
  image builds as `necroproc-dev` (an extra `-t` beside the CLI's own
  hash tag) — every runtime view reads like the project instead of a
  hash or a random pair of words. Both names live in the committed
  spec (`runArgs`, `build.options`), so they hold no matter who starts
  the rig. The CLI tracks rigs by their id-label, never the name, so
  reuse and recreation are untouched; a rig created before the line
  adopts the name on its next recreation.
- **The seat's known edge.** The runtime (Docker on OrbStack) has a
  stale-mount family — a long-lived rig's volume view can go empty or
  stale while the storage is intact (fresh containers see it fine).
  The battery fails loudly (ENOENT on the daemon binary, watcher
  stalls) — the remedy is recreating the rig (`docker rm` the
  container, `devcontainer up` again) and rerunning, never chasing
  test ghosts.
- **The rig's keychain.** The Secret Service runs in the container:
  the image carries `dbus` + `gnome-keyring`, and the start script
  (the spec's `postStartCommand` — that property is the command seat;
  `overrideCommand` is a boolean in the spec) raises a session bus at
  the `DBUS_SESSION_BUS_ADDRESS` the `containerEnv` names, then
  unlocks the keyring as the bus's first client — the order law: a
  client before the unlock is activated into a locked daemon, and a
  later unlock spawns a rival. The script's children DETACH from the
  caller's streams — a world daemon holding an attached pipe holds
  the caller forever (the bus's stdin is `/dev/null`, the keyring
  speaks to nothing). The keyrings ride the `necroproc-keyrings`
  volume and survive recreation. A plain `docker restart` skips the
  start command, and a bus gone with its socket left stale refuses
  every client (`Failed to connect to socket`) — the unlock included:
  the unlock connects to the bus, it does not raise it. The remedy is
  `just keyring-unlock`: it kills the world's own bus (the seat path
  rides the pattern, so a test's private bus never meets it) and
  re-runs the start script — the pair rebuilt in the order law,
  unlocked, returning. A daemon restarted without a reachable bus
  hands out nothing, and the `secret` verbs speak the remedy when the
  store is gone.
- **Editor faces are runtime layers.** VS Code and Zed open the rig
  natively; JetBrains rides its own devcontainer support; nvim stays
  host-native — the nvim attach is one dynamic `cmd` in the global
  rustaceanvim config (a buffer's project carrying the rig's
  `.devcontainer/` is the consent; every other project attaches
  natively), the recipe lives in CONTRIBUTING.md. Definition jumps
  into third-party crates open on the host for the same reason: the
  registry's sources ride the repo-local cargo-home bind.

## Lifecycle hooks

Both shorthand and explicit presets resolve `pre_spawn`, `postmortem`,
`before_init`, `post_cleanup`, `on_restart`, and `on_healthy` through the
same config normalization. Changes to these lists sync to the config
view and take effect on the next applicable command or attempt.
`on_restart` and `on_healthy` use plain `LifecycleHook` scripts with no
stdout redirect or secret access. Only `before_init` and `pre_spawn`
hooks accept nonempty `secrets`. Verify restart refusal through the progress stream
and the retained PID; verify a readiness dump arrives as one output
frame while the live process continues writing.

## The gate ritual

Every change passes the same three gates before it is handed over — the
commands are unchanged; their seat is the container:

1. `just cargo +nightly fmt && just cargo +nightly fmt --check` — canonical.
2. `just cargo clippy --all-targets` — **zero** warnings, not a quiet handful.
3. `just cargo test` **three times back-to-back** — the suite must be green
   every run (`grep -c FAILED` reports 0 each time). Timing-sensitive E2Es
   only earn trust by passing consecutively.

A change is not done because its own test passes; it is done when the whole
suite passes three times in a row.

For diagnosis, `just cargo test -- --test-threads=1` runs tests serially.
Cargo's `-j1` limits build jobs only. Keep all three gate runs on the
same source and test snapshot at the default test parallelism.

## Releases

**One-time setup.** The public `NoManColonies/homebrew-tap` repository
needs a default branch. In `NoManColonies/necroproc`, set the Actions
repository secret `HOMEBREW_TAP_TOKEN` to a fine-grained PAT with
**Contents: Read and write** on `homebrew-tap` alone. Only the final
push uses it. The draft uses the source repository's `GITHUB_TOKEN`.

**Rehearse before tagging.** Once the Release workflow is on the default
branch, run `gh workflow run release.yml --ref <branch>` with `draft_tag`
empty. Preflight resolves the selected commit on Ubuntu and skips the
release notes check. Download the
`rehearsal` artifact with `gh run download <run-id> -n rehearsal -D <dir>`.
This run leaves releases and the tap untouched. In the download directory:

1. Run `shasum -a 256 -c SHA256SUMS` and extract the archive for this Mac
   into an empty directory. Each archive contains `necroproc` and `LICENSE`.
2. Use the binary's absolute path for `--version`, `otool -L` and `otool -l`.
   Check the crate version, system libraries and minimum macOS version.
   For a live smoke test use a throwaway `HOME`, working directory, config
   and short `NECROPROC_SOCKET`. Stop only that home's daemon with SIGINT
   to its `daemon.pid`. Leave the seated daemon alone.

**Tag and review.** Run the gates and `just cargo audit` before pushing
the tag printed by `ruby .github/release.rb tag`. Use `X.Y` for `X.Y.0`
and `X.Y.Z` for a positive patch, with no `v` prefix. The tagged commit
must contain the workflow, matching crate and lockfile versions and one
`## X.Y.Z — YYYY-MM-DD` changelog section with the full crate version.
Ubuntu checks the pushed tag and notes before either Mac starts. Both
native builds and packaging use the same commit from preflight. Apple
Silicon and Intel runners each build `necroproc` with `--release --locked`,
check the binary version and create the archive for their architecture.
Ubuntu inspects both archives with LLVM 18's `lipo` and `otool`, writes
`SHA256SUMS` and uploads the rehearsal artifact or opens the draft.
The engine uses Zig's baseline CPU. The binaries retain the
linker's signature behavior; there is no Developer ID or notarization.
Review the draft's verbatim changelog section, both
`necroproc-<tag>-<target>.tar.gz` files and `SHA256SUMS`, then publish the
draft by hand. Never move a tag or replace an asset. Fixes get a new tag.

**Recover a build failure before draft creation.** If the tagged source
is correct and only the build environment or workflow needed repair,
push the workflow fix to `main`, then run
`gh workflow run release.yml --ref main -f draft_tag=0.7.1` with the
existing tag (for example, `0.7` for `0.7.0`). This uses
the repaired workflow with the existing tag's commit, release helper
and changelog. It refuses to create a second draft or release.
Re-running the original failed job uses its original workflow.

Ghostty runs Git from its extracted source under `target/` and checks
tags against Ghostty's own version. `.cargo/config.toml` stops Git
discovery at `target/`; the workflow also sets the boundary for older
tags. For a local install from the original `0.6` checkout, use
`GIT_CEILING_DIRECTORIES="$PWD/target" just install`.

**Publication updates the tap.** Publishing a stable release runs only
the macOS tap job. Prereleases skip it. After a fresh download,
`.github/release.rb` recomputes both hashes, checks the manifest,
architecture, system linkage and absence of Cellar paths, and renders
`.github/necroproc.rb.erb`. The higher deployment floor covers both Macs;
macOS 11 is Homebrew's minimum. These are relocatable upstream archives,
so the bottle-only `:any_skip_relocation` setting does not apply. Homebrew
reads the tag from the URL; `brew test` checks the full crate version.
The runner audits
both architectures before pushing `Formula/necroproc.rb` to the tap's
default branch. Change the template here to change future renders.

**Check the installation.** Run `brew install NoManColonies/tap/necroproc`,
`brew audit NoManColonies/tap/necroproc` and `brew test NoManColonies/tap/necroproc`.
Compare `"$(brew --prefix)/bin/necroproc" --version` with the source
install by full path. PATH order determines which client runs. A new
daemon uses its summoner's binary; a running daemon keeps its version
through `brew upgrade` until restarted. A mismatch warns and the client
can still connect. `brew uninstall necroproc` removes the Homebrew copy.

## The dependency ritual

Housekeeping keeps the dependency tree honest along four laws:

- **The age law.** A dependency version is adopted only after it has
  seasoned — a minimum release age of **14 days** measured from the
  crates.io publish stamp to the adoption day. The law is
  resolver-enforced, not prose: `.cargo/config.toml` sets
  `registry.global-min-publish-age = "14 days"` (RFC 3923, stable since
  cargo 1.100), and the resolver refuses any younger version —
  fail-closed: if no seasoned version satisfies a requirement,
  resolution errors, it never falls back onto the too-fresh release.
  Versions already in `Cargo.lock` are kept regardless of age, so
  enabling the cooldown never downgrades; `cargo update` reports what it
  held back, and the held names ride the change's record until the next
  pass adopts them. The law binds both faces of drift: the transitive
  reshuffle (`cargo update` — the quiet face where most supply-chain
  risk lives) and the direct bumps (a `Cargo.toml` requirement move —
  resolution fails on a too-young pin, and the override below is the
  only way through).
- **The exemption.** RustSec advisories override the age law: a security
  fix adopts immediately. The age law governs freshness, never patches.
  The override is a per-invocation act, recorded by the lockfile and
  named in the change:
  `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p crate
  --precise X.Y.Z`. A yanked stamp in the lockfile is remediated the
  same way — the oldest unyanked releases that satisfy the tree win.
  `cargo install` ignores the cooldown entirely; pin a version there if
  it matters.
- **The audit.** `cargo audit` runs green on every dependency-touching
  change and every release. Vulnerabilities adopt the patched floor; the
  yanked warnings clear by the same remediation.
- **The sweep.** `cargo machete` reports no unused dependencies;
  `cargo tree -d` duplicates are named and explained (or resolved);
  the feature discipline stays exactly as the `Cargo.toml` comments speak
  — every `default-features = false` law and every spelled feature list —
  and a bump that renames or re-gates a feature re-cuts its comment in the
  same change.

Direct requirement bumps are deliberate, never housekeeping: a `Cargo.toml`
version move happens only when the tree wants the new API or the fix.
The deliberate pins stay deliberate — `tokio 1.54.1`, tui-term's
`default-features = false` seam (its default feature would bring a second
terminal engine into the graph), `libghostty-vt` at one pinned
upstream revision (a `[patch.crates-io]` seat in `Cargo.toml`: the
registry's releases still build an older engine, and the patch leaves
when a tagged release carries this one), `snafu 0.9.2`,
`portable-pty 0.9.0` — and the bump-sensitive surfaces each walk their
own law: a jemalloc bump smoke-runs the release binary (`just install`'s
build), a tachyonfx bump re-runs the golden renders, a wire-trio bump
(schema-generating serde/schemars/axum) fires the schema tripwire
(`cargo test --test schema`), a tui-term bump re-checks the seam and the
monitor pane's renders, and a libghostty-vt revision move or version
bump re-runs the engine bench and the daemon battery. A patched
dependency stands outside the age law by construction — a revision has
no publish stamp — so its pin is the revision written at the patch seat
and recorded in the lockfile, and it moves only by an explicit edit of
that seat, never by a `cargo update`.

## Testing philosophy

- **No mocking seams, no dependency injection.** Behavior is split into
  functions small enough to test directly. Real effects — PTYs, signals,
  sockets, resize ioctls — are exercised by integration E2Es against the
  real daemon and the real `poltergeist` binary
  (`CARGO_BIN_EXE_necroproc` / `CARGO_BIN_EXE_poltergeist`).
- **Experiments prove tests bite.** To confirm a test guards a behavior,
  disable the fix, run the test, and watch it starve — then restore. A
  passing test is not proof; a test that fails when the behavior is removed
  is. Experiments are run once and reverted immediately; the experiment's
  starvation is recorded with the change.
- **Unit tests live beside the code** (`#[cfg(test)] mod tests`), pin
  exact strings where the vocabulary is the contract (footer lines, banner
  bodies, wire round-trips), and stay pure unless the effect is the point.
- **What a retired reference proved is written down first.** Before a
  reference implementation leaves the tree, its answers to the feeds
  the pins replay are captured into fixtures beside the pins — the
  dump's byte law under `src/screen/tests/fixtures/`, each tape's final
  window under `tests/bench/fixtures/` — and the product is held to
  the writing, byte for byte or cell for cell.
- **The file law**: no Rust file — `src/` or `tests/`, test modules
  included — runs past 1,000 lines; a file that crosses the line is split
  into its own module directory. `tests/files.rs` is the law's teeth
  (clippy has no file-length lint); the guard's allowlist stands
  empty — every file, the integration suites included, lives under
  the law.

## E2E conventions

The integration suites (`tests/daemon/`, `tests/tui/` — one binary
each, theme files under a directory root) boot real
daemons on tagged sockets and drive them through the same wire surface the
CLI uses. The hard-won rules:

- **Reserve shared resources per test binary.** Tests that hand TCP
  ports to children, probe closed ports or rebind listeners take the
  binary's TCP semaphore before choosing ports. Reserve a pair together.
  The library's live server environment has a separate guard that
  restores the previous layer. Bind each guard before the fixtures so
  cleanup runs first, even on panic. Acquire once per test; helpers
  never reacquire. These permits do not coordinate separate Cargo runs
  or other programs.
- **Socket hygiene.** Each daemon gets its own tagged socket under a
  temp dir. Distinct full paths run concurrently; sharing a basename
  is safe. Tags stay **short** — macOS UDS addresses cap out around 104
  bytes — and the harness unlinks stale per-pid socket corpses before
  binding (pids recycle; a corpse becomes a mystery `AddrInUse`).
- **The guards clean through the unwind.** The temp dir arms at its
  creation (`temp_e2e_dir` — the suite fixture, the guard riding the
  return) and the window child rests through the `Window` drop (SIGINT
  to the session leader, the grace poll, the SIGKILL fallback, the
  master's EOF ending the capture thread) — a failing assert's litter
  stops at the assertion, no strays. The manual `remove_dir_all` tails
  stay: a passing test cleans twice harmlessly (the guard's `let _ =`
  swallows the gone-dir error), a failing test cleans once.
- **Wire gates for sequencing.** Wait for state transitions via the
  lifecycle facts (`wait_process` / `wait_for_process` helpers), never by
  sleeping alone.
- **Wait helpers poll the decoded screen.** `wait_until` scans the current
  screen render, not the raw stream — ring lines are cumulative and cannot
  gate cycles.
- **Decoder discipline.** A test that resizes its master PTY must decode at
  the new geometry — replaying old-geometry frames onto a fixed grid reads
  as garbage. The helpers (`screen_text_at`, `wait_screen_at`) carry the
  geometry explicitly. ONE decoder reads every capture —
  `tests/common/decode.rs`, a terminal of the tree's own engine fed the
  whole capture and read back as cells through the product's window —
  and its law is pinned to what the harnesses' parser wrote before it
  left the tree (`tests/decode.rs`); a bare LF while a wrap is pending
  is the one reading that moved, and no capture meets it.
- **Children register signals late.** A resize receipt can only print after
  the child installed its SIGWINCH handler — wait for a streamed line plus a
  beat before resizing.
- **The idle lifecycle hub delivers nothing.** An `/sse/events` stream that
  just opened emits no frame until something happens; prove liveness with a
  known event before waiting for a quiet one.
- **Receipt dialects differ.** poltergeist prints `winsize RxC` (with an
  `x`); the daemon's separators speak `rows×cols`. Assert against the right
  dialect for the surface under test.
- **TUI harnesses resize through the seat.** The harness's own probe-resize
  lands after the client's; don't let a probe mask the behavior under test
  (a resize-geometry bug once survived a TUI E2E this way and was caught by
  the `tail` E2E, which has no resize arm to mask it).
- **The harness skips the intro.** Every spawned window boots through
  the splash otherwise (its showcase holds 3 s by default), and the
  suites are not about the splash — `spawn_tui_at` prepends
  `--skip-intro` (the bare `spawn_tree`/`spawn_tabular` carry it
  before their verb) so the page is the first paint. The intro's own
  file (`tests/tui/splash.rs`) spawns through the door —
  `spawn_window_at`, the raw spawn whose args ride as given —
  unskipped, naming its dwell in `env_overrides`.
- **The ui-carrying world prompts.** A fixture whose yaml carries
  the `[ui]` section and no setting file raises the migration glass
  after the first paint, and the modal owns the keys until it is
  gone — `dismiss_migration_glass` (wait for the glass, esc, wait
  it gone) speaks before the test's own verbs. A config without the
  section never prompts, and the helper must not be called there
  (its wait would hang on the glass's absence). The section rides
  the fixture BEFORE the daemon boots — a post-boot yaml edit lands
  a pending change and gates every window the test spawns.

## The bench target

`tests/bench/` measures two things against their alternatives: the two
output routes — CPU per byte and where, thread by thread (the old SSE
face and the octet face on the same daemon, the same day) — and, in
`engine.rs`, the terminal engine on the tapes, every cell watched
against the last seal (the engine bench, below). The
routes' harness carries no product code: one world per run (a scratch
config, a fresh daemon, one pinned `yes` flooding its PTY), the
consumers are the product's own in-process paths (`Client::sse` +
`decode_output` + the client's seat on the old face, `Client::octet` into
the same seat on the new face), and the accounting is `getrusage`
deltas — `RUSAGE_CHILDREN` across the daemon's raise-and-reap,
`RUSAGE_SELF` across the consumer's window, bytes counted at the
consumer's mouth. The scenarios: the floor (the flood with no
subscriber), each route with history into the seat, and the new
route live-only discarded. The world lock holds ONE daemon at a time —
the children accounting is a process-global sum, and two parallel
daemons would poison each other's deltas. THE CHILDREN DELTA HOLDS
THE FLOOD TOO: the daemon reaps `yes`, and a reaped child's clock folds
into its parent's — so the floor's run reads one more clock,
`/proc/<pid>/task/*/stat`, a thread at a time (Linux — the rig), at
the raise, across the window and to the exit's door, and attributes
the daemon's whole life: the raise, the window by thread name (the
pump; the screen's owning thread, where the engine sits; the rest,
each by its own name), the daemon's own reap, and the children's share
beyond the daemon's threads — the flood itself. A share that is not
the pump's is attributed in the ledger, never folded into "the parse".
Every table is printed beside the sealed numbers of the run before it
(`streams.rs` carries them; they move only at a seal), with the mean
chunk the consumer's bytes arrived in — the transport's grain, without
which a per-chunk cost reads as a per-byte one.

- **The measuring tests are `#[ignore]`d** — the battery never pays
  for them. Run them deliberately:

  ```sh
  just cargo test --release --test bench -- --ignored --nocapture
  ```

  The release build is the point (the product's own codegen — a debug
  build would lie about every crate in the path) and it is slow (fat
  LTO): the target belongs to no gate. The harness's own pins (the
  flood's shape, the rusage and per-thread readers, the tapes' shapes,
  the window's cells, the tables' arithmetic and the gate's) stay
  un-ignored and ride the battery; the ignored tests skipping there
  is the assertion.
- **The profile's recipe** (where the CPU goes, as flamegraphs,
  host-native — that is where the user's daemon runs): install with
  the debug info kept for the session —
  `CARGO_PROFILE_RELEASE_DEBUG=true CARGO_PROFILE_RELEASE_STRIP=none
  just install` — and a plain `just install` after. The capturer is
  `xctrace record --template 'Time Profiler'` in its launch form (the
  tool owns the process's whole life; the recording ends when the
  process exits — SIGINT the daemon, never the tool). Fold and render
  with `inferno-collapse-xctrace | inferno-flamegraph` (rustfilt for
  demangled frames). xctrace's export now names the stack wrapper
  `tagged-backtrace`, which the collapser does not know — rename it
  to `backtrace` in the exported XML before folding. Profile one
  process at a time, and give the target's stdout a real sink
  (`--target-stdout /dev/null`): the piping through the capturer
  throttles the flood.
- **The engine bench** (`tests/bench/engine.rs`, its pins in
  `engine/tests.rs`; the tapes and their pins in `tapes.rs`) measures
  the terminal engine on the tapes,
  no daemon: five tapes built in memory (the `yes`
  flood, a build log, a full-screen repaint, a one-line spinner, a CJK
  service log whose last wide glyph cannot fit the screen's last column)
  fed in the pump's 16 KiB chunks to a libghostty-vt
  terminal at the shared geometry, one `RUSAGE_SELF` delta per
  whole-tape pass after a warm quarter — each tape under both orders
  of its shapes, the lesser floor kept, so the order of measurement is
  never read as the engine's cost; the same run line prints its table.
  TWO SHAPES: the parse alone (the daemon's cost — one owner
  thread a process feeds the engine) and the parse with a window built
  after every chunk (the client's — what a pane pays a frame: the one
  way every window is read off the engine, into the product's own
  window, `necroproc::screen::Window`). Every cell of the table prints
  beside the range the last seal wrote for it — the regression watch;
  it asserts nothing. Only the
  engine's speed rides the ignored test — the tapes' shapes, the
  per-MiB arithmetic, the watch's verdicts, what the engine keeps as
  history (the daemon's byte budget, pruned a page at a time) and
  the WRITTEN WINDOWS — each tape's final window as the reference
  engine read it before it left the tree, set down under
  `tests/bench/fixtures/`, the engine held to the writing cell for
  cell — are un-ignored pins in the battery.

## Debugging idioms

- The client's settings file is LIVE under the TUI: edit
  `necroproc-setting.toml` and the session follows — the theme, the
  glyphs and the ring capacity apply as the edit settles, no dialog,
  no restart. An unparsable edit speaks the footer's note and keeps
  the face; fix the file and the fix applies. The daemon never hears
  the file — a settings edit lands no pending change and no `a`/`d`
  gate.
- The setting page (`4`, the strip's fourth stop) edits the same
  file on a face: the glyph face, the ring capacity, the light and
  dark palettes, and the intro switch are a DRAFT — nothing lands
  until `enter` opens the confirm glass and the write lands (the
  ear then applies the rest), `r` restores the draft to the
  built-in defaults behind its own glass. The radio fields (the
  glyph face, both palettes, the mode) open their selector pane on
  space — a section right of config behind the dim `│` bar, the
  options the selectable list anchored to the field's own row,
  `→`/`l` opening the walked radio field's pane, `←`/`h` and `esc`
  closing unlanded, space picking: the draft stamps, and the
  mode's pick moves the session LIVE (light, dark, and `system` —
  the following state, the corner icon wearing `𝐀` while it
  stands) with its leaf stamped — the save carries the choice into
  the file. The mode flip (`0` or the corner's click) persists on
  its own: the leaf written into the file directly, no glass — and
  the next boot wears the flipped mode. The theme fields breathe:
  a stepped palette previews in the whole frame while the cursor
  stands on the row, and a theme pane's walked option speaks in
  the same breath. The rows and options wear the cyan `>` `<` pair
  under the pointer. The `t theme` dialog is retired — the page
  its only successor.
- `RUST_LOG=necroproc=debug` for the daemon's tracing; the TUI keeps the
  client's own ring on the log page (`3`), scrolled with arrows/PgUp/PgDn,
  `G` home to the live tail, the wheel riding too. On the monitor, `/`
  searches a frozen copy of scrollback; `z` prints the visible pane or
  committed results. The log page's severity filter narrows the flood: four
  checkboxes at the page's top (all checked at boot), `←/→` focusing a box
  — the walked box underlined — and space toggling it — view-only, the
  ring keeps recording everything,
  and TRACE rides Debug's box. The mouse answers the strip too: motion
  over a box bolds its label in the working cyan, and a click on a box is
  the space
  on the box it chose (the cursor walks there and the box flips).
- A daemon that won't bind: check for a stale socket corpse at the tagged
  path and for summoned daemons loitering from earlier runs (their autoexec
  pids are harmless but noisy in `ps`).
- Known flake under watch: the missing-config fails-fast test bounds itself
  at 3 seconds of wall clock and has flaked once under full-suite parallel
  load. If it starves again, raise the bound or make it load-tolerant —
  don't thin the assertion.
- Comments in this tree carry the design reasoning; when a comment and the
  code disagree, suspect the comment first, verify against the laws in
  [`laws.md`](laws.md), and fix whichever is wrong.

## A worked loop

```sh
cargo build                                   # poltergeist must exist for the E2Es
cargo run -- daemon --config examples/necroproc.yaml &
cargo run -- pin api                          # watch the closure rise
cargo run --                                # Tab to pick, space to re-preset, r to bounce
cargo +nightly fmt && cargo clippy --all-targets && cargo test   # the gates
```
