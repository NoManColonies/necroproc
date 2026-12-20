use super::*;

#[test]
fn parses_key_value_lines_with_comments_quotes_and_export() {
    let text = "\
# a comment line

PLAIN=1
export EXPORTED=2
QUOTED=\"hello world\"
SINGLE='single # not a comment'
UNQUOTED=raw text # a trailing comment
ESCAPED=\"line\\nbroken\t\"
EQ==inside=
# trailing comment ignored
";
    let map = parse_env_file(text).expect("parses");
    assert_eq!(map.get("PLAIN").map(String::as_str), Some("1"));
    assert_eq!(map.get("EXPORTED").map(String::as_str), Some("2"));
    assert_eq!(map.get("QUOTED").map(String::as_str), Some("hello world"));
    assert_eq!(
        map.get("SINGLE").map(String::as_str),
        Some("single # not a comment")
    );
    assert_eq!(map.get("UNQUOTED").map(String::as_str), Some("raw text"));
    assert_eq!(
        map.get("ESCAPED").map(String::as_str),
        Some("line\nbroken\t")
    );
    assert_eq!(map.get("EQ").map(String::as_str), Some("=inside="));
    assert_eq!(map.iter().count(), 7);
    // DECLARATION ORDER survives: the file's lines walk in order.
    let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "PLAIN", "EXPORTED", "QUOTED", "SINGLE", "UNQUOTED", "ESCAPED", "EQ"
        ]
    );
    // Later duplicates overwrite earlier ones, in place.
    let map = parse_env_file("A=1\nB=2\nA=3\n").expect("parses");
    assert_eq!(map.get("A").map(String::as_str), Some("3"));
    let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["A", "B"], "the overwrite keeps the first position");
}

#[test]
fn a_broken_line_is_an_error_with_the_offending_line() {
    let err = parse_env_file("GOOD=1\n= novalue\n").expect_err("empty key must fail");
    assert_eq!(
        err,
        EnvFileError::Malformed {
            line: 2,
            text: "= novalue".to_string()
        },
        "the 1-based line number names the offender"
    );
    assert_eq!(err.to_string(), "line 2 is not KEY=VALUE: `= novalue`");
    // A keyless line (no `=` at all) fails the same way.
    let err = parse_env_file("JUST_TEXT\n").expect_err("no = must fail");
    assert_eq!(
        err,
        EnvFileError::Malformed {
            line: 1,
            text: "JUST_TEXT".to_string()
        }
    );
}

#[test]
fn values_are_taken_raw_the_substitution_is_not_the_parsers() {
    // THE LAW THIS PARSER EXISTS FOR: dotenvy substituted `$VAR`
    // against the daemon's current env AT PARSE TIME, silently
    // resolving unknown vars to EMPTY STRING. Raw means raw — the
    // sequential expansion gives the values their meaning later.
    let map = parse_env_file("HOME_REF=$HOME/logs\nCHAIN=$BASE/456\nUNKNOWN_REF=$NOPE/x\n")
        .expect("parses");
    assert_eq!(map.get("HOME_REF").map(String::as_str), Some("$HOME/logs"));
    assert_eq!(map.get("CHAIN").map(String::as_str), Some("$BASE/456"));
    assert_eq!(map.get("UNKNOWN_REF").map(String::as_str), Some("$NOPE/x"));
}

#[test]
fn env_map_round_trips_in_declaration_order() {
    // The document order SURVIVES the parse — the sequential
    // expansion's foundation. A BTreeMap here would sort the keys
    // and break the shell-mimic law.
    let text = "APP: \"$APP_DIR/bin\"\nAPP_DIR: /opt\n";
    let map: EnvMap = yaml_serde::from_str(text).expect("the env map parses");
    let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["APP", "APP_DIR"], "declaration order preserved");
    // Later duplicate keys overwrite earlier ones, in place.
    let text = "A: 1\nB: 2\nA: 3\n";
    let map: EnvMap = yaml_serde::from_str(text).expect("parses");
    assert_eq!(map.get("A").map(String::as_str), Some("3"));
    let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["A", "B"], "the overwrite keeps the first position");
    // Serializes back as a plain object.
    let json = serde_json::to_value(&map).expect("serializes");
    assert_eq!(json, serde_json::json!({"A": "3", "B": "2"}));
}

