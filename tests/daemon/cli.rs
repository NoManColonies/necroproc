//! The CLI verbs as child processes: the status trees, the glyph
//! layering, the styled chrome, tail and dump, the verbs' walks.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn config_seal_verbs_are_visible_and_refuse_before_probing_off_macos() {
    let dir = temp_e2e_dir("necroproc-seal-");
    let help = run_cli(&dir, &["config", "--help"]);
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    for verb in ["verify", "apply", "discard", "rescan", "seal", "unseal"] {
        assert!(
            text.lines()
                .any(|l| l.split_whitespace().next() == Some(verb)),
            "{text}"
        );
    }
    assert_eq!(text.matches("macOS only").count(), 2);
    for verb in ["seal", "unseal"] {
        let output = run_cli(&dir, &["config", verb, "--config", "missing.yaml"]);
        assert!(!output.status.success());
        let err = String::from_utf8(output.stderr).unwrap();
        assert_eq!(err.lines().count(), 1, "{err}");
        assert!(
            err.contains(&format!(
                "config {verb} needs macOS device owner authentication"
            )),
            "{err}"
        );
        assert!(!dir.join(".necroproc/daemon.pid").exists());
    }
}

#[test]
fn status_marks_only_references_in_both_themes() {
    let dir = temp_e2e_dir("necroproc-e2e-references-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            r#"
server:
  socket: {}
processes:
  - {{name: a, cmd: x, depends_on: [d]}}
  - {{name: b, cmd: x, depends_on: [d]}}
  - {{name: d, cmd: x}}
  - {{name: p, cmd: x, depends_on: [z]}}
  - {{name: q, cmd: x, depends_on: [z]}}
  - {{name: z, cmd: x, depends_on: [c]}}
  - {{name: c, cmd: x}}
  - {{name: x, cmd: x, depends_on: [y]}}
  - {{name: y, cmd: x, depends_on: [x]}}
"#,
            socket.display()
        ),
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    for args in [&["status"][..], &["status", "--nerd-font"]] {
        let output = run_cli(&dir, args);
        assert!(output.status.success(), "{output:?}");
        let tree = String::from_utf8(output.stdout).unwrap();
        let marks: Vec<_> = tree.lines().filter(|row| row.contains('↩')).collect();
        assert_eq!(marks.len(), 4, "{tree}");
        for (name, count) in [("d", 1), ("z", 2), ("x", 1)] {
            assert_eq!(
                tree.matches(&format!("◌ {name} ↩ · idle")).count(),
                count,
                "{tree}"
            );
            assert_eq!(
                tree.matches(&format!("◌ {name} · idle")).count(),
                1,
                "{tree}"
            );
        }
        assert!(
            tree.contains("◌ a · idle · unpinned\n└─ ◌ d · idle"),
            "{tree}"
        );
    }
}

