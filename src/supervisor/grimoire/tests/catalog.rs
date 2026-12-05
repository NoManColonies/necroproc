use super::*;

#[test]
fn the_catalog_is_built_eagerly_from_the_resolved_config() {
    let grimoire = grimoire_from_yaml(TWO_PROCESSES);

    assert_eq!(
        grimoire.metadata.read().len(),
        2,
        "every configured process, spawned or not"
    );
    let api = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("api"))
        .expect("api cataloged")
        .clone();
    assert_eq!(*api.state.borrow(), State::Idle, "born idle — the lazy law");
    assert_eq!(
        api.preset_names().len(),
        2,
        "full preset catalog on the node"
    );
    let (pin, dep) = api.default_names();
    assert_eq!(pin.as_str(), "production", "first-in-list default");
    assert_eq!(dep.as_str(), "production");
    assert_eq!(
        api.screen.lock().screen().size(),
        (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
        "screen geometry from the layered [server]"
    );
    assert!(
        grimoire.handle(&ProcessName::new("api")).is_none(),
        "no handle before the first attempt"
    );
}

#[tokio::test]
async fn the_geometry_write_lands_its_process_and_speaks_resized() {
    // The resize verb's write, landed by the process's own watchdog
    // drive: the NAMED process's screen truth (set_size + the
    // boundary), the `Resized` broadcast naming it, the OTHER
    // process's screen untouched (mixed geometries are
    // representable), and the SILENT no-op — an unchanged write
    // answers `false` and fires nothing at all. With no live attempt
    // there is no PTY to touch (the daemon E2E proves the
    // live-child layer for real). The seats also raise both
    // processes (the birth law) — the boot chatter is drained and
    // the asserts filter for the Resized event.
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let mut events = grimoire.events.subscribe();
    let api = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("api"))
        .expect("api cataloged")
        .clone();
    let postgres = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("postgres"))
        .expect("postgres cataloged")
        .clone();
    // Let the boot raises speak before the write under test.
    tokio::time::sleep(Duration::from_millis(100)).await;

    // The write (the verb's whole body): api → 30×100.
    let changed = grimoire.resize_one(
        &ProcessName::new("api"),
        NonZeroU16::new(30).unwrap(),
        NonZeroU16::new(100).unwrap(),
    );
    assert!(changed, "a first move is a change");

    // The drive lands the apply — the broadcast is the IT-LANDED
    // signal, and it names whose geometry moved (other events may
    // interleave; this wait filters for the Resized fact).
    let landed = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match events.recv().await {
                Ok(event @ LifecycleEvent::Resized { .. }) => break event,
                Ok(_) => continue,
                Err(err) => panic!("the hub lives: {err}"),
            }
        }
    })
    .await
    .expect("the apply lands");
    assert!(
        matches!(
            landed,
            LifecycleEvent::Resized { ref process, rows: 30, cols: 100 }
                if process == &ProcessName::new("api")
        ),
        "the broadcast names the moved process: {landed:?}"
    );

    // api's screen followed; postgres's kept its own stored truth.
    assert_eq!(
        api.screen.lock().screen().size(),
        (NonZeroU16::new(30).unwrap(), NonZeroU16::new(100).unwrap()),
        "api's parser followed its own geometry"
    );
    assert_eq!(
        postgres.screen.lock().screen().size(),
        (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
        "postgres's screen is untouched — no world resize exists anymore"
    );
    assert_eq!(
        api.geometry.borrow().clone(),
        crate::wire::ScreenGeometry {
            rows: 30,
            cols: 100,
            scrollback: 1000
        },
        "the watchable is the stored truth"
    );

    // The SILENT no-op: the same geometry again — the receipt says
    // unchanged and the drive fires nothing (the dedup, proven by
    // the quiet hub: no further Resized for api).
    let changed = grimoire.resize_one(
        &ProcessName::new("api"),
        NonZeroU16::new(30).unwrap(),
        NonZeroU16::new(100).unwrap(),
    );
    assert!(!changed, "an unchanged write is no change");
    tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            match events.recv().await {
                Ok(LifecycleEvent::Resized { process, .. })
                    if process == ProcessName::new("api") =>
                {
                    panic!("the unchanged write must stay silent: {process}")
                }
                Ok(_) => continue,
                Err(_) => std::future::pending::<()>().await,
            }
        }
    })
    .await
    .expect_err("the unchanged write stayed silent — no broadcast");
    assert_eq!(
        postgres.screen.lock().screen().size(),
        (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
        "silence everywhere: postgres never moved"
    );
}

#[tokio::test]
async fn the_relay_broadcasts_state_changes_and_only_changes() {
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let mut events = grimoire.events.subscribe();
    grimoire.relay_state_changes();

    let api = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("api"))
        .expect("api cataloged")
        .clone();

    // No initial event: states arrive via GET /processes; the relay
    // forwards changes only.
    // (The relay task races its first poll; give it a beat to start.)
    tokio::time::sleep(Duration::from_millis(10)).await;
    api.state.send_replace(State::Summoning);
    tokio::time::sleep(Duration::from_millis(10)).await;
    let first = events.try_recv().expect("state change relayed");
    assert_eq!(
        first,
        LifecycleEvent::State {
            name: ProcessName::new("api"),
            state: State::Summoning,
        }
    );

    api.state.send_replace(State::Alive);
    tokio::time::sleep(Duration::from_millis(10)).await;
    let second = events.try_recv().expect("second change relayed");
    assert_eq!(
        second,
        LifecycleEvent::State {
            name: ProcessName::new("api"),
            state: State::Alive,
        }
    );
    assert!(
        events.try_recv().is_err(),
        "no phantom events — one broadcast per change"
    );
}
