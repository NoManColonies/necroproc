//! The delivery gate's pins (the file law's child file): the union
//! over the two compiled lists, the empty list's nothing, the
//! bequeathed names' and the declared maps' bypass, `TERM`/`PWD`
//! under the list, and the birth gate's sight of an edited hook (134).

use super::*;

use crate::entity::LifecycleHook;

fn filters(yaml: &str) -> Option<crate::config::EnvFilters> {
    yaml_serde::from_str(yaml).ok()
}

fn layers(
    process: Option<crate::config::EnvFilters>,
    preset: Option<crate::config::EnvFilters>,
) -> crate::entity::EnvLayers {
    crate::entity::EnvLayers {
        process_env_files: Vec::new(),
        process_env: Default::default(),
        preset_env_files: Vec::new(),
        preset_env: Default::default(),
        process_env_whitelist: process,
        preset_env_whitelist: preset,
        process_strip_env_prefixes: Vec::new(),
        preset_strip_env_prefixes: Vec::new(),
    }
}

/// The layers with the declared `env` maps in place — the maps' keys
/// are the bypass set the gate reads (the plan's expanded maps share
/// them).
fn layers_with_maps(
    process: Option<crate::config::EnvFilters>,
    preset: Option<crate::config::EnvFilters>,
    process_map: &[(&str, &str)],
    preset_map: &[(&str, &str)],
) -> crate::entity::EnvLayers {
    let mut layers = layers(process, preset);
    for (key, value) in process_map {
        layers.process_env.set(key, value);
    }
    for (key, value) in preset_map {
        layers.preset_env.set(key, value);
    }
    layers
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// NO LIST IS YESTERDAY'S MAP: `None` at both layers is no gate —
/// the map stands byte-for-byte (the whole law's first promise).
#[test]
fn no_list_is_yesterday_s_map() {
    let mut map = env(&[("HOME", "/h"), ("APP_ONE", "1"), ("PWD", "/nowhere")]);
    let before = map.clone();
    filter_delivered_env(&mut map, &layers(None, None), &[]);
    assert_eq!(map, before, "no gate, no change");
}

/// THE EMPTY LIST IS NOTHING — BUT THE BYPASSES STAND: `[]` at both
/// layers empties the map except the deltas' keys (the bequest
/// bypasses the gate — ruled) and the `env` maps' own names (the
/// gate sits between the files and the maps — ruled).
#[test]
fn an_empty_list_leaves_the_bequest_and_the_maps() {
    let mut gate = layers(filters("[]"), filters("[]"));
    gate.process_env.set("DECLARED", "map");
    gate.preset_env.set("PRESET_MAP", "map");
    let mut map = env(&[
        ("HOME", "/h"),
        ("APP_ONE", "1"),
        ("PWD", "/nowhere"),
        ("BEQUEATHED", "yes"),
        ("DECLARED", "map"),
        ("PRESET_MAP", "map"),
    ]);
    filter_delivered_env(&mut map, &gate, &["BEQUEATHED".to_string()]);
    assert_eq!(
        map,
        env(&[
            ("BEQUEATHED", "yes"),
            ("DECLARED", "map"),
            ("PRESET_MAP", "map"),
        ]),
        "`[]` is nothing — the bequest and the maps aside"
    );
}

/// THE GATE SITS BETWEEN THE FILES AND THE MAPS: a name the `env`
/// maps declare arrives whatever the lists say — a process-level
/// map name under its own list's exclusion, a preset-map name under
/// the union's; the undeclared twins (the file-borne, the
/// inherited) fall.
#[test]
fn the_declared_env_maps_ride_past_the_gate() {
    let gate = layers_with_maps(
        filters("[KEEP_.*]"),
        filters("[OTHER_.*]"),
        &[("KEEP_ONE", "1"), ("ODDBALL", "process-map")],
        &[("PRESET_ODDBALL", "preset-map")],
    );
    let mut map = env(&[
        ("HOME", "/h"),
        ("FILE_STRAY", "file"),
        ("ODDBALL", "process-map"),
        ("PRESET_ODDBALL", "preset-map"),
        ("KEEP_ONE", "1"),
    ]);
    filter_delivered_env(&mut map, &gate, &[]);
    assert_eq!(
        map,
        env(&[
            ("ODDBALL", "process-map"),
            ("PRESET_ODDBALL", "preset-map"),
            ("KEEP_ONE", "1"),
        ]),
        "the declared names stand — the lists never touched them"
    );
}

/// THE UNION GOVERNS: a name matching EITHER list delivers — the
/// process-level family and the preset's own both stand, the
/// stranger drops; `None` at one layer contributes nothing to the
/// union.
#[test]
fn the_union_of_two_lists_governs() {
    let mut map = env(&[
        ("ONE_A", "process-list"),
        ("TWO_B", "preset-list"),
        ("THREE_C", "stranger"),
    ]);
    filter_delivered_env(
        &mut map,
        &layers(filters("[ONE_.*]"), filters("[TWO_.*]")),
        &[],
    );
    assert_eq!(map.keys().cloned().collect::<Vec<_>>(), ["ONE_A", "TWO_B"]);

    // ONE LIST ALONE: `None` beside it rides past — its absence adds
    // no names and blocks none.
    let mut map = env(&[("ONE_A", "1"), ("TWO_B", "2")]);
    filter_delivered_env(&mut map, &layers(filters("[ONE_.*]"), None), &[]);
    assert_eq!(map.keys().cloned().collect::<Vec<_>>(), ["ONE_A"]);
}

/// NO EXEMPT CLASS: `TERM` (the default that joined the map), `PWD`
/// (the rewrite's product), `DAEMON_PWD` — names under the list like
/// any other; naming them is the way to keep them.
#[test]
fn term_and_pwd_are_names_like_any_other() {
    let mut map = env(&[
        ("TERM", "xterm-256color"),
        ("PWD", "/the/declared/cwd"),
        ("DAEMON_PWD", "/daemon"),
        ("KEPT", "named"),
    ]);
    filter_delivered_env(&mut map, &layers(filters("[KEPT]"), None), &[]);
    assert_eq!(
        map,
        env(&[("KEPT", "named")]),
        "the chain's own names fall too"
    );

    // NAMING THEM KEEPS THEM: the rewrite's product stands under its
    // own pattern (the `PWD` rewrite's gate-side case — the rewrite
    // landed before the gate).
    let mut map = env(&[("PWD", "/the/declared/cwd"), ("APP", "1")]);
    filter_delivered_env(&mut map, &layers(filters("['^PWD$', APP]"), None), &[]);
    assert_eq!(
        map,
        env(&[("PWD", "/the/declared/cwd"), ("APP", "1")]),
        "the named rewrite stands"
    );
}

/// THE BIRTH GATE SEES AN EDITED HOOK: a `before_init` entry whose
/// `env_whitelist` edited is a different array — the apply's birth
/// gate speaks; two compiles of one pattern are one array and stay
/// silent.
#[test]
fn the_birth_gate_sees_an_edited_hook() {
    let hook = |filters: &str| {
        let cmd = String::from("/bin/true");
        LifecycleHook {
            cmd,
            env_whitelist: yaml_serde::from_str(filters).expect("the hook's list parses"),
            ..Default::default()
        }
    };
    let birth = vec![hook("[]")];
    let edited = vec![hook("[APP_]")];
    assert!(
        super::super::before_init_speaks(RaiseReason::ConfigApply, &edited, &birth),
        "the edited gate is a different array — the birth walks"
    );
    let same = vec![hook("[]")];
    assert!(
        !super::super::before_init_speaks(RaiseReason::ConfigApply, &same, &birth),
        "two compiles of one pattern are one array — silence"
    );
}
