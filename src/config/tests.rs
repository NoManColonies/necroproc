//! The config module's tests: the search order, the boot pipeline's
//! verdicts and its deprecations, the round trip — the parent file's
//! child topic (the file law).

use super::*;

#[test]
fn field_aliases_read_either_spelling_write_only_the_canonical_key_and_reject_both() {
    fn check<T: serde::de::DeserializeOwned + serde::Serialize + std::fmt::Debug>(
        base: &str,
        old: &str,
        new: &str,
    ) {
        let read = |fields: &str| yaml_serde::from_str::<T>(&format!("{base}\n{fields}"));
        let write = |fields: &str| serde_json::to_value(read(fields).unwrap()).unwrap();
        let legacy = format!("{old}: [APP_.*]");
        let current = format!("{new}: [APP_.*]");
        let result = write(&legacy);
        assert_eq!(result, write(&current));
        assert_eq!(result[new], serde_json::json!(["APP_.*"]));
        assert!(result.get(old).is_none());
        for fields in [
            format!("{legacy}\n{current}"),
            format!("{current}\n{legacy}"),
        ] {
            let error = read(&fields).unwrap_err().to_string();
            assert!(
                error.contains(&format!("duplicate field `{new}`")),
                "{error}"
            );
        }
        if new == "env_whitelist" {
            assert!(write("").get(new).is_none());
            for key in [old, new] {
                assert_eq!(write(&format!("{key}: null")), write(""));
                assert_eq!(write(&format!("{key}: []"))[new], serde_json::json!([]));
                let error = read(&format!("{key}: ['foo(']")).unwrap_err().to_string();
                assert!(
                    error.contains("invalid `env_whitelist` pattern `foo(`"),
                    "{error}"
                );
            }
        }
    }

    let named = "name: app\ncmd: /bin/true";
    check::<Process>(named, "watchs", "watches");
    check::<Preset>(named, "watchs", "watches");
    check::<Process>(named, "env_filters", "env_whitelist");
    check::<Preset>(named, "env_filters", "env_whitelist");
    check::<crate::entity::HookScript>("cmd: /bin/true", "env_filters", "env_whitelist");
    check::<crate::entity::LifecycleHook>("cmd: /bin/true", "env_filters", "env_whitelist");
}

#[test]
fn field_aliases_are_local_to_their_mapping() {
    let process: Process = yaml_serde::from_str(
        r#"
name: app
watchs: [shared.conf]
env_whitelist: [SHARED]
env: {watchs: literal, env_filters: untouched}
presets:
  - name: dev
    cmd: /bin/true
    watches: [dev.conf]
    env_filters: [DEV]
    pre_spawn: [{cmd: /bin/true, env_whitelist: [BEFORE]}]
    on_restart: [{cmd: /bin/true, env_filters: [RESTART]}]
"#,
    )
    .unwrap();
    let written = serde_json::to_value(process).unwrap();
    assert_eq!(written["env"]["watchs"], "literal");
    assert_eq!(written["env"]["env_filters"], "untouched");
    assert_eq!(written["watches"][0], "shared.conf");
    assert_eq!(written["env_whitelist"][0], "SHARED");
    let dev = &written["presets"][0];
    assert_eq!(dev["watches"][0], "dev.conf");
    assert_eq!(dev["env_whitelist"][0], "DEV");
    assert_eq!(dev["pre_spawn"][0]["env_whitelist"][0], "BEFORE");
    assert_eq!(dev["on_restart"][0]["env_whitelist"][0], "RESTART");
}

/// THE PRECEDENCE PIN — the search order is the layer law flag >
/// env > file: an explicit `--config` beats `NECROPROC_CONFIG`,
/// the env beats the file search, and the empty string reads as
/// unset (the file search answers, exactly as when the var never
/// existed). The env value rides in as a parameter — the process
/// env is never touched, so parallel tests stay honest.
#[test]
fn the_config_search_order_is_flag_then_env_then_the_file_defaults() {
    let env = std::ffi::OsStr::new("/env/pointed.yaml");
    assert_eq!(
        resolve_layered(Some(Path::new("/flag/set.yaml")), Some(env)),
        PathBuf::from("/flag/set.yaml"),
        "the flag beats the env"
    );
    assert_eq!(
        resolve_layered(None, Some(env)),
        PathBuf::from("/env/pointed.yaml"),
        "the env beats the file search"
    );
    assert_eq!(
        resolve_layered(None, Some(std::ffi::OsStr::new(""))),
        resolve_layered(None, None),
        "an empty env is unset — the file search answers"
    );
}