#[test]
fn status_renders_the_forest_tree() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-status-");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Pin the api root: the walk raises api and its closure (postgres);
    // redis stays a stray — IDLE, never claimed.
    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // The nerd-font run: `--nerd-font` opts the palette up (ASCII is the
    // default), and the Nerd glyphs ride through the real binary.
    let output = run_cli(&dir, &["status", "--nerd-font"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // The one-line header carries the health digest: two running, one
    // idle (nested under the debug row — never claimed).
    assert!(
        stdout.contains("3 processes — 2 healthy · 1 not running"),
        "{stdout}"
    );
    // The pinned root, its preset rows in payload order (name-sorted:
    // debug first), and each row's own deps nested — postgres under
    // the selected production row, exactly once.
    assert!(stdout.contains("\u{f08d} ● api · alive"), "{stdout}");
    assert!(
        stdout.contains("[production] · selected · default"),
        "{stdout}"
    );
    assert!(stdout.contains("[debug]"), "{stdout}");
    assert!(stdout.contains("   └─ ● postgres · alive"), "{stdout}");
    assert!(stdout.contains("│  └─ ◌ redis · idle"), "{stdout}");
    assert_eq!(stdout.matches("postgres").count(), 1, "{stdout}");
    // The retired tails: api's own row carries no `[active-preset]` —
    // the preset rows carry it (and `pin would use […]` is gone: the
    // `· default` marker answers it). postgres keeps its own
    // implicit-default tail — the nested dep's row speaks its preset.
    assert!(!stdout.contains("pin would use"), "{stdout}");
    let api_row = stdout
        .lines()
        .find(|line| line.contains("api · alive"))
        .expect("the api row");
    assert!(!api_row.contains("· ["), "{api_row}");
    assert!(stdout.contains("· [default]"), "{stdout}");
}

/// The pin-less half of the digest: strays are full roots — a pin-less forest
/// still renders as a tree, with the would-be closure nested beneath
/// each stray and the digest in the header.
#[test]
fn status_expands_a_pin_less_forest() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-strays-");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // api FIRST in config order, so its dep nests beneath it as a real
    // subtree instead of referencing an earlier stray root.
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // NO pins: every root is a stray — and under the lazy law an
    // unclaimed catalog is IDLE. The summary still carries the
    // default-pin preset's edges, so api's would-be closure renders.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // Both idle: the digest names the class.
    assert!(stdout.contains("2 processes — 2 not running"), "{stdout}");
    // The stray root, idle and unpinned, with its explicit word (the
    // would-be tail is retired — the `· default` marker on the preset
    // row answers it)…
    assert!(
        stdout.contains("api · idle") && stdout.contains("unpinned"),
        "{stdout}"
    );
    assert!(stdout.contains("└─ [production] · default"), "{stdout}");
    assert!(!stdout.contains("pin would use"), "{stdout}");
    // …and the would-be closure nested beneath the preset row as a
    // real subtree — postgres drawn exactly once, never re-rooted.
    assert!(stdout.contains("   └─ ◌ postgres · idle"), "{stdout}");
    assert_eq!(stdout.matches("postgres").count(), 1, "{stdout}");
}

