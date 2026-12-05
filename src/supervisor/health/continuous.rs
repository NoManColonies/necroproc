//! The continuous watch: the poller that never sleeps off
//! ([`run_watch_loop`]) and the turnover's entry ([`watch_continuous`]).

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::DEFAULT_CHECK_TIMEOUT;
use crate::entity::Health;
use crate::entity::State;

use super::probe::connect_once;
use super::probe::connect_uds_once;
use super::probe::probe_once;

/// THE CONTINUOUS WATCH — the poller that never sleeps off. Entered
/// only after a `Latched` latch, and only when the check declared a
/// `frequency`: the probe re-asks at that cadence for the attempt's
/// whole life, and every answer moves the attempt through the
/// metadata's state watch — the same voice the supervisor speaks.
/// THE TWIN-STROKE LAW: a failed probe from `Alive` writes
/// `degraded` AND health `failed` in the same closure — the state
/// and the fact agree by construction, never by luck; a passing
/// probe from `Degraded` writes `alive` AND health `healthy` the
/// same way (SELF-RECOVERY — no operator action). The flips are
/// GUARDED: only `Alive` degrades and only `Degraded` recovers, so
/// a stale probe against a dying (or already-replaced) attempt
/// touches nothing. NO HYSTERESIS: one failed probe degrades, one
/// passing probe recovers — damping can join the knobs later; the
/// flapping question is a decision, not an accident. NO VERDICT: a
/// failing probe never kills — Degraded is not death; the kill
/// channel does not ride here. The retire law: this watch lives
/// only while the state is one of the two living shapes it owns
/// (`Alive`/`Degraded`); ANYTHING else — `Dying`, a crash, a
/// banish, or a new attempt's `Summoning`/`Rising` — is someone
/// else's move, and the watch retires before it can disagree (its
/// own guarded flips cannot fire against those states regardless —
/// belt and braces). A probe that takes too long is a failed probe,
/// same as any other failure — WHAT the ask is and HOW LONG it may
/// take are the caller's closure (the http caller passes the
/// check's own `timeout` — the DUAL ROLE).
///
/// THE SPOKEN TRANSITIONS: each flip that LANDS is also spoken —
/// `speak("degraded")` on the fail, `speak("recovered")` on the
/// recovery — the separator grammar's first mid-attempt voices (the
/// edges-only law bends here: a degradation happens mid-attempt by
/// definition, and the operator watching a dump needs the boundary
/// marked exactly where it happened). The calls ride INSIDE the
/// guard — a flip that never landed never speaks, so a stale watch
/// against a replaced attempt is silent by construction.
pub(super) async fn run_watch_loop<F, Fut, S>(
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    frequency: Duration,
    mut speak: S,
    mut probe_once: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
    S: FnMut(&str),
{
    // The first watch-probe lands one full cadence after the latch:
    // the latch probe just PASSED — an immediate re-ask would spend
    // the endpoint's patience proving nothing new.
    let mut next_probe = tokio::time::Instant::now() + frequency;
    loop {
        tokio::select! {
            // Someone else moved the attempt: retire unless the new
            // shape is one of ours (our own twin-strokes also fire
            // this arm — borrow, glance, keep watching).
            _ = state.changed() => {
                if !matches!(*state.borrow_and_update(), State::Alive | State::Degraded) {
                    return;
                }
            }
            _ = tokio::time::sleep_until(next_probe) => {
                let passed = probe_once().await;
                let mut degraded = false;
                let mut recovered = false;
                // send_if_modified: the no-stroke branches must bump
                // nothing — a passing probe while alive lands here
                // every tick, and a version bump per tick would fan a
                // ghost `State` event into the relay per tick (the
                // ghost-notify wedge — see [`Grimoire::claim_spawn`]).
                state_tx.send_if_modified(|attempt_state| match (passed, &*attempt_state) {
                    (false, State::Alive) => {
                        *attempt_state = State::Degraded;
                        degraded = true;
                        true
                    }
                    (true, State::Degraded) => {
                        *attempt_state = State::Alive;
                        recovered = true;
                        true
                    }
                    // A failing probe twice in a row (already
                    // degraded), a passing probe while alive, or any
                    // probe against a shape we don't own: no stroke.
                    _ => false,
                });
                if degraded {
                    health.send_replace(Health::Failed);
                    speak("degraded");
                }
                if recovered {
                    health.send_replace(Health::Healthy);
                    speak("recovered");
                }
                next_probe = tokio::time::Instant::now() + frequency;
            }
        }
    }
}

/// THE TURNOVER'S ENTRY: a continuous watch over
/// an attempt that is already PAST its latch — `Alive` (or freshly
/// cleared from `Degraded` by the turnover). The raise path latches
/// then watches ([`probe_http`] family); a config apply's turnover
/// lands MID-attempt, where the latch is history: the new
/// watch starts IMMEDIATELY — no latch phase, no kill channel
/// (a burn verdict belongs to a `Rising` attempt; this one is alive).
/// The per-probe bound rides the dual role — the check's own
/// `timeout` bounds each watch-probe, exactly as the raise path's
/// watch does. A non-continuous check is refused by the caller; a
/// latch-shaped check that slips through retires silently.
pub async fn watch_continuous<S>(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    check: Check,
    speak: S,
) where
    S: FnMut(&str),
{
    match check {
        Check::Http {
            url,
            status,
            timeout,
            frequency: Some(frequency),
        } => {
            let client = match reqwest::Client::builder().build() {
                Ok(client) => client,
                Err(_) => return,
            };
            let expected = status.unwrap_or(200);
            let bound = timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT);
            run_watch_loop(state, state_tx, health, frequency, speak, || {
                probe_once(&client, &url, expected, bound)
            })
            .await;
        }
        Check::Port {
            host,
            port,
            timeout,
            frequency: Some(frequency),
        } => {
            let address = format!("{host}:{port}");
            let bound = timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT);
            run_watch_loop(state, state_tx, health, frequency, speak, || {
                connect_once(&address, bound)
            })
            .await;
        }
        Check::Uds {
            path,
            timeout,
            frequency: Some(frequency),
        } => {
            let bound = timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT);
            run_watch_loop(state, state_tx, health, frequency, speak, || {
                connect_uds_once(&path, bound)
            })
            .await;
        }
        // The caller gates on continuity; a latch-shaped check that
        // slips through has no watch to run — retire silently.
        Check::Log { .. }
        | Check::Timeout(_)
        | Check::Http { .. }
        | Check::Port { .. }
        | Check::Uds { .. } => {}
    }
}
