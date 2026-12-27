use super::*;
use crate::config::ResolvedConfig;
use crate::config::ResolvedProcess;
use crate::error::forest::PinSwarmSnafu;
use crate::server::lifecycle::describe_of;
use crate::server::lifecycle::run_pin;
use crate::server::lifecycle::settle_walk;
use crate::server::sse::failure_node;

/// The goodbye: an idle grimoire is already at rest, so
/// `POST /shutdown` releases nothing, answers the frozen shape, and
/// fires the farewell (`true` — going down) — the signal the serve
/// loop selects and the SSE bodies end themselves on. (The
/// cascade-with-children story is the daemon E2E's: real poltergeists
/// dying + reaping through the whole wire.)
#[tokio::test]
async fn the_shutdown_endpoint_fires_the_farewell() {
    let (grimoire, _meta) = shared();
    let mut events = grimoire.events.subscribe();
    let (path, mut going_down) = spawn_server_farewell(grimoire).await;

    let (head, body) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // The running horde lays down: the count is the PINS the rest
    // cleared (an idle world pins nothing).
    assert_eq!(body, r#"{"unpinned":0}"#, "the frozen shape");

    // The trigger resolved with the going-down verdict.
    going_down
        .changed()
        .await
        .expect("the farewell fired before the reply");
    assert!(*going_down.borrow(), "the verdict is: going down");
    let (head, again) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(again, body);
    assert_eq!(
        events.try_recv().unwrap(),
        LifecycleEvent::ShuttingDown { unpinned: 0 }
    );
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

/// THE SETTLE'S ARMS (the unit law on the universal settle): alive is
/// the receipt; a `banished` landing is the preempt's own verdict —
/// its words, never the catch-all's; `dying` keeps the wait alive (a
/// concurrent kill's claim flips the walk's own transients, and the
/// bounded ladder rides to its landing); and the catch-all still
/// speaks "still retryable" for the refusal-table words it owns. The
/// grimoire is the tests' direct-built one — the settle reads only the
/// state watch, so driving the mark IS driving the walk's world.
#[tokio::test]
async fn an_alive_landing_concludes_the_receipt() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Alive);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert!(outcome.is_ok(), "alive is the receipt: {outcome:?}");
}

#[tokio::test]
async fn a_banished_landing_concludes_the_preempts_verdict() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Banished);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert_eq!(
        outcome,
        Err("the walk landed banished — a concurrent kill owns the ending".to_owned()),
        "the preempt's verdict, in its own words"
    );
}

#[tokio::test]
async fn a_dying_mark_keeps_the_wait_alive_until_the_ladder_lands() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Restarting);
    let task_grimoire = Arc::clone(&grimoire);
    let watch =
        tokio::spawn(async move { settle_walk(&task_grimoire, &ProcessName::new("api")).await });

    // THE PREEMPT, mid-wait: the kill claim flips the walk's own
    // transient. The settle must NOT conclude on the flip — the mark
    // is the ladder in motion, not a landing.
    meta.state.send_replace(State::Dying);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !watch.is_finished(),
        "dying keeps the wait alive — the ladder is bounded, the landing is banished"
    );

    // THE LANDING: the ladder's own verdict concludes the wait, with
    // the preempt's words — not the catch-all's "still retryable"
    // (the prior shape is gone).
    meta.state.send_replace(State::Banished);
    let outcome = watch.await.expect("the settle task");
    assert_eq!(
        outcome,
        Err("the walk landed banished — a concurrent kill owns the ending".to_owned()),
    );
}

#[tokio::test]
async fn the_catch_all_still_speaks_the_retryable_verdict_for_its_own_words() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::DepsFailed);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert_eq!(
        outcome,
        Err("the walk landed deps-failed — the prior shape stands, still retryable".to_owned()),
        "the catch-all keeps its own words — the banished landing never rides it"
    );
}

