//! The references walk's pins: the flat rows preset-major and
//! name-sorted within, a multi-preset process one row per preset, the
//! name miss an empty list, the hooks never scanned, the states read
//! as they stand — and the route serving the walker's JSON face.

use std::collections::BTreeMap;

use super::*;
use crate::config::EffectiveServer;
use crate::config::ResolvedConfig;
use crate::config::ResolvedProcess;
use crate::config::reload::ConfigLedger;
use crate::entity::HookScript;
use crate::entity::SecretRef;
use crate::server::secrets::references_of;

/// A grimoire of `states`' processes, each meta its own (the shared()
/// twin would couple their state watches) — the walker reads each
/// process's state as it stands.
fn world(states: &[(&str, State)]) -> Arc<Grimoire> {
    let mut metadata = HashMap::new();
    for (name, state) in states {
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), instruction(name, "default"));
        let meta = Arc::new(ProcessMetadata::new(
            &ProcessName::new(*name),
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            false,
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        ));
        meta.state.send_replace(state.clone());
        metadata.insert(ProcessName::new(*name), meta);
    }
    Arc::new(Grimoire {
        tasks: Default::default(),
        metadata: RwLock::new(metadata),
        handles: RwLock::new(HashMap::new()),
        pins: RwLock::new(Vec::new()),
        events: broadcast::channel(1024).0,
        banner_zone: parking_lot::RwLock::new(jiff::tz::TimeZone::UTC).into(),
        boot_geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        watchdogs: Mutex::new(HashMap::new()),
        progress: Mutex::new(HashMap::new()),
        pending_raises: Mutex::new(HashMap::new()),
        pending_restarts: Mutex::new(HashMap::new()),
        deferred_shields: Mutex::new(Default::default()),
        stats: tokio::sync::watch::channel(crate::wire::StatsFrame::unsampled()).0,
    })
}

/// One resolved node: each (preset, secrets) pair becomes an
/// instruction whose top-level `secrets` list carries the names.
fn node(presets: Vec<(&str, Vec<&str>)>, implicit_default: bool) -> ResolvedProcess {
    ResolvedProcess {
        default_pin_preset: PresetName::new(presets[0].0),
        default_dep_preset: PresetName::new(presets[0].0),
        implicit_default,
        categories: Vec::new(),
        presets: presets
            .into_iter()
            .map(|(preset, secrets)| {
                let mut built = instruction("fixture", preset);
                built.secrets = secrets
                    .iter()
                    .map(|name| SecretRef {
                        namespace: "default".into(),
                        name: (*name).to_owned(),
                        env: "DB_PASS".to_owned(),
                    })
                    .collect();
                (PresetName::new(preset), built)
            })
            .collect(),
    }
}

/// The resolved config over `processes`.
fn resolved(processes: Vec<(&str, ResolvedProcess)>) -> ResolvedConfig {
    ResolvedConfig {
        naming: Default::default(),
        workspaces: vec![],
        task_categories: Default::default(),
        task_parameters: Default::default(),
        task_order: Vec::new(),
        tasks: Default::default(),
        server: None,
        categories: Vec::new(),
        processes: processes
            .into_iter()
            .map(|(name, node)| (ProcessName::new(name), node))
            .collect(),
    }
}

/// THE GROUPING, LITERAL: the rows are one flat list sorted
/// preset-major, name-sorted within — `default` first (api before
/// web), the `serve` preset after; a process referencing through two
/// presets yields TWO rows; a non-referencing process yields none.
#[test]
fn the_rows_group_preset_major_and_name_within() {
    let grimoire = world(&[
        ("api", State::Alive),
        ("web", State::Alive),
        ("zed", State::Alive),
    ]);
    let config = resolved(vec![
        ("zed", node(vec![("default", vec!["other-pass"])], true)),
        (
            "web",
            node(
                vec![("default", vec!["e2e-pass"]), ("serve", vec!["e2e-pass"])],
                false,
            ),
        ),
        ("api", node(vec![("default", vec!["e2e-pass"])], true)),
    ]);
    let reply = references_of("e2e-pass", &config, &grimoire);
    let rows: Vec<String> = reply
        .references
        .iter()
        .map(|row| format!("{} ({})", row.process, row.preset))
        .collect();
    assert_eq!(
        rows,
        vec!["api (default)", "web (default)", "web (serve)"],
        "preset-major, name-sorted within: {rows:?}"
    );
}

/// THE NAME MISS: a secret nobody declares walks to an empty list —
/// never a refusal (the keychain's truth is not the daemon's to
/// check).
#[test]
fn a_name_nobody_declares_walks_to_an_empty_list() {
    let grimoire = world(&[("api", State::Alive)]);
    let config = resolved(vec![(
        "api",
        node(vec![("default", vec!["e2e-pass"])], true),
    )]);
    let reply = references_of("ghost-pass", &config, &grimoire);
    assert!(reply.references.is_empty());
}

/// THE HOOKS NEVER SCAN: a pre-spawn hook declaring the name is no
/// row — the hooks live outside the forest, their secrets read at
/// their own run; only the instruction's top-level list answers.
#[test]
fn the_hooks_stay_out_of_the_answer() {
    let grimoire = world(&[("api", State::Alive)]);
    let mut hook_only = node(vec![("default", Vec::new())], true);
    let mut hook = HookScript {
        cmd: "/bin/true".to_owned(),
        ..Default::default()
    };
    hook.secrets = vec![SecretRef {
        namespace: "default".into(),
        name: "e2e-pass".to_owned(),
        env: "DB_PASS".to_owned(),
    }];
    let instruction = hook_only
        .presets
        .get_mut(&PresetName::new("default"))
        .unwrap();
    instruction.pre_spawn = vec![hook];
    let config = resolved(vec![("api", hook_only)]);

    let reply = references_of("e2e-pass", &config, &grimoire);
    assert!(reply.references.is_empty(), "the hook's secret is its own");
}

