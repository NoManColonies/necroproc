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

mod continuous;
mod probe;
mod watch;

pub use continuous::watch_continuous;
pub(super) use probe::probe_http;
pub(super) use probe::probe_port;
pub(super) use probe::probe_uds;
pub(super) use watch::watch_log;
pub(super) use watch::watch_survival;

use std::time::Duration;

use crate::entity::Health;
use crate::entity::ProcessMetadata;
use crate::entity::land_alive;

use super::hooks::HealthyHooks;

/// Land the initial verdict and start the attempt's detached hook list.
/// Continuous transitions never enter this path.
pub(super) fn land_ready(
    meta: &std::sync::Arc<ProcessMetadata>,
    checked: bool,
    on_healthy: Option<HealthyHooks>,
) -> bool {
    if !land_alive(meta) {
        return false;
    }
    if checked {
        meta.health.send_replace(Health::Healthy);
    }
    if let Some(hooks) = on_healthy {
        hooks.run_on_healthy(meta.clone());
    }
    true
}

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

#[cfg(test)]
mod tests;
