//! The server env module's pins (the file law's child file): the
//! settings ladder — the geometry's rungs and the scrollback budget's
//! (127.2) — the seed's fail-fast, and the server layer's walk, its
//! anchor, its precedence and its named failures.

use super::*;
use std::path::Path;
use std::path::PathBuf;

use crate::entity::bytes::KIB;
use crate::entity::bytes::MIB;

/// THE SEED FAILS FAST (the dotenvy replacement's law): a seed
/// value referencing a variable the boot env does not define
/// refuses the BOOT with the variable named — never dotenvy's
/// silent empty.
#[test]
fn a_seed_reference_to_an_undefined_var_refuses_the_boot() {
    let dir = temp_dir("seed-refusal");
    let file = dir.join("seed.env");
    std::fs::write(&file, "WAND=$NECRO9_SEED_NOPE/x\n").expect("write the seed file");
    let err = plan_env_seed(&[file]).expect_err("the undefined seed var refuses");
    let message = err.to_string();
    assert!(
        message.contains("NECRO9_SEED_NOPE is not set"),
        "the variable is named: {message}"
    );
    assert!(message.contains("seed env file"), "{message}");
}

use crate::error::config::ConfigError;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-server-env-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    dir
}

fn write_env_file(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write the temp env file");
    path
}

fn server(rows: u16, socket: &str) -> Option<Server> {
    Some(Server {
        socket: Some(socket.into()),
        rows: Some(rows),
        cols: Some(80),
        scrollback_capacity: Some(2 * MIB),
        ..Server::default()
    })
}

fn env_layer(socket: Option<&str>, rows: Option<u16>) -> ServerEnv {
    ServerEnv {
        socket: socket.map(PathBuf::from),
        rows,
        cols: None,
        scrollback_capacity: None,
    }
}

/// An env layer naming only the scrollback budget.
fn budget_layer(raw: &str) -> ServerEnv {
    ServerEnv {
        scrollback_capacity: Some(raw.to_string()),
        ..ServerEnv::default()
    }
}

fn merge(yaml: Option<&Server>, env: &ServerEnv) -> Result<EffectiveServer, ConfigError> {
    merge_layer(
        yaml,
        env,
        (None, None),
        Path::new("/cfg"),
        Path::new("/home/user"),
    )
}

#[test]
fn defaults_apply_without_any_layer() {
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        None,
        &ServerEnv::default(),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect("defaults resolve");
    assert_eq!(
        resolved.socket,
        Path::new("/home/user/.necroproc/daemon.sock")
    );
    assert_eq!(resolved.rows.get(), 24);
    assert_eq!(resolved.cols.get(), 80);
    assert_eq!(resolved.scrollback_capacity, 2 * MIB);
}

/// THE BUDGET'S LADDER (127.2): the default is 2 MiB when no layer
/// names it; the env wins over the YAML, in either of the env's two
/// spellings (digits alone are bytes; the grammar's units ride).
#[test]
fn the_scrollback_budget_layers_env_over_yaml_over_two_mib() {
    let yaml = Server {
        scrollback_capacity: Some(512 * KIB),
        ..Server::default()
    };
    assert_eq!(
        merge(Some(&yaml), &ServerEnv::default())
            .expect("yaml names it")
            .scrollback_capacity,
        512 * KIB,
        "the YAML's budget stands when the env is silent"
    );
    assert_eq!(
        merge(Some(&yaml), &budget_layer("2097152"))
            .expect("bare digits")
            .scrollback_capacity,
        2 * MIB,
        "env digits alone are bytes, and the env beats the YAML"
    );
    assert_eq!(
        merge(None, &budget_layer("768KiB"))
            .expect("the grammar's unit")
            .scrollback_capacity,
        768 * KIB
    );
    assert_eq!(
        merge(None, &budget_layer("0"))
            .expect("zero is legal")
            .scrollback_capacity,
        0,
        "zero reaches the engine as zero — what it means is the engine's"
    );
}

