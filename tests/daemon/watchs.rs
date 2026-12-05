//! The `watchs` field and the file watchers: the edits that restart
//! or retarget, the preset swap's re-selection, the env-expanded
//! paths.

use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

// ---- the `watchs` field (generic watchables) ----

/// THE DEV LOOP (the point of the watchs family): a process-level
/// `watchs` path feeds the running selection — a settled edit to the
/// app's own config restarts it IN PLACE under the `file-change`
/// voice, the raise separator names the cause, and the retire ruling
/// holds (no death banner, `last_death` untouched).
#[test]
fn a_watchs_edit_restarts_the_running_app_under_the_file_change_voice() {
    let dir = std::env::temp_dir().join(format!("necro115-dev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let app_conf = dir.join("app.conf");
    std::fs::write(&app_conf, "setting=one\n").expect("write the app config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: app\n    cmd: {poltergeist}\n    args: [--stdout-text, boot-verse, --stdout-every, \"200\"]\n    watchs: [./app.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    wait_for_process(&socket, "app", |p| p["state"] == "alive");
    wait_for_dump(&socket, "app", "boot-verse");

    // THE EDIT: the watched app-config file changes under the run.
    std::fs::write(&app_conf, "setting=two\n").expect("rewrite the app config");
    wait_for_process(&socket, "app", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE VOICE NAMES THE CAUSE; THE RETIRE RULING HOLDS.
    let dump = wait_for_dump(&socket, "app", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the dev-loop restart speaks the file-change voice: {dump}"
    );
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "app");
    assert_eq!(row["restarts"], 1, "exactly one in-place restart: {row}");
    assert!(
        row["last_death"].is_null(),
        "the file-change retire records no death: {row}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNSELECTED WATCHS (the selection scope): the watcher only
/// follows the SELECTED set — an edit to an unselected preset's
/// `watchs` path does nothing at runtime (the attempt is
/// byte-identical), and the later swap's raise picks the list up
/// naturally.
#[test]
fn an_unselected_preset_watchs_edit_does_nothing_until_a_swap() {
    let dir = std::env::temp_dir().join(format!("necro115-unsel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let side_conf = dir.join("side.conf");
    std::fs::write(&side_conf, "side=one\n").expect("write the side config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: split\n    default_pin_preset: sel\n    presets:\n      - name: sel\n        cmd: {poltergeist}\n        args: [--stdout-text, sel-verse, --stdout-every, \"200\"]\n      - name: side\n        cmd: {poltergeist}\n        args: [--stdout-text, side-verse, --stdout-every, \"200\"]\n        watchs: [./side.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["split"]}"#);
    wait_for_process(&socket, "split", |p| p["state"] == "alive");
    wait_for_dump(&socket, "split", "sel-verse");

    // THE UNSELECTED EDIT: side's watched file changes under sel's run.
    std::fs::write(&side_conf, "side=two\n").expect("rewrite the side config");
    // Longer than the debounce window: nothing classifies.
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "split");
    assert_eq!(
        row["restarts"], 0,
        "no restart from an unselected list: {row}"
    );
    assert_eq!(row["state"], "alive");
    let dump = get(&socket, "/processes/split/output").1;
    assert!(
        !dump.contains("file-change"),
        "the running attempt is byte-identical: {dump}"
    );

    // THE SWAP FOLLOWS THE NEW SELECTION: side's list takes over, and
    // the SAME file's next edit now restarts under the voice.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["split"],"preset":"side"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 1 && p["active_preset"] == "side"
    });
    let dump = wait_for_dump(&socket, "split", "side-verse");
    assert!(
        dump.contains("spawn #2 (preset-swap)"),
        "the swap speaks its own voice: {dump}"
    );
    std::fs::write(&side_conf, "side=three\n").expect("rewrite the side config again");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "split", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the swapped-in selection's watchs feed the voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FIELD EDIT IS A CONFIG SYNC: editing the `watchs`
/// field itself restarts NOTHING — the running attempt is untouched —
/// and the watcher RE-TARGETS: the new path's edit now restarts under
/// the voice, the old path's no longer does.
#[test]
fn a_watchs_field_edit_retargets_the_watcher_without_a_restart() {
    let dir = std::env::temp_dir().join(format!("necro115-retgt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let old_conf = dir.join("old.conf");
    let new_conf = dir.join("new.conf");
    std::fs::write(&old_conf, "old=one\n").expect("write the old config");
    std::fs::write(&new_conf, "new=one\n").expect("write the new config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: retarget\n    cmd: {poltergeist}\n    args: [--stdout-text, tgt-verse, --stdout-every, \"200\"]\n    watchs: [./old.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["retarget"]}"#);
    wait_for_process(&socket, "retarget", |p| p["state"] == "alive");
    wait_for_dump(&socket, "retarget", "tgt-verse");

    // THE FIELD EDIT: watchs moves from old.conf to new.conf — a
    // config sync, never a restart (watchs is not an execution field).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(&config, edited.replace("[./old.conf]", "[./new.conf]"))
        .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a watchs field edit restarts nothing (config sync): {body}"
    );
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "retarget");
    assert_eq!(row["restarts"], 0, "the attempt is untouched: {row}");
    assert_eq!(row["state"], "alive");

    // THE RE-TARGET, NEW SIDE: the fresh declaration watches from now
    // on — new.conf's edit restarts under the voice.
    std::fs::write(&new_conf, "new=two\n").expect("rewrite the new config");
    wait_for_process(&socket, "retarget", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "retarget", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the new path's edit restarts: {dump}"
    );

    // THE RE-TARGET, OLD SIDE: the abandoned path edits to nothing —
    // the declaration no longer names it.
    std::fs::write(&old_conf, "old=two\n").expect("rewrite the old config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "retarget");
    assert_eq!(row["restarts"], 1, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/retarget/output").1;
    assert!(
        !dump.contains("spawn #3"),
        "no restart from the old path: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SWAP RE-TARGETS (the selection scope, both sides): two presets,
/// each with its own `watchs` — the watcher follows the selection, so
/// after the swap the NEW selection's file restarts the process and
/// the abandoned selection's file edits to nothing.
#[test]
fn a_preset_swap_retargets_the_watcher_to_the_new_selection() {
    let dir = std::env::temp_dir().join(format!("necro115-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let a_conf = dir.join("a.conf");
    let b_conf = dir.join("b.conf");
    std::fs::write(&a_conf, "a=one\n").expect("write a's config");
    std::fs::write(&b_conf, "b=one\n").expect("write b's config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: swapper\n    default_pin_preset: alpha\n    watchs: [./shared.conf]\n    presets:\n      - name: alpha\n        cmd: {poltergeist}\n        args: [--stdout-text, a-verse, --stdout-every, \"200\"]\n        watchs: [./a.conf]\n      - name: beta\n        cmd: {poltergeist}\n        args: [--stdout-text, b-verse, --stdout-every, \"200\"]\n        watchs: [./b.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let shared_conf = dir.join("shared.conf");
    std::fs::write(&shared_conf, "shared=one\n").expect("write the shared config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["swapper"]}"#);
    wait_for_process(&socket, "swapper", |p| p["state"] == "alive");
    wait_for_dump(&socket, "swapper", "a-verse");

    // UNDER ALPHA: beta's file edits to nothing; the process-level
    // shared file restarts (it feeds every selection).
    std::fs::write(&b_conf, "b=two\n").expect("rewrite b's config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "swapper");
    assert_eq!(row["restarts"], 0, "beta's list is unwatched: {row}");
    std::fs::write(&shared_conf, "shared=two\n").expect("rewrite the shared config");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "swapper", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the process-level list feeds every selection: {dump}"
    );

    // THE SWAP: beta's list takes over — alpha's file edits to
    // nothing, beta's file now restarts.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["swapper"],"preset":"beta"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 2 && p["active_preset"] == "beta"
    });
    std::fs::write(&a_conf, "a=two\n").expect("rewrite a's config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "swapper");
    assert_eq!(row["restarts"], 2, "alpha's list is unwatched now: {row}");
    std::fs::write(&b_conf, "b=three\n").expect("rewrite b's config again");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 3
    });
    let dump = wait_for_dump(&socket, "swapper", "spawn #4 (file-change)");
    assert!(
        dump.contains("spawn #4 (file-change)"),
        "the new selection's list feeds the voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RESOLUTION (both levels, their own layers): a process-level
/// watchs path expands against the daemon env + the process env
/// layers, a preset-level one against the completed agg (the preset's
/// own env feeds its own fields) — each file's edit restarts under
/// the voice.
#[test]
fn a_watchs_path_expands_its_env_references_at_both_levels() {
    let dir = std::env::temp_dir().join(format!("necro115-exp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let proc_conf = dir.join("proc.conf");
    let preset_conf = dir.join("preset.conf");
    std::fs::write(&proc_conf, "p=one\n").expect("write the process config");
    std::fs::write(&preset_conf, "q=one\n").expect("write the preset config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: expand\n    env:\n      PROC_VAR: {}\n    watchs: [$PROC_VAR/proc.conf]\n    presets:\n      - name: only\n        cmd: {poltergeist}\n        args: [--stdout-text, exp-verse, --stdout-every, \"200\"]\n        env:\n          PRESET_VAR: {}\n        watchs: [$PRESET_VAR/preset.conf]\n",
            socket.display(),
            dir.display(),
            dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["expand"]}"#);
    wait_for_process(&socket, "expand", |p| p["state"] == "alive");
    wait_for_dump(&socket, "expand", "exp-verse");

    // THE PROCESS-LEVEL PATH: $PROC_VAR resolved through the process
    // env map — its file's edit restarts.
    std::fs::write(&proc_conf, "p=two\n").expect("rewrite the process config");
    wait_for_process(&socket, "expand", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "expand", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the process-level path resolved and restarts: {dump}"
    );

    // THE PRESET-LEVEL PATH: $PRESET_VAR resolved through the preset's
    // own env map — its file's edit restarts too.
    std::fs::write(&preset_conf, "q=two\n").expect("rewrite the preset config");
    wait_for_process(&socket, "expand", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "expand", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the preset-level path resolved and restarts: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MOVED RESOLUTION (a restart and a config sync in one apply, each on its
/// own subject): an env change that moves a RESOLVED watchs path
/// carries ITS OWN classified restart (the env is an execution field —
/// the `config-apply` voice), and the watcher re-targets onto the
/// newly resolved set with no restart of its own (config sync): the new
/// path's edit now restarts, the old path's no longer does.
#[test]
fn an_env_change_moving_a_resolved_watchs_path_retargets_through_the_apply() {
    let dir = std::env::temp_dir().join(format!("necro115-move-{}", std::process::id()));
    let dir1 = dir.join("home-one");
    let dir2 = dir.join("home-two");
    std::fs::create_dir_all(&dir1).expect("create dir one");
    std::fs::create_dir_all(&dir2).expect("create dir two");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(dir1.join("app.conf"), "a=one\n").expect("write file one");
    std::fs::write(dir2.join("app.conf"), "a=two\n").expect("write file two");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: wmover\n    cmd: {poltergeist}\n    args: [--stdout-text, wm-verse, --stdout-every, \"200\"]\n    watchs: [$BASE/app.conf]\n    env:\n      BASE: {}\n",
            socket.display(),
            dir1.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["wmover"]}"#);
    wait_for_process(&socket, "wmover", |p| p["state"] == "alive");
    wait_for_dump(&socket, "wmover", "wm-verse");

    // THE MOVE: BASE points at dir two — an env-map change is an
    // execution change (the restart classification): the apply restarts in place under
    // its own voice. The WATCHS subject moves silently alongside
    // (config sync): no restart of its own, the watcher re-derives onto
    // dir two's file with the raise's fresh resolution.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace(
            &format!("BASE: {}", dir1.display()),
            &format!("BASE: {}", dir2.display()),
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["wmover"]"#),
        "the env change restarts per the classification: {body}"
    );
    wait_for_process(&socket, "wmover", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "wmover", "spawn #2 (config-apply)");
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the env restart speaks the apply's voice, not file-change: {dump}"
    );

    // THE RE-TARGET, NEW SIDE: dir two's file now feeds the voice.
    std::fs::write(dir2.join("app.conf"), "a=three\n").expect("rewrite file two");
    wait_for_process(&socket, "wmover", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "wmover", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the moved-to path's edit restarts: {dump}"
    );

    // THE RE-TARGET, OLD SIDE: dir one's file edits to nothing — the
    // resolution no longer names it.
    std::fs::write(dir1.join("app.conf"), "a=stale\n").expect("edit the old path");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "wmover");
    assert_eq!(row["restarts"], 2, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/wmover/output").1;
    assert!(
        !dump.contains("spawn #4"),
        "no restart from the old path: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