/// The config example, essentially verbatim.
const EXAMPLE: &str = r#"
server:
  socket: ~/.necroproc/daemon.sock
  rows: 24
  cols: 80
  scrollback_capacity: 2MiB

processes:
  # Shorthand: no explicit presets => implicit "default" preset.
  - name: redis
    cmd: redis-server
    env_file: ./common.env
    env: { REDIS_ARGS: "--save 60 1000" }

  - name: api
    default_pin_preset: production
    default_dep_preset: debug
    env_file: ./api.env
    presets:
      - name: production
        cmd: node
        args: [server.js]
        cwd: ./apps/api
        env_file: ./apps/api/prod.env
        env: { PORT: "6666" }
        depends_on: [postgres, redis]
        stop_timeout: 5
        check:
          log:
            pattern: "listening on"
      - name: debug
        cmd: node
        args: [server.js, --verbose]
        depends_on: [postgres, redis]
"#;

#[test]
fn parses_the_shape_from_the_plan() {
    let config: Config = yaml_serde::from_str(EXAMPLE).expect("the plan's example must parse");

    let server = config.server.expect("a [server] section");
    assert_eq!(
        server.socket.as_deref(),
        Some(Path::new("~/.necroproc/daemon.sock"))
    );
    assert_eq!(server.rows, Some(24));
    assert_eq!(server.cols, Some(80));
    assert_eq!(server.scrollback_capacity, Some(2 * 1024 * 1024));
    assert_eq!(
        server.scrollback, None,
        "the old key is a tombstone — the example no longer speaks it"
    );

    let [redis, api] = config.processes.as_slice() else {
        panic!("expected exactly two processes");
    };
    assert_eq!(redis.name, "redis");
    assert_eq!(redis.cmd.as_deref(), Some("redis-server"));
    assert_eq!(
        redis.env.get("REDIS_ARGS").map(String::as_str),
        Some("--save 60 1000")
    );

    assert_eq!(api.name, "api");
    assert_eq!(api.default_pin_preset.as_deref(), Some("production"));
    assert_eq!(api.default_dep_preset.as_deref(), Some("debug"));
    assert_eq!(api.cmd, None, "api uses explicit presets, no shorthand");

    let [production, debug] = api.presets.as_slice() else {
        panic!("expected exactly two presets");
    };
    assert_eq!(production.cwd.as_deref(), Some(Path::new("./apps/api")));
    assert_eq!(production.env.get("PORT").map(String::as_str), Some("6666"));
    assert_eq!(production.depends_on, ["postgres", "redis"]);
    assert_eq!(
        production.stop_timeout,
        Some(Duration::from_secs(5)),
        "the bare number is SECONDS — the non-breaking form"
    );
    assert_eq!(debug.args, ["server.js", "--verbose"]);
    assert_eq!(debug.stop_timeout, None, "unset stop_timeout stays unset");
    // The check union: the preset's readiness check parses into
    // its method key; the variant without one stays None.
    assert_eq!(
        production.check,
        Some(crate::entity::Check::Log {
            pattern: "listening on".to_string(),
            timeout: None,
        }),
        "the log watch is the union's first variant"
    );
    assert_eq!(debug.check, None, "the implicit default: alive is ready");
}

/// The prose fields parse on both routes — preset-level beside
/// explicit presets, process-level on the shorthand route — and ride
/// VERBATIM (markdown intact, no escaping, no trimming).
#[test]
fn the_prose_fields_parse_on_both_routes() {
    let yaml = r#"
processes:
  - name: api
    presets:
      - name: staging
        cmd: kubectl
        summary: The **staging** variant.
        description: First line.
          Second line.
  - name: redis
    cmd: redis-server
    summary: Short summary of the process.
    description: Longer description.
"#;
    let config: Config = yaml_serde::from_str(yaml).expect("the prose fields parse");
    let [api, redis] = config.processes.as_slice() else {
        panic!("expected exactly two processes");
    };
    let [staging] = api.presets.as_slice() else {
        panic!("expected exactly one preset");
    };
    assert_eq!(
        staging.summary.as_deref(),
        Some("The **staging** variant."),
        "the preset's summary lands verbatim (markdown intact)"
    );
    assert_eq!(
        staging.description.as_deref(),
        Some("First line. Second line."),
        "the preset's description folds the YAML flow — verbatim words"
    );
    assert_eq!(
        redis.summary.as_deref(),
        Some("Short summary of the process."),
        "the shorthand route lands the process-level pair"
    );
    assert_eq!(
        redis.description.as_deref(),
        Some("Longer description."),
        "the shorthand route lands the process-level pair"
    );
}