#[test]
fn layers_merge_lowest_to_highest_per_the_plan() {
    // daemon < process_file < process_env < preset_file < preset_env
    let daemon = BTreeMap::from([
        ("A".to_string(), "daemon".to_string()),
        ("B".to_string(), "daemon".to_string()),
        ("C".to_string(), "daemon".to_string()),
        ("D".to_string(), "daemon".to_string()),
        ("E".to_string(), "daemon".to_string()),
    ]);
    let layers = ParsedEnvLayers {
        process_file: BTreeMap::from([
            ("A".to_string(), "process_file".to_string()),
            ("B".to_string(), "process_file".to_string()),
            ("C".to_string(), "process_file".to_string()),
        ]),
        process_env: BTreeMap::from([
            ("B".to_string(), "process_env".to_string()),
            ("C".to_string(), "process_env".to_string()),
            ("D".to_string(), "process_env".to_string()),
        ]),
        preset_file: BTreeMap::from([
            ("C".to_string(), "preset_file".to_string()),
            ("D".to_string(), "preset_file".to_string()),
            ("E".to_string(), "preset_file".to_string()),
        ]),
        preset_env: BTreeMap::from([
            ("E".to_string(), "preset_env".to_string()),
            ("F".to_string(), "preset_env".to_string()),
        ]),
    };

    let env = resolve_env(&layers, &daemon);
    assert_eq!(env.get("A").map(String::as_str), Some("process_file"));
    assert_eq!(env.get("B").map(String::as_str), Some("process_env"));
    assert_eq!(env.get("C").map(String::as_str), Some("preset_file"));
    assert_eq!(env.get("D").map(String::as_str), Some("preset_file"));
    assert_eq!(env.get("E").map(String::as_str), Some("preset_env"));
    assert_eq!(env.get("F").map(String::as_str), Some("preset_env"));
    assert_eq!(env.len(), 6);
}

#[test]
fn empty_layers_pass_the_daemon_env_through_untouched() {
    let daemon = BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]);
    let env = resolve_env(&ParsedEnvLayers::default(), &daemon);
    assert_eq!(env, daemon);
}

// ---- the env_files entry (119) ----

#[test]
fn an_entry_reads_as_a_path_or_a_spec() {
    // THE SHORTCUT FORM: a bare path.
    let entry: EnvFile = yaml_serde::from_str("./one.env").expect("the path form parses");
    assert_eq!(entry.path(), Path::new("./one.env"));
    assert!(!entry.optional(), "the bare path form is required");
    assert_eq!(entry.prefix(), "", "the bare path carries no prefix");

    // THE SPEC FORM: the `{path, optional, prefix}` table.
    let entry: EnvFile =
        yaml_serde::from_str("{path: ./two.env, optional: true}").expect("the spec form parses");
    assert_eq!(entry.path(), Path::new("./two.env"));
    assert!(entry.optional(), "the spec carries the flag");
    assert_eq!(entry.prefix(), "", "`prefix` defaults empty");

    // An entry that is NEITHER — a number, a bool — speaks the
    // reader's own words (the manual reader's expecting; the old
    // untagged enum's generic words are gone with the derive).
    let err = yaml_serde::from_str::<EnvFile>("7").expect_err("a number is no entry");
    assert!(
        err.to_string()
            .contains("expected an env file entry (a path or a {path, optional, prefix} table)"),
        "the reader's own words: {err}"
    );
}

#[test]
fn optional_defaults_false() {
    // The spec form without the flag: required, like the bare path.
    let entry: EnvFile = yaml_serde::from_str("{path: ./three.env}").expect("the spec parses bare");
    assert_eq!(entry.path(), Path::new("./three.env"));
    assert!(!entry.optional(), "`optional` defaults false");
}