/// THE SWARM'S RIDE-TO-END LAW (item 54), on the real collection: one
/// refusing walk never stops its peers — every armed walk runs, the
/// landed and the refused come back TOGETHER in the armed set's order
/// (whatever the completion order was), and the aggregate error names
/// the refused root with its verdict, the failure frame's node riding
/// the same root.
#[tokio::test]
async fn the_swarm_rides_to_end_and_collects_in_armed_order() {
    let (grimoire, _meta) = shared();
    // THE ARM: api first (its walk runs — the spawn's landing is an
    // outcome, the pin law), ghost second (absent from the catalog —
    // its walk refuses at its own name lookup, instantly). The
    // completion order is ghost-then-api; the ARMED order is the
    // reply's.
    let armed = vec![
        (ProcessName::new("api"), PresetName::new("default")),
        (ProcessName::new("ghost"), PresetName::new("default")),
    ];
    let outcome = run_pin(&grimoire, armed, None, None).await;

    assert_eq!(
        outcome.failed.len(),
        1,
        "the refusal rode along: {:?}",
        outcome.failed
    );
    assert_eq!(outcome.failed[0].0.as_str(), "ghost");
    assert!(
        outcome.failed[0].1.contains("no such process"),
        "the verdict rides the name: {:?}",
        outcome.failed[0]
    );
    assert_eq!(outcome.pinned.len(), 1, "the peer landed beside it");
    assert_eq!(outcome.pinned[0].name.as_str(), "api");
    assert_eq!(outcome.pinned[0].preset.as_str(), "default");

    // THE AGGREGATE: the verb's verdict names the refused with its
    // verdict, and the failure frame's node rides the same root.
    let err = PinSwarmSnafu {
        failures: outcome.failed,
    }
    .build();
    assert!(
        err.to_string()
            .contains("pin failed: ghost: no such process"),
        "the aggregate speaks: {err}"
    );
    assert_eq!(
        failure_node(&err).map(|node| node.as_str().to_owned()),
        Some("ghost".to_owned()),
        "the failure frame's node is the refused root"
    );
}

