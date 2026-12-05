//! The health evaluator: one task per checked attempt, reading the
//! attempt's readiness out of the feed the pump already fans out —
//! no new taps. The subscription is taken SYNCHRONOUSLY by the raise
//! path BEFORE the pump starts (the tokio-broadcast race lesson: a
//! receiver only sees sends from its creation, and the magic line can
//! land within the first milliseconds), then handed to this task,
//! which scans the PTY-merged stream for the check's pattern.
//!
//! Four evaluators, one law — the check GATES the `rising → alive`
//! transition (alive means READY, not merely executing), the latch is
//! attempt-scoped, and a death before the pass retires the watch (the
//! watcher owns the fact's reset):
//!
//! - [`watch_log`] scans the feed for the pattern; the pass is the
//!   first matching line.
//! - [`watch_survival`] watches the clock; the pass is the deadline
//!   itself (the attempt survived — the cheap proxy for "didn't
//!   crash on boot"). No feed, no verdict window beyond it: the
//!   survival seconds ARE the window, so the `healthcheck-failed`
//!   verdict can never draw first.
//! - [`probe_http`] polls the check's URL at the shared probe
//!   interval; the pass is the first response carrying the expected
//!   status. The daemon executes the probe (the localhost control
//!   plane), so no feed is touched; the verdict window still rules
//!   — a never-answering endpoint draws the daemon's verdict like a
//!   mute child's feed.
//! - [`probe_port`] polls the check's address at the shared probe
//!   interval; the pass is the first TCP connect that succeeds — a
//!   bare connect proves someone is listening. Same daemon-side
//!   law, same verdict window.
//! - [`probe_uds`] polls the check's socket path at the shared
//!   probe interval; the pass is the first Unix-stream connect that
//!   succeeds — the path is not merely present but SERVED (the
//!   exists-but-deaf trap: a socket file can outlive its listener,
//!   so existence alone never opens a gate). Same daemon-side law,
//!   same verdict window.
//!
//! All five share [`run_probe_loop`] — the guarded flip (only a
//! `Rising` attempt moves — a `Dying` claim is never overwritten),
//! the interval cadence, and the death watch that retires a corpse's
//! evaluator instead of parking it forever. A `watch_log`,
//! `probe_http`, `probe_port`, or `probe_uds` whose window burns out
//! hands [`WatchEvent::Healthcheck`] to the attempt's kill channel
//! and the watcher ends the attempt
//! (`crashed #N (healthcheck-failed)`).

use std::future::Future;
use std::time::Duration;

use tokio::sync::broadcast;
use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::DEFAULT_CHECK_TIMEOUT;
use crate::entity::Health;
use crate::entity::OutputChunk;
use crate::entity::State;
use crate::entity::WatchEvent;

/// The probe cadence while a latched probe's verdict window is open:
/// the daemon re-asks its endpoint every quarter second — fast
/// enough that a booting endpoint's flip is caught within a tick,
/// slow enough that a refusing endpoint never spins the loop. The
/// shared knob for every probe method's gate poll (http, port, uds);
/// a continuous check's re-ask cadence is the config-visible
/// `frequency`. Tune here, one place.
const PROBE_INTERVAL: Duration = Duration::from_millis(250);

/// One probe's own deadline — how long a single request may take
/// before it counts as a failed probe. A hung endpoint must not eat
/// the whole verdict window in one parked request; the shared knob
/// bounding every probe method's single ask.
/// Tune here, one place.
const PROBE_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// Watch one attempt's feed for its check's pattern. The state
/// RECEIVER is the pre-subscribed death watch (subscribed at the
/// raise, so no transition is missed); the state SENDER carries the
/// guarded flip. Exits when the pattern lands (the flip latched), when the
/// attempt's state moves on (death — the watcher owns the fact's
/// reset), when the feed's sender goes away (never, in practice), or
/// when the verdict window burns out (the kill channel carries the
/// ending).
pub async fn watch_log(
    mut feed: broadcast::Receiver<OutputChunk>,
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    check: Check,
) {
    let timeout = check.timeout();
    let pattern = match check {
        Check::Log { pattern, .. } => pattern,
        // The raise path dispatches on the variant: the survival
        // proxy and the probes have no line to watch and never
        // reach the scanner.
        Check::Timeout(_) | Check::Http { .. } | Check::Port { .. } | Check::Uds { .. } => return,
    };
    // The line fragments: a chunk boundary can split the pattern (or
    // any line) mid-way, so the scan carries the tail after the last
    // newline into the next chunk. Lossy UTF-8 per chunk — a pattern
    // straddling a split multi-byte char is the known blind spot
    // (a pattern dialect revisits the decoding).
    let mut carry = String::new();
    // The verdict window: an ABSOLUTE deadline armed once, at the
    // attempt's Alive (this task's birth) — the beat_deadline
    // discipline, so unrelated wakeups never restart the countdown.
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let chunk = tokio::select! {
            received = feed.recv() => match received {
                Ok(chunk) => chunk,
                // Fell behind the ring: resync and keep scanning (the
                // missed window could hold the match — a 1024-chunk
                // backlog means the child out-wrote the evaluator,
                // which a boot banner does not do).
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            // Any state transition after this task's start is the
            // attempt ending (the task is spawned at the Alive flip):
            // the watcher resets the fact — this watch just retires.
            changed = state.changed() => match changed {
                Ok(()) => return,
                Err(_) => return,
            },
            // The window burned out without a match: the daemon's
            // verdict. The watcher owns the ending — the ladder, the
            // `healthcheck-failed` banner, the corpse — this task
            // only names it and retires.
            _ = tokio::time::sleep_until(deadline) => {
                let _ = kill_tx.send(WatchEvent::Healthcheck);
                return;
            }
        };
        carry.push_str(&String::from_utf8_lossy(chunk.as_slice()));
        if carry.contains(&pattern) {
            // LATCHED — and the flip: the check GATES the rising →
            // alive transition, so the pass IS the transition. The
            // write is GUARDED (only a `Rising` attempt moves): a kill
            // may have claimed `Dying` in the instant between the
            // match and the flip, and a `Dying` claim must never be
            // overwritten (the counterpart of Drop's atomic claim).
            // Losing the race retires the watch silently — the
            // attempt's ending owns the fact. send_if_modified: the
            // losing branch must bump nothing — the killer's write
            // already spoke.
            let ready = state_tx.send_if_modified(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    true
                } else {
                    false
                }
            });
            if ready {
                health.send_replace(Health::Healthy);
            }
            return;
        }
        // Whole lines never re-scan: drop everything through the last
        // newline, keep the partial tail. A bounded carry keeps a
        // mute child's stream from growing it without a match — a
        // pattern longer than the cap can never land whole anyway
        // (it would need to fit between two newlines it does not
        // have), so trimming at 64 KiB is honest.
        if let Some(boundary) = carry.rfind('\n') {
            carry.drain(..=boundary);
        } else if carry.len() > 64 * 1024 {
            let keep = carry.len() - pattern.len().min(carry.len());
            carry.drain(..keep);
        }
    }
}

