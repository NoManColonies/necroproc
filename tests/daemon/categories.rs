//! The categories on the control verbs: the pin and the unpin aimed by
//! category — the daemon resolves each requested category against the
//! RESPECTED config's memberships (the catalog's name order) into the
//! name list that feeds the existing walk; the one-aim law (names and
//! categories are exclusive); an unknown category and a
//! declared-but-unmembered one both refuse, named.

use crate::common::*;
use crate::helpers::*;

/// The categories world: three INDEPENDENT processes (no `depends_on` —
/// a category walk's cast is exactly its members, no closure riders) and
/// one declared-but-unmembered category. `data` → [alpha, beta]; `web`
/// → [beta, solo]; `lonely` → declared, nobody joined.
fn write_category_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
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
    path
}

/// THE CATEGORY PIN: `data` resolves to [alpha, beta] — both members
/// pinned and raised in ONE walk, the reply naming each member with the
/// preset the pin took, in the catalog's NAME order (the resolution's
/// deterministic order, not the request's).
#[test]
fn a_category_pin_raises_every_member_in_catalog_order() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["data"]}"#);
    assert!(
        status.contains("200"),
        "the category pin landed: {status} {body}"
    );
    let reply: serde_json::Value = serde_json::from_str(&body).expect("the pin reply");
    assert_eq!(
        reply["pinned"]
            .as_array()
            .expect("the per-name outcomes")
            .iter()
            .map(|row| row["name"].as_str().expect("a name").to_owned())
            .collect::<Vec<_>>(),
        vec!["alpha", "beta"],
        "the members, in the catalog's name order: {reply}"
    );
    assert_eq!(reply["pinned"][0]["preset"], "default");
    assert_eq!(reply["pinned"][1]["preset"], "default");

    wait_for_process(&socket, "alpha", |p| p["state"] == "alive");
    wait_for_process(&socket, "beta", |p| p["state"] == "alive");
    wait_for_dump(&socket, "alpha", "alpha-verse");
    wait_for_dump(&socket, "beta", "beta-verse");
    // The aim was by category, but the landings are ordinary pins.
    let world = processes(&socket);
    assert_eq!(summary(&world, "alpha")["pinned"], true);
    assert_eq!(summary(&world, "beta")["pinned"], true);
    assert_eq!(summary(&world, "solo")["pinned"], false, "not aimed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CATEGORY UNPIN: `data` releases [alpha, beta] — both pins drop
/// (the reply naming them, name order again), and with nothing else
/// holding them the processes land `banished`. A member another aim
/// holds survives the release (the unpin latch, unchanged).
#[test]
fn a_category_unpin_releases_every_member() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-unpin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // Two aims stack: `data` pins alpha+beta, then `web` pins solo
    // (beta already pinned — the second aim rides past it).
    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["data"]}"#);
    assert!(status.contains("200"), "the data pin: {status} {body}");
    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["web"]}"#);
    assert!(status.contains("200"), "the web pin: {status} {body}");
    wait_for_process(&socket, "alpha", |p| p["state"] == "alive");
    wait_for_process(&socket, "beta", |p| p["state"] == "alive");
    wait_for_process(&socket, "solo", |p| p["state"] == "alive");

    // THE RELEASE: `data` unpin drops alpha and beta; solo is not
    // aimed and survives.
    let (status, body) = post_json(&socket, "/unpin", r#"{"names":[],"categories":["data"]}"#);
    assert!(
        status.contains("200"),
        "the category unpin: {status} {body}"
    );
    let reply: serde_json::Value = serde_json::from_str(&body).expect("the unpin reply");
    assert_eq!(
        reply["unpinned"]
            .as_array()
            .expect("the released names")
            .iter()
            .map(|row| row.as_str().expect("a name").to_owned())
            .collect::<Vec<_>>(),
        vec!["alpha", "beta"],
        "the released members, in the catalog's name order: {reply}"
    );

    // Nothing else holds them — the latch walks both to `banished`.
    wait_for_process(&socket, "alpha", |p| p["state"] == "banished");
    wait_for_process(&socket, "beta", |p| p["state"] == "banished");
    let world = processes(&socket);
    assert_eq!(summary(&world, "solo")["pinned"], true, "not aimed");
    assert_eq!(summary(&world, "solo")["state"], "alive", "the bystander");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ONE-AIM LAW ON THE WIRE: a request carrying names AND
/// categories refuses — 409, both verbs, the verdict naming the
/// exclusivity (the CLI refuses the mix before the wire; the daemon
/// refuses it regardless).
#[test]
fn the_wire_refuses_the_names_and_categories_mix() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-mix-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let (status, body) = post_json(
        &socket,
        "/pin",
        r#"{"names":["solo"],"categories":["data"]}"#,
    );
    assert!(
        status.contains("409"),
        "the pin mix refuses: {status} {body}"
    );
    assert!(body.contains("not both"), "the verdict: {body}");

    let (status, body) = post_json(
        &socket,
        "/unpin",
        r#"{"names":["solo"],"categories":["data"]}"#,
    );
    assert!(
        status.contains("409"),
        "the unpin mix refuses: {status} {body}"
    );
    assert!(body.contains("not both"), "the verdict: {body}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNKNOWN CATEGORY: a category declared NOWHERE refuses both
/// verbs, the name spoken — the operator aimed and hit nothing.
#[test]
fn an_unknown_category_refuses_named() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-unknown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["ghost"]}"#);
    assert!(
        status.contains("409"),
        "the unknown pin refuses: {status} {body}"
    );
    assert!(
        body.contains("no such category: ghost"),
        "the verdict: {body}"
    );

    let (status, body) = post_json(&socket, "/unpin", r#"{"names":[],"categories":["ghost"]}"#);
    assert!(
        status.contains("409"),
        "the unknown unpin refuses: {status} {body}"
    );
    assert!(
        body.contains("no such category: ghost"),
        "the verdict: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DECLARED-BUT-UNMEMBERED CATEGORY: `lonely` stands in the
/// registry but nobody joined it — the resolution comes up empty and
/// the refusal says so (aimed, hit nothing).
#[test]
fn a_declared_but_unmembered_category_refuses() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-lonely-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["lonely"]}"#);
    assert!(
        status.contains("409"),
        "the empty pin refuses: {status} {body}"
    );
    assert!(
        body.contains("category `lonely` is declared but has no members"),
        "the verdict: {body}"
    );

    let (status, body) = post_json(&socket, "/unpin", r#"{"names":[],"categories":["lonely"]}"#);
    assert!(
        status.contains("409"),
        "the empty unpin refuses: {status} {body}"
    );
    assert!(
        body.contains("declared but has no members"),
        "the verdict: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY RE-CUTS THE REGISTRY: an applied pending that edits the
/// categories re-cuts the RESPECTED config — `/categories` speaks the
/// fresh registry (the category verbs resolve against it too; a
/// stale seat would have the wire answering the boot world forever).
#[test]
fn an_apply_recuts_the_registry_the_wire_speaks() {
    let dir = std::env::temp_dir().join(format!("necro113-cats-apply-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_category_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The boot registry: three categories, `web` speaking its
    // members.
    let (_, body) = get(&socket, "/categories");
    assert!(
        body.contains(r#""name":"web""#) && body.contains("solo"),
        "the boot registry: {body}"
    );

    // The edit: the registry re-cuts to `data` alone, solo's
    // membership gone.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("categories: [data, web, lonely]", "categories: [data]");
    let edited = edited.replace("categories: [data, web]", "categories: [data]");
    let edited = edited.replace("\n    categories: [web]", "");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // THE FRESH WIRE: `web` and `lonely` gone, `data`'s members
    // re-speaked (solo's membership dropped with its categories).
    let (_, body) = get(&socket, "/categories");
    assert!(
        body.contains(r#""name":"data""#)
            && !body.contains(r#""name":"web""#)
            && !body.contains(r#""name":"lonely""#)
            && !body.contains("solo"),
        "the registry re-cut with the apply: {body}"
    );

    // AND THE CATEGORY VERBS RESOLVE FRESH: the stale registry would
    // still resolve `web` — the fresh one refuses it named.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":[],"categories":["web"]}"#);
    assert!(
        status.contains("409") && body.contains("no such category"),
        "the fresh registry answers the verbs: {status} {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
