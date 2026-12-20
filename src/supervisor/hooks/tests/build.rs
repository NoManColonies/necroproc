use super::*;

#[test]
fn the_bequest_parser_speaks_both_env_line_forms() {
    let stdout = "PLAIN=1\nexport EXPORTED=2\nexport QUOTED=\"a b\"\n\
                      SINGLE='lit # eral'\nLAST=with space # a comment\n\n";
    let (pairs, junk) = parse_bequest(stdout);
    assert_eq!(
        pairs,
        vec![
            ("PLAIN".to_string(), "1".to_string()),
            ("EXPORTED".to_string(), "2".to_string()),
            ("QUOTED".to_string(), "a b".to_string()),
            ("SINGLE".to_string(), "lit # eral".to_string()),
            ("LAST".to_string(), "with space".to_string()),
        ],
        "both forms parse; the value grammar is the env files'"
    );
    assert!(junk.is_empty(), "nothing here is junk: {junk:?}");
}

#[test]
fn junk_lines_come_back_named_and_nothing_else_is_lost() {
    let (pairs, junk) = parse_bequest("GOOD=1\nthis is junk\n===\nALSO=2\n");
    assert_eq!(
        pairs,
        vec![
            ("GOOD".to_string(), "1".to_string()),
            ("ALSO".to_string(), "2".to_string()),
        ],
        "the lines that parse apply"
    );
    assert_eq!(
        junk,
        vec!["this is junk".to_string(), "===".to_string()],
        "junk is named for the warn-and-skip, never a refusal"
    );
}

#[test]
fn the_bequest_diffs_against_what_was_actually_sent() {
    let mut sent = BTreeMap::new();
    sent.insert("KNOWN".to_string(), "1".to_string());
    sent.insert("STALE".to_string(), "old".to_string());
    let pairs = vec![
        ("KNOWN".to_string(), "1".to_string()),   // same — no delta
        ("STALE".to_string(), "new".to_string()), // changed — delta
        ("NEW".to_string(), "x".to_string()),     // new — delta
    ];
    let deltas = bequest_deltas(pairs, &sent);
    assert_eq!(
        deltas,
        BTreeMap::from([
            ("STALE".to_string(), "new".to_string()),
            ("NEW".to_string(), "x".to_string()),
        ]),
        "only the deltas bequeath"
    );
}