/// Watch one attempt survive its deadline — the survival proxy's
/// whole law: the attempt that is still alive to meet the deadline
/// has proved itself ("didn't crash on boot"), and the pass IS the
/// `rising → alive` transition. No feed (there is no line to watch)
/// and no kill channel (there is no verdict to name): a death before
/// the deadline is the crash path's ending — the watcher resets the
/// fact and this watch retires. The deadline is absolute, armed once
/// at the attempt's birth — the beat_deadline discipline.
pub async fn watch_survival(
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    check: Check,
) {
    let window = match check {
        // The raise path dispatches on the variant: the log watch
        // owns the feed and never reaches the clock; the probes own
        // their endpoints.
        Check::Timeout(window) => window,
        Check::Log { .. } | Check::Http { .. } | Check::Port { .. } | Check::Uds { .. } => return,
    };
    let deadline = tokio::time::Instant::now() + window;
    tokio::select! {
        // Survived to the deadline: the same guarded flip as the log
        // watch — only a `Rising` attempt moves, and a `Dying` claim
        // (a stop landing in the deadline's instant) latches nothing.
        // send_if_modified: the losing branch bumps nothing.
        _ = tokio::time::sleep_until(deadline) => {
            let ready = state_tx.send_if_modified(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    true
                } else {
                    false
                }
            });
            if ready {
                health.send_replace(Health::Healthy);
            }
        }
        // A death before the deadline: the attempt survived nothing —
        // the crash path owns the ending and the fact's reset; this
        // watch retires silently (the gate never opens on a corpse).
        // Both arms retire: the sender's drop (Err) is the same
        // silence as a transition (Ok).
        _ = state.changed() => {}
    }
}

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
async fn run_watch_loop<F, Fut, S>(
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

/// How the latch phase ended — [`run_probe_loop`]'s verdict to its
/// caller. Only `Latched` may hand off to the continuous watch: a
/// window burn named the daemon's verdict (the kill is in flight),
/// and a retirement means the attempt is already ending — neither
/// may start a lifetime watch over a dying attempt.
enum LatchOutcome {
    /// The guarded flip landed: the attempt is `Alive`, the check
    /// latched.
    Latched,
    /// The verdict window burned out — the kill channel now carries
    /// the `healthcheck-failed` verdict.
    WindowBurned,
    /// The state moved out from under the watch (a death, a kill) —
    /// the crash path owns the ending.
    Retired,
}

/// The probes' shared LATCH skeleton — one shape, every daemon-side
/// probe a caller of it. The first probe fires immediately (a ready
/// endpoint latches on the first ask, not an interval late); each
/// failed probe re-arms the next ask a full interval out; the pass
/// is the guarded flip (only a `Rising` attempt moves — a `Dying`
/// claim is never overwritten, and a late pass after the kill
/// channel already named the verdict is equally impotent); a death
/// mid-poll retires the watch silently; and the window burning out
/// names the daemon's verdict through the kill channel. The
/// deadline is absolute, armed once at the attempt's birth — the
/// beat_deadline discipline. WHAT to ask is the caller's closure;
/// whether an ask passed is its bool. The WHY-it-ended is the
/// return: the continuous watch ([`run_watch_loop`]) may follow
/// only a `Latched` ending.
async fn run_probe_loop<F, Fut>(
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    window: Duration,
    mut probe_once: F,
) -> LatchOutcome
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + window;
    // The first probe fires immediately: an endpoint that was ready
    // before the attempt latches on the first ask, not an interval
    // late. Each failed probe re-arms the next ask a full interval
    // out.
    let mut next_probe = tokio::time::Instant::now();
    loop {
        tokio::select! {
            // The window burned out without a pass: the daemon's
            // verdict — the same naming-and-retiring law as the
            // other evaluators'.
            _ = tokio::time::sleep_until(deadline) => {
                let _ = kill_tx.send(WatchEvent::Healthcheck);
                return LatchOutcome::WindowBurned;
            }
            _ = tokio::time::sleep_until(next_probe) => {
                let passed = probe_once().await;
                if passed {
                    // LATCHED — the guarded flip (see the doc): a
                    // late pass after the kill channel already named
                    // the verdict is equally impotent — the watcher's
                    // kill moves the state out of `Rising` first.
                    // send_if_modified: the losing branch bumps
                    // nothing.
                    let ready = state_tx.send_if_modified(|attempt_state| {
                        if matches!(attempt_state, State::Rising) {
                            *attempt_state = State::Alive;
                            true
                        } else {
                            false
                        }
                    });
                    if ready {
                        health.send_replace(Health::Healthy);
                        return LatchOutcome::Latched;
                    }
                    // The flip never landed: the attempt was moved
                    // out of `Rising` under us (a kill in flight) —
                    // the ending is spoken; this watch retires.
                    return LatchOutcome::Retired;
                }
                next_probe = tokio::time::Instant::now() + PROBE_INTERVAL;
            }
            // A death mid-poll: the crash path owns the ending and
            // the fact's reset; this watch retires silently. Both
            // arms retire — the sender's drop (Err) is the same
            // silence as a transition (Ok).
            _ = state.changed() => return LatchOutcome::Retired,
        }
    }
}

