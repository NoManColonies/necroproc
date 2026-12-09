//! THE TOLERANT BATCH UNPIN (item 55): the batch release stops failing
//! on its first held target — a not-pinned name SKIPS (never in the
//! reply), the request succeeds when at least one target released, and
//! only a batch that released nothing fails (the aggregate naming
//! every held target, in the request's order). The stranger keeps its
//! frozen 404, refusing before any pin moves. The tolerance lives in
//! the daemon's walk, so every client inherits it — the category aim
//! rides the same walk verbatim. The LATCH races too: a co-held
//! node's release mid-swap (a dependent unpinned while its holder's
//! new preset is still landing) must never kill the swapping root —
//! the pin's keep-alive claim is physically true from the declaration
//! stroke, not from the walk's landing.

use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;

use crate::common::*;
use crate::helpers::*;

/// The unpin world: three independent sleep processes (no
/// `depends_on` — a release's cast is exactly its name) and one
/// two-member category, `duo` → [alpha, beta].
fn write_unpin_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             categories: [duo]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n\
             \x20   categories: [duo]\n\
             \x20 - name: beta\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n\
             \x20   categories: [duo]\n\
             \x20 - name: solo\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// THE MIXED BATCH: one pinned, one not — the pinned releases, the
/// not-pinned skips silently (never in the reply), and the request
/// SUCCEEDS. The stranger face rides the same aim: an unknown name
/// refuses the frozen 404 BEFORE any pin moves — the pinned peer keeps
/// its pin, the batch never half-applies around a stranger.
#[test]
fn the_mixed_batch_releases_the_pinned_and_skips_the_rest() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-unpin-mixed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_unpin_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["alpha"]);

    // THE STRANGER: the 404 lands before anything releases.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["alpha","ghost"]}"#);
    assert!(head.contains("404"), "the stranger refuses: {head} {body}");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "alpha")["pinned"],
        true,
        "the 404 refused before any pin moved: {body}"
    );

    // THE MIXED BATCH: alpha releases, beta skips, the request succeeds.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["alpha","beta"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the mixed batch succeeds on its one release: {head} {body}"
    );
    let reply: Value = serde_json::from_str(&body).expect("the reply parses");
    assert_eq!(
        reply["unpinned"],
        serde_json::json!(["alpha"]),
        "only the released names, the shape's own law: {body}"
    );

    // The release landed at rest — the ladder walked, the intentional
    // death spoken (`banished`, the unpin the banner's own reason);
    // the skip left beta exactly as it stood.
    wait_for_process(&socket, "alpha", |p| {
        p["pinned"] == false && p["state"] == "banished" && p["last_death"]["reason"] == "unpin"
    });
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "beta")["state"], "idle");
    assert_eq!(summary(&snapshot, "beta")["pinned"], false);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ALL-HELD BATCH: nothing could release — the verb fails with the
