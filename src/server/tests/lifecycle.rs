use super::*;
use crate::server::lifecycle::settle_walk;

/// The goodbye: an idle grimoire is already at rest, so
/// `POST /shutdown` releases nothing, answers the frozen shape, and
/// fires the farewell (`true` — going down) — the signal the serve
/// loop selects and the SSE bodies end themselves on. (The
/// cascade-with-children story is the daemon E2E's: real poltergeists
/// dying + reaping through the whole wire.)
#[tokio::test]
async fn the_shutdown_endpoint_fires_the_farewell() {
    let (grimoire, _meta) = shared();
    let (path, mut going_down) = spawn_server_farewell(grimoire).await;

    let (head, body) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // The running horde lays down: the count is the PINS the rest
    // cleared (an idle world pins nothing).
    assert_eq!(body, r#"{"unpinned":0}"#, "the frozen shape");

    // The trigger resolved with the going-down verdict.
    going_down
        .changed()
        .await
        .expect("the farewell fired before the reply");
    assert!(*going_down.borrow(), "the verdict is: going down");
}

/// THE SETTLE'S ARMS (the unit law on the universal settle): alive is
/// the receipt; a `banished` landing is the preempt's own verdict —
/// its words, never the catch-all's; `dying` keeps the wait alive (a
/// concurrent kill's claim flips the walk's own transients, and the
/// bounded ladder rides to its landing); and the catch-all still
/// speaks "still retryable" for the refusal-table words it owns. The
/// grimoire is the tests' direct-built one — the settle reads only the
/// state watch, so driving the mark IS driving the walk's world.
#[tokio::test]
async fn an_alive_landing_concludes_the_receipt() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Alive);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert!(outcome.is_ok(), "alive is the receipt: {outcome:?}");
}

#[tokio::test]
async fn a_banished_landing_concludes_the_preempts_verdict() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Banished);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert_eq!(
        outcome,
        Err("the walk landed banished — a concurrent kill owns the ending".to_owned()),
        "the preempt's verdict, in its own words"
    );
}

#[tokio::test]
async fn a_dying_mark_keeps_the_wait_alive_until_the_ladder_lands() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::Restarting);
    let task_grimoire = Arc::clone(&grimoire);
    let watch =
        tokio::spawn(async move { settle_walk(&task_grimoire, &ProcessName::new("api")).await });

    // THE PREEMPT, mid-wait: the kill claim flips the walk's own
    // transient. The settle must NOT conclude on the flip — the mark
    // is the ladder in motion, not a landing.
    meta.state.send_replace(State::Dying);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !watch.is_finished(),
        "dying keeps the wait alive — the ladder is bounded, the landing is banished"
    );

    // THE LANDING: the ladder's own verdict concludes the wait, with
    // the preempt's words — not the catch-all's "still retryable"
    // (the prior shape is gone).
    meta.state.send_replace(State::Banished);
    let outcome = watch.await.expect("the settle task");
    assert_eq!(
        outcome,
        Err("the walk landed banished — a concurrent kill owns the ending".to_owned()),
    );
}

#[tokio::test]
async fn the_catch_all_still_speaks_the_retryable_verdict_for_its_own_words() {
    let (grimoire, meta) = shared();
    meta.state.send_replace(State::DepsFailed);

    let outcome = settle_walk(&grimoire, &ProcessName::new("api")).await;
    assert_eq!(
        outcome,
        Err("the walk landed deps-failed — the prior shape stands, still retryable".to_owned()),
        "the catch-all keeps its own words — the banished landing never rides it"
    );
}