/// Poll one attempt's URL until it answers the expected status — the
/// http probe's law: the daemon executes the probe (the localhost
/// control plane), asking at the shared probe interval while the
/// verdict window is open, and the first conforming response IS the
/// `rising → alive` transition. No feed is touched (the child's
/// output says nothing about an endpoint); the kill channel rides
/// while the window is open — a never-conforming endpoint burns the
/// window and draws the daemon's verdict like any other pending
/// check. The deadline is absolute, armed once at the attempt's
/// birth — the beat_deadline discipline.
///
/// CONTINUOUS MODE: a `frequency` on the check extends the latch
/// into [`run_watch_loop`] — the first success opens the gates AND
/// starts the watch (the latch is the ENTRY), and the probe
/// re-asks at the cadence for the attempt's whole life, moving the
/// attempt through `alive`/`degraded` by the twin-stroke law. A
/// `Latched` latch is the ONLY handoff — a burned window or a
/// retired watch never starts a lifetime watch over a dying
/// attempt. Absent `frequency` the evaluator returns after the
/// latch — the latch-once behavior, byte-for-byte.
///
/// The `speak` closure rides into the watch: the metadata's
/// [`ProcessMetadata::write_banner`], so each landed transition is
/// a separator line on the screen and the fan-out (`degraded` /
/// `recovered`) — the operator reading a dump sees the boundary
/// where it happened.
pub async fn probe_http<S>(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    check: Check,
    speak: S,
) where
    S: FnMut(&str),
{
    let (window, url, expected, frequency) = match check {
        Check::Http {
            url,
            status,
            timeout,
            frequency,
        } => (
            timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
            url,
            status.unwrap_or(200),
            frequency,
        ),
        // The raise path dispatches on the variant: the feed, clock,
        // and connect watches never reach the poller.
        Check::Log { .. } | Check::Timeout(_) | Check::Port { .. } | Check::Uds { .. } => return,
    };
    // The client is built once per evaluator (reqwest pools; a
    // localhost probe reuses nothing much, but the build is cheap
    // and one client per watch keeps the law local). A build failure
    // is a never-passing check by construction — retire; the verdict
    // window will name it.
    let client = match reqwest::Client::builder().build() {
        Ok(client) => client,
        Err(_) => return,
    };
    // THE LATCH: the shared skeleton, the per-probe bound the
    // shared 2s knob (a hung endpoint is a failed probe, not a
    // parked one — the WINDOW decides pending-vs-verdict, the knob
    // decides hung-vs-answered).
    let outcome = run_probe_loop(
        state.clone(),
        state_tx.clone(),
        health.clone(),
        kill_tx,
        window,
        || probe_once(&client, &url, expected, PROBE_REQUEST_TIMEOUT),
    )
    .await;
    // THE WATCH: only a latched latch extends into the continuous
    // poller, and only when the check declared a cadence. The
    // per-probe bound rides the DUAL ROLE — the check's own
    // `timeout` value now bounds each watch-probe (a probe that
    // exceeds it is a failed probe, and a failed probe degrades).
    if matches!(outcome, LatchOutcome::Latched)
        && let Some(frequency) = frequency
    {
        run_watch_loop(state, state_tx, health, frequency, speak, || {
            probe_once(&client, &url, expected, window)
        })
        .await;
    }
}

/// One probe: GET the URL, bounded by the given per-probe deadline,
/// and judge only the status. Everything else — connection refused
/// (endpoint not up yet), a hung endpoint (the deadline bites), a
/// malformed URL, DNS garbage (config that probes nothing) — is a
/// failed probe: the check stays pending and the verdict window
/// decides. The BOUND is the caller's: the latch probes ride the
/// shared 2s knob, the continuous watch-probes ride the check's own
/// `timeout` (the dual role).
async fn probe_once(client: &reqwest::Client, url: &str, expected: u16, bound: Duration) -> bool {
    match tokio::time::timeout(bound, client.get(url).send()).await {
        Ok(Ok(response)) => response.status().as_u16() == expected,
        Ok(Err(_)) | Err(_) => false,
    }
}