#[test]
fn a_humanized_stop_timeout_parses_and_emits_humanized() {
    // The vocabulary's BOTH forms on one field: the humanized
    // string parses to the Duration, and the EMISSION is always
    // the humanized form — even for a bare-seconds input (the
    // wire speaks one form; the bare number stays input-only).
    let config: Config =
        yaml_serde::from_str("processes:\n  - name: api\n    cmd: api\n    stop_timeout: \"2m\"\n")
            .expect("the humanized form parses");
    let process = &config.processes[0];
    assert_eq!(process.stop_timeout, Some(Duration::from_secs(120)));

    let config: Config =
        yaml_serde::from_str("processes:\n  - name: api\n    cmd: api\n    stop_timeout: 5\n")
            .expect("the bare form parses");
    assert_eq!(
        serde_json::to_value(&config.processes[0]).expect("the config serializes")["stop_timeout"],
        serde_json::json!("5s"),
        "the emission is the humanized string"
    );
}

#[test]
fn a_hook_timeout_speaks_bare_and_humanized_as_one_value() {
    // The hook's own `timeout` rides the same duration vocabulary:
    // bare seconds and the humanized string parse to ONE value,
    // and the emission is the humanized form either way.
    let bare: Config = yaml_serde::from_str(
        "processes:\n  - name: api\n    cmd: api\n    pre_spawn:\n      - cmd: x\n        timeout: 2\n",
    )
    .expect("the bare form parses");
    let humanized: Config = yaml_serde::from_str(
        "processes:\n  - name: api\n    cmd: api\n    pre_spawn:\n      - cmd: x\n        timeout: \"2s\"\n",
    )
    .expect("the humanized form parses");
    assert_eq!(
        bare.processes[0].pre_spawn[0].timeout, humanized.processes[0].pre_spawn[0].timeout,
        "both forms parse to the same Duration"
    );
    assert_eq!(
        serde_json::to_value(&bare.processes[0].pre_spawn[0]).expect("the hook serializes")["timeout"],
        serde_json::json!("2s"),
        "the emission is the humanized string"
    );
}

#[test]
fn rejects_unknown_fields() {
    let result = yaml_serde::from_str::<Config>("proceses: []");
    assert!(result.is_err(), "typo'd keys must not parse silently");
}

/// The check union is externally tagged: one method key under
/// `check:` — a typo'd METHOD or an unknown field inside the
/// method must refuse, not parse into silence.
#[test]
fn rejects_an_unknown_check_method_or_field() {
    let bad_method = "processes:\n  - name: api\n    cmd: top\n    check:\n      grep: x\n";
    assert!(
        yaml_serde::from_str::<Config>(bad_method).is_err(),
        "no such method key"
    );
    let bad_field =
        "processes:\n  - name: api\n    cmd: top\n    check:\n      log:\n        regex: x\n";
    assert!(
        yaml_serde::from_str::<Config>(bad_field).is_err(),
        "the log watch takes a pattern, not a regex"
    );
    // The edge-triggered refusal: `log` is a line said once — a
    // `frequency` on it means nothing, and the payload struct's
    // deny_unknown_fields refuses it (the probe variants join
    // the continuous club; log never does).
    let frequency_on_log = "processes:\n  - name: api\n    cmd: top\n    check:\n      log:\n        pattern: ready\n        frequency: \"1s\"\n";
    assert!(
        yaml_serde::from_str::<Config>(frequency_on_log).is_err(),
        "a frequency on an edge-triggered check is config that means nothing"
    );
    // THE NESTED SURVIVAL PAYLOAD REFUSES, CLEANLY AND FAST: the
    // survival method's payload is the window ITSELF (a scalar —
    // `timeout: "3s"`), not a map; the schema's first cut
    // double-wrapped the arm and nudged authors into
    // `timeout: {timeout: "3s"}` — config that means nothing,
    // refused with the duration expectation named (the parser
    // never hangs — the error is immediate).
    let nested_survival = "processes:\n  - name: api\n    cmd: top\n    check:\n      timeout:\n        timeout: \"3s\"\n";
    let err = yaml_serde::from_str::<Config>(nested_survival)
        .expect_err("the nested survival payload must refuse");
    assert!(
        err.to_string().contains("a duration"),
        "the refusal names the duration expectation: {err}"
    );
}

