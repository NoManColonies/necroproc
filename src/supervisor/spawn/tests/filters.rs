//! The delivery gate's pins (the file law's child file): the union
//! over the two compiled lists, the empty list's nothing, the
//! bequeathed names' bypass, `TERM`/`PWD` under the list, and the
//! birth gate's sight of an edited hook (134).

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
        process_env_filters: process,
        preset_env_filters: preset,
    }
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

/// THE EMPTY LIST IS NOTHING — BUT THE BEQUEATHED NAMES STAND: `[]`
/// at both layers empties the map except the deltas' keys (the
/// bequest bypasses the gate — ruled).
#[test]
fn an_empty_list_admits_nothing_but_the_bequeathed_stand() {
    let mut map = env(&[
        ("HOME", "/h"),
        ("APP_ONE", "1"),
        ("PWD", "/nowhere"),
        ("BEQUEATHED", "yes"),
    ]);
    filter_delivered_env(
        &mut map,
        &layers(filters("[]"), filters("[]")),
        &["BEQUEATHED".to_string()],
    );
    assert_eq!(
        map,
        env(&[("BEQUEATHED", "yes")]),
        "`[]` is nothing — the bequeathed name aside"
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
/// `env_filters` edited is a different array — the apply's birth
/// gate speaks; two compiles of one pattern are one array and stay
/// silent.
#[test]
fn the_birth_gate_sees_an_edited_hook() {
    let hook = |filters: &str| {
        let cmd = String::from("/bin/true");
        LifecycleHook {
            cmd,
            env_filters: yaml_serde::from_str(filters).expect("the hook's list parses"),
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
