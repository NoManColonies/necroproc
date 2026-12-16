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
        None,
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
        None,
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
        Some(Path::new("/proc/cwd")),
        None,
    )
    .expect("the hook builds");
    assert_eq!(built.cwd.as_deref(), Some(Path::new("/repo/sibling")));
    assert_eq!(built.args, vec!["/repo/sibling"]);
    assert_eq!(
        built.env.get("PWD").map(String::as_str),
        Some("/repo/sibling")
    );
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
