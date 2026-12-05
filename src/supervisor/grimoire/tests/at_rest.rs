use super::*;

/// The shutdown endpoint's settle-verdict: terminal
/// states rest, live states don't — one live process anywhere spoils
/// the whole grimoire's rest.
#[test]
fn at_rest_demands_terminal_states_everywhere() {
    let grimoire = grimoire_from_yaml(TWO_PROCESSES);
    // The lazy law: an untouched grimoire IS at rest — idle nodes
    // hold no handles and no watchdogs; there is nothing pending.
    assert!(grimoire.at_rest(), "an idle world is at rest");

    let meta = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("postgres"))
        .expect("the catalog entry")
        .clone();
    meta.state.send_replace(State::Alive);
    assert!(!grimoire.at_rest(), "one live process spoils the rest");
    meta.state.send_replace(State::Dying);
    assert!(!grimoire.at_rest(), "mid-teardown is not rest");

    meta.state.send_replace(State::Banished);
    // The OTHER node's birth claim settles too — every entry must be
    // terminal before the grimoire rests.
    grimoire
        .metadata
        .read()
        .get(&ProcessName::new("api"))
        .expect("the catalog entry")
        .state
        .send_replace(State::Banished);
    assert!(grimoire.at_rest(), "banished is terminal");
    meta.state
        .send_replace(State::Crashed(CrashReason::LostDependency));
    assert!(grimoire.at_rest(), "a corpse needs no teardown");
}