/// A VALUE THAT REFUSES FAILS THE LOAD, the field named — the
/// budget is the daemon's screen geometry, never a cosmetic skip.
#[test]
fn a_refusing_env_budget_fails_the_load_with_the_field_named() {
    for junk in ["4.5MiB", "4 MiB", "4MB", "lots", "-5"] {
        let err = merge(None, &budget_layer(junk)).expect_err("the junk refuses");
        assert!(
            matches!(
                &err,
                ConfigError::InvalidByteCount {
                    field: "scrollback_capacity",
                    ..
                }
            ),
            "{junk}: {err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("`server.scrollback_capacity`"),
            "{message}"
        );
        assert!(message.contains("B, KiB, MiB, GiB"), "{message}");
    }
    // The overflow refuses the same way, by its own words.
    let err = merge(None, &budget_layer("18446744073709551616")).expect_err("the overflow refuses");
    let message = err.to_string();
    assert!(
        message.contains("`server.scrollback_capacity`"),
        "{message}"
    );
    assert!(message.contains("overflows"), "{message}");
}

/// THE YAML RUNG refuses the same way, inside the typed parse:
/// serde names the field, the message is the grammar's.
#[test]
fn a_refusing_yaml_budget_fails_the_parse_with_the_field_named() {
    let err = yaml_serde::from_str::<Server>("scrollback_capacity: 4.5MiB\n")
        .expect_err("a fraction refuses");
    let message = err.to_string();
    assert!(message.contains("scrollback_capacity"), "{message}");
    assert!(message.contains("B, KiB, MiB, GiB"), "{message}");
    assert!(
        yaml_serde::from_str::<Server>("scrollback_capacity: 512KiB\n").is_ok(),
        "the grammar's spelling parses"
    );
    assert!(
        yaml_serde::from_str::<Server>("scrollback_capacity: 512\n").is_ok(),
        "the bare number is bytes"
    );
    assert!(
        yaml_serde::from_str::<Server>("scrollback_capacity: -1\n").is_err(),
        "byte counts are unsigned"
    );
}

/// THE TOMBSTONE: the old `scrollback` key parses and sets nothing
/// — the budget is the default (or the new key's) whatever the old
/// key says.
#[test]
fn the_old_scrollback_key_parses_and_sets_nothing() {
    let yaml: Server = yaml_serde::from_str("scrollback: 1000\nscrollback_capacity: 512KiB\n")
        .expect("both keys parse — the old one is a tombstone");
    assert_eq!(yaml.scrollback, Some(1000), "the tombstone still parses");
    assert_eq!(yaml.scrollback_capacity, Some(512 * KIB));
    assert_eq!(
        merge(Some(&yaml), &ServerEnv::default())
            .expect("the layering")
            .scrollback_capacity,
        512 * KIB,
        "the new key speaks; the old one moves nothing"
    );

    let old_alone: Server = yaml_serde::from_str("scrollback: 100000\n").expect("it parses");
    assert_eq!(
        merge(Some(&old_alone), &ServerEnv::default())
            .expect("the layering")
            .scrollback_capacity,
        2 * MIB,
        "an old file loads, and its line count sets nothing — the default stands"
    );
}

#[test]
fn unconfigured_geometry_falls_to_the_launchers_defaults() {
    // The auto-exec'er scanned a 30×100 terminal and passed the
    // chrome-offset values as flags: the screens come out 17×100 —
    // a same-sized window then shows a child border-to-border.
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        None,
        &ServerEnv::default(),
        (Some(17), Some(100)),
        Path::new("/cfg"),
        home,
    )
    .expect("launcher-derived geometry");
    assert_eq!(resolved.rows.get(), 17);
    assert_eq!(resolved.cols.get(), 100);
}

#[test]
fn config_and_env_still_beat_the_launcher_flags_per_field() {
    // The whole ladder in one resolution: env rows beats the YAML
    // rows, the YAML rows beats the flags — and the YAML's UNSET
    // cols falls past it to the flag's width.
    let home = Path::new("/home/user");
    let yaml = Server {
        socket: Some("/tmp/s".into()),
        rows: Some(48),
        cols: None,
        ..Server::default()
    };
    let resolved = merge_layer(
        Some(&yaml),
        &env_layer(None, Some(12)),
        (Some(17), Some(100)),
        Path::new("/cfg"),
        home,
    )
    .expect("laddered resolution");
    assert_eq!(resolved.rows.get(), 12, "env over yaml over the flags");
    assert_eq!(
        resolved.cols.get(),
        100,
        "unset yaml cols falls to the flag"
    );
}

#[test]
fn a_zero_flag_value_still_yields_a_legal_screen() {
    // A stray hand passing `--default-parser-row 0` clamps to the
    // NonZero floor rather than failing the boot.
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        None,
        &ServerEnv::default(),
        (Some(0), Some(40)),
        Path::new("/cfg"),
        home,
    )
    .expect("clamped geometry");
    assert_eq!(resolved.rows.get(), 1);
    assert_eq!(resolved.cols.get(), 40);
}