#[test]
fn a_prefix_rides_the_spec_form_and_defaults_empty() {
    // THE PREFIX WRITTEN: the key reads, LITERAL — no `$VAR`
    // expansion at the key's seat.
    let entry: EnvFile =
        yaml_serde::from_str("{path: ./p.env, prefix: 'P_$N'}").expect("the prefix parses");
    assert_eq!(
        entry.prefix(),
        "P_$N",
        "the prefix is literal — a key's part, never expanded"
    );
    // THE BARE TABLE without the key: empty — today.
    let entry: EnvFile = yaml_serde::from_str("{path: ./p.env, optional: true}").expect("parses");
    assert_eq!(entry.prefix(), "", "the key absent is empty");
}

#[test]
fn a_typoed_key_refuses_the_parse_naming_the_key() {
    // THE SPEC'S OPEN DOOR CLOSES: an unknown key refuses — the
    // mirror's own `deny_unknown_fields` words, the key named
    // (`optional`'s typos refused with it).
    let err = yaml_serde::from_str::<EnvFile>("{path: ./p.env, prefx: P_}")
        .expect_err("a typo'd key refuses");
    let words = err.to_string();
    assert!(words.contains("unknown field"), "the refusal: {words}");
    assert!(words.contains("prefx"), "the key named: {words}");

    // A table without `path` refuses `missing field`.
    let err = yaml_serde::from_str::<EnvFile>("{optional: true}").expect_err("no path refuses");
    let words = err.to_string();
    assert!(words.contains("missing field"), "the refusal: {words}");
    assert!(words.contains("path"), "the field named: {words}");
}

#[test]
fn one_or_many_reads_a_bare_entry_or_a_list() {
    // A BARE PATH under the field reads as one item — through a
    // Process parse, the field's own deserializer.
    let text = "name: api\ncmd: /bin/true\ncwd: .\nenv_files: ./one.env\n";
    let process: super::super::Process =
        yaml_serde::from_str(text).expect("the bare path reads as one item");
    assert_eq!(process.env_files.len(), 1);
    assert_eq!(process.env_files[0].path(), Path::new("./one.env"));

    // A BARE TABLE reads as one item too — symmetric with the
    // alias (the same visitor), the prefix riding.
    let text = "name: api\ncmd: /bin/true\ncwd: .\nenv_files: {path: ./two.env, optional: true, prefix: P_}\n";
    let process: super::super::Process =
        yaml_serde::from_str(text).expect("the bare table reads as one item");
    assert_eq!(process.env_files.len(), 1);
    assert!(process.env_files[0].optional());
    assert_eq!(process.env_files[0].prefix(), "P_");

    // A SEQUENCE is the list — both shapes co-exist in one list.
    let text = "\
name: api
cmd: /bin/true
cwd: .
env_files:
  - ./one.env
  - path: ./two.env
    optional: true
  - {path: ./three.env, prefix: S_}
";
    let process: super::super::Process = yaml_serde::from_str(text).expect("the list parses");
    assert_eq!(process.env_files.len(), 3);
    assert_eq!(process.env_files[0].path(), Path::new("./one.env"));
    assert!(process.env_files[1].optional());
    assert!(!process.env_files[2].optional());
    assert_eq!(process.env_files[2].prefix(), "S_");
}

#[test]
fn the_alias_folds_into_a_one_item_list() {
    // `env_file: x.env` through a Process parse reads EXACTLY as
    // `env_files: [x.env]` — one REQUIRED entry.
    let text = "\
name: api
cmd: /bin/true
cwd: .
env_file: ./x.env
";
    let process: super::super::Process = yaml_serde::from_str(text).expect("the alias parses");
    assert_eq!(process.env_files.len(), 1, "one item");
    assert_eq!(process.env_files[0].path(), Path::new("./x.env"));
    assert!(
        !process.env_files[0].optional(),
        "the alias is one REQUIRED entry"
    );
}

