//! The active screen's wake arms — the loop's single driver arm's
//! whole body, lifted out of [`super::window`] so the page law and
//! the file law both breathe. Each arm re-derives ONLY what the
//! waking page owns (the activation rule's own shape): the monitor
//! its beat, throb, and swap quieting; the dashboard its frame,
//! beat, throb, and ripples; the log page nothing — the draw reads
//! the ring through the seat's settle, so a fresh line lands with a
//! redraw and no arithmetic. Pure sequencing over the loop's own
//! state — the futures, the streams, and the select stay in
//! [`super::window`].

use super::dashboard_beat_deadline;
use super::driver::DashboardDriver;
use super::driver::DashboardWake;
use super::driver::MonitorDriver;
use super::driver::MonitorWake;
use super::driver::Wake;
use super::herdr::Reporter;
use super::modal::Kind;
use super::monitor::Monitor;
use super::monitor::beat_deadline;
use super::progress;
use super::session::Session;
use super::throb_deadline;

/// One wake, dispatched. The arms here are the loop's own — the
/// match moved verbatim beside its enum, the borrow shape the
/// callers' (the drivers and the session ride `&mut`, the monitor's
/// sync awaits inside).
pub(super) async fn handle(
    wake: Wake,
    monitor: &mut Monitor,
    state: &mut Session,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    herdr: &mut Reporter,
) {
    match wake {
        // — THE MONITOR'S —
        // Fresh content: a completed log line or fed pane bytes bumped
        // the tee's channel. A burst coalesces into one wake.
        Wake::Monitor(MonitorWake::Redraw) => {}
        // The uptime beat: exactly when a humanized form next
        // changes. The sync refreshes the strip's other facts
        // too (drift repair), then re-arms from the fresh
        // truth.
        Wake::Monitor(MonitorWake::Beat) => {
            monitor.sync().await;
            herdr.observe(&monitor.summaries, state.background());
            monitor_driver.beat_at = beat_deadline(&monitor.summaries);
        }
        // The progress dialog's throbber pulse: one tick per
        // [`THROB_STEP`] while the walk runs. The deadline
        // re-derives HERE — nowhere else fires this arm — and
        // disarms the moment the walk concluded (`advance`
        // answers false) or the dialog closed: the quiet world
        // draws nothing again.
        Wake::Monitor(MonitorWake::Throb) => {
            // ONE PULSE, ONE TICK: every monitor-page pulse
            // advances the world's throb tick — the horde
            // line's in-flight bucket (and the dashboard's
            // tree rows, on its return) take their frames
            // from it. The arm's re-derivation follows the
            // pulse's owner: the dialog's walk governs its
            // own advance; everything else re-arms while the
            // stage holds in-flight work.
            dashboard_driver.throb_tick += 1;
            monitor_driver.throb_at = match state.modal.as_mut() {
                Some(Kind::Progress(dialog)) => {
                    if dialog.advance() {
                        Some(tokio::time::Instant::now() + progress::THROB_STEP)
                    } else {
                        None
                    }
                }
                // The dropdown's rows keep their own frame
                // count — the modal tick the rows read —
                // walking the same two frames the world tick
                // just advanced.
                Some(Kind::Processes { tick, .. }) => {
                    *tick += 1;
                    throb_deadline(&monitor.summaries, state.background())
                }
                _ => throb_deadline(&monitor.summaries, state.background()),
            };
        }
        // The sweep's, the ripple's and the leaver's beats: the
        // deadlines derive at the render's tail — these arms only
        // quiet the frozen world (the unfreeze re-arms at its own).
        Wake::Monitor(MonitorWake::Swap)
        | Wake::Dashboard(DashboardWake::Ripple)
        | Wake::Dashboard(DashboardWake::Leaver) => {
            if state.frozen {
                monitor_driver.swap_at = None;
                dashboard_driver.ripple_at = None;
                dashboard_driver.leaver_at = None;
            }
        }
        // — THE DASHBOARD'S —
        // A fresh frame: the sampler's latest telemetry. The
        // table joins it by name against the synced summaries
        // at the draw; the frame itself is the whole update.
        Wake::Dashboard(DashboardWake::Frame(frame)) => {
            dashboard_driver.latest = frame;
        }
        // The table's uptime beat: the same drift repair the monitor's
        // beat runs — sync, then re-arm from the fresh truth (the
        // dashboard's own rule: every attempt that renders an uptime).
        Wake::Dashboard(DashboardWake::Beat) => {
            monitor.sync().await;
            herdr.observe(&monitor.summaries, state.background());
            dashboard_driver.beat_at = dashboard_beat_deadline(&monitor.summaries);
        }
        // The tree rows' throbber pulse: one tick per
        // [`progress::THROB_STEP`] while a process holds the
        // stage in flight. The counter is THE WORLD'S tick —
        // the horde summary's in-flight bucket takes its
        // frame from it too, above both pages; the deadline
        // re-derives from the current summaries — the moment
        // the world settles, the arm disarms and the quiet
        // world draws nothing again.
        Wake::Dashboard(DashboardWake::Throb) => {
            dashboard_driver.throb_tick += 1;
            dashboard_driver.throb_at = throb_deadline(&monitor.summaries, state.background());
        }
        // The stream ended — a dark daemon: retire into
        // pending and quiet (the lifecycle's own discipline).
        // The last frame stays on the glass; the next `1`
        // press renders `—` stats against the ring's carried
        // news.
        Wake::Dashboard(DashboardWake::Ended) => {
            dashboard_driver.retire();
        }
        // — THE LOG PAGE'S —
        // Fresh lines landed: the draw below reads the ring
        // through the seat's settle — nothing to re-derive.
        Wake::Logs => {}
    }
}