#[test]
fn env_overrides_yaml_but_not_the_other_way() {
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        server(48, "~/.local/sock").as_ref(),
        &env_layer(Some("/tmp/env.sock"), Some(12)),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect("layered resolution");
    assert_eq!(resolved.socket, Path::new("/tmp/env.sock"));
    assert_eq!(resolved.rows.get(), 12);
    // Unset env fields fall through to YAML.
    assert_eq!(resolved.cols.get(), 80);
}

#[test]
fn yaml_overrides_defaults_and_expands_tilde() {
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        server(48, "~/.local/sock").as_ref(),
        &ServerEnv::default(),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect("yaml resolution");
    assert_eq!(resolved.socket, Path::new("/home/user/.local/sock"));
    assert_eq!(resolved.rows.get(), 48);
}

#[test]
fn a_relative_socket_anchors_against_the_config_dir() {
    let home = Path::new("/home/user");
    let resolved = merge_layer(
        server(24, "run/daemon.sock").as_ref(),
        &env_layer(Some("./socks/d.sock"), None),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect("anchored resolution");
    assert_eq!(resolved.socket, Path::new("/cfg/socks/d.sock"));
}

#[test]
fn a_zero_geometry_is_rejected_wherever_it_lies() {
    let home = Path::new("/home/user");
    let from_yaml = merge_layer(
        server(0, "/tmp/s").as_ref(),
        &ServerEnv::default(),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect_err("zero rows in yaml");
    assert!(matches!(
        from_yaml,
        ConfigError::InvalidServerValue {
            field: "rows",
            value: 0,
            ..
        }
    ));

    let from_env = merge_layer(
        server(24, "/tmp/s").as_ref(),
        &env_layer(None, Some(0)),
        (None, None),
        Path::new("/cfg"),
        home,
    )
    .expect_err("zero rows in env");
    assert!(matches!(
        from_env,
        ConfigError::InvalidServerValue {
            field: "rows",
            value: 0,
            ..
        }
    ));
}

#[test]
fn seeding_plans_only_absent_vars_and_prefers_the_first_file() {
    let dir = temp_dir("seed");
    let first = write_env_file(&dir, "one.env", "NECROPROC_ROWS=12\nSHARED=from-first\n");
    let second = write_env_file(&dir, "two.env", "NECROPROC_COLS=99\nSHARED=from-second\n");

    // NECROPROC_SOCKET stands in the boot env — the seed must skip
    // it. The boot env rides in as plain data: the test never
    // writes to the process env (a mutation here would race every
    // sibling test's env reads — the pure core is the whole law).
    let mut boot_env = std::env::vars().collect::<std::collections::BTreeMap<_, _>>();
    boot_env.insert("NECROPROC_SOCKET".to_string(), "/tmp/real.sock".to_string());

    let plan = plan_env_seed_with(&[first, second], &boot_env).expect("plan the seed");

    assert_eq!(
        plan,
        vec![
            ("NECROPROC_ROWS".to_string(), "12".to_string()),
            ("SHARED".to_string(), "from-first".to_string()),
            ("NECROPROC_COLS".to_string(), "99".to_string()),
        ],
        "real-env vars skipped, first file wins for duplicates"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_missing_seed_file_is_an_env_file_error() {
    let err = plan_env_seed(&[PathBuf::from("/nonexistent/seed.env")]).expect_err("missing file");
    assert!(matches!(err, ConfigError::EnvFile { .. }));
}

// === THE SERVER LAYER (122): the parse, the walk, the anchor, the
// precedence — the five pins. ===

use std::collections::BTreeMap;

use crate::config::EnvFile;
use crate::config::EnvMap;
use crate::error::spawn::SpawnError;

/// A `[server]` section carrying BOTH keys parses into the DTO —
/// the list (the shapes) and the ordered map — and the alias
/// beside the list refuses the parse (serde's duplicate field).
#[test]
fn the_server_section_reads_env_files_and_env() {
    let yaml = "socket: /tmp/s.sock\nenv_files:\n  - ./one.env\n  - path: ./two.env\n    optional: true\nenv:\n  PORT: \"4000\"\n  LOG: quiet\n";
    let parsed: Server = yaml_serde::from_str(yaml).expect("the section parses");
    assert_eq!(parsed.env_files.len(), 2, "both entries ride");
    assert!(
        parsed.env_files[1].optional(),
        "the spec form's posture reads"
    );
    assert_eq!(
        parsed.env.get("PORT").map(String::as_str),
        Some("4000"),
        "the ordered map reads"
    );

    // THE ALIAS BESIDE THE LIST REFUSES THE PARSE.
    let alias = "socket: /tmp/s.sock\nenv_file: ./one.env\nenv_files: [./two.env]\n";
    assert!(
        yaml_serde::from_str::<Server>(alias).is_err(),
        "env_file beside env_files refuses the parse"
    );
}

/// THE WALK'S ORDER: the files load in declaration order, then the
/// map — each layer seeing everything beneath it, a later layer's
/// value standing over an earlier's for one key.
#[test]
fn the_server_layer_walks_files_then_map_in_order() {
    let dir = temp_dir("server-layer-order");
    std::fs::write(dir.join("one.env"), "SHARED=from-file\nFILE_ONLY=yes\n")
        .expect("write the first file");
    let layer = ServerLayer {
        root_dir: dir.clone(),
        env_files: vec![
            EnvFile::Path(dir.join("one.env")),
            EnvFile::Spec {
                path: dir.join("ghosts.env"),
                optional: true,
                prefix: String::new(),
            },
        ],
        env: EnvMap::from([("SHARED", "from-map"), ("MAP_ONLY", "yes")]),
    };
    let inherited = BTreeMap::from([("INHERITED".to_string(), "yes".to_string())]);
    let resolved =
        resolve_server_layer(&layer, &inherited, None).expect("the optional miss is excused");
    assert_eq!(
        resolved.get("SHARED").map(String::as_str),
        Some("from-map"),
        "the map stands over the file — files before the map"
    );
    assert_eq!(resolved.get("FILE_ONLY").map(String::as_str), Some("yes"));
    assert_eq!(resolved.get("MAP_ONLY").map(String::as_str), Some("yes"));
    assert_eq!(
        resolved.get("INHERITED").map(String::as_str),
        Some("yes"),
        "what the layer does not name survives"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn server_watch_paths_follow_the_ordered_prefixed_walk() {
    let dir = temp_dir("server-watch-chain");
    let first = write_env_file(&dir, "first.env", "NEXT=second.env\n");
    let layer = ServerLayer {
        root_dir: dir.clone(),
        env_files: vec![
            EnvFile::Spec {
                path: "first.env".into(),
                optional: false,
                prefix: "CHAIN_".into(),
            },
            EnvFile::Path("$CHAIN_NEXT".into()),
        ],
        env: EnvMap::default(),
    };
    assert_eq!(
        server_layer_watch_paths(&layer),
        [first.clone(), dir.join("second.env")]
    );
    std::fs::write(&first, "NEXT=third.env\n").unwrap();
    assert_eq!(
        server_layer_watch_paths(&layer),
        [first, dir.join("third.env")]
    );
}

/// THE PREFIXED NAME IS THE NAME, SERVER-SIDE: an entry's `prefix`
/// renames at load — the resolved layer carries `P_FOO` and never
/// `FOO`, a sibling line referencing the raw name refuses named, and
/// the section's `env` map references the prefixed form.
#[test]
fn a_prefixed_server_file_defines_only_the_prefixed_names() {
    let dir = temp_dir("server-layer-prefix");
    std::fs::write(dir.join("app.env"), "FOO=bar\nSIB=$FOO/tail\n").expect("write the file");
    let layer = ServerLayer {
        root_dir: dir.clone(),
        env_files: vec![EnvFile::Spec {
            path: PathBuf::from("./app.env"),
            optional: false,
            prefix: String::from("P_"),
        }],
        env: EnvMap::from([("MAPPED", "${P_FOO}/from-map")]),
    };
    let inherited = BTreeMap::new();
    let err = resolve_server_layer(&layer, &inherited, None)
        .expect_err("the sibling's raw reference refuses");
    let message = err.to_string();
    assert!(
        message.contains("FOO") && !message.contains("P_FOO"),
        "the RAW name refused — the prefixed one stands: {message}"
    );

    // THE PREFIXED SIBLING IS THE WAY, and the map after the files
    // references the prefixed form.
    std::fs::write(dir.join("app.env"), "FOO=bar\nSIB=$P_FOO/tail\n").expect("rewrite");
    let resolved =
        resolve_server_layer(&layer, &inherited, None).expect("the prefixed chain builds");
    assert_eq!(
        resolved.get("P_FOO").map(String::as_str),
        Some("bar"),
        "the prefixed name is the only name defined"
    );
    assert_eq!(
        resolved.get("P_SIB").map(String::as_str),
        Some("bar/tail"),
        "the prefixed chain builds in line order"
    );
    assert_eq!(
        resolved.get("MAPPED").map(String::as_str),
        Some("bar/from-map"),
        "the map references the prefixed form"
    );
    assert!(
        !resolved.contains_key("FOO") && !resolved.contains_key("SIB"),
        "the raw names are nowhere: {resolved:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE ANCHOR: a RELATIVE server entry anchors at the ROOT config's
/// directory (the section is root-only — the anchor is one
/// directory for every process), and a value's `$PWD` reads that
/// same directory.
#[test]
fn a_relative_server_entry_anchors_at_the_root_config_dir() {
    let dir = temp_dir("server-layer-anchor");
    std::fs::write(dir.join("here.env"), "FROM_FILE=yes\n").expect("write the file");
    let layer = ServerLayer {
        root_dir: dir.clone(),
        env_files: vec![EnvFile::Path(PathBuf::from("./here.env"))],
        env: EnvMap::from([("AT_PWD", "$PWD/named")]),
    };
    let inherited = BTreeMap::new();
    let resolved = resolve_server_layer(&layer, &inherited, None)
        .expect("the relative entry anchors at the root dir");
    assert_eq!(
        resolved.get("FROM_FILE").map(String::as_str),
        Some("yes"),
        "the file at the root dir loaded"
    );
    assert_eq!(
        resolved.get("AT_PWD").map(String::as_str),
        Some(&*format!("{}/named", dir.display())),
        "a value's `$PWD` reads the root config's directory"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE PRECEDENCE (rule 6's letter): the server layer folds ABOVE
/// the inherited environment — a value it names OVERWRITES the
/// inherited one; one it does not name survives.
#[test]
fn the_server_layer_rides_above_the_inherited_env() {
    let layer = ServerLayer {
        root_dir: PathBuf::from("/cfg"),
        env_files: Vec::new(),
        env: EnvMap::from([("PORT", "4000")]),
    };
    let inherited = BTreeMap::from([
        ("PORT".to_string(), "3000".to_string()),
        ("SHELL".to_string(), "/bin/zsh".to_string()),
    ]);
    let resolved = resolve_server_layer(&layer, &inherited, None).expect("the map folds");
    assert_eq!(
        resolved.get("PORT").map(String::as_str),
        Some("4000"),
        "the server value overwrites the inherited one"
    );
    assert_eq!(
        resolved.get("SHELL").map(String::as_str),
        Some("/bin/zsh"),
        "what it does not name survives"
    );
}

/// THE WALK'S FAILURES, NAMED: a missing REQUIRED entry fails with
/// the path spoken; a value naming an unset variable fails the
/// same way, the variable named. (The OPTIONAL miss's excuse is
/// the order pin's second entry.)
#[test]
fn a_server_layer_failure_names_its_fact() {
    let missing = ServerLayer {
        root_dir: PathBuf::from("/nonexistent-cfg"),
        env_files: vec![EnvFile::Path(PathBuf::from("./ghosts.env"))],
        env: EnvMap::default(),
    };
    let err = resolve_server_layer(&missing, &BTreeMap::new(), None)
        .expect_err("the missing required entry fails the walk");
    match &err {
        SpawnError::EnvFile { path, .. } => {
            assert!(
                path.to_string_lossy().contains("ghosts.env"),
                "the path named: {err}"
            );
        }
        other => panic!("the env-file error speaks: {other:?}"),
    }

    let unset = ServerLayer {
        root_dir: PathBuf::from("/cfg"),
        env_files: Vec::new(),
        env: EnvMap::from([("PORT", "$NECRO122_SERVER_NOPE")]),
    };
    let err = resolve_server_layer(&unset, &BTreeMap::new(), None)
        .expect_err("the unset variable fails the walk");
    let message = err.to_string();
    assert!(
        message.contains("NECRO122_SERVER_NOPE is not set"),
        "the variable is named: {message}"
    );
    assert!(message.contains("server env"), "the field named: {message}");
}
