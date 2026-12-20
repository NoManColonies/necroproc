//! The daemon-side probes — http, port, and uds polling behind ONE
//! latch skeleton ([`run_probe_loop`]): the guarded flip, the shared
//! cadence, and the burn verdict.

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::DEFAULT_CHECK_TIMEOUT;
use crate::entity::ProcessMetadata;
use crate::entity::State;
use crate::entity::WatchEvent;

use super::HealthyHooks;
use super::PROBE_INTERVAL;
use super::PROBE_REQUEST_TIMEOUT;
use super::continuous::run_watch_loop;
use super::land_ready;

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
    meta: std::sync::Arc<ProcessMetadata>,
    on_healthy: Option<HealthyHooks>,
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
                    // THE LANDING RULE (land_alive): the flip carries
                    // the walk's one dep re-consult — a direct dep
                    // that died mid-raise marks the fresh body
                    // `degraded(dependency)` instead of seeding a
                    // stuck `alive` over a dead closure. The losing
                    // branch bumps nothing.
                    if land_ready(&meta, true, on_healthy) {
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
pub(in crate::supervisor) async fn probe_http<S>(
    state: watch::Receiver<State>,
    meta: std::sync::Arc<ProcessMetadata>,
    on_healthy: Option<HealthyHooks>,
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
        meta.clone(),
        on_healthy,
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
        run_watch_loop(
            state,
            meta.state.clone(),
            meta.health.clone(),
            frequency,
            speak,
            || probe_once(&client, &url, expected, window),
        )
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
pub(super) async fn probe_once(
    client: &reqwest::Client,
    url: &str,
    expected: u16,
    bound: Duration,
) -> bool {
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
pub(in crate::supervisor) async fn probe_port<S>(
    state: watch::Receiver<State>,
    meta: std::sync::Arc<ProcessMetadata>,
    on_healthy: Option<HealthyHooks>,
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
        meta.clone(),
        on_healthy,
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
        run_watch_loop(
            state,
            meta.state.clone(),
            meta.health.clone(),
            frequency,
            speak,
            || connect_once(&address, window),
        )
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
pub(in crate::supervisor) async fn probe_uds<S>(
    state: watch::Receiver<State>,
    meta: std::sync::Arc<ProcessMetadata>,
    on_healthy: Option<HealthyHooks>,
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
        meta.clone(),
        on_healthy,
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
        run_watch_loop(
            state,
            meta.state.clone(),
            meta.health.clone(),
            frequency,
            speak,
            || connect_uds_once(&path, window),
        )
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
pub(super) async fn connect_once(address: &str, bound: Duration) -> bool {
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
pub(super) async fn connect_uds_once(path: &str, bound: Duration) -> bool {
    match tokio::time::timeout(bound, tokio::net::UnixStream::connect(path)).await {
        Ok(Ok(_stream)) => true,
        Ok(Err(_)) | Err(_) => false,
    }
}