/// THE FOCUSED VERB (item 101), end-to-end: `status NAME` renders the
/// chosen process's closure alone — the single root, the preset rows,
/// both presets' deps nested once, the outsider stray silent — while
/// the header digest still counts the whole catalog, and an unknown
/// name refuses with the daemon's own words. Bare `status` on the
/// same snapshot keeps its stray roots (the byte-for-byte law).
#[test]
fn status_focuses_one_closure_and_refuses_the_unknown() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-focus-");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // The forest config plus one outsider: mailer shares nothing with
    // api — the omitted side the focused face must keep silent.
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n  - name: redis\n    cmd: {poltergeist}\n    args: [--stdout-text, cache-warm, --stdout-every, 200]\n  - name: mailer\n    cmd: {poltergeist}\n    args: [--stdout-text, mail-drop, --stdout-every, 200]\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n      - name: debug\n        cmd: {poltergeist}\n        args: [--stdout-text, debug-verse, --stdout-every, 200]\n        depends_on: [redis]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Pin the api root: the walk raises api and postgres (the
    // production closure); redis and mailer stay IDLE strays.
    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // The focused face: api's closure alone — the preset rows in
    // payload order (name-sorted: debug first), redis nested beneath
    // debug, postgres beneath the selected production row, mailer
    // nowhere, no stray roots, no `· unpinned` word — and the digest
    // still whole-catalog.
    let output = run_cli(&dir, &["status", "--nerd-font", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("4 processes — 2 healthy · 2 not running"),
        "{stdout}"
    );
    assert!(stdout.contains("● api · alive"), "{stdout}");
    assert!(stdout.contains("│  └─ ◌ redis · idle"), "{stdout}");
    assert!(
        stdout.contains("[production] · selected · default"),
        "{stdout}"
    );
    assert!(stdout.contains("   └─ ● postgres · alive"), "{stdout}");
    assert!(
        !stdout.contains("mailer"),
        "the outsider is omitted: {stdout}"
    );
    assert!(
        !stdout.contains("unpinned"),
        "the single root speaks no stray word: {stdout}"
    );
    assert_eq!(stdout.matches("postgres").count(), 1, "{stdout}");
    assert_eq!(stdout.matches("redis").count(), 1, "{stdout}");

    // An unknown name refuses: exit failure, the daemon's own words
    // (a piped stderr strips the codes).
    let output = run_cli(&dir, &["status", "ghost"]);
    assert_eq!(output.status.code(), Some(1), "the unknown refuses");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such process: ghost"), "{stderr}");

    // Bare `status` on the same snapshot keeps the stray roots whole —
    // mailer stands as a root, unpinned.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let bare = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(bare.contains("mailer · idle · unpinned"), "{bare}");
}

/// The glyph theme layers, black-box: config's `ui.glyphs`, the
/// `NECROPROC_GLYPHS` env var, and the `--nerd-font` flag stack per the
/// crate's chain — flag > env > YAML > ascii, the same law as the
/// socket.
#[test]
fn glyphs_layer_flag_over_env_over_config() {
    let dir = temp_e2e_dir("necroproc-e2e-glyphs-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // A pin-less stray pair with the CONFIG layer set to nerd-font. The
    // file sits in the XDG slot under the CLI's HOME — the config search
    // must FIND it for the config layer to reach the client (the daemon
    // is pointed at the very same file explicitly).
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the config dir");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\nui:\n  glyphs: nerd-font\n\nprocesses:\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lazy world: raise api — postgres rises INSIDE the closure (a
    // nested dep), and the glyph layers render the ALIVE glyphs.
    pin_and_wait(&socket, &["api"]);

    let stdout = |args: &[&str], env: &[(&str, &str)]| {
        let output = spawn_cli(&dir, args, env)
            .output()
            .expect("run the CLI verb");
        assert!(output.status.success(), "{:?}", output.status);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    // YAML layer alone: the config says nerd-font, so the nerd
    // thumbtack renders with no flag and no env. (The state glyph
    // proves nothing here — the static set is themeless; the pin is
    // the column's one themed glyph the tree carries.)
    let out = stdout(&["status"], &[]);
    assert!(out.contains("\u{f08d} ● api · alive"), "{out}");

    // Env beats YAML: NECROPROC_GLYPHS=ascii pulls it back down.
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "ascii")]);
    assert!(out.contains("* ● api · alive"), "{out}");

    // The env var alone carries nerd-font (and the alias parses).
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "nerd")]);
    assert!(out.contains("\u{f08d} ● api · alive"), "{out}");

    // The flag beats everything: env says ascii, the flag still opts up.
    let out = stdout(&["status", "--nerd-font"], &[("NECROPROC_GLYPHS", "ascii")]);
    assert!(out.contains("\u{f08d} ● api · alive"), "{out}");

    // An invalid env value ignores the layer: the config's nerd-font
    // applies — a typo never fails a verb.
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "nerdfont")]);
    assert!(out.contains("\u{f08d} ● api · alive"), "{out}");
}

/// The styled chrome follows the terminal's conventions, black-box
/// Styled output: a piped run gets NO codes — `anstream::AutoStream` adapts
/// (NO_COLOR / CLICOLOR / TERM / TTY all fold into the same decision),
/// which is exactly what every piped grep in this file relies on —
/// while `CLICOLOR_FORCE=1` keeps the codes, on the status tree and
/// the stderr error lines alike.
#[test]
fn styled_chrome_follows_the_term_conventions() {
    let dir = temp_e2e_dir("necroproc-e2e-style-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // One never-started process: the tree names it, nothing more needed.
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: /usr/bin/true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let config_arg = config.to_str().expect("utf-8 temp dir");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Default piped run: the codes are stripped — plain bytes only.
    let output = run_cli(&dir, &["status", "--config", config_arg]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains('\u{1b}'), "{stdout}");
    assert!(stdout.contains("postgres"), "{stdout}");

    // CLICOLOR_FORCE=1: the convention forces the codes through the
    // pipe; the words underneath are unchanged.
    let output = spawn_cli(
        &dir,
        &["status", "--config", config_arg],
        &[("CLICOLOR_FORCE", "1")],
    )
    .output()
    .expect("run the CLI verb");
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains('\u{1b}'), "{stdout}");
    assert!(stdout.contains("postgres"), "{stdout}");

    // The error line obeys the same conventions on stderr: plain by
    // default, codes under force — and under force the color runs
    // through the WHOLE diagnostic (glyph, spacing, message: one
    // red+bold span), not just the icon. `tail` of a never-started
    // name fails against the live daemon without summoning anything
    // new.
    let output = run_cli(&dir, &["tail", "ghost", "--config", config_arg]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains('\u{1b}'), "{stderr}");
    assert!(
        stderr.contains("◉ the daemon refused /stream/ghost/output (404): no such process: ghost"),
        "the plain line keeps today's exact bytes: {stderr}"
    );
    let output = spawn_cli(
        &dir,
        &["tail", "ghost", "--config", config_arg],
        &[("CLICOLOR_FORCE", "1")],
    )
    .output()
    .expect("run the CLI verb");
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains('\u{1b}'), "{stderr}");
    assert!(
        stderr
            .contains("\u{1b}[1m\u{1b}[31m◉ the daemon refused /stream/ghost/output (404): no such process: ghost\u{1b}[0m"),
        "the whole diagnostic — wrapped chain included — rides inside the alarm's span: {stderr}"
    );
}