/// THE STATES AS THEY STAND: each row carries its process's CURRENT
/// state, read at query time — the walker's face is truth; the
/// client's excluded set (idle / banished / crashed / deps-failed)
/// judges the same instant, the walker filtering nothing.
#[test]
fn the_states_ride_the_rows_as_they_stand() {
    let grimoire = world(&[
        ("api", State::Alive),
        (
            "web",
            State::Crashed(crate::entity::CrashReason::SpawnFailed),
        ),
        ("zed", State::Idle),
    ]);
    let config = resolved(vec![
        ("zed", node(vec![("default", vec!["e2e-pass"])], true)),
        ("web", node(vec![("default", vec!["e2e-pass"])], true)),
        ("api", node(vec![("default", vec!["e2e-pass"])], true)),
    ]);
    let reply = references_of("e2e-pass", &config, &grimoire);
    let mut by_process: BTreeMap<ProcessName, State> = reply
        .references
        .iter()
        .map(|row| (row.process.clone(), row.state.clone()))
        .collect();
    assert_eq!(
        by_process.remove(&ProcessName::new("api")),
        Some(State::Alive)
    );
    assert_eq!(
        by_process.remove(&ProcessName::new("web")),
        Some(State::Crashed(crate::entity::CrashReason::SpawnFailed))
    );
    assert_eq!(
        by_process.remove(&ProcessName::new("zed")),
        Some(State::Idle)
    );
}

/// The route on a temp UDS, serving MY resolved config (the shared
/// spawn's ledger is empty by design): the same ApiState shape, the
/// config the walker's own.
async fn spawn_with_config(grimoire: Arc<Grimoire>, config: ResolvedConfig) -> PathBuf {
    static ROUTE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = ROUTE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "necroproc-secrets-{}-{seq}.sock",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
    let (farewell, going_down) = watch::channel(false);
    let effective = EffectiveServer {
        socket: path.clone(),
        rows: std::num::NonZeroU16::new(24).unwrap(),
        cols: std::num::NonZeroU16::new(80).unwrap(),
        scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    };
    let ledger = Arc::new(ConfigLedger::boot(
        std::path::PathBuf::from("/dev/null"),
        config,
        effective,
        std::path::PathBuf::from("/"),
        (None, None),
    ));
    let state = crate::server::ApiState::new(
        grimoire,
        ledger,
        Arc::new(super::Operations::new()),
        farewell,
        going_down,
        crate::server::Repose::new(),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, crate::server::router(state)).await;
    });
    path
}

/// THE ROUTE IS THE WALKER'S JSON FACE: the query's rows serialize
/// flat, the miss answers 200 with an empty list — never a refusal.
#[tokio::test]
async fn the_route_serves_the_walkers_json_face() {
    let grimoire = world(&[
        ("api", State::Alive),
        ("web", State::Alive),
        ("zed", State::Alive),
    ]);
    let config = resolved(vec![
        ("zed", node(vec![("default", vec!["other-pass"])], true)),
        (
            "web",
            node(
                vec![("default", vec!["e2e-pass"]), ("serve", vec!["e2e-pass"])],
                false,
            ),
        ),
        ("api", node(vec![("default", vec!["e2e-pass"])], true)),
    ]);
    let mut config = config;
    let zed = config.processes.get_mut(&ProcessName::new("zed")).unwrap();
    let secret = &mut zed
        .presets
        .get_mut(&PresetName::new("default"))
        .unwrap()
        .secrets[0];
    secret.name = "e2e-pass".into();
    secret.namespace = "p +/d".into();
    let path = spawn_with_config(grimoire, config).await;
    let (head, body) = get(&path, "/secrets/e2e-pass/references?namespace=p%20%2B%2Fd").await;
    assert!(head.starts_with("HTTP/1.1 200"));
    let reply: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["references"].as_array().unwrap().len(), 1);
    assert_eq!(reply["references"][0]["process"], "zed");

    let (head, body) = get(&path, "/secrets/e2e-pass/references").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let rows: Vec<String> = serde_json::from_str::<serde_json::Value>(&body)
        .expect("the JSON face")
        .get("references")
        .expect("the references key")
        .as_array()
        .expect("the flat list")
        .iter()
        .map(|row| {
            format!(
                "{} ({})",
                row["process"].as_str().expect("the process name"),
                row["preset"].as_str().expect("the preset name")
            )
        })
        .collect();
    assert_eq!(rows, vec!["api (default)", "web (default)", "web (serve)"]);
    // The states ride the wire as they stand: the states' own words.
    let face: Vec<String> = serde_json::from_str::<serde_json::Value>(&body)
        .expect("the JSON face")
        .get("references")
        .expect("the references key")
        .as_array()
        .expect("the flat list")
        .iter()
        .map(|row| row["state"].as_str().expect("the state word").to_owned())
        .collect();
    assert_eq!(face, vec!["alive", "alive", "alive"]);

    let (head, body) = get(&path, "/secrets/ghost-pass/references").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"references":[]}"#, "the miss is an empty list");

    let _ = std::fs::remove_file(&path);
}
