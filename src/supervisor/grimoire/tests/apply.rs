use super::*;

/// THE APPLY's law: the diff runs over the catalog
/// keyed by NAME. A kept process's view syncs wholesale; a
/// dropped process is RELEASED (the catalog entry gone); an added
/// name is INSTALLED fresh `Idle`. The diff DTO names all three.
#[tokio::test]
async fn the_apply_diff_runs_over_the_catalog() {
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let fresh = resolved_from_yaml(
        "
processes:
  - name: postgres
    cmd: postgres-16
  - name: added
    cmd: newcomer
",
    );

    let diff = grimoire.apply_diff(&fresh, Duration::from_secs(1));

    // The name-level facts: api released, added installed, nothing
    // running so nothing restarted.
    let released: Vec<_> = diff.released.iter().map(|n| n.as_str()).collect();
    let added: Vec<_> = diff.added.iter().map(|n| n.as_str()).collect();
    assert_eq!(released, vec!["api"], "the removed name is released");
    assert_eq!(added, vec!["added"], "the added name is installed");
    assert!(diff.restarted.is_empty(), "nothing was running");

    // The removed process left the catalog entirely.
    assert!(
        !grimoire
            .metadata
            .read()
            .contains_key(&ProcessName::new("api")),
        "released: the catalog no longer speaks the name"
    );

    // The kept process's view speaks new.
    let postgres = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("postgres"))
        .expect("kept")
        .clone();
    assert_eq!(
        postgres.default_pin().cmd,
        "postgres-16",
        "the view synced to the new body"
    );

    // The added process is INSTALLED but stays IDLE — the config is
    // the catalog's truth, not a command: it rises when a verb
    // claims it, the same lazy law as every boot-time node.
    let newcomer = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("added"))
        .expect("installed")
        .clone();
    assert_eq!(
        newcomer.default_pin().cmd,
        "newcomer",
        "its body is the new config's"
    );
    assert_eq!(
        *newcomer.state.borrow(),
        State::Idle,
        "installed idle — no verb has claimed it"
    );
    assert!(
        grimoire.handle(&ProcessName::new("added")).is_none(),
        "no handle: nothing raised it"
    );
}