#[test]
fn rejects_a_process_without_a_name() {
    let result = yaml_serde::from_str::<Config>("processes:\n  - cmd: top\n");
    assert!(result.is_err(), "name is the process identity");
}

#[test]
fn rejects_a_preset_without_a_cmd() {
    let result = yaml_serde::from_str::<Config>(
        "processes:\n  - name: api\n    presets:\n      - name: only\n",
    );
    assert!(result.is_err(), "a preset owns its spawn instruction");
}

#[test]
fn an_empty_config_is_valid() {
    let config: Config = yaml_serde::from_str("{}").expect("an empty config parses");
    assert!(config.server.is_none());
    assert!(config.processes.is_empty());
}

#[test]
fn load_reports_a_missing_file_as_a_read_error() {
    let err = load(Path::new("/nonexistent/necroproc.yaml")).unwrap_err();
    assert!(matches!(err, ConfigError::Read { .. }));
}

#[test]
fn load_round_trips_a_file() {
    let path = std::env::temp_dir().join(format!("necroproc-config-{}.yaml", std::process::id()));
    std::fs::write(&path, EXAMPLE).expect("write the temp config");
    let loaded = load(&path).expect("load the temp config");
    assert_eq!(loaded.config.processes.len(), 2);
    assert_eq!(loaded.dir, path.parent().expect("temp file has a parent"));
    std::fs::remove_file(&path).ok();
}

