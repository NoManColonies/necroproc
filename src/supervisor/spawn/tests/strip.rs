//! The cut's pins (the file law's child file): the remainder
//! delivered, the longest of several matches, the remainder never
//! re-tested, the cut's silent win over a born name, the bequeathed
//! names' stand, `PWD`/`TERM` under the cut, the gate reading the
//! name before the cut, and the birth gate's sight of an edited hook
//! (135).

use super::*;

use crate::entity::LifecycleHook;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn cut(map: &mut BTreeMap<String, String>, process: &[&str], preset: &[&str]) {
    let owned = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    crate::config::strip_delivered_env(map, &[], &owned(process), &owned(preset));
}

/// NO LIST IS YESTERDAY'S MAP: empty at both layers (the field's
/// default and `[]` are one fact) is no cut — the map stands
/// byte-for-byte (the whole law's first promise).
#[test]
fn no_list_is_yesterday_s_map() {
    let mut map = env(&[("HOME", "/h"), ("APP_ONE", "1"), ("PWD", "/nowhere")]);
    let before = map.clone();
    cut(&mut map, &[], &[]);
    assert_eq!(map, before, "no list, no change");

    let mut map = env(&[("APP_ONE", "1")]);
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "1")]),
        "an empty preset list adds no cut and blocks none"
    );
}

/// A LISTED PREFIX DELIVERS THE REMAINDER: the name beginning with a
/// listed prefix arrives cut; an unlisted name stands.
#[test]
fn a_listed_prefix_delivers_the_remainder() {
    let mut map = env(&[("APP_ONE", "1"), ("APP_TWO", "2"), ("OTHER", "kept")]);
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "1"), ("TWO", "2"), ("OTHER", "kept")]),
        "the listed family cut, the stranger standing"
    );
}

/// THE LONGEST OF SEVERAL MATCHES IS CUT: the list's order never
/// matters and no entry is shadowed — `APP_` beats `A` whichever way
/// the list is written.
#[test]
fn the_longest_of_several_matches_is_cut() {
    let mut map = env(&[("APP_ONE", "1")]);
    cut(&mut map, &["A", "APP_"], &[]);
    assert_eq!(map, env(&[("ONE", "1")]), "the longest came off");

    let mut map = env(&[("APP_ONE", "1")]);
    cut(&mut map, &["APP_", "A"], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "1")]),
        "the same cut, the list written the other way"
    );
}

/// THE REMAINDER IS NEVER RE-TESTED: `ABAB` cut once by the longest
/// `AB` arrives `AB` — the remainder that still begins with a listed
/// prefix takes no second cut.
#[test]
fn the_remainder_is_never_re_tested() {
    let mut map = env(&[("ABAB", "1")]);
    cut(&mut map, &["AB", "B"], &[]);
    assert_eq!(map, env(&[("AB", "1")]), "one cut, whatever the remainder");
}

/// A NAME THAT IS THE PREFIX STANDS (ruled: a cut leaving nothing
/// leaves the name standing); an empty entry matches every name and
/// removes nothing — a no-op by construction.
#[test]
fn a_name_that_is_the_prefix_stands() {
    let mut map = env(&[("APP_", "1"), ("APP_ONE", "2")]);
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[("APP_", "1"), ("ONE", "2")]),
        "the bare prefix stood, the longer name cut"
    );

    let mut map = env(&[("APP_ONE", "1")]);
    cut(&mut map, &[""], &[]);
    assert_eq!(map, env(&[("APP_ONE", "1")]), "the empty entry cut nothing");
}

/// THE CUT WINS, SILENTLY — over a born UNDECLARED name: a cut pair
/// lands over a born name of its remainder, whatever the key order;
/// of two cut names landing on one remainder the LATER in key order
/// wins. (A DECLARED name is exempt — the next pin.)
#[test]
fn the_cut_wins_a_born_name_and_an_earlier_cut() {
    let mut map = env(&[("APP_ONE", "cut"), ("ONE", "born")]);
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "cut")]),
        "the cut overwrote the born name"
    );

    // TWO CUTS, ONE REMAINDER: `ABX` cuts by `AB`, `AX` by `A` — the
    // later key in map order lands last and wins.
    let mut map = env(&[("ABX", "from-abx"), ("AX", "from-ax")]);
    cut(&mut map, &["AB", "A"], &[]);
    assert_eq!(
        map,
        env(&[("X", "from-ax")]),
        "the later in key order wins the shared remainder"
    );
}

/// THE BEQUEATHED NAMES STAND (ruled: the cut does not apply to the
/// bequest): a delta's key arrives whole whatever the list says —
/// every other name takes its cut.
#[test]
fn the_bequeathed_names_stand() {
    let mut map = env(&[("APP_DELTA", "bequeathed"), ("APP_ONE", "1")]);
    let standing = [String::from("APP_DELTA")];
    crate::config::strip_delivered_env(&mut map, &standing, &[String::from("APP_")], &[]);
    assert_eq!(
        map,
        env(&[("APP_DELTA", "bequeathed"), ("ONE", "1")]),
        "the bequest stood uncut, the layer name cut"
    );
}