#[test]
fn the_alias_beside_the_list_refuses_the_parse() {
    // Both keys on one struct refuse — the alias shares its
    // field's slot in the derived reader, so the co-existence is
    // serde's own duplicate-field error, named by the file's
    // parse.
    let text = "\
name: api
cmd: /bin/true
cwd: .
env_file: ./old.env
env_files: [./new.env]
";
    let err =
        yaml_serde::from_str::<super::super::Process>(text).expect_err("the co-existence refuses");
    assert!(
        err.to_string().contains("duplicate field"),
        "serde's own refusal: {err}"
    );
    assert!(
        err.to_string().contains("env_files"),
        "the field named: {err}"
    );
}

#[test]
fn a_missing_file_and_an_unreadable_one_speak_different_kinds() {
    let dir = std::env::temp_dir().join(format!("necro119-kinds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");

    // A MISSING file: `NotFound` — the one kind `optional` excuses.
    let err = read_env_file(&dir.join("ghosts.env")).expect_err("missing file");
    match &err {
        EnvFileError::Io { kind, .. } => {
            assert_eq!(*kind, std::io::ErrorKind::NotFound, "{err:?}");
        }
        other => panic!("a missing file speaks Io: {other:?}"),
    }

    // A DIRECTORY in the file's place: present, but unreadable —
    // its OWN kind, never excused. The Display keeps its word for
    // word.
    let err = read_env_file(&dir).expect_err("a directory is unreadable");
    match &err {
        EnvFileError::Io { kind, .. } => {
            assert_eq!(*kind, std::io::ErrorKind::IsADirectory, "{err:?}");
        }
        other => panic!("a directory speaks Io: {other:?}"),
    }
    assert!(
        err.to_string().starts_with("could not be read:"),
        "the Display word for word: {err}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_gate_reads_as_a_list_and_admits_the_whole_name() {
    // THE WHOLE NAME IS THE MATCH: the written family (`APP_.*`)
    // compiles wrapped `^(?:…)$` — `APP_ONE` admits, `XAPP_ONE`
    // and `APP` alone do not; a written `^`/`$` is harmless (the
    // wrap around it).
    let filters: EnvFilters = yaml_serde::from_str("[APP_.*]").expect("the list parses");
    assert!(filters.admits("APP_ONE"), "the family admits");
    assert!(
        !filters.admits("XAPP_ONE"),
        "the prefix is not a substring match"
    );
    assert!(!filters.admits("APP"), "the family needs the underscore");
    let anchored: EnvFilters =
        yaml_serde::from_str("['^APP_.*$']").expect("the anchored form parses");
    assert!(
        anchored.admits("APP_ONE"),
        "a written ^/$ is harmless — the wrap is around it"
    );
    // THE EXACT NAME: `PATH` admits `PATH` alone — the whole-name
    // law's sharpest form.
    let exact: EnvFilters = yaml_serde::from_str("[PATH]").expect("parses");
    assert!(exact.admits("PATH"));
    assert!(!exact.admits("PATH_EXTRA"));
    assert!(!exact.admits("THE_PATH"));
    // THE EMPTY LIST IS A GATE ADMITTING NOTHING.
    let empty: EnvFilters = yaml_serde::from_str("[]").expect("the empty list parses");
    assert!(!empty.admits("ANYTHING"), "`[]` is nothing");
    // DECLARATION ORDER rides the compiled set.
    let pair: EnvFilters = yaml_serde::from_str("[ONE_.*, TWO_.*]").expect("the pair parses");
    assert!(
        pair.admits("ONE_A") && pair.admits("TWO_B"),
        "either admits"
    );
}

#[test]
fn a_bare_pattern_and_a_broken_one_refuse_the_parse() {
    // A LIST ONLY: a bare pattern (a string, not a list) refuses.
    let err = yaml_serde::from_str::<EnvFilters>("APP_.*").expect_err("a bare pattern refuses");
    let words = err.to_string();
    assert!(
        words.contains("a list of `env_whitelist` patterns"),
        "the expecting voice: {words}"
    );
    // A PATTERN THE ENGINE REFUSES refuses the parse — the
    // pattern and the engine's words after it.
    let err = yaml_serde::from_str::<EnvFilters>("['foo(']").expect_err("a broken pattern refuses");
    let words = err.to_string();
    assert!(words.contains("`foo(`"), "the pattern named: {words}");
    assert!(
        words.contains("regex parse error"),
        "the engine's words ride after: {words}"
    );
}

#[test]
fn the_field_reads_none_empty_and_a_list() {
    // THE FIELD'S THREE FACTS on the real DTO: absent is NO GATE
    // (None), a bare `env_whitelist:` is YAML's null — absent too,
    // `[]` is a gate admitting nothing.
    let bare: crate::config::Process =
        yaml_serde::from_str("name: gated\ncmd: /bin/true\n").expect("parses");
    assert!(bare.env_whitelist.is_none(), "absent is None");
    let nulled: crate::config::Process =
        yaml_serde::from_str("name: gated\ncmd: /bin/true\nenv_whitelist:\n")
            .expect("the bare key parses");
    assert!(nulled.env_whitelist.is_none(), "null is absent");
    let empty: crate::config::Process =
        yaml_serde::from_str("name: gated\ncmd: /bin/true\nenv_whitelist: []\n").expect("parses");
    let filters = empty.env_whitelist.as_ref().expect("`[]` is Some");
    assert!(!filters.admits("ANYTHING"), "`[]` is nothing");
    let listed: crate::config::Process =
        yaml_serde::from_str("name: gated\ncmd: /bin/true\nenv_whitelist: [APP_.*]\n")
            .expect("parses");
    assert!(
        listed
            .env_whitelist
            .as_ref()
            .expect("the list is Some")
            .admits("APP_ONE"),
        "the list compiles as the config reads"
    );
}

#[test]
fn two_compiles_of_one_pattern_are_one_list_and_clone_carries_the_set() {
    // THE EQUALITY IS THE WRITTEN PATTERNS — the diff's truth:
    // two parses of one list are equal (an apply's compare
    // silences), the compiled set their consequence.
    let a: EnvFilters = yaml_serde::from_str("[APP_.*, DB_.*]").expect("parses");
    let b: EnvFilters = yaml_serde::from_str("[APP_.*, DB_.*]").expect("parses");
    assert_eq!(a, b, "two compiles of one pattern are one list");
    // THE CLONE CARRIES THE SET: the instruction's and the birth
    // snapshot's clones admit without recompiling.
    let cloned = a.clone();
    assert_eq!(cloned, a);
    assert!(cloned.admits("APP_ONE") && cloned.admits("DB_X"));
    assert!(!cloned.admits("OTHER"));
    // A DIFFERENT LIST IS A DIFFERENT GATE.
    let other: EnvFilters = yaml_serde::from_str("[APP_.*]").expect("parses");
    assert_ne!(a, other, "the written patterns are the equality");
}

/// THE CUT'S OWN PINS (135) — the pure rename at delivery:
/// `cut_env_prefix` over one name.

#[test]
fn the_longest_listed_prefix_comes_off_once() {
    // THE LONGEST of several matching the beginning — the list's
    // order never matters, no entry shadowed.
    assert_eq!(cut_env_prefix("APP_ONE", &["A", "APP_"]), "ONE");
    assert_eq!(cut_env_prefix("APP_ONE", &["APP_", "A"]), "ONE");
    // THE REMAINDER IS NEVER RE-TESTED: `ABAB` cut once by `AB`
    // arrives `AB`, whatever the remainder still begins with.
    assert_eq!(cut_env_prefix("ABAB", &["AB", "B"]), "AB");
    // AN UNLISTED NAME STANDS.
    assert_eq!(cut_env_prefix("OTHER", &["APP_"]), "OTHER");
}

#[test]
fn a_cut_leaving_nothing_leaves_the_name_standing() {
    // The name IS the prefix — the empty remainder is no rename.
    assert_eq!(cut_env_prefix("APP_", &["APP_"]), "APP_");
    // AN EMPTY ENTRY matches every name and removes nothing.
    assert_eq!(cut_env_prefix("APP_ONE", &[""]), "APP_ONE");
    assert_eq!(cut_env_prefix("APP_ONE", &["", "APP_"]), "ONE");
    // AN EMPTY LIST AT ALL cuts nothing.
    assert_eq!(cut_env_prefix("APP_ONE", &[]), "APP_ONE");
}