/// aggregate naming every held target in the request's order, and the
/// single-name face rides the same walk (one held target, the
/// aggregate speaking just it).
#[test]
fn the_all_held_batch_fails_naming_every_target() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-unpin-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_unpin_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE BATCH: two held targets, one aggregate, the request's order.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["solo","beta"]}"#);
    assert!(
        head.contains("409"),
        "the nothing-released batch fails: {head} {body}"
    );
    assert!(
        body.contains("unpin failed: solo: not pinned; beta: not pinned"),
        "the aggregate names every held target: {body}"
    );

    // THE SINGLE NAME: a batch of one — the same walk, the same law.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["solo"]}"#);
    assert!(head.contains("409"), "{head} {body}");
    assert!(
        body.contains("unpin failed: solo: not pinned"),
        "the aggregate speaks just the held one: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CATEGORY FACE rides the same walk verbatim: `duo` resolves to
/// [alpha, beta] in the catalog's name order — the pinned member
/// releases, the held one skips, the request succeeds; aimed again
/// with nothing pinned, the same aggregate names both members.
#[test]
fn the_category_aim_rides_the_same_tolerant_walk() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-unpin-cats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_unpin_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["alpha"]);

    // THE FIRST AIM: alpha releases, beta skips, success.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":[],"categories":["duo"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the category batch succeeds on its one release: {head} {body}"
    );
    let reply: Value = serde_json::from_str(&body).expect("the reply parses");
    assert_eq!(
        reply["unpinned"],
        serde_json::json!(["alpha"]),
        "the released member, the held one skipped: {body}"
    );
    wait_for_process(&socket, "alpha", |p| {
        p["pinned"] == false && p["state"] == "banished" && p["last_death"]["reason"] == "unpin"
    });

    // THE SECOND AIM: nothing pinned — the aggregate names the members
    // in the catalog's name order.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":[],"categories":["duo"]}"#);
    assert!(head.contains("409"), "{head} {body}");
    assert!(
        body.contains("unpin failed: alpha: not pinned; beta: not pinned"),
        "the aggregate rides the category aim too: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MID-SWAP RELEASE: a dependent's unpin racing its holder's
/// preset swap. `db` runs `lone` (its DEP preset, born under a 3s
/// kill grace — the swap's kill stage walks it, holding the walk
/// open); `app` depends on `db` and holds `db`'s keep-alive Arc in
/// its deps vec. Pinning `db` to `clustered` declares the pin (the
/// glyph flips at once) and flips `swapping-preset` — and the entry's
/// own Arc MUST be seated at that same declaration stroke, or the
/// unpin of `app` here passes the sole-holder verdict on the pin
/// claim, drops what is physically the LAST strong ref, and the Arc's
/// drop IS the kill: `db` banishes mid-swap while still showing
/// pinned, and its fresh closure (`node-b`, `node-c`) cascades free
/// behind it. THE LAW: `app` releases (the receipt says so), `db`
/// lands the swap alive and still pinned, and the new closure stays.
#[test]
fn the_mid_swap_release_of_a_coholder_spares_the_swapping_root() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-unpin-swaprace-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: db\n\
             \x20   default_pin_preset: clustered\n\
             \x20   default_dep_preset: lone\n\
             \x20   presets:\n\
             \x20     - name: lone\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"trap '' TERM; echo lone-verse; sleep 60\"]\n\
             \x20       stop_timeout: \"3s\"\n\
             \x20     - name: clustered\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo clustered-verse; sleep 60\"]\n\
             \x20       depends_on: [node-b, node-c]\n\
             \x20 - name: node-b\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n\
             \x20 - name: node-c\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n\
             \x20 - name: app\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, 'exec sleep 60']\n\
             \x20   depends_on: [db]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // STEP ONE: pin the dependent — `db` rises as its dep under the
    // DEP preset, `app`'s deps vec holding `db`'s keep-alive Arc.
    pin_and_wait(&socket, &["app"]);
    wait_for_process(&socket, "db", |p| {
        p["state"] == "alive" && p["active_preset"] == "lone"
    });

    // STEP TWO, IN FLIGHT: pin `db` to `clustered` — the swap walks
    // on `db`'s own watchdog (kill under `lone`'s 3s grace, gate the
    // fresh closure, raise). The thread owns the pin's synchronous
    // reply; the flip is the race's starting gun.
    let swap_socket = socket.clone();
    let swapper = std::thread::spawn(move || {
        post_json(
            &swap_socket,
            "/pin",
            r#"{"names":["db"],"preset":"clustered"}"#,
        )
    });
    wait_for_process(&socket, "db", |p| {
        p["state"]["swapping-preset"] == "clustered"
    });

    // STEP THREE, MID-SWAP: release the co-holder. `app`'s death
    // drains its deps vec — with the keep-alive claim seated at the
    // declaration, the entry's own Arc survives the drop; `db` never
    // even flickers.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["app"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the release landed: {head} {body}"
    );

    // THE RECEIPT: `app` released at rest, the unpin its own reason.
    wait_for_process(&socket, "app", |p| {
        p["pinned"] == false && p["state"] == "banished" && p["last_death"]["reason"] == "unpin"
    });

    // THE REGRESSION: the swapping root SURVIVES the co-holder's
    // release — the swap lands `clustered` alive, still pinned, and
    // the fresh closure stays. (With the slot filled at the walk's
    // landing instead, `db` is already banished here and this wait
    // times out.)
    wait_for_process(&socket, "db", |p| {
        p["state"] == "alive" && p["active_preset"] == "clustered" && p["pinned"] == true
    });
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "node-b")["state"], "alive");
    assert_eq!(summary(&snapshot, "node-c")["state"], "alive");

    // The pin's own reply: the walk concluded with its decision.
    let (head, body) = swapper.join().expect("the swap thread never panics");
    assert!(
        head.starts_with("HTTP/1.1 200"),
        "the swap landed: {head} {body}"
    );
    assert!(body.contains("\"preset\":\"clustered\""), "{body}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
