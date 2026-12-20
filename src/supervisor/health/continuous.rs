//! The continuous watch: the poller that never sleeps off
//! ([`run_watch_loop`]) and the turnover's entry ([`watch_continuous`]).

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::DEFAULT_CHECK_TIMEOUT;
use crate::entity::DegradedReason;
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
/// `degraded(check)` AND health `failed` in the same closure — the
/// state and the fact agree by construction, never by luck; a passing
/// probe from `degraded(check)` writes `alive` AND health `healthy`
/// the same way (SELF-RECOVERY — no operator action). The flips are
/// GUARDED: only `Alive` degrades (to `Check` — this watch's own
/// cause) and only `degraded(check)` recovers — a `Dependency` cause
/// is the dep-watchdog's mark, never this probe's to clear or
/// overwrite (it keeps running over it — the child runs — so its own
/// cause still speaks when it applies). A stale probe against a
/// dying (or already-replaced) attempt touches nothing. NO HYSTERESIS: one failed probe degrades, one
/// passing probe recovers — damping can join the knobs later; the
/// flapping question is a decision, not an accident. NO VERDICT: a
/// failing probe never kills — Degraded is not death; the kill
/// channel does not ride here. The retire law: this watch lives
/// only while the state is one of the two living shapes it owns
/// (`Alive`/`Degraded(_)` — both degraded causes, the child runs).
/// A restart claim pauses the watch while the hook may still refuse;
/// the committed restart aborts it before replacing the child.
/// Other states retire the watch before it can disagree (its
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
        let current = state.borrow_and_update().clone();
        let running = matches!(current, State::Alive | State::Degraded(_));
        if !running
            && !matches!(
                current,
                State::Restarting | State::SwappingPreset(_) | State::RetryingDeps
            )
        {
            return;
        }
        tokio::select! {
            changed = state.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = tokio::time::sleep_until(next_probe), if running => {
                let passed = probe_once().await;
                let mut degraded = false;
                let mut recovered = false;
                // send_if_modified: the no-stroke branches must bump
                // nothing — a passing probe while alive lands here
                // every tick, and a version bump per tick would fan a
                // ghost `State` event into the relay per tick (the
                // ghost-notify wedge — see [`Grimoire::claim_spawn`]).
                // THE TWO CAUSES, the probe's guards: a fail degrades
                // ONLY from `Alive` (its own cause, `Check`); a pass
                // recovers ONLY `Degraded(Check)` — it must never
                // clear a dead dependency (the dep-watchdog owns that
                // recovery), and a fail never overwrites a
                // `Dependency` cause with `Check`. The probe keeps
                // running on BOTH degraded causes — the child runs —
                // so its verdict is honest whenever its own cause
                // applies.
                state_tx.send_if_modified(|attempt_state| match (passed, &*attempt_state) {
                    (false, State::Alive) => {
                        *attempt_state = State::Degraded(DegradedReason::Check);
                        degraded = true;
                        true
                    }
                    (true, State::Degraded(DegradedReason::Check)) => {
                        *attempt_state = State::Alive;
                        recovered = true;
                        true
                    }
                    // A failing probe twice in a row (already
                    // check-degraded) or against a dependency-degraded
                    // attempt (not this cause's verdict to overwrite),
                    // a passing probe while alive, or any probe
                    // against a shape we don't own: no stroke.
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