/// THE DESCRIBE RESOLUTION (the pure face — the endpoint is its JSON
/// cast). A resolved world from spec lines: each `(name, implicit,
/// pin_default, presets)` entry lands in the map keyed by its
/// instruction's own process name (the helper stamps it), so the pins
/// read like the catalog they build.
fn described(
    entries: Vec<(&str, bool, &str, Vec<ProcessInstruction>)>,
    categories: Vec<crate::entity::CategoryName>,
) -> crate::wire::DescribeResponse {
    let processes = entries
        .into_iter()
        .map(|(name, implicit, pin_default, presets)| {
            let presets = presets
                .into_iter()
                .map(|mut instruction| {
                    instruction.process = ProcessName::new(name);
                    (instruction.preset.clone(), instruction)
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            let node = ResolvedProcess {
                default_pin_preset: PresetName::new(pin_default),
                default_dep_preset: PresetName::new(pin_default),
                implicit_default: implicit,
                categories: categories.clone(),
                presets,
            };
            (ProcessName::new(name), node)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    describe_of(&ResolvedConfig {
        naming: Default::default(),
        workspaces: vec![],
        task_categories: Default::default(),
        task_parameters: Default::default(),
        task_order: Vec::new(),
        tasks: Default::default(),
        server: None,
        categories,
        processes,
    })
}

#[test]
fn describe_preserves_task_order_and_exposes_only_public_facts() {
    let yaml = "
categories: [data]
processes: [{name: postgres, cmd: postgres}]
tasks:
  - name: migrate
    cmd: run
    args: [$BIN, up]
    parameters:
      - {name: db, spec: required}
      - {name: schema, default: public}
      - {name: table, spec: optional}
      - {name: files, spec: wildcard}
    depends_on: [postgres]
    categories: [data]
    secrets: [{name: db, namespace: prod, env: DB_PASS}]
    env: {PRIVATE: hidden}
  - name: backup
    cmd: save
";
    let root = std::path::Path::new("/cfg");
    let loaded = crate::config::parse_loaded(yaml, root).unwrap();
    let response = describe_of(&crate::config::normalize(loaded, root).unwrap());
    let json = serde_json::to_value(&response).unwrap();
    assert_eq!(
        json["tasks"],
        serde_json::json!([
            {"name":"migrate", "command":"run $BIN up", "parameters":[
                {"name":"db","kind":"required"},
                {"name":"schema","kind":"optional","default":"public"},
                {"name":"table","kind":"optional"},
                {"name":"files","kind":"wildcard"}
            ], "depends_on":["postgres"], "categories":["data"], "secrets":["prod/db"]},
            {"name":"backup", "command":"save", "parameters":[], "depends_on":[], "categories":[], "secrets":[]}
        ])
    );
    assert_eq!(
        serde_json::from_value::<crate::wire::DescribeResponse>(json).unwrap(),
        response
    );
}

#[test]
fn describe_accepts_a_process_only_daemon_payload() {
    let response: crate::wire::DescribeResponse =
        serde_json::from_str(r#"{"processes":[]}"#).unwrap();
    assert!(response.tasks.is_empty());
}

/// The implicit-default process speaks EVERYTHING at the top: prose,
/// categories, the AS-WRITTEN launch line, the edges — and its wire
/// `presets` vec stays empty (the facts spoke at top level; no
/// duplicate `### default`).
#[test]
fn the_implicit_default_process_speaks_everything_at_the_top() {
    let mut shorthand = instruction("api", "default");
    shorthand.summary = Some("Short summary.".to_owned());
    shorthand.description = Some("Longer description.".to_owned());
    shorthand.cmd = "cargo".to_owned();
    shorthand.args = vec!["run".to_owned(), "--bin".to_owned(), "api".to_owned()];
    shorthand.depends_on = vec![ProcessName::new("postgres"), ProcessName::new("redis")];

    let response = described(
        vec![("api", true, "default", vec![shorthand])],
        vec![crate::entity::CategoryName::new("backend")],
    );
    let [process] = response.processes.as_slice() else {
        panic!("one process, one description");
    };
    assert_eq!(process.name.as_str(), "api");
    assert_eq!(process.summary.as_deref(), Some("Short summary."));
    assert_eq!(process.description.as_deref(), Some("Longer description."));
    assert_eq!(process.categories.len(), 1);
    assert_eq!(
        process.command.as_deref(),
        Some("cargo run --bin api"),
        "the launch line joins AS WRITTEN"
    );
    assert_eq!(
        process
            .depends_on
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        vec!["postgres", "redis"],
        "the edges ride at the top"
    );
    assert!(
        process.presets.is_empty(),
        "an implicit-default process serves an empty presets vec"
    );
}

/// THE SECRET NAMES (132): the top carries the default-pin
/// instruction's names, each explicit preset its own — the keychain
/// names alone, never the env var names, never a value.
#[test]
fn the_describe_speaks_the_secret_names_alone() {
    let mut shorthand = instruction("api", "default");
    shorthand.secrets = vec![
        crate::entity::SecretRef {
            namespace: "default".into(),
            name: String::from("db-pass"),
            env: String::from("DB_PASS"),
        },
        crate::entity::SecretRef {
            namespace: "default".into(),
            name: String::from("api-token"),
            env: String::from("API_TOKEN"),
        },
    ];
    let mut staging = instruction("svc", "staging");
    staging.secrets = vec![crate::entity::SecretRef {
        namespace: "default".into(),
        name: String::from("staging-db"),
        env: String::from("DB_PASS"),
    }];

    let response = described(
        vec![
            ("api", true, "default", vec![shorthand]),
            (
                "svc",
                false,
                "staging",
                vec![staging, instruction("svc", "quiet")],
            ),
        ],
        Vec::new(),
    );
    let [api, svc] = response.processes.as_slice() else {
        panic!("two processes, two descriptions");
    };
    assert_eq!(
        api.secrets,
        vec![String::from("db-pass"), String::from("api-token")],
        "the names alone ride the top level"
    );
    assert!(
        api.secrets.iter().all(|name| name != "DB_PASS"),
        "never the env var names"
    );
    let [quiet, pinned] = svc.presets.as_slice() else {
        panic!("two explicit presets, name-sorted");
    };
    assert_eq!(quiet.name.as_str(), "quiet");
    assert!(
        quiet.secrets.is_empty(),
        "the other preset's list stays its own"
    );
    assert_eq!(pinned.name.as_str(), "staging");
    assert_eq!(
        pinned.secrets,
        vec![String::from("staging-db")],
        "the preset's own names"
    );
}

/// The top-level prose falls back to the DEFAULT-PIN preset's — the
/// variant a bare pin raises — deliberately duplicating its `##`
/// section: the top answers "what is this process", the sections list
/// the variants. Command/edges stay top-absent: multi-preset processes
/// speak per-preset.
#[test]
fn the_top_prose_falls_back_to_the_default_pin_preset() {
    let mut dev = instruction("api", "development");
    dev.summary = Some("The dev variant.".to_owned());
    let mut staging = instruction("api", "staging");
    staging.summary = Some("The staging variant.".to_owned());
    staging.description = Some("What staging runs like.".to_owned());
    staging.depends_on = vec![ProcessName::new("postgres")];

    let response = described(
        vec![("api", false, "staging", vec![dev, staging])],
        Vec::new(),
    );
    let [process] = response.processes.as_slice() else {
        panic!("one process, one description");
    };
    assert_eq!(
        process.summary.as_deref(),
        Some("The staging variant."),
        "the fallback speaks the default-pin preset's prose"
    );
    assert_eq!(
        process.description.as_deref(),
        Some("What staging runs like."),
        "the fallback speaks the default-pin preset's prose"
    );
    assert!(
        process.command.is_none(),
        "a multi-preset process has no top-level command"
    );
    assert!(
        process.depends_on.is_empty(),
        "a multi-preset process has no top-level edges"
    );
    let staging_section = process
        .presets
        .iter()
        .find(|section| section.name.as_str() == "staging")
        .expect("the default-pin preset keeps its section");
    assert_eq!(
        staging_section.summary.as_deref(),
        Some("The staging variant."),
        "THE DUPLICATE, by design: the section repeats the fallback"
    );
    assert_eq!(staging_section.command.as_str(), "/usr/bin/true");
    assert_eq!(
        staging_section
            .depends_on
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        vec!["postgres"],
        "the section's own edges"
    );
}

/// The bare-top absence: a default-pin preset declaring NEITHER field
/// leaves the top prose absent — no invented filler, the honest mirror.
#[test]
fn a_bare_default_pin_leaves_the_top_prose_absent() {
    let mut dev = instruction("api", "development");
    dev.summary = Some("The dev variant.".to_owned());
    let bare = instruction("api", "staging");

    let response = described(vec![("api", false, "staging", vec![dev, bare])], Vec::new());
    let [process] = response.processes.as_slice() else {
        panic!("one process, one description");
    };
    assert!(
        process.summary.is_none() && process.description.is_none(),
        "the bare default-pin preset leaves the top absent"
    );
    assert_eq!(process.presets.len(), 2, "both explicit presets speak");
}

/// THE FOOL'S TRAP on the wire: an explicit preset NAMED `default`
/// keeps its `##` section — the implicit-default shortcut (empty
/// presets vec, top-level command) never fires for it.
#[test]
fn an_explicit_preset_named_default_keeps_its_section() {
    let mut explicit = instruction("api", "default");
    explicit.summary = Some("Explicitly named default.".to_owned());
    explicit.cmd = "node".to_owned();
    explicit.args = vec!["server.js".to_owned()];

    let response = described(vec![("api", false, "default", vec![explicit])], Vec::new());
    let [process] = response.processes.as_slice() else {
        panic!("one process, one description");
    };
    assert!(
        process.command.is_none(),
        "the name never buys the top-level command — only the declaration"
    );
    let [section] = process.presets.as_slice() else {
        panic!("the explicit preset keeps its section");
    };
    assert_eq!(section.name.as_str(), "default");
    assert_eq!(
        section.summary.as_deref(),
        Some("Explicitly named default.")
    );
    assert_eq!(section.command.as_str(), "node server.js");
}

/// THE AS-WRITTEN LAW on the launch line: inline `$VAR` references
/// ride intact, and an argless command is the bare cmd (no trailing
/// space).
#[test]
fn the_command_line_joins_as_written() {
    let mut with_args = instruction("api", "default");
    with_args.cmd = "cargo".to_owned();
    with_args.args = vec!["run".to_owned(), "--bin".to_owned(), "$BIN".to_owned()];
    let mut bare = instruction("idle", "default");
    bare.cmd = "top".to_owned();

    let response = described(vec![("api", true, "default", vec![with_args])], Vec::new());
    assert_eq!(
        response.processes[0].command.as_deref(),
        Some("cargo run --bin $BIN"),
        "the variable rides verbatim — the expansion happens at spawn"
    );

    let response = described(vec![("idle", true, "default", vec![bare])], Vec::new());
    assert_eq!(
        response.processes[0].command.as_deref(),
        Some("top"),
        "no args, no trailing space"
    );
}

/// The catalog walks in the resolved map's own order (name-sorted) —
/// insertion order never decides the payload — and an empty catalog
/// describes nothing.
#[test]
fn the_payload_walks_the_catalogs_name_order_and_the_empty_catalog_speaks_nothing() {
    let web = instruction("web", "default");
    let api = instruction("api", "default");
    let response = described(
        vec![
            ("web", true, "default", vec![web]),
            ("api", true, "default", vec![api]),
        ],
        Vec::new(),
    );
    let names: Vec<_> = response.processes.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["api", "web"], "the name-sorted walk");

    let response = described(Vec::new(), Vec::new());
    assert!(
        response.processes.is_empty(),
        "an empty catalog describes nothing"
    );
}