/// The pre-flight's law, both directions: a bootable file passes,
/// and every catalog fault a boot would die on is the verdict —
/// the same pipeline, the same refusals.
#[test]
fn the_boot_pipeline_passes_a_bootable_file_and_judges_the_faults() {
    let dir = std::env::temp_dir().join(format!("necroproc-bootpipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");

    let good = dir.join("good.yaml");
    std::fs::write(
        &good,
        "server:\n  rows: 24\n  cols: 80\n\nprocesses:\n  - name: web\n    cmd: /bin/true\n    cwd: .\n",
    )
    .expect("write the good config");
    let deprecations = boot_pipeline(&good).expect("a bootable file passes the pipeline");
    assert!(
        deprecations.is_empty(),
        "a clean file carries no sightings: {deprecations:?}"
    );

    let duplicate = dir.join("duplicate.yaml");
    std::fs::write(
        &duplicate,
        "processes:\n  - name: web\n    cmd: /bin/true\n  - name: web\n    cmd: /bin/true\n",
    )
    .expect("write the duplicate catalog");
    let err = boot_pipeline(&duplicate).expect_err("a duplicate name is a boot fault");
    assert!(
        err.to_string().contains("is already defined in"),
        "the verdict names the prior file: {err}"
    );

    let zero = dir.join("zero.yaml");
    std::fs::write(
        &zero,
        "server:\n  rows: 0\n  cols: 80\n\nprocesses:\n  - name: web\n    cmd: /bin/true\n",
    )
    .expect("write the zero geometry");
    let err = boot_pipeline(&zero).expect_err("a zero setting is a boot fault");
    assert!(
        err.to_string().contains("`server.rows` must be at least 1"),
        "the verdict names the setting: {err}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE DEPRECATIONS RIDE THE VERDICT: a deprecated key boots (the
/// registry is a posture, not a refusal) and the pipeline returns
/// the sighting beside the pass — addressed in the config's
/// vocabulary, named exactly.
#[test]
fn the_boot_pipeline_returns_its_deprecations_beside_the_pass() {
    let dir = std::env::temp_dir().join(format!("necroproc-bootdep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let legacy = dir.join("legacy.yaml");
    std::fs::write(
        &legacy,
        r#"server:
  rows: 24
  cols: 80

processes:
  - name: web
    cmd: /bin/true
    cwd: .
    pre_spawn:
      - cmd: /bin/true
        stdout_as_env_bequest: true
"#,
    )
    .expect("write the legacy config");
    let deprecations = boot_pipeline(&legacy).expect("a deprecated key still boots");
    assert_eq!(deprecations.len(), 1, "{deprecations:?}");
    assert_eq!(deprecations[0].address, "process 'web' pre-spawn hook #1");
    assert_eq!(deprecations[0].file, legacy);
    std::fs::remove_dir_all(&dir).ok();
}

/// The seed the summon's never-found verdict teaches is REAL: the
/// one-line `processes: []` file passes the boot pipeline — the
/// message's copy-pasteable instruction boots a daemon, defaults
/// and all (no `[server]` section is the home-anchored default
/// socket, the same one the client probed).
#[test]
fn the_seed_the_summon_teaches_boots() {
    let dir = std::env::temp_dir().join(format!("necroproc-seed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let seed = dir.join("necroproc.yaml");
    std::fs::write(&seed, "processes: []\n").expect("write the seed");
    boot_pipeline(&seed).expect("the taught seed boots");
    std::fs::remove_dir_all(&dir).ok();
}

/// A plain lifecycle hook takes the shared option set only — the stdout
/// voices are the raised walks' property (nothing follows a book-end
/// to pipe to, nothing bequeaths), so a stray stdout key — new or
/// deprecated alias — on either array refuses the config, the key
/// named. `deny_unknown_fields` is the law's carrier.
#[test]
fn a_stdout_voice_on_a_plain_lifecycle_hook_refuses_naming_the_key() {
    for (field, key) in [
        ("before_init", "stdout_piped_to"),
        ("post_cleanup", "stdout_piped_to"),
        ("before_init", "stdout_as_env_bequest"),
        ("post_cleanup", "stdout_as_env_bequest"),
        ("on_restart", "stdout_piped_to"),
        ("on_healthy", "stdout_piped_to"),
        ("on_restart", "stdout_as_env_bequest"),
        ("on_healthy", "stdout_as_env_bequest"),
    ] {
        let bad = format!(
            "processes:\n  - name: api\n    cmd: /bin/true\n    {field}:\n      - cmd: /bin/true\n        {key}: env_bequest\n"
        );
        let err = yaml_serde::from_str::<Config>(&bad)
            .expect_err("a stdout voice has no business on a book-end hook");
        let words = err.to_string();
        assert!(
            words.contains("unknown field"),
            "the refusal names the shape: {words}"
        );
        assert!(
            words.contains(key),
            "the refusal names the offending key `{key}`: {words}"
        );
    }
    // The plain script parses — the shared option set stands.
    let good = "processes:\n  - name: api\n    cmd: /bin/true\n    before_init:\n      - cmd: /bin/true\n        args: [prepare]\n        timeout: 5\n    post_cleanup:\n      - cmd: /bin/true\n";
    yaml_serde::from_str::<Config>(good).expect("a plain book-end hook parses");
}

/// THE QUOTES ARE THE LAW the lint's teaching stands on: a bare `~`
/// is YAML's NULL — the typed parse reads no `cwd`, exactly what the
/// lint judges — while the quoted `"~"` is the tilde STRING and
/// `$HOME` the variable string, both declarations. The parse and the
/// lint read one meaning.
#[test]
fn a_bare_tilde_cwd_is_null_and_a_quoted_one_is_the_tilde() {
    let bare = "processes:\n  - name: api\n    cmd: /bin/true\n    cwd: ~\n";
    let config: Config = yaml_serde::from_str(bare).expect("the bare tilde parses");
    assert!(
        config.processes[0].cwd.is_none(),
        "a bare ~ is null: {:?}",
        config.processes[0].cwd
    );
    let quoted = "processes:\n  - name: api\n    cmd: /bin/true\n    cwd: \"~\"\n";
    let config: Config = yaml_serde::from_str(quoted).expect("the quoted tilde parses");
    assert_eq!(
        config.processes[0].cwd.as_deref(),
        Some(Path::new("~")),
        "the quoted tilde is the string"
    );
    let var = "processes:\n  - name: api\n    cmd: /bin/true\n    cwd: $HOME\n";
    let config: Config = yaml_serde::from_str(var).expect("the var parses");
    assert_eq!(
        config.processes[0].cwd.as_deref(),
        Some(Path::new("$HOME")),
        "the variable rides as written"
    );
}
