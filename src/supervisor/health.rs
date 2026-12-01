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
use std::sync::mpsc;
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
/// shared knob for every probe method (http today; port and uds as
/// they land); the config-visible cadence waits for Phase 7's
/// `frequency` and its duration format. Tune here, one place.
const PROBE_INTERVAL: Duration = Duration::from_millis(250);

/// One probe's own deadline — how long a single request may take
/// before it counts as a failed probe. A hung endpoint must not eat
/// the whole verdict window in one parked request; the shared knob
/// for every probe method (Phase 7 names the config-visible field).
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
    kill_tx: mpsc::Sender<WatchEvent>,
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
    // straddling a split multi-byte char is v1's known blind spot
    // (the regex amendment revisits the decoding).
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
            // attempt's ending owns the fact.
            let mut ready = false;
            state_tx.send_modify(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    ready = true;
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
    let seconds = match check {
        // The raise path dispatches on the variant: the log watch
        // owns the feed and never reaches the clock; the probes own
        // their endpoints.
        Check::Timeout(seconds) => seconds,
        Check::Log { .. } | Check::Http { .. } | Check::Port { .. } | Check::Uds { .. } => return,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    tokio::select! {
        // Survived to the deadline: the same guarded flip as the log
        // watch — only a `Rising` attempt moves, and a `Dying` claim
        // (a stop landing in the deadline's instant) latches nothing.
        _ = tokio::time::sleep_until(deadline) => {
            let mut ready = false;
            state_tx.send_modify(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    ready = true;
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

/// Poll one attempt's URL until it answers the expected status — the
/// http probe's whole law: the daemon executes the probe (the
/// localhost control plane), asking at the shared probe interval
/// while the verdict window is open, and the first conforming
/// response IS the `rising → alive` transition. No feed is touched
/// (the child's output says nothing about an endpoint); the kill
/// channel still rides — a never-conforming endpoint burns the
/// window and draws the daemon's verdict like any other pending
/// check. The deadline is absolute, armed once at the attempt's
/// birth — the beat_deadline discipline.
/// The probes' shared skeleton — one shape, every daemon-side probe
/// a caller of it. The first probe fires immediately (a ready
/// endpoint latches on the first ask, not an interval late); each
/// failed probe re-arms the next ask a full interval out; the pass
/// is the guarded flip (only a `Rising` attempt moves — a `Dying`
/// claim is never overwritten, and a late pass after the kill
/// channel already named the verdict is equally impotent); a death
/// mid-poll retires the watch silently; and the window burning out
/// names the daemon's verdict through the kill channel. The
/// deadline is absolute, armed once at the attempt's birth — the
/// beat_deadline discipline. WHAT to ask is the caller's closure;
/// whether an ask passed is its bool.
async fn run_probe_loop<F, Fut>(
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: mpsc::Sender<WatchEvent>,
    window: Duration,
    mut probe_once: F,
) where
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
                return;
            }
            _ = tokio::time::sleep_until(next_probe) => {
                let passed = probe_once().await;
                if passed {
                    // LATCHED — the guarded flip (see the doc): a
                    // late pass after the kill channel already named
                    // the verdict is equally impotent — the watcher's
                    // kill moves the state out of `Rising` first.
                    let mut ready = false;
                    state_tx.send_modify(|attempt_state| {
                        if matches!(attempt_state, State::Rising) {
                            *attempt_state = State::Alive;
                            ready = true;
                        }
                    });
                    if ready {
                        health.send_replace(Health::Healthy);
                    }
                    return;
                }
                next_probe = tokio::time::Instant::now() + PROBE_INTERVAL;
            }
            // A death mid-poll: the crash path owns the ending and
            // the fact's reset; this watch retires silently. Both
            // arms retire — the sender's drop (Err) is the same
            // silence as a transition (Ok).
            _ = state.changed() => {}
        }
    }
}

pub async fn probe_http(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: mpsc::Sender<WatchEvent>,
    check: Check,
) {
    let (window, url, expected) = match check {
        Check::Http {
            url,
            status,
            timeout,
        } => (
            timeout
                .map(Duration::from_secs)
                .unwrap_or(DEFAULT_CHECK_TIMEOUT),
            url,
            status.unwrap_or(200),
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
    run_probe_loop(state, state_tx, health, kill_tx, window, || {
        probe_once(&client, &url, expected)
    })
    .await;
}

/// One probe: GET the URL, bounded by the per-probe deadline, and
/// judge only the status. Everything else — connection refused
/// (endpoint not up yet), a hung endpoint (the deadline bites), a
/// malformed URL, DNS garbage (config that probes nothing) — is a
/// failed probe: the check stays pending and the verdict window
/// decides.
async fn probe_once(client: &reqwest::Client, url: &str, expected: u16) -> bool {
    match tokio::time::timeout(PROBE_REQUEST_TIMEOUT, client.get(url).send()).await {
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
pub async fn probe_port(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: mpsc::Sender<WatchEvent>,
    check: Check,
) {
    let (window, host, port) = match check {
        Check::Port {
            host,
            port,
            timeout,
        } => (
            timeout
                .map(Duration::from_secs)
                .unwrap_or(DEFAULT_CHECK_TIMEOUT),
            host,
            port,
        ),
        // The raise path dispatches on the variant: the feed, clock,
        // and endpoint watches never reach the connect probe.
        Check::Log { .. } | Check::Timeout(_) | Check::Http { .. } | Check::Uds { .. } => return,
    };
    let address = format!("{host}:{port}");
    run_probe_loop(state, state_tx, health, kill_tx, window, || {
        connect_once(&address)
    })
    .await;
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
pub async fn probe_uds(
    state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: mpsc::Sender<WatchEvent>,
    check: Check,
) {
    let (window, path) = match check {
        Check::Uds { path, timeout } => (
            timeout
                .map(Duration::from_secs)
                .unwrap_or(DEFAULT_CHECK_TIMEOUT),
            path,
        ),
        // The raise path dispatches on the variant: the feed, clock,
        // and endpoint watches never reach the connect probe.
        Check::Log { .. } | Check::Timeout(_) | Check::Http { .. } | Check::Port { .. } => return,
    };
    run_probe_loop(state, state_tx, health, kill_tx, window, || {
        connect_uds_once(&path)
    })
    .await;
}

/// One probe: a TCP connect, bounded by the per-probe deadline. A
/// refusal (nobody bound yet) and a black-hole address (the deadline
/// bites) are failed probes: the check stays pending and the verdict
/// window decides. The stream itself drops — the connect IS the
/// evidence; the protocol above the port says nothing the daemon
/// could judge.
async fn connect_once(address: &str) -> bool {
    match tokio::time::timeout(
        PROBE_REQUEST_TIMEOUT,
        tokio::net::TcpStream::connect(address),
    )
    .await
    {
        Ok(Ok(_stream)) => true,
        Ok(Err(_)) | Err(_) => false,
    }
}

/// One probe: a Unix-stream connect, bounded by the per-probe
/// deadline. A missing path, a path nobody has bound yet, and the
/// exists-but-deaf trap (a plain file or orphaned socket wearing the
/// name — the connect fails) are failed probes, as is a black-hole
/// path (the deadline bites): the check stays pending and the
/// verdict window decides. The stream itself drops — the connect IS
/// the evidence; the protocol above the socket says nothing the
/// daemon could judge.
async fn connect_uds_once(path: &str) -> bool {
    match tokio::time::timeout(PROBE_REQUEST_TIMEOUT, tokio::net::UnixStream::connect(path)).await {
        Ok(Ok(_stream)) => true,
        Ok(Err(_)) | Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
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
                env: crate::entity::EnvLayers {
                    process_env_file: None,
                    process_env: Default::default(),
                    preset_env_file: None,
                    preset_env: Default::default(),
                },
                depends_on: Vec::new(),
                stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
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
            timeout: Some(secs),
        }
    }

    /// A kill channel with its receiving end — the timeout verdict's
    /// destination (the same std unbounded channel the handle uses,
    /// sync-send Drop-safe).
    fn kill_channel() -> (
        std::sync::mpsc::Sender<crate::entity::WatchEvent>,
        std::sync::mpsc::Receiver<crate::entity::WatchEvent>,
    ) {
        std::sync::mpsc::channel()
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
        let (kill_tx, kill_rx) = kill_channel();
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
            kill_rx.recv_timeout(Duration::from_millis(50)).is_err(),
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
        let (kill_tx, kill_rx) = kill_channel();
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
        let check = Check::Timeout(0);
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
        let check = Check::Timeout(60);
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
        let check = Check::Timeout(0);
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: None,
        };
        let task = tokio::spawn(super::probe_http(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            kill_rx.recv_timeout(Duration::from_millis(50)).is_err(),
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(1),
        };
        let task = tokio::spawn(super::probe_http(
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: None,
        };
        let task = tokio::spawn(super::probe_port(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            kill_rx.recv_timeout(Duration::from_millis(50)).is_err(),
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(1),
        };
        let task = tokio::spawn(super::probe_port(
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Uds {
            path: path_string.clone(),
            timeout: None,
        };
        let task = tokio::spawn(super::probe_uds(
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            kill_rx.recv_timeout(Duration::from_millis(50)).is_err(),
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
        let (kill_tx, kill_rx) = kill_channel();
        let check = Check::Uds {
            path: path.display().to_string(),
            timeout: Some(1),
        };
        let task = tokio::spawn(super::probe_uds(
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
        let _ = std::fs::remove_file(&path);
    }
}