#[test]
fn the_hook_env_layers_under_the_base_rule_map_wins() {
    let dir = std::env::temp_dir().join(format!("necro10-hookenv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("hook.env"), "FROM_FILE=file\nSHARED=file\n")
        .expect("write the hook env file");
    let mut hook = make_hook("/bin/echo", &[]);
    hook.env_files = vec![crate::config::EnvFile::Path(dir.join("hook.env"))];
    hook.env.set("FROM_MAP", "map");
    hook.env.set("SHARED", "map");

    let mut base = daemon(&[("NECRO10_DAEMON", "d"), ("SHARED", "process")]);
    base.insert("FROM_PROC_FILE".to_string(), "proc-file".to_string());
    let mut deltas = BTreeMap::new();
    deltas.insert("BEQUEATHED".to_string(), "yes".to_string());

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 3,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        &dir,
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");

    // The layer stack: daemon ⊕ process ⊕ deltas ⊕ hook file ⊕
    // hook map — MAP WINS over the file, the file over the process
    // base, the deltas ride through, and the context vars join
    // topmost.
    assert_eq!(
        built.env.get("NECRO10_DAEMON").map(String::as_str),
        Some("d")
    );
    assert_eq!(
        built.env.get("FROM_PROC_FILE").map(String::as_str),
        Some("proc-file")
    );
    assert_eq!(built.env.get("BEQUEATHED").map(String::as_str), Some("yes"));
    assert_eq!(built.env.get("FROM_FILE").map(String::as_str), Some("file"));
    assert_eq!(built.env.get("FROM_MAP").map(String::as_str), Some("map"));
    assert_eq!(
        built.env.get("SHARED").map(String::as_str),
        Some("map"),
        "the hook's own map wins over its own file"
    );
    assert_eq!(
        built.env.get("NECROPROC_PROCESS").map(String::as_str),
        Some("hooked")
    );
    assert_eq!(
        built.env.get("NECROPROC_ATTEMPT").map(String::as_str),
        Some("3")
    );
    // Absent hook cwd → the process's resolved cwd.
    assert_eq!(built.cwd.as_deref(), Some(Path::new("/proc/cwd")));

    // The hook's own cwd (expandable + anchored) wins when present.
    let mut hook = make_hook("/bin/echo", &[]);
    hook.cwd = Some(PathBuf::from("$NECRO10_DAEMON/relative"));
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        &dir,
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    assert_eq!(
        built.cwd.as_deref(),
        Some(Path::new(&dir).join("d/relative").as_path()),
        "the hook cwd expands against the hook's agg, then anchors"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_hook_expansion_base_is_the_full_spawn_agg() {
    // THE LAW: a hook is any other instruction — its fields
    // expand against the FULL layered agg (daemon ⊕ process ⊕
    // preset), exactly the map the main command's launcher fields
    // expanded against. A hook arg referencing a PRESET-env var
    // resolves; the delivered execution env carries all of it.
    let hook = make_hook("/bin/echo", &["$NECRO10_WHO-$NECRO10_PRESET"]);
    let mut plan = plan_with(&[("NECRO10_WHO", "process")], None);
    plan.preset_env
        .insert("NECRO10_PRESET".to_string(), "preset".to_string());
    plan.preset_file
        .insert("NECRO10_FROM_PRESET_FILE".to_string(), "filed".to_string());
    let base = daemon(&[]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &(base
            .iter()
            .chain(plan.process_env.iter())
            .chain(plan.preset_env.iter())
            .chain(plan.preset_file.iter())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()),
        &BTreeMap::new(),
        &std::env::temp_dir(),
        None,
    )
    .expect("the hook builds");
    assert_eq!(
        built.args,
        vec!["process-preset"],
        "the process AND preset layers feed the hook's fields — \
             one expansion process for every instruction"
    );
    assert_eq!(
        built
            .env
            .get("NECRO10_FROM_PRESET_FILE")
            .map(String::as_str),
        Some("filed"),
        "the preset file layer stands beneath the hook too"
    );
}

#[test]
fn build_hook_updates_pwd_to_the_hook_effective_cwd() {
    let mut hook = make_hook("/bin/echo", &["$PWD"]);
    hook.cwd = Some(PathBuf::from("../sibling"));
    let base = daemon(&[("PWD", "/old")]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &BTreeMap::new(),
        Path::new("/repo/sub"),
        Some(Path::new("/old")),
    )
    .expect("the hook builds");
    // THE HOOK'S RELATIVE CWD ANCHORS AT THE INHERITED `PWD` (121's
    // Strike 10): `../sibling` resolves against `/old` — the base's,
    // the process's effective directory — and the config dir
    // (`/repo/sub`) is never consulted for it.
    assert_eq!(built.cwd.as_deref(), Some(Path::new("/sibling")));
    assert_eq!(built.args, vec!["/sibling"]);
    assert_eq!(built.env.get("PWD").map(String::as_str), Some("/sibling"));
}

#[test]
fn a_hooks_list_loads_in_order_beneath_its_map() {
    // THE HOOK'S LIST LAW: the hook's env_files load IN ORDER beneath
    // the base and the deltas, the map joining last (map wins) — the
    // later file's value stands over the earlier's for one key.
    let dir = std::env::temp_dir().join(format!("necro119-hooklist-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(
        dir.join("one.env"),
        "SHARED=from-one
ONLY_ONE=first
",
    )
    .expect("write the first file");
    std::fs::write(
        dir.join("two.env"),
        "SHARED=from-two
ONLY_TWO=second
",
    )
    .expect("write the second file");
    let mut hook = make_hook("/bin/echo", &[]);
    hook.env_files = vec![
        crate::config::EnvFile::Path(dir.join("one.env")),
        crate::config::EnvFile::Path(dir.join("two.env")),
    ];
    hook.env.set("FROM_MAP", "map");
    hook.env.set("SHARED", "map");

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[("NECRO119_DAEMON", "d")]),
        &BTreeMap::new(),
        &dir,
        None,
    )
    .expect("the hook builds");

    assert_eq!(
        built.env.get("ONLY_ONE").map(String::as_str),
        Some("first"),
        "the earlier file's own key landed"
    );
    assert_eq!(
        built.env.get("ONLY_TWO").map(String::as_str),
        Some("second"),
        "the later file's own key landed"
    );
    assert_eq!(
        built.env.get("SHARED").map(String::as_str),
        Some("map"),
        "the map joins last — it wins over both files, the later file over the earlier"
    );
}

#[test]
fn law_two_the_hook_walk_in_order() {
    // LAW 2'S HOOK LAYER (120, Delta 4): the hook's declared `cwd`
    // resolves FIRST — against the base ⊕ the deltas ⊕ the context
    // vars, never against the hook's own layers — rewriting `PWD`, so
    // the hook's RELATIVE env file anchors under it and a `$PWD`
    // value in it reads the HOOK's directory; then the file, then the
    // map, then cmd/args.
    let dir = std::env::temp_dir().join(format!("necro120-hooklaw-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("hooks")).expect("create the hook dir");
    std::fs::write(dir.join("hooks/own.env"), "HERE=$PWD\n").expect("write the hook env file");

    // ARM 1 — the declared cwd opens the layer.
    let mut hook = make_hook("/bin/echo", &["$PWD"]);
    hook.cwd = Some(PathBuf::from("./hooks"));
    hook.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./own.env"))];
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[]),
        &BTreeMap::new(),
        &dir,
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    let hooks_dir = dir.join("hooks");
    assert_eq!(built.cwd.as_deref(), Some(hooks_dir.as_path()));
    assert_eq!(
        built.env.get("HERE").map(String::as_str),
        Some(hooks_dir.to_string_lossy().as_ref()),
        "the file's `$PWD` read the HOOK's directory"
    );
    assert_eq!(built.args, vec![hooks_dir.to_string_lossy().as_ref()]);

    // ARM 2 — the cutoff: a `cwd` naming a variable only the hook's
    // OWN file defines refuses at the step, the variable named.
    let mut hook = make_hook("/bin/echo", &[]);
    hook.cwd = Some(PathBuf::from("$ONLY_IN_OWN_FILE/work"));
    hook.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./own.env"))];
    let err = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[]),
        &BTreeMap::new(),
        &dir,
        Some(Path::new("/proc/cwd")),
    )
    .unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "ONLY_IN_OWN_FILE");
        }
        other => panic!("the hook's own-file feeder refuses at the step: {other:?}"),
    }

    // ARM 3 — rule 7, untouched: a hook WITHOUT a cwd runs in the
    // process's resolved cwd, and its `$PWD` reads the same.
    let hook = make_hook("/bin/echo", &["$PWD"]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[("PWD", "/proc/cwd")]),
        &BTreeMap::new(),
        &dir,
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    assert_eq!(built.cwd.as_deref(), Some(Path::new("/proc/cwd")));
    assert_eq!(built.args, vec!["/proc/cwd"], "the inherited `PWD` stands");
    assert_eq!(built.env.get("PWD").map(String::as_str), Some("/proc/cwd"));

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn a_hook_without_cwd_runs_where_pwd_says() {
    // RULE 4'S HOOK ARM (121): a hook WITHOUT a `cwd` runs where the
    // chain's `PWD` points — the process's EFFECTIVE directory (the
    // base's `PWD`), whatever the daemon's own directory is; and a
    // process that itself declared none runs at the config dir, the
    // hook following.
    let dir = std::env::temp_dir().join(format!("necro121-hookpwd-{}", std::process::id()));
    let app = dir.join("app");
    std::fs::create_dir_all(&app).expect("create the process's directory");

    // ARM 1 — the process in `<config>/app` (declared cwd resolved at
    // spawn, carried to the hook base as its `PWD`): the hook follows.
    let hook = make_hook("/bin/echo", &["$PWD"]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[("PWD", app.to_string_lossy().as_ref())]),
        &BTreeMap::new(),
        &dir,
        Some(app.as_path()),
    )
    .expect("the hook builds");
    assert_eq!(
        built.cwd.as_deref(),
        Some(app.as_path()),
        "the hook runs where the process's `PWD` points"
    );
    assert_eq!(
        built.env.get("PWD").map(String::as_str),
        Some(app.to_string_lossy().as_ref()),
        "the delivered `PWD` names the hook's own directory"
    );

    // ARM 2 — the process itself declared none: the base's `PWD` is
    // the chain's opening (the config dir); the hook follows it there.
    let hook = make_hook("/bin/echo", &[]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[("PWD", dir.to_string_lossy().as_ref())]),
        &BTreeMap::new(),
        &dir,
        Some(dir.as_path()),
    )
    .expect("the hook builds");
    assert_eq!(
        built.cwd.as_deref(),
        Some(dir.as_path()),
        "the cwd-less process's hook runs at the config dir"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn a_hooks_relative_cwd_anchors_at_the_inherited_pwd() {
    // STRIKE 10'S HOOK ARM (121): a hook's RELATIVE declared `cwd`
    // anchors against the `PWD` it inherits — the process's effective
    // directory — never the config dir: the process in
    // `<config>/app`, the hook's `cwd: ./sub`, lands `<config>/app/sub`.
    let dir = std::env::temp_dir().join(format!("necro121-hookrel-{}", std::process::id()));
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("sub")).expect("create the app and its sub");

    let mut hook = make_hook("/bin/echo", &[]);
    hook.cwd = Some(PathBuf::from("./sub"));
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &daemon(&[("PWD", app.to_string_lossy().as_ref())]),
        &BTreeMap::new(),
        &dir,
        Some(app.as_path()),
    )
    .expect("the hook builds");
    assert_eq!(
        built.cwd.as_deref(),
        Some(app.join("sub").as_path()),
        "the hook's relative cwd anchored at the inherited `PWD`"
    );
    assert_eq!(
        built.env.get("PWD").map(String::as_str),
        Some(app.join("sub").to_string_lossy().as_ref()),
        "the delivered `PWD` follows the hook's own resolution"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOOK'S OWN GATE (134): the hook's `env_whitelist` retains the
/// hook's delivered env at the build's end — the base, the deltas so
/// far, the hook's own layers, the context vars, the `PWD` last word
/// — against THIS hook's compiled set alone; absent is everything,
/// exactly yesterday's map. A hook under a list loses
/// `NECROPROC_*` unless it names them — its `args` still expanded
/// against the whole agg above.
#[test]
fn a_hooks_own_list_retains_its_env_at_the_build_s_end() {
    let mut hook = make_hook("/bin/echo", &[]);
    hook.env_whitelist =
        yaml_serde::from_str("[HOOK_.*, NECROPROC_PROCESS]").expect("the list parses");
    let mut base = daemon(&[("STRAY", "dropped"), ("HOOK_BASE", "kept")]);
    base.insert(String::from("NECROPROC_PROCESS"), String::from("hooked"));
    let mut deltas = BTreeMap::new();
    deltas.insert("DELTA_STRAY".to_string(), "dropped".to_string());
    deltas.insert("HOOK_DELTA".to_string(), "kept".to_string());

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");

    // THE RETAIN: the named families stand — the base's, the deltas'
    // — every other dropped; the context var stands ONLY because the
    // list names it.
    assert_eq!(
        built.env.get("HOOK_BASE").map(String::as_str),
        Some("kept"),
        "the base's named name stands"
    );
    assert_eq!(
        built.env.get("HOOK_DELTA").map(String::as_str),
        Some("kept"),
        "the deltas' named name stands"
    );
    assert_eq!(
        built.env.get("NECROPROC_PROCESS").map(String::as_str),
        Some("hooked"),
        "the context var stands — the list names it"
    );
    assert!(
        !built.env.contains_key("STRAY") && !built.env.contains_key("DELTA_STRAY"),
        "the unnamed fall: {built:?}"
    );
    assert!(
        !built.env.contains_key("NECROPROC_ATTEMPT"),
        "the unnamed context var falls too: {built:?}"
    );
    // THE LAST WORD: `PWD` is under the list like any name.
    assert!(
        !built.env.contains_key("PWD"),
        "an unnamed `PWD` falls with the rest: {built:?}"
    );

    // ABSENT IS EVERYTHING: the same hook without the field builds
    // yesterday's map.
    let bare = make_hook("/bin/echo", &[]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &bare,
        &base,
        &deltas,
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    assert!(
        built.env.contains_key("STRAY")
            && built.env.contains_key("DELTA_STRAY")
            && built.env.contains_key("NECROPROC_ATTEMPT"),
        "no list, no gate: {built:?}"
    );
}

/// THE HOOK'S OWN MAP RIDES PAST ITS LIST (134, amended): a name the
/// hook's `env` map declares arrives whatever the list says — while
/// the base's names (the process's maps among them, riding the agg)
/// stay under the list, and the deltas so far with them.
#[test]
fn the_hook_s_own_env_map_rides_past_its_list() {
    let mut hook = make_hook("/bin/echo", &[]);
    hook.env = crate::config::EnvMap::from([("OWN_GIFT", "hook-map")]);
    hook.env_whitelist = yaml_serde::from_str("[HOOK_.*]").expect("the list parses");
    let base = daemon(&[("STRAY", "dropped"), ("HOOK_BASE", "kept")]);
    let mut deltas = BTreeMap::new();
    deltas.insert("DELTA_STRAY".to_string(), "dropped".to_string());

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");

    // THE MAP'S GIFT ARRIVES: `OWN_GIFT` matches no pattern — the
    // hook's own map declared it, the gate sits between the files
    // and the map.
    assert_eq!(
        built.env.get("OWN_GIFT").map(String::as_str),
        Some("hook-map"),
        "the hook's own map rides past its list: {built:?}"
    );
    // THE BASE STAYS UNDER THE LIST: the admitted family stands, the
    // unnamed base name and the unnamed delta fall.
    assert_eq!(
        built.env.get("HOOK_BASE").map(String::as_str),
        Some("kept"),
        "the base's named name stands"
    );
    assert!(
        !built.env.contains_key("STRAY") && !built.env.contains_key("DELTA_STRAY"),
        "the base and the deltas are still under the list: {built:?}"
    );
    // THE LAST WORD: `PWD` is under the list like any name.
    assert!(
        !built.env.contains_key("PWD"),
        "an unnamed `PWD` falls with the rest: {built:?}"
    );
}

/// THE ARGS STILL EXPAND AGAINST THE WHOLE AGG: the gate is a
/// delivery fact, never an expansion one — a hook whose `args`
/// reference a name its own list drops still receives the expanded
/// string.
#[test]
fn the_gate_never_touches_the_hook_s_own_expansions() {
    let mut hook = make_hook("/bin/echo", &["value=$STRAY"]);
    hook.env_whitelist = yaml_serde::from_str("[KEPT]").expect("the list parses");
    let base = daemon(&[("STRAY", "from-base"), ("KEPT", "1")]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &BTreeMap::new(),
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    assert_eq!(
        built.args,
        vec![String::from("value=from-base")],
        "the expansion read the whole agg — the gate never touched it"
    );
    assert!(
        !built.env.contains_key("STRAY"),
        "the delivered env is still gated: {built:?}"
    );
}

/// THE HOOK'S OWN CUT (135): the hook's `strip_env_prefixes` rebuild
/// the hook's delivered env at the build's end, right behind its
/// gate — THE CUT SITS BETWEEN THE FILES AND THE MAP (ruled): the
/// hook's OWN `env` map's names stand WHOLE whatever the list says,
/// while the hook's own FILE's names take the cut; unlisted names
/// stand (`TERM`, `PWD`, the context vars among them); absent is
/// yesterday's map byte-for-byte.
#[test]
fn the_hook_s_own_list_cuts_its_env_at_the_build_s_end() {
    let dir = std::env::temp_dir().join(format!("necro135-hookstrip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("hook.env"), "HOOK_FILE=file-loaded\n")
        .expect("write the temp hook env file");
    let mut hook = make_hook("/bin/echo", &[]);
    hook.env = crate::config::EnvMap::from([("HOOK_MARK", "found")]);
    hook.env_files = vec![crate::config::EnvFile::Path(dir.join("hook.env"))];
    hook.strip_env_prefixes = vec![String::from("HOOK_")];
    let base = daemon(&[("STRAY", "dropped"), ("OTHER_BASE", "kept")]);
    let mut deltas = BTreeMap::new();
    deltas.insert("HOOK_DELTA".to_string(), "kept".to_string());

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");

    // THE HOOK'S OWN MAP RIDES PAST ITS OWN CUT (ruled): the map's
    // `HOOK_MARK` arrives WHOLE — the list inert on it.
    assert_eq!(
        built.env.get("HOOK_MARK").map(String::as_str),
        Some("found"),
        "the hook's own map rode past its own cut: {built:?}"
    );
    // THE HOOK'S OWN FILE IS UNDER THE CUT: `HOOK_FILE` arrives
    // `FILE`.
    assert_eq!(
        built.env.get("FILE").map(String::as_str),
        Some("file-loaded"),
        "the file's listed name arrived cut: {built:?}"
    );
    assert!(
        !built.env.contains_key("HOOK_FILE"),
        "the file's original is gone: {built:?}"
    );
    // THE DELTAS SO FAR STAND (ruled: the bequest is never cut): the
    // delta an earlier hook bequeathed arrives whole whatever this
    // list says.
    assert_eq!(
        built.env.get("HOOK_DELTA").map(String::as_str),
        Some("kept"),
        "the bequeathed delta stood uncut: {built:?}"
    );
    // THE UNLISTED STAND: the base's names, the context vars, `PWD`.
    assert_eq!(
        built.env.get("OTHER_BASE").map(String::as_str),
        Some("kept"),
        "the unlisted base name stands"
    );
    assert_eq!(
        built.env.get("PWD").map(String::as_str),
        Some("/proc/cwd"),
        "the unlisted `PWD` stands"
    );
    assert_eq!(
        built.env.get("NECROPROC_PROCESS").map(String::as_str),
        Some("hooked"),
        "the unlisted context var stands"
    );

    // ABSENT IS YESTERDAY'S MAP: the same hook with the same own
    // layers, the list gone.
    let mut bare = make_hook("/bin/echo", &[]);
    bare.env = crate::config::EnvMap::from([("HOOK_MARK", "found")]);
    bare.env_files = vec![crate::config::EnvFile::Path(dir.join("hook.env"))];
    bare_env_assertions(
        &build_hook(
            &HookFacts {
                name: &ProcessName::new("hooked"),
                attempt: 1,
                death_reason: None,
            },
            &bare,
            &base,
            &deltas,
            Path::new("/tmp"),
            Some(Path::new("/proc/cwd")),
        )
        .expect("the hook builds"),
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The bare hook's map keeps every original name — the no-list law's
/// assertions, shared by the strip pin above.
fn bare_env_assertions(built: &BuiltHook) {
    assert!(
        built.env.contains_key("HOOK_DELTA")
            && built.env.contains_key("OTHER_BASE")
            && built.env.contains_key("PWD")
            && built.env.contains_key("HOOK_FILE")
            && built.env.contains_key("HOOK_MARK"),
        "no list, no cut: {built:?}"
    );
}

/// THE DELTAS SO FAR STAND AT THE HOOK'S CUT (ruled: the bequest is
/// never cut): a delta an earlier hook bequeathed arrives whole
/// whatever this hook's list says — the base's listed name beside it
/// takes its cut.
#[test]
fn the_deltas_so_far_stand_at_the_hook_s_cut() {
    let mut hook = make_hook("/bin/echo", &[]);
    hook.strip_env_prefixes = vec![String::from("APP_")];
    let base = daemon(&[("APP_BASE", "layered")]);
    let mut deltas = BTreeMap::new();
    deltas.insert("APP_DELTA".to_string(), "bequeathed".to_string());

    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &deltas,
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");

    assert_eq!(
        built.env.get("APP_DELTA").map(String::as_str),
        Some("bequeathed"),
        "the bequeathed name stood uncut: {built:?}"
    );
    assert_eq!(
        built.env.get("BASE").map(String::as_str),
        Some("layered"),
        "the base's listed name cut: {built:?}"
    );
    assert!(
        !built.env.contains_key("APP_BASE"),
        "the base's original is gone: {built:?}"
    );
}

/// THE CUT NEVER TOUCHES THE HOOK'S OWN EXPANSIONS: a delivery fact,
/// never an expansion one — a hook whose `args` reference a name its
/// own list cuts still receives the expanded string, and the
/// delivered env carries the remainder.
#[test]
fn the_cut_never_touches_the_hook_s_own_expansions() {
    let mut hook = make_hook("/bin/echo", &["value=$APP_ONE"]);
    hook.strip_env_prefixes = vec![String::from("APP_")];
    let base = daemon(&[("APP_ONE", "from-base")]);
    let built = build_hook(
        &HookFacts {
            name: &ProcessName::new("hooked"),
            attempt: 1,
            death_reason: None,
        },
        &hook,
        &base,
        &BTreeMap::new(),
        Path::new("/tmp"),
        Some(Path::new("/proc/cwd")),
    )
    .expect("the hook builds");
    assert_eq!(
        built.args,
        vec![String::from("value=from-base")],
        "the expansion read the ORIGINAL name — the cut never touched it"
    );
    assert_eq!(
        built.env.get("ONE").map(String::as_str),
        Some("from-base"),
        "the delivered env carries the remainder: {built:?}"
    );
    assert!(
        !built.env.contains_key("APP_ONE"),
        "the original is gone: {built:?}"
    );
}
