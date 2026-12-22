//! The suites' config writers: the YAML fixtures every E2E builds its
//! world from — the daemon's `server.*` block preserved by every
//! extend (the harness lesson), the socket path inlined so the child
//! finds the daemon. Split beside the window helpers (the file law).

use std::path::Path;

/// The dir's config, extended with the two-process catalog (`api` then
/// `web`, none started): the SAME server section preserved — the
/// harness lesson, never drop it — plus ABSOLUTE cmds (the config-cwd
/// law). `api` sorts first, so it is the one the default choice picks.
pub(crate) fn extend_with_catalog(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: web\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the catalog");
}

/// The dir's config, extended with the wheel testbed: one process,
/// `monk`, whose default preset chants THIRTY numbered verses
/// (`verse 10`..`verse 39`, two digits so no needle prefixes another)
/// and then sleeps. `server.*` preserved — the harness lesson.
pub(crate) fn extend_with_monk(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: monk\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"for i in $(seq 10 39); do echo verse $$i; done; sleep 60\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the monk");
}

/// Three coloured needles ten rows apart, with long context that wraps
/// when the master shrinks. The shared monk's verses stay byte-exact.
pub(crate) fn extend_with_scribe(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            r#"server:
  socket: {}
  rows: 24
  cols: 80
processes:
  - name: scribe
    cmd: /bin/sh
    args:
      - -c
      - |
        for i in $$(seq 10 39); do
          case $$i in
            15|25|35) printf '\033[31;44mInkMark\033[0m %s\n' "$$i" ;;
            *) echo "context $$i abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz" ;;
          esac
        done
        sleep 60
"#,
            socket.display()
        ),
    )
    .unwrap();
}

/// The dir's config, extended with the picker's testbed: one process,
/// `choir`, with TWO presets — `chant` and `hum` — each echoing its own
/// opening line and sleeping. Two presets so the cursor has somewhere
/// to go; distinct openings so the chosen preset's SPAWN is provable
/// from the pane. `server.*` preserved — the harness lesson.
/// The categories world: three INDEPENDENT poltergeist children (a
/// category walk's cast is exactly its members, no closure riders) —
/// `data` → [alpha, beta]; `web` → [beta, solo]. The dialog E2E's
/// and the dashboard sidebar's shared fixture.
pub(crate) fn write_categories_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             categories: [data, web]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-verse, --stdout-every, 200]\n\
             \x20   categories: [data, web]\n\
             \x20 - name: solo\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, solo-verse, --stdout-every, 200]\n\
             \x20   categories: [web]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

pub(crate) fn extend_with_choir(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: choir\n\
             \x20   presets:\n\
             \x20     - name: chant\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo chant-begin; sleep 60\"]\n\
             \x20     - name: hum\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo hum-begin; sleep 60\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the choir");
}

/// The forest: api depends on postgres — the pin family's tree dialog
/// needs a closure to nest. API's pre-spawn hook sleeps two seconds,
/// so the walk (and the dialog's live window) outlasts the test's own
/// poll by a wide margin — the closure rises in the first moments
/// (postgres's pid lands while the dialog lives) and the receipt
/// waits on api's liturgy. A no-check raise concludes within
/// milliseconds and nothing would be catchable.
pub(crate) fn extend_with_forest(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20       pre_spawn:\n\
             \x20         - cmd: /bin/sh\n\
             \x20           args: [-c, \"sleep 2\"]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo pg-ready; sleep 30\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the forest");
}

/// The herald: a pre-spawn hook that heralds its speech, then hangs
/// past its own one-second timeout — the raise crashes
/// `pre_spawn_failed`. The heralded line is on the glass WHILE the
/// walk still runs (the screen voice's live stream), before the
/// timeout banner can exist. The token is ASSEMBLED at runtime — the
/// start separator echoes the argv, and the needle must be able to
/// prove the STREAM spoke, not the separator.
pub(crate) fn extend_with_herald(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: herald\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, \"sleep 60\"]\n\
             \x20   pre_spawn:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"echo hooked-li''ve && sleep 5\"]\n\
             \x20       timeout: 1\n",
            socket.display()
        ),
    )
    .expect("extend the config with the herald");
}