/// Poll one attempt's address until a TCP connect succeeds — the
/// port probe's whole law: the daemon executes the probe (the
/// localhost control plane), asking at the shared probe interval
/// while the verdict window is open, and the first connect that
/// lands IS the `rising → alive` transition. A bare connect is the
/// verdict: someone is listening (the protocol above the port says
/// nothing the daemon could judge). No feed is touched; the kill
/// channel rides — a never-listening address burns the window and
/// draws the daemon's verdict. The deadline is absolute, armed once
/// at the attempt's birth — the beat_deadline discipline.
///
/// CONTINUOUS MODE: a `frequency` on the check extends the latch
/// into [`run_watch_loop`] — the first success opens the gates AND
/// starts the watch (the latch is the ENTRY), and the connect
/// re-asks at the cadence for the attempt's whole life, moving the
/// attempt through `alive`/`degraded` by the twin-stroke law (the
/// listener dropping mid-life degrades; the re-bind recovers). A
/// `Latched` latch is the ONLY handoff — a burned window or a
/// retired watch never starts a lifetime watch over a dying
/// attempt. Absent `frequency` the evaluator returns after the
/// latch — the latch-once behavior, byte-for-byte.
///
/// The `speak` closure rides into the watch: the metadata's
/// [`ProcessMetadata::write_banner`], so each landed transition is
/// a separator line on the screen and the fan-out (`degraded` /
/// `recovered`) — the operator reading a dump sees the boundary
/// where it happened.
pub async fn probe_port<S>(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    check: Check,
    speak: S,
) where
    S: FnMut(&str),
{
    let (window, address, frequency) = match check {
        Check::Port {
            host,
            port,
            timeout,
            frequency,
        } => (
            timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
            format!("{host}:{port}"),
            frequency,
        ),
        // The raise path dispatches on the variant: the feed, clock,
        // and endpoint watches never reach the connect probe.
        Check::Log { .. } | Check::Timeout(_) | Check::Http { .. } | Check::Uds { .. } => return,
    };
    // THE LATCH: the shared skeleton, the per-connect bound the
    // shared 2s knob (a black-hole address is a failed probe, not a
    // parked one — the WINDOW decides pending-vs-verdict, the knob
    // decides hung-vs-answered).
    let outcome = run_probe_loop(
        state.clone(),
        state_tx.clone(),
        health.clone(),
        kill_tx,
        window,
        || connect_once(&address, PROBE_REQUEST_TIMEOUT),
    )
    .await;
    // THE WATCH: only a latched latch extends into the continuous
    // poller, and only when the check declared a cadence. The
    // per-connect bound rides the DUAL ROLE — the check's own
    // `timeout` value now bounds each watch-connect (a connect that
    // exceeds it is a failed probe, and a failed probe degrades).
    if matches!(outcome, LatchOutcome::Latched)
        && let Some(frequency) = frequency
    {
        run_watch_loop(state, state_tx, health, frequency, speak, || {
            connect_once(&address, window)
        })
        .await;
    }
}

/// Poll one attempt's socket path until a Unix-stream connect
/// succeeds — the uds probe's whole law: the daemon executes the
/// probe (the localhost control plane), asking at the shared probe
/// interval while the verdict window is open, and the first connect
/// that lands IS the `rising → alive` transition. A bare connect is
/// the verdict: the path is not merely present but SERVED — the
/// exists-but-deaf trap (a socket file can outlive its listener)
/// means existence alone never opens a gate. No feed is touched; the
/// kill channel rides — a never-binding path burns the window and
/// draws the daemon's verdict. The deadline is absolute, armed once
/// at the attempt's birth — the beat_deadline discipline.
///
/// CONTINUOUS MODE: a `frequency` on the check extends the latch
/// into [`run_watch_loop`] — the first success opens the gates AND
/// starts the watch (the latch is the ENTRY), and the connect
/// re-asks at the cadence for the attempt's whole life, moving the
/// attempt through `alive`/`degraded` by the twin-stroke law (an
/// unlink mid-life degrades, a re-bind recovers — and the
/// exists-but-deaf trap degrades too: the continuous rule is
/// STRICTER than the latch rule, a deaf path is no longer granted
/// the pending grace). A `Latched` latch is the ONLY handoff — a
/// burned window or a retired watch never starts a lifetime watch
/// over a dying attempt. Absent `frequency` the evaluator returns
/// after the latch — the latch-once behavior, byte-for-byte.
///
/// The `speak` closure rides into the watch: the metadata's
/// [`ProcessMetadata::write_banner`], so each landed transition is
/// a separator line on the screen and the fan-out (`degraded` /
/// `recovered`) — the operator reading a dump sees the boundary
/// where it happened.
pub async fn probe_uds<S>(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    check: Check,
    speak: S,
) where
    S: FnMut(&str),
{
    let (window, path, frequency) = match check {
        Check::Uds {
            path,
            timeout,
            frequency,
        } => (timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT), path, frequency),
        // The raise path dispatches on the variant: the feed, clock,
        // and endpoint watches never reach the connect probe.
        Check::Log { .. } | Check::Timeout(_) | Check::Http { .. } | Check::Port { .. } => return,
    };
    // THE LATCH: the shared skeleton, the per-connect bound the
    // shared 2s knob (a black-hole path is a failed probe, not a
    // parked one — the WINDOW decides pending-vs-verdict, the knob
    // decides hung-vs-answered).
    let outcome = run_probe_loop(
        state.clone(),
        state_tx.clone(),
        health.clone(),
        kill_tx,
        window,
        || connect_uds_once(&path, PROBE_REQUEST_TIMEOUT),
    )
    .await;
    // THE WATCH: only a latched latch extends into the continuous
    // poller, and only when the check declared a cadence. The
    // per-connect bound rides the DUAL ROLE — the check's own
    // `timeout` value now bounds each watch-connect (a connect that
    // exceeds it is a failed probe, and a failed probe degrades).
    if matches!(outcome, LatchOutcome::Latched)
        && let Some(frequency) = frequency
    {
        run_watch_loop(state, state_tx, health, frequency, speak, || {
            connect_uds_once(&path, window)
        })
        .await;
    }
}

/// One probe: a TCP connect, bounded by the given per-connect
/// deadline. A refusal (nobody bound yet) and a black-hole address
/// (the deadline bites) are failed probes: the check stays pending
/// and the verdict window decides. The stream itself drops — the
/// connect IS the evidence; the protocol above the port says
/// nothing the daemon could judge. The BOUND is the caller's: the
/// latch probes ride the shared 2s knob, the continuous
/// watch-probes ride the check's own `timeout` (the dual role).
async fn connect_once(address: &str, bound: Duration) -> bool {
    match tokio::time::timeout(bound, tokio::net::TcpStream::connect(address)).await {
        Ok(Ok(_stream)) => true,
        Ok(Err(_)) | Err(_) => false,
    }
}