#[test]
fn tail_follows_history_and_live_bytes() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-tail-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    // --history: the snapshot (screen + scrollback, replayable ANSI)
    // prints before the follow settles in.
    let mut tail = spawn_cli(&dir, &["tail", "monk", "--history"], &[])
        .spawn()
        .expect("spawn tail --history");
    let pipe = Pipe::take(&mut tail);
    wait_pipe(&pipe, "monk-rune", 3);
    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let status = wait_exit(&mut tail, 15);
    assert!(!status.success(), "SIGINT ends a handler-less follower");

    // Without --history on a settled, silent process: no snapshot may
    // leak, and there are no live bytes — the pipe stays empty.
    let mut quiet = spawn_cli(&dir, &["tail", "monk"], &[])
        .spawn()
        .expect("spawn tail");
    let pipe = Pipe::take(&mut quiet);
    std::thread::sleep(Duration::from_millis(900));
    assert!(
        !pipe.contains("monk-rune"),
        "the snapshot leaked without --history: {}",
        pipe.text()
    );
    necroproc::util::signal::signal_group(quiet.id(), libc::SIGINT);
    let _ = wait_exit(&mut quiet, 15);

    // Live-only ordering: subscribe BEFORE the herald ever rises — its
    // first verse rides the stream once the pin summons it.
    let mut herald_tail = spawn_cli(&dir, &["tail", "herald"], &[])
        .spawn()
        .expect("spawn tail");
    let pipe = Pipe::take(&mut herald_tail);
    post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    wait_pipe(&pipe, "herald-verse", 5);
    necroproc::util::signal::signal_group(herald_tail.id(), libc::SIGINT);
    let _ = wait_exit(&mut herald_tail, 15);
}