/// The dir's config, extended with the book-end testbed: one process,
/// `bookend`, whose body echoes its own verse and sleeps, with a
/// `before_init` gate and a `post_cleanup` sweep. EVERY needle is
/// runtime-assembled (`born-o''ne`, `swept-clea''n`, `body-o''ne`):
/// the separators echo the expanded argv WITH quotes, so only the
/// STREAM can match the plain words — the count laws depend on it.
/// `server.*` preserved — the harness lesson.
pub(crate) fn extend_with_bookend(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: bookend\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, \"echo body-o''ne; sleep 60\"]\n\
             \x20   before_init:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"echo born-o''ne\"]\n\
             \x20   post_cleanup:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"echo swept-clea''n\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the bookend");
}

/// The grove: twenty-six independent sleepers, `t01`..`t26` — the
/// bare window's wheel testbed. Twenty-six root rows overflow the
/// 24-row pty's body (23 rows above the footer), so the first rows
/// scroll out of view and the last rows wait below the fold.
pub(crate) fn extend_with_grove(config: &Path, socket: &Path) {
    let mut processes = String::new();
    for index in 1..=26 {
        processes.push_str(&format!(
            " - name: t{index:02}\n   presets:\n     - name: default\n       \
             cmd: /bin/sleep\n       args: [60]\n     - name: pool\n       \
             cmd: /bin/sleep\n       args: [75]\n"
        ));
    }
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n{processes}",
            socket.display()
        ),
    )
    .expect("extend the config with the grove");
}

/// The mixed world: two livers (one depending on the other), a
/// scheduled crasher, and two at-rest shapes — the row verbs' and
/// the menus' testbed (the gates speak over the finished truth: the
/// livers alive, the crasher dead on schedule, the idler and the
/// banisher never summoned).
pub(crate) fn write_mixed_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: crasher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: [--crash-after, 1]\n\
             \x20     - name: pool\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: [--crash-after, 1]\n\
             \x20 - name: idler\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: banisher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n",
            socket.display()
        ),
    )
    .expect("write the mixed config");
    config
}

/// The dir's config, extended with the settle walk's testbed: one
/// process, `scale`, with SIX presets — the six modes, distinct words
/// with no needle inside another — so the picker's content-hugging
/// glass (rows + 2) rides the settle law's fits-exact rung: a fitting
/// dropdown whose last option once shoved the top off the glass.
/// `server.*` preserved — the harness lesson.
pub(crate) fn extend_with_scale(config: &Path, socket: &Path) {
    let mut presets = String::new();
    for mode in [
        "ionian", "dorian", "phrygian", "lydian", "aeolian", "locrian",
    ] {
        presets.push_str(&format!(
            "\x20     - name: {mode}\n\x20       cmd: /bin/sleep\n\x20       args: [30]\n"
        ));
    }
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: scale\n\
             \x20   presets:\n{presets}",
            socket.display()
        ),
    )
    .expect("extend the config with the scale");
}

/// The dir's config, extended with the stacking sweep's testbed:
/// three processes — `ash`, `birch`, `cedar`, the catalog's world
/// order — each chanting three of its own lines and sleeping. Three
/// bodies so two rapid swaps have somewhere to go; per-process words
/// so the newest body is provable whole and the elders provable
/// gone. `server.*` preserved — the harness lesson.
pub(crate) fn extend_with_trio(config: &Path, socket: &Path) {
    let mut processes = String::new();
    for name in ["ash", "birch", "cedar"] {
        processes.push_str(&format!(
            " - name: {name}\n   presets:\n     - name: default\n       \
             cmd: /bin/sh\n       args: [-c, \"echo {name}-one; echo \
             {name}-two; echo {name}-three; sleep 30\"]\n"
        ));
    }
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n{processes}",
            socket.display()
        ),
    )
    .expect("extend the config with the trio");
}