/// NO EXEMPT CLASS: `TERM` (the default in the map) and `PWD` (the
/// rewrite's product) are names under the cut like any other — an
/// unlisted one stands as itself, a listed one sheds its prefix, and
/// a cut landing on the chain's own name wins it.
#[test]
fn pwd_and_term_are_names_like_any_other() {
    let mut map = env(&[
        ("TERM", "xterm-256color"),
        ("PWD", "/the/declared/cwd"),
        ("APP_ONE", "1"),
    ]);
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[
            ("TERM", "xterm-256color"),
            ("PWD", "/the/declared/cwd"),
            ("ONE", "1"),
        ]),
        "the chain's own unlisted names stand"
    );

    // A LISTED CHAIN NAME CUTS: `DAEMON_PWD` under `DAEMON_` arrives
    // `PWD` — over the rewrite's own, the cut winning.
    let mut map = env(&[("PWD", "/declared/cwd"), ("DAEMON_PWD", "/daemon")]);
    cut(&mut map, &["DAEMON_"], &[]);
    assert_eq!(
        map,
        env(&[("PWD", "/daemon")]),
        "the cut won the chain's own name"
    );
}

/// THE GATE READS THE NAME BEFORE THE CUT (the ruled order): the
/// pattern matches the ORIGINAL — the admitted family delivered
/// un-prefixed, the excluded stray gone.
#[test]
fn the_gate_reads_the_name_before_the_cut() {
    let mut map = env(&[("APP_ONE", "1"), ("STRAY", "dropped")]);
    filter_delivered_env(
        &mut map,
        &crate::entity::EnvLayers {
            process_env_files: Vec::new(),
            process_env: Default::default(),
            preset_env_files: Vec::new(),
            preset_env: Default::default(),
            process_env_whitelist: yaml_serde::from_str("[APP_.*]").ok(),
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        &[],
    );
    assert_eq!(
        map,
        env(&[("APP_ONE", "1")]),
        "the gate spoke the original name"
    );
    cut(&mut map, &["APP_"], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "1")]),
        "the cut rode behind it — the family delivered un-prefixed"
    );
}

/// THE TWO LISTS ARE ONE SET (134's union without its emptying
/// clause): a prefix either list names is cut; the preset list's cuts
/// land beside the process list's, the collision's later key winning.
#[test]
fn the_two_lists_are_one_set() {
    let mut map = env(&[("A_ONE", "a"), ("B_ONE", "b"), ("C_ONE", "c")]);
    cut(&mut map, &["A_"], &["B_"]);
    assert_eq!(
        map,
        env(&[("ONE", "b"), ("C_ONE", "c")]),
        "both lists cut — the later key winning the shared remainder"
    );
}

/// THE DECLARED ENV MAPS RIDE PAST THE CUT (ruled: the cut sits
/// between the files and the map — it does not affect the same-level
/// env map): a name the `env` maps declare stands WHOLE whatever the
/// lists say — the longest listed prefix inert on it — and a cut
/// pair landing on a declared remainder is DROPPED, the map's own
/// value standing.
#[test]
fn the_declared_env_maps_ride_past_the_cut() {
    // THE DECLARED NAME STANDS WHOLE: the map's `HOOK_MARK` under a
    // list naming `HOOK_` — no cut; the file-borne `HOOK_FILE`
    // takes its cut.
    let mut map = env(&[("HOOK_MARK", "map-held"), ("HOOK_FILE", "file")]);
    let standing = [String::from("HOOK_MARK")];
    crate::config::strip_delivered_env(&mut map, &standing, &[String::from("HOOK_")], &[]);
    assert_eq!(
        map,
        env(&[("HOOK_MARK", "map-held"), ("FILE", "file")]),
        "the declared name stood whole, the file's name cut"
    );

    // THE CUT NEVER LANDS ON A DECLARED REMAINDER: the file's
    // `APP_ONE` cutting toward the declared `ONE` — the map's value
    // stands, the cut pair dropped.
    let mut map = env(&[("APP_ONE", "file-cut"), ("ONE", "map-held")]);
    let standing = [String::from("ONE")];
    crate::config::strip_delivered_env(&mut map, &standing, &[String::from("APP_")], &[]);
    assert_eq!(
        map,
        env(&[("ONE", "map-held")]),
        "the map's value stood — the cut never touched it"
    );

    // THE BEQUEST'S STANDING TWIN: a cut landing on a bequeathed
    // remainder is dropped the same way.
    let mut map = env(&[("APP_GIFT", "file-cut"), ("GIFT", "bequeathed")]);
    let standing = [String::from("GIFT")];
    crate::config::strip_delivered_env(&mut map, &standing, &[String::from("APP_")], &[]);
    assert_eq!(
        map,
        env(&[("GIFT", "bequeathed")]),
        "the bequest's value stood — the cut pair dropped"
    );
}

/// THE BIRTH GATE SEES AN EDITED HOOK: a `before_init` entry whose
/// `strip_env_prefixes` edited is a different array — the apply's
/// birth gate speaks; the same array stays silent.
#[test]
fn the_birth_gate_sees_an_edited_hook() {
    let hook = |strip: &[&str]| {
        let cmd = String::from("/bin/true");
        LifecycleHook {
            cmd,
            strip_env_prefixes: strip.iter().map(|p| p.to_string()).collect(),
            ..Default::default()
        }
    };
    let birth = vec![hook(&[])];
    let edited = vec![hook(&["APP_"])];
    assert!(
        super::super::before_init_speaks(RaiseReason::ConfigApply, &edited, &birth),
        "the edited cut is a different array — the birth walks"
    );
    let same = vec![hook(&[])];
    assert!(
        !super::super::before_init_speaks(RaiseReason::ConfigApply, &same, &birth),
        "the same array is silence"
    );
}