/// One probe: a Unix-stream connect, bounded by the given
/// per-connect deadline. A missing path, a path nobody has bound
/// yet, and the exists-but-deaf trap (a plain file or orphaned
/// socket wearing the name — the connect fails) are failed probes,
/// as is a black-hole path (the deadline bites): the check stays
/// pending and the verdict window decides. The stream itself drops
/// — the connect IS the evidence; the protocol above the socket
/// says nothing the daemon could judge. The BOUND is the caller's:
/// the latch probes ride the shared 2s knob, the continuous
/// watch-probes ride the check's own `timeout` (the dual role).
async fn connect_uds_once(path: &str, bound: Duration) -> bool {
    match tokio::time::timeout(bound, tokio::net::UnixStream::connect(path)).await {
        Ok(Ok(_stream)) => true,
        Ok(Err(_)) | Err(_) => false,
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use crate::entity::Check;
    use crate::entity::Health;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;

    /// Metadata with an open fanout — the evaluator's stage.
    fn metadata() -> Arc<ProcessMetadata> {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            ProcessInstruction {
                process: ProcessName::new("postgres"),
                preset: PresetName::new("default"),
                cmd: "/bin/sh".to_string(),
                args: Vec::new(),
                cwd: None,
                config_dir: PathBuf::new(),
                env: crate::entity::EnvLayers {
                    process_env_file: None,
                    process_env: Default::default(),
                    preset_env_file: None,
                    preset_env: Default::default(),
                },
                watchs: crate::entity::WatchLayers::default(),
                depends_on: Vec::new(),
                stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
                snapshot_file: None,
                pre_spawn: Vec::new(),
                postmortem: Vec::new(),
                check: None,
            },
        );
        Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ))
    }

    fn log_check(pattern: &str) -> Check {
        Check::Log {
            pattern: pattern.to_string(),
            timeout: None,
        }
    }

    fn log_check_with_timeout(pattern: &str, secs: u64) -> Check {
        Check::Log {
            pattern: pattern.to_string(),
            timeout: Some(Duration::from_secs(secs)),
        }
    }

    /// A kill channel with its receiving end — the timeout verdict's
    /// destination (the same std unbounded channel the handle uses,
    /// sync-send Drop-safe).
    fn kill_channel() -> (
        tokio::sync::mpsc::UnboundedSender<crate::entity::WatchEvent>,
        tokio::sync::mpsc::UnboundedReceiver<crate::entity::WatchEvent>,
    ) {
        tokio::sync::mpsc::unbounded_channel()
    }

    /// Wait until the predicate holds or the deadline passes — the
    /// evaluator is a spawned task on the same runtime; the test YIELDS
    /// between polls (a blocking sleep would starve it).
    async fn wait_for(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("predicate never held within 3s");
    }

    /// THE GATE'S LAW: the check passes and the attempt moves
    /// `Rising → Alive` — alive means READY, not merely executing —
    /// with the health fact latching healthy in the same stroke. The
    /// raise path arms `Rising` + pending; the evaluator's latch is
    /// the transition.
    #[tokio::test]
    async fn the_latch_flips_a_rising_attempt_alive() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("database system is ready");
        let (kill_tx, _kill_rx) = kill_channel();
        tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        assert_eq!(*meta.health.borrow(), Health::Pending);
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"2026-01-01 LOG:  database system is ready to accept connections\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
    }

    /// The flip is GUARDED: only a `Rising` attempt moves. A kill may
    /// have claimed `Dying` in the instant between the match and the
    /// flip — a `Dying` claim must never be overwritten (the
    /// counterpart of Drop's atomic claim), and a dying attempt
    /// latches nothing: its ending owns the fact.
    #[tokio::test]
    async fn the_latch_never_overwrites_a_dying_claim() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Dying);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("database system is ready");
        let (kill_tx, _kill_rx) = kill_channel();
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"database system is ready\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the claim stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task latched nothing — the ending owns the fact"
        );
    }

    #[tokio::test]
    async fn a_pattern_split_across_chunks_still_latches() {
        // The pump's chunk boundaries are read-timing dependent — the
        // evaluator must carry the partial line across chunks.
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("ready to accept");
        let (kill_tx, _kill_rx) = kill_channel();
        tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"LOG:  database system is ready to".to_vec(),
            ))
            .expect("the subscriber is live");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*meta.health.borrow(), Health::Pending, "no premature latch");
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b" accept connections\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| *meta.health.borrow() == Health::Healthy).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Alive,
            "the split match still gates the transition"
        );
    }

    #[tokio::test]
    async fn an_unspoken_pattern_stays_pending_and_the_task_retires_on_death() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("never spoken");
        let (kill_tx, mut kill_rx) = kill_channel();
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        // Noise that does not match: nothing moves — the task
        // itself never writes facts (the raise path armed pending;
        // this watch only ever latches, and only on a match).
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"starting up\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*meta.health.borrow(), Health::Pending);
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);

        // The attempt ends: the state moves, the watch retires (the
        // watcher — not this task — owns the fact's reset in prod).
        meta.state.send_replace(crate::entity::State::Crashed(
            crate::entity::CrashReason::Exited(Some(1)),
        ));
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task never touched the fact on death — the watcher owns the reset"
        );
        assert!(
            matches!(
                *meta.state.borrow(),
                crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
            ),
            "the task flipped nothing — the ending stands"
        );
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a death retirement names no verdict — the ending was not ours"
        );
    }

    #[tokio::test]
    async fn the_burned_window_names_the_verdict_through_the_kill_channel() {
        // The method's timeout is the verdict window: a check that
        // never passes within it hands `WatchEvent::Healthcheck` to
        // the attempt's kill channel — the watcher's ending, not this
        // task's (the task only names it and retires). An absolute
        // deadline armed at birth bounds the wait.
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = log_check_with_timeout("never spoken", 0);
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    }

    /// THE SURVIVAL LAW: the attempt that is alive to meet the
    /// deadline has proved itself — the pass IS the transition, and
    /// the health fact latches healthy in the same stroke. No feed,
    /// no verdict: the clock alone decides.
    #[tokio::test]
    async fn the_survival_deadline_flips_a_survivor_alive() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(Duration::ZERO);
        tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
    }

    /// A death before the deadline is the crash path's ending: the
    /// watch retires silently, the flip never lands, and the fact
    /// stays as the raise armed it — the gate never opens on a
    /// corpse.
    #[tokio::test]
    async fn a_death_before_the_deadline_retires_the_survival_watch_silently() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(Duration::from_secs(60));
        let task = tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        meta.state.send_replace(crate::entity::State::Crashed(
            crate::entity::CrashReason::Exited(Some(0)),
        ));
        wait_for(|| task.is_finished()).await;
        assert!(
            matches!(
                *meta.state.borrow(),
                crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(0))),
            ),
            "the crash path's ending stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the watch latched nothing — the ending owns the fact"
        );
    }

    /// The flip is guarded here too: a stop claiming `Dying` in the
    /// deadline's instant is never overwritten, and a dying attempt
    /// latches nothing — the same counterpart of Drop's atomic claim
    /// the log watch honors.
    #[tokio::test]
    async fn the_survival_flip_never_overwrites_a_dying_claim() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Dying);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(Duration::ZERO);
        let task = tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the claim stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the deadline latched nothing — the ending owns the fact"
        );
    }

    /// A one-answer localhost server: every connection gets this
    /// canned HTTP response, then the socket closes. Ephemeral port —
    /// the law is the status, not the address. One head read before
    /// the answer (a GET head is one read's worth on loopback).
    async fn canned_status_server(status_line: &'static str, body: &'static str) -> u16 {
        use tokio::io::AsyncReadExt;
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the test server binds");
        let port = listener.local_addr().expect("the bound address").port();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(_) => return,
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let head = format!(
                        "{status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.flush().await;
                });
            }
        });
        port
    }

    /// A flip-status server: each connection re-reads the flag at the
    /// ask — `200 OK` while it holds true, `404 Not Found` while
    /// false — the in-process double for the continuous watch (the
    /// latch passes on true; flip false and the watch degrades; flip
    /// true and it recovers). The phase is the flag's AT the probe,
    /// never at the server's boot.
    /// A flip LISTENER — the port watch's stage: `serving == true`
    /// holds a bound listener (connects succeed), `serving == false`
    /// drops it (connects refuse — the only flap a connect probe can
    /// see). The re-bind rides the same port: the dropped listener's
    /// queued connections die by RST (never TIME_WAIT), so the
    /// kernel frees the port within the 10ms poll. The listen
    /// backlog absorbs the probes (a completed handshake is all the
    /// probe wants — nobody must accept).
    async fn flip_listener_server(serving: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the stage binds");
        let port = listener.local_addr().expect("the bound address").port();
        tokio::spawn(async move {
            let mut held = Some(listener);
            loop {
                match (
                    serving.load(std::sync::atomic::Ordering::Relaxed),
                    held.take(),
                ) {
                    (true, None) => {
                        held = tokio::net::TcpListener::bind(("127.0.0.1", port))
                            .await
                            .ok();
                    }
                    (false, Some(l)) => drop(l),
                    (true, Some(l)) => held = Some(l),
                    (false, None) => {}
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        port
    }

    /// A flip SOCKET stage — the uds watch's stage: `serving == true`
    /// holds a bound listener (connects succeed), `serving == false`
    /// drops it — and a dropped UnixListener LEAVES ITS FILE: the
    /// exists-but-deaf trap, the connect's ENOTSOCK/ECONNREFUSED.
    /// The re-bind clears the stale file first (the poltergeist law —
    /// a deaf file blocks the bind) then binds anew. The listen
    /// backlog absorbs the probes; nobody must accept.
    async fn flip_socket_server(
        serving: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "necroproc-uds-flipwatch-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).expect("the stage binds");
        let bound = path.clone();
        tokio::spawn(async move {
            let path = bound;
            let mut held = Some(listener);
            loop {
                match (
                    serving.load(std::sync::atomic::Ordering::Relaxed),
                    held.take(),
                ) {
                    (true, None) => {
                        let _ = std::fs::remove_file(&path);
                        held = tokio::net::UnixListener::bind(&path).ok();
                    }
                    (false, Some(l)) => drop(l),
                    (true, Some(l)) => held = Some(l),
                    (false, None) => {}
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        path
    }

    async fn flip_status_server(healthy: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
        use tokio::io::AsyncReadExt;
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the test server binds");
        let port = listener.local_addr().expect("the bound address").port();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(_) => return,
                };
                let healthy = healthy.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let (status, body) = if healthy.load(std::sync::atomic::Ordering::Relaxed) {
                        ("HTTP/1.1 200 OK", "OK")
                    } else {
                        ("HTTP/1.1 404 Not Found", "nope")
                    };
                    let head = format!(
                        "{status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.flush().await;
                });
            }
        });
        port
    }

    /// A stalling-status server: `200 OK` instantly while the flag
    /// holds false, `200 OK` after a 400ms think while true — the
    /// in-process SLOW endpoint. The dual-role law's double: the
    /// latch (bounded by the shared 2s knob) rides the instant
    /// answers, the watch (bounded by the check's own `timeout`)
    /// rides the stalls.
    async fn stalling_status_server(stalled: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
        use tokio::io::AsyncReadExt;
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the test server binds");
        let port = listener.local_addr().expect("the bound address").port();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(_) => return,
                };
                let stalled = stalled.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    if stalled.load(std::sync::atomic::Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                    let head =
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.flush().await;
                });
            }
        });
        port
    }

    /// THE CONTINUOUS WATCH'S WHOLE RHYTHM: the latch opens the
    /// gates (`frequency` present), the endpoint turns sour, and the
    /// watch DEGRADES the attempt — `alive → degraded` with health
    /// `failed` in the SAME stroke (the twin-fact law) — then turns
    /// healthy again and the watch SELF-RECOVERS (`degraded →
    /// alive`, health `healthy`). No verdict ever draws (the kill
    /// channel stays empty — Degraded is not death), and the
    /// attempt counter never moves (a degraded attempt is the SAME
    /// attempt).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_continuous_watch_degrades_and_self_recovers_in_twin_strokes() {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let healthy = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_status_server(healthy.clone()).await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The spoken transitions: each LANDED flip speaks — the
        // separator grammar's mid-attempt voices.
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch: alive + healthy, the gates' opening stroke.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
        let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

        // The sour turn: the next watch-probe fails → degraded, and
        // the fact rides WITH it — one writer, two facts.
        healthy.store(false, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the twin stroke: degraded carries failed with it"
        );

        // The recovery: healthy again, the next passing probe
        // returns BOTH facts — self-recovery, no operator action.
        healthy.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin stroke back: alive carries healthy with it"
        );

        // No verdict, no new attempt: Degraded is not death.
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a failing probe never names the verdict"
        );
        assert_eq!(
            meta.attempts.load(Ordering::Relaxed),
            attempts_at_latch,
            "a degradation is the same attempt"
        );
        // THE SPOKEN WORDS: exactly the two transitions, in order —
        // the latch itself speaks nothing.
        wait_for(|| spoken.lock().expect("the spoken lock").len() == 2).await;
        assert_eq!(
            &*spoken.lock().expect("the spoken lock"),
            &["degraded".to_string(), "recovered".to_string()],
            "each landed flip spoke its word, once, in order"
        );
    }

    /// THE PORT WATCH: the same twin-stroke law over the connect
    /// probe — the listener dropping mid-life degrades (a refused
    /// connect is a failed probe), the re-bind self-recovers, the
    /// child is never touched, and each landed flip speaks its word.
    /// The latch itself speaks nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_port_watch_degrades_and_self_recovers_when_the_listener_moves() {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let serving = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_listener_server(serving.clone()).await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The spoken transitions: each LANDED flip speaks — the
        // separator grammar's mid-attempt voices.
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_port(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch: alive + healthy, the gates' opening stroke.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
        let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

        // The listener drops: the next watch-connect refuses →
        // degraded, and the fact rides WITH it — one writer, two
        // facts.
        serving.store(false, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the twin stroke: degraded carries failed with it"
        );

        // The re-bind: the next passing connect returns BOTH facts —
        // self-recovery, no operator action.
        serving.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin stroke back: alive carries healthy with it"
        );

        // No verdict, no new attempt: Degraded is not death.
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a refused connect never names the verdict"
        );
        assert_eq!(
            meta.attempts.load(Ordering::Relaxed),
            attempts_at_latch,
            "a degradation is the same attempt"
        );
        // THE SPOKEN WORDS: exactly the two transitions, in order —
        // the latch itself speaks nothing.
        wait_for(|| spoken.lock().expect("the spoken lock").len() == 2).await;
        assert_eq!(
            &*spoken.lock().expect("the spoken lock"),
            &["degraded".to_string(), "recovered".to_string()],
            "each landed flip spoke its word, once, in order"
        );
    }

    /// THE UDS WATCH, both failure flavors: the exists-but-deaf trap
    /// (the listener drops, the FILE STAYS — the connect refuses) and
    /// the plain unlink (the path vanishes — ENOENT) BOTH degrade,
    /// each re-bind recovers, the child is never touched, and each
    /// landed flip speaks its word. The continuous rule is STRICTER
    /// than the latch rule: a deaf path, granted the pending grace
    /// during the latch, is a failed probe in the watch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_uds_watch_degrades_and_self_recovers_when_the_path_moves() {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let serving = std::sync::Arc::new(AtomicBool::new(true));
        let path = flip_socket_server(serving.clone()).await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Uds {
            path: path.display().to_string(),
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The spoken transitions: each LANDED flip speaks — the
        // separator grammar's mid-attempt voices.
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_uds(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch: alive + healthy, the gates' opening stroke.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
        let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

        // ACT 1 — THE EXISTS-BUT-DEAF TRAP: the listener drops, the
        // file stays, the connect refuses → degraded, the fact rides
        // WITH it — one writer, two facts.
        serving.store(false, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the deaf trap degrades: degraded carries failed with it"
        );

        // The re-bind clears the stale file and serves again → the
        // next passing connect returns BOTH facts — self-recovery.
        serving.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin stroke back: alive carries healthy with it"
        );

        // ACT 2 — THE PLAIN UNLINK: the path vanishes while the
        // listener is still held — the connect's ENOENT degrades.
        std::fs::remove_file(&path).expect("the unlink lands");
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the unlink degrades too"
        );

        // The re-bind (the stale-file clear is a no-op here) →
        // recovered. The 30ms gap lets the stage process the drop
        // tick before the re-bind tick (a 10ms poll runs the stage).
        serving.store(false, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(30)).await;
        serving.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the recovery after the unlink"
        );

        // No verdict, no new attempt: Degraded is not death.
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a failing connect never names the verdict"
        );
        assert_eq!(
            meta.attempts.load(Ordering::Relaxed),
            attempts_at_latch,
            "a degradation is the same attempt"
        );
        // THE SPOKEN WORDS: exactly the four transitions, in order —
        // the latch itself speaks nothing.
        wait_for(|| spoken.lock().expect("the spoken lock").len() == 4).await;
        assert_eq!(
            &*spoken.lock().expect("the spoken lock"),
            &[
                "degraded".to_string(),
                "recovered".to_string(),
                "degraded".to_string(),
                "recovered".to_string(),
            ],
            "each landed flip spoke its word, once, in order"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// THE RETIRE LAW: the watch lives only while the state is one
    /// of the two living shapes it owns. A `Dying` move (a kill in
    /// flight) retires it — and a healthy endpoint afterwards must
    /// NOT resurrect the dying attempt: the recovery stroke is
    /// guarded, `Dying` is nobody's to flip from the watch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_watch_retires_on_a_death_and_never_strokes_a_shape_it_does_not_own() {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let healthy = std::sync::Arc::new(AtomicBool::new(false));
        let port = flip_status_server(healthy.clone()).await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, _kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The latch needs a passing probe FIRST — boot healthy, let
        // it latch, then sour.
        healthy.store(true, Ordering::Relaxed);
        let task = tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        healthy.store(false, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;

        // THE KILL IN FLIGHT: Dying lands under the watch.
        meta.state.send_replace(crate::entity::State::Dying);
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the watch retired without a stroke"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the watch never touched the fact on the way out"
        );

        // The endpoint recovers — the dead attempt stays dead.
        healthy.store(true, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "a recovery stroke never resurrects a dying attempt"
        );
    }

    /// THE DUAL ROLE: the check's `timeout` is the verdict window
    /// during the latch AND the per-probe bound in the watch. The
    /// endpoint answers instantly at the latch (the 2s-knob-bounded
    /// latch probes ride through), then stalls 400ms — longer than
    /// the 300ms `timeout` — and every watch-probe now TIMES OUT:
    /// a probe that exceeds the bound is a FAILED probe, and a
    /// failed probe DEGRADES.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_probe_slower_than_the_timeout_is_a_failed_probe_that_degrades() {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let stalled = std::sync::Arc::new(AtomicBool::new(false));
        let port = stalling_status_server(stalled.clone()).await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_millis(300)),
            frequency: Some(Duration::from_millis(50)),
        };
        tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        // The latch rides the instant answers: alive before the
        // first stall can land.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);

        // THE STALL: 400ms answers against a 300ms bound — the
        // timeout IS the failed probe.
        stalled.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Degraded).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "a timed-out probe degrades with its fact"
        );
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a stalled endpoint in the watch degrades — it never verdicts"
        );
    }

    /// THE PROBE'S LAW: the first response carrying the expected
    /// status IS the transition — the daemon executes the probe (the
    /// in-process server is the endpoint), the flip lands within a
    /// probe interval of the conforming answer, and the latch rides
    /// the same stroke as every other evaluator's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_http_probe_flips_when_the_endpoint_answers_the_status() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let port = canned_status_server("HTTP/1.1 200 OK", "OK").await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: None,
            frequency: None,
        };
        let task = tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a passing probe names no verdict"
        );
    }

    /// A never-conforming endpoint burns the window: every probe
    /// answers the WRONG status, the check stays pending, and the
    /// verdict window names the daemon's verdict through the kill
    /// channel — the same ending the log watch draws for a mute
    /// child, pointed at an endpoint instead of a feed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_http_probe_names_the_verdict_when_the_status_never_matches() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let port = canned_status_server("HTTP/1.1 500 Internal Server Error", "nope").await;
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(1)),
            frequency: None,
        };
        let task = tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    }

    /// THE CONNECT PROBE'S LAW: the first TCP connect that lands IS
    /// the transition — a bare connect proves someone is listening,
    /// the flip is the same guarded stroke as every other
    /// evaluator's, and a passing probe names no verdict.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_port_probe_flips_when_someone_is_listening() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the test listener binds");
        let port = listener.local_addr().expect("the bound address").port();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: None,
            frequency: None,
        };
        let task = tokio::spawn(super::probe_port(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a passing probe names no verdict"
        );
        drop(listener);
    }

    /// A never-listening address burns the window: every connect is
    /// refused (the listener is gone before the probe arms), the
    /// check stays pending, and the verdict window names the daemon's
    /// verdict through the kill channel.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_port_probe_names_the_verdict_when_nobody_ever_listens() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        // Reserve an ephemeral port, then drop the listener: the
        // address refuses connects (nobody bound). The reclaim race
        // (the kernel handing the port to another process within the
        // second the probe runs) is the test's only exposure.
        let port = {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("the reservation binds");
            listener.local_addr().expect("the bound address").port()
        };
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(1)),
            frequency: None,
        };
        let task = tokio::spawn(super::probe_port(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    }

    /// THE UDS PROBE'S LAW: the first Unix-stream connect that lands
    /// IS the transition — a bare connect proves the path is served,
    /// the flip is the same guarded stroke as every other
    /// evaluator's, and a passing probe names no verdict.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_uds_probe_flips_when_the_path_accepts_the_connect() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let path =
            std::env::temp_dir().join(format!("necroproc-uds-flip-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).expect("the test listener binds");
        let path_string = path.display().to_string();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Uds {
            path: path_string.clone(),
            timeout: None,
            frequency: None,
        };
        let task = tokio::spawn(super::probe_uds(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a passing probe names no verdict"
        );
        drop(listener);
        let _ = std::fs::remove_file(&path);
    }

    /// THE EXISTS-BUT-DEAF TRAP: the path EXISTING proves nothing —
    /// a plain file wearing the socket's name refuses every connect,
    /// the check stays pending, and the verdict window names the
    /// daemon's verdict. Existence alone never opens a gate; the
    /// connect is the evidence.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_uds_probe_names_the_verdict_when_the_path_is_deaf() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        // A PLAIN FILE at the path: it exists (a stat would pass),
        // but nothing is listening — every connect fails (ENOTSOCK).
        let path =
            std::env::temp_dir().join(format!("necroproc-uds-deaf-{}.sock", std::process::id()));
        std::fs::write(&path, b"not a socket").expect("the plain file");
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Uds {
            path: path.display().to_string(),
            timeout: Some(Duration::from_secs(1)),
            frequency: None,
        };
        let task = tokio::spawn(super::probe_uds(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
        let _ = std::fs::remove_file(&path);
    }
}