#[test]
fn dump_prints_the_screen_and_names_unknown_spirits() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-dump-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    let output = run_cli(&dir, &["dump", "monk"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("monk-rune"), "{stdout}");

    // The flag's proof: herald chants forever — pinned here (the
    // birth law summons through the pin, monk's own settle shape), so
    // the daemon's scrollback accumulates rows the viewport scrolls
    // away. Wait for the spill (the daemon's OWN history dump carrying
    // 30 chants — the param's first client), then the pair: the
    // default speaks the current screen alone, `--history` is
    // strictly bigger.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    assert!(status.contains("200"), "herald rises: {status}");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut spilled = 0;
    while std::time::Instant::now() < deadline {
        let (_, dump) = get(&socket, "/processes/herald/output?history=true");
        spilled = dump.matches("herald-verse").count();
        if spilled >= 30 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        spilled >= 30,
        "herald never spilled the viewport: {spilled} chants"
    );

    let output = run_cli(&dir, &["dump", "herald"]);
    assert!(output.status.success(), "{:?}", output.status);
    let screen = String::from_utf8_lossy(&output.stdout);
    assert!(screen.contains("herald-verse"), "{screen}");
    let screen_lines = screen.lines().count();

    let output = run_cli(&dir, &["dump", "--history", "herald"]);
    assert!(output.status.success(), "{:?}", output.status);
    let full = String::from_utf8_lossy(&output.stdout);
    assert!(full.contains("herald-verse"), "{full}");
    let full_lines = full.lines().count();
    assert!(
        screen_lines < full_lines,
        "the scrollback prepends: {screen_lines} viewport lines vs {full_lines} with history"
    );

    // The read surface's only refusal, named by the ApiError body.
    let output = run_cli(&dir, &["dump", "ghost"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such process: ghost"), "{stderr}");
}

#[test]
fn the_cli_pin_walks_the_closure() {
    // Short dir prefix on purpose: these tests bind the HOME-anchored
    // default socket, and a UDS path fits 103 bytes — the macOS temp
    // base is 48 of them, so the longest name here leaves margin
    // (the `-e2e` prefixes of older tests run one byte from the cliff).
    let dir = temp_e2e_dir("necroproc-cli-pin-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // One plain line per pinned root — the preset the pin RESOLVED to —
    // and the finish line. The POST awaited the whole gated raise, so
    // when the lines print, the closure is already standing.
    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api pinned [production]"), "{stdout}");
    assert!(stdout.contains("1 process pinned"), "{stdout}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pinned"], true, "{api}");

    // The explicit preset beats the default: a swap onto the live root
    // (respawn + the abandoned dep cascades away).
    let output = run_cli(&dir, &["pin", "api", "--preset", "debug"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api pinned [debug]"), "{stdout}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "api")["active_preset"],
        "debug",
        "the swap took"
    );
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
}

#[test]
fn the_cli_unpin_severs_pins_and_the_closure_cascades() {
    let dir = temp_e2e_dir("necroproc-cli-unpin-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // The sever: one plain line per released pin + the finish line, and
    // the cascade takes the closure — root and solely-held dep fall.
    let output = run_cli(&dir, &["unpin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api unpinned"), "{stdout}");
    assert!(stdout.contains("1 pin released"), "{stdout}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");

    // Unpinning an unpinned name is a refusal: error line, exit 1 —
    // the single name is a one-target batch, the aggregate speaking
    // just it (the tolerant walk's law, item 55).
    let output = run_cli(&dir, &["unpin", "api"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unpin failed: api: not pinned"), "{stderr}");
}

#[test]
fn the_cli_restart_walks_again() {
    let dir = temp_e2e_dir("necroproc-cli-restart-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: doomed\n    cmd: {poltergeist}\n    args: [--stdout-text, short-life, --stdout-every, 100, --exit-after, 1]\n  - name: lonely\n    cmd: {poltergeist}\n    args: [--stdout-text, lonely-rune, --stdout-every, 500]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "doomed"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "doomed", |p| p["state"].is_object());
    // The corpse's pid: the server hides a crashed attempt's stale pid
    // (pid ⇒ Alive), so this is often `null` — and `null` never equals a
    // fresh attempt's pid, which is the point of the assertion.
    let corpse_pid = summary(&processes(&socket), "doomed")["pid"].clone();

    // The restart through the CLI: the line names the fresh attempt.
    let output = run_cli(&dir, &["restart", "doomed"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("○ doomed restarted (attempt 2)"),
        "{stdout}"
    );

    wait_for_process(&socket, "doomed", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let doomed = summary(&snapshot, "doomed");
    assert_ne!(doomed["pid"], corpse_pid, "a fresh child on the same slot");
    assert_eq!(doomed["restarts"], 1, "{doomed}");

    // Refusals keep the frozen conventions: an unknown name is a 404
    // — one error line and exit 1. (The birth law leaves no
    // never-started name to refuse: every configured process has
    // risen; a restart over a BANISHED name is the never-started
    // refusal, exercised below by unpinning lonely first.)
    let output = run_cli(&dir, &["restart", "ghost"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such process: ghost"), "{stderr}");

    // Pin + unpin lonely (the birth law keeps it alive unpinned only
    // while a holder exists — lonely has none, so the unpin kills it).
    let output = run_cli(&dir, &["pin", "lonely"]);
    assert!(output.status.success(), "{output:?}");
    wait_for_process(&socket, "lonely", |p| p["state"] == "alive");
    let output = run_cli(&dir, &["unpin", "lonely"]);
    assert!(output.status.success(), "{output:?}");
    wait_for_process(&socket, "lonely", |p| p["state"] == "banished");

    let output = run_cli(&dir, &["restart", "lonely"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("lonely has never been started"),
        "the banished name is the never-started refusal: {stderr}"
    );
}

/// THE CATEGORY CLI: `pin --categories` through the real binary — the
/// members pin and raise, the per-name lines speak; positional names
/// beside the flag refuse the mix (exit 1, stderr verdict);
/// `--preset` under `--categories` is IGNORED and SPOKEN — one stderr
/// line names the dropped flag, the walk still lands.
#[test]
fn the_pin_takes_categories_refuses_the_mix_and_speaks_the_dropped_preset() {
    let dir = temp_e2e_dir("necro-e2e-cli-cats-");
    std::fs::create_dir_all(dir.join(".necroproc")).expect("create the runtime dir");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             categories: [data, web, lonely]\n\n\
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

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE CATEGORY PIN: the members land, the per-name lines speak.
    let output = run_cli(&dir, &["pin", "--categories", "data"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("alpha pinned [default]"), "{stdout}");
    assert!(stdout.contains("beta pinned [default]"), "{stdout}");
    wait_for_process(&socket, "alpha", |p| p["state"] == "alive");
    wait_for_process(&socket, "beta", |p| p["state"] == "alive");

    // THE MIX REFUSES: positional names beside the flag — exit 1, the
    // verdict on stderr, nothing walked (solo stays unpinned).
    let output = run_cli(&dir, &["pin", "solo", "--categories", "web"]);
    assert_eq!(output.status.code(), Some(1), "the mix refuses");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not both"), "the verdict: {stderr}");
    let world = processes(&socket);
    assert_eq!(summary(&world, "solo")["pinned"], false, "nothing walked");

    // THE PRESET SPOKEN: `--preset` under `--categories` is IGNORED and
    // SPOKEN — one stderr line names the dropped flag; the walk still
    // lands (solo pins by its own default).
    let output = run_cli(&dir, &["pin", "--categories", "web", "--preset", "debug"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--preset debug ignored"),
        "the dropped flag spoken: {stderr}"
    );
    wait_for_process(&socket, "solo", |p| p["state"] == "alive");
    let world = processes(&socket);
    assert_eq!(summary(&world, "solo")["pinned"], true, "the aim landed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The describe verb end-to-end: the REAL CLI against the REAL daemon,
/// the markdown face byte-exact. The config carries every shape at
/// once — the default-pin fallback (the top speaks staging's prose and
/// its `###` repeats it), a sparse sibling section, the shorthand's own
/// facts — and the name filter plus the unknown-name refusal ride the
/// same daemon.
#[test]
fn describe_speaks_the_catalogs_markdown() {
    let dir = temp_e2e_dir("necroproc-e2e-describe-");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\ncategories: [backend, data]\n\nprocesses:\n  - name: api\n    categories: [backend]\n    default_pin_preset: staging\n    presets:\n      - name: staging\n        cmd: cargo\n        args: [run, --bin, api, --release]\n        summary: The staging variant.\n        description: What staging runs like.\n        depends_on: [postgres]\n      - name: dev\n        cmd: cargo\n        args: [run, --bin, api]\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n    categories: [data]\n    summary: The wal keeper.\n    description: The dependency every stack grows from.\n",
            socket.display()
        ) + "\ntasks:\n  - name: migrate\n    cmd: run\n    parameters: [{name: db, spec: required}]\n",
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Describe-all: the whole catalog, byte-exact — the top prose falls
    // back to the default-pin preset (staging) and duplicates its
    // section by design; the sections walk name-sorted (dev first);
    // the shorthand speaks its own facts with the launch line as
    // written; the empty lists skip their bullets; the control pair
    // rides every block, the Presets bullet the explicit-preset one,
    // each section its own `--preset` pin.
    let output = run_cli(&dir, &["describe"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let expected = format!(
        "# Processes\n\n## api\n\n\
         - **Summary:** The staging variant.\n\
         - **Description:** What staging runs like.\n\
         - **Categories:** backend\n\
         - **Pin:** `necroproc pin api`\n\
         - **Unpin:** `necroproc unpin api`\n\
         - **Presets:** dev, staging\n\n\
         ### dev\n\n\
         - **Command:** `cargo run --bin api`\n\
         - **Pin:** `necroproc pin api --preset dev`\n\n\
         ### staging\n\n\
         - **Summary:** The staging variant.\n\
         - **Description:** What staging runs like.\n\
         - **Command:** `cargo run --bin api --release`\n\
         - **Dependencies:** postgres\n\
         - **Pin:** `necroproc pin api --preset staging`\n\n\
         ## postgres\n\n\
         - **Summary:** The wal keeper.\n\
         - **Description:** The dependency every stack grows from.\n\
         - **Categories:** data\n\
         - **Command:** `{poltergeist} --stdout-text wal-flush --stdout-every 200`\n\
         - **Pin:** `necroproc pin postgres`\n\
         - **Unpin:** `necroproc unpin postgres`\n"
    );
    let tasks = "# Tasks\n\n## migrate\n\n\
                 - **Command:** `run`\n\
                 - **Parameters:** `db` (required)\n\
                 - **Exec:** `necroproc exec migrate <db>`\n\
                 - **Abort:** `necroproc abort migrate`\n\
                 - **Inspect:** `necroproc inspect migrate`\n";
    assert_eq!(
        stdout,
        format!("{expected}\n{tasks}"),
        "the whole catalog, byte-exact"
    );
    let output = run_cli(&dir, &["describe", "migrate"]);
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(output.stdout, tasks.as_bytes());

    // A named pick: one block alone, byte-exact.
    let output = run_cli(&dir, &["describe", "postgres"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let expected = format!(
        "# Processes\n\n## postgres\n\n\
         - **Summary:** The wal keeper.\n\
         - **Description:** The dependency every stack grows from.\n\
         - **Categories:** data\n\
         - **Command:** `{poltergeist} --stdout-text wal-flush --stdout-every 200`\n\
         - **Pin:** `necroproc pin postgres`\n\
         - **Unpin:** `necroproc unpin postgres`\n"
    );
    assert_eq!(stdout, expected, "the named block alone");

    // An unknown name refuses: exit failure, the error line (a piped
    // stderr strips the codes — the words alone).
    let output = run_cli(&dir, &["describe", "ghost"]);
    assert_eq!(output.status.code(), Some(1), "the unknown refuses");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no such process or task: ghost"),
        "{stderr}"
    );

    // The guard's Drop speaks the graceful SIGINT (children pruned,
    // socket unlinked) — the raw shutdown POST is the suite's
    // post_json, a set_read_timeout path this macOS host refuses.
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DAEMON-BACKED RULING, end-to-end: describe with NO daemon
/// running — the connect law summons one, the verb speaks its catalog,
/// and the raised daemon is laid to rest through its published pid
/// file (the status twin of this pin lives in the summon suite; this
/// file holds describe's — the suite's line law keeps them apart).
#[test]
fn describe_summons_the_daemon_when_none_answers() {
    let dir = temp_e2e_dir("necroproc-e2e-dsummon-");
    // The XDG fallback config is where a summoned server looks when no
    // flags and no ./necroproc.yaml exist — the CLIENT never reads it;
    // it exists purely so the raised daemon has a grimoire.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    // The socket the config names must be the one the client probes —
    // the home-anchored default, both sides agreeing without a flag.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    cmd: top\n    summary: The idle sentinel.\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    // No daemon: the verb must summon one, connect, and speak the
    // grimoire's markdown — the whole chain from a single read command.
    let output = run_cli(&dir, &["describe"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout,
        "# Processes\n\n## api\n\n\
         - **Summary:** The idle sentinel.\n\
         - **Command:** `top`\n\
         - **Pin:** `necroproc pin api`\n\
         - **Unpin:** `necroproc unpin api`\n",
        "the summoned daemon's catalog, byte-exact"
    );

    // The raised daemon is its own group leader; the CLI that summoned
    // it is long gone. Its published corpses tell the cleanup story:
    // pid file → SIGINT → socket unlinked.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file exists")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    assert!(
        socket.exists(),
        "the daemon bound before publishing the pid"
    );
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the summoned daemon unlinked its socket");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
