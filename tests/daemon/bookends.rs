//! The book-end hooks' E2Es: the birth gate and the ending's sweep
//! across the daemon's verbs — the apply faces (a changed
//! `before_init` re-speaks on the in-place restart, an unchanged one
//! stays silent) and the sync's removal face (the drop's banish
//! walks the cleanup; the in-place restart never does).

use crate::common::*;
use crate::helpers::*;

/// THE INIT GATE'S APPLY FACE: an apply that changes `before_init`
/// re-speaks the init on the in-place restart; an apply that changes
/// only the exec fields keeps the array UNCHANGED — the restart
/// fires, the init stays silent. The needles are runtime-assembled
/// (`born-o''ne`): the separators echo the expanded argv WITH
/// quotes, so only the STREAM can match the plain words.
#[test]
fn an_apply_re_speaks_a_changed_init_and_an_unchanged_one_stays_silent() {
    let dir = temp_e2e_dir("necroproc-e2e-apply-gate-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, verse-1, --stdout-every, \"200\"]\n    before_init:\n      - cmd: /bin/sh\n        args: [-c, \"echo born-o''ne\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    // The settle anchor: the gate's speech streamed during the hook;
    // the ok separator provably follows it.
    let dump = wait_for_dump(&socket, "mortal", "before-init #1 ok");
    assert!(
        dump.contains("born-one") && !dump.contains("born-two"),
        "the birth spoke its init exactly once: {dump}"
    );

    // THE CHANGED APPLY: the liturgy AND the exec move — the
    // in-place restart re-speaks the init, the new body's frame
    // beside the old one's.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, verse-2, --stdout-every, \"200\"]\n    before_init:\n      - cmd: /bin/sh\n        args: [-c, \"echo born-t''wo\"]\n",
            socket.display()
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    // The gate's own frame: the streamed speech of the fresh walk.
    // (A hook's #N is its INDEX in the walk, never the attempt's —
    // the spawn separator carries the attempt number.) The new
    // attempt's verse proves the restart itself.
    wait_for_dump(&socket, "mortal", "born-two");
    let dump = wait_for_dump(&socket, "mortal", "verse-2");
    assert!(
        dump.contains("born-two") && !dump.contains("born-three"),
        "the changed init spoke again on the fresh attempt: {dump}"
    );
    assert_eq!(
        dump.matches("born-one").count(),
        1,
        "the birth's own speech stands, undoubled: {dump}"
    );

    // THE UNCHANGED APPLY: only the exec moves, the array stands —
    // the restart fires (verse-3 proves the fresh attempt) and the
    // init stays silent.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, verse-3, --stdout-every, \"200\"]\n    before_init:\n      - cmd: /bin/sh\n        args: [-c, \"echo born-t''wo\"]\n",
            socket.display()
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    let dump = wait_for_dump(&socket, "mortal", "verse-3");
    assert_eq!(
        dump.matches("before-init #").count(),
        4,
        "the unchanged array re-rises silent: {dump}"
    );
    assert_eq!(
        dump.matches("born-two").count(),
        1,
        "no re-speak — the init spoke once, at the changed apply: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SYNC'S TWO FACES: the in-place restart never reaches
/// `banish()` — the cleanup stays silent — while the REMOVAL face
/// (an apply that drops the process) banishes it, and THAT banish's
/// `post_cleanup` runs. THE DURABLE PROOF: a dropped process leaves
/// the wire entirely (no banished row to wait on), so the cleanup
/// hook TOUCHES A MARKER — the file outlives the vanished node.
#[test]
fn the_syncs_removal_face_speaks_the_cleanup_and_its_restart_face_stays_silent() {
    let dir = temp_e2e_dir("necroproc-e2e-apply-cleanup-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let marker = dir.join("swept");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, verse-1, --stdout-every, \"200\"]\n    post_cleanup:\n      - cmd: /bin/sh\n        args: [-c, \"touch {}\"]\n",
            socket.display(),
            marker.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "verse-1");
    assert!(!marker.exists(), "a running attempt's face never sweeps");

    // THE RESTART FACE: the exec moves, the process survives in place
    // — no banish, no cleanup run.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, verse-2, --stdout-every, \"200\"]\n    post_cleanup:\n      - cmd: /bin/sh\n        args: [-c, \"touch {}\"]\n",
            socket.display(),
            marker.display()
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    let dump = wait_for_dump(&socket, "mortal", "verse-2");
    assert!(
        !dump.contains("post-cleanup") && !marker.exists(),
        "the in-place restart never banishes: {dump}"
    );

    // THE REMOVAL FACE: the fresh config drops mortal — the sync
    // banishes it, and the ended attempt's own cleanup runs. The
    // node then leaves the wire entirely; the marker is the proof.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !marker.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the removal face's banish never walked the cleanup"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SWAP ARC, the daemon's own walk: pinning a live process under a
/// DIFFERENT preset kills the old attempt, walks the OLD preset's
/// `post_cleanup`, then raises the fresh attempt — whose gate speaks
/// the NEW preset's `before_init`. The dump's order is the proof:
/// the retiring ending lands BEFORE the new birth.
#[test]
fn a_preset_swap_walks_the_retiring_cleanup_then_the_new_birth() {
    let dir = temp_e2e_dir("necroproc-e2e-swap-arc-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    default_pin_preset: first\n    presets:\n      - name: first\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-1, --stdout-every, \"200\"]\n        before_init:\n          - cmd: /bin/sh\n            args: [-c, \"echo born-firs''t\"]\n        post_cleanup:\n          - cmd: /bin/sh\n            args: [-c, \"echo swept-firs''t\"]\n      - name: second\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-2, --stdout-every, \"200\"]\n        before_init:\n          - cmd: /bin/sh\n            args: [-c, \"echo born-seco''nd\"]\n        post_cleanup:\n          - cmd: /bin/sh\n            args: [-c, \"echo swept-seco''nd\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"],"preset":"first"}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "mortal", "verse-1");
    assert!(
        dump.contains("born-first") && !dump.contains("post-cleanup"),
        "the first pin's birth spoke its init, nothing has ended yet: {dump}"
    );

    // THE SWAP: the second preset — the old attempt dies, its era's
    // cleanup walks, the fresh birth's gate speaks the new init.
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"],"preset":"second"}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "mortal", "verse-2");
    assert!(
        dump.contains("swept-first") && dump.contains("born-second"),
        "the arc's both halves spoke: {dump}"
    );
    let swept = dump.find("swept-first").expect("the retiring ending spoke");
    let born = dump.find("born-second").expect("the new birth spoke");
    assert!(
        swept < born,
        "the retiring cleanup walked BEFORE the new birth: {dump}"
    );
    assert!(
        dump.contains("preset-swap"),
        "the fresh attempt's separator names the swap: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
