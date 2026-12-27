use super::Client;
use super::ClientError;
use super::DashboardDriver;
use super::LOG_TARGET;
use super::Monitor;
use super::MonitorDriver;
use super::Note;
use super::Session;
use super::SseEvent;
use super::Tab;
use super::applied_receipt;
use super::rearm_throb;
use crate::cli::status;
use crate::tui::dashboard_beat_deadline;
use crate::tui::herdr::Reporter;
use crate::tui::monitor::beat_deadline;
use crate::tui::shutdown;
use crate::wire::CategoriesResponse;

pub(super) enum Verdict {
    Live,
    Retired,
    Goodbye(String),
}

pub(super) async fn handle(
    event: Option<Result<SseEvent, ClientError>>,
    monitor: &mut Monitor,
    state: &mut Session,
    client: &Client,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    herdr: &mut Reporter,
) -> Verdict {
    match event {
        // A transition landed — decode the JSON payload,
        // name the state in the diary, and re-sync so the
        // strip speaks the daemon's current truth.
        Some(Ok(event)) => {
            match serde_json::from_str::<crate::wire::LifecycleEvent>(&event.data) {
                Ok(crate::wire::LifecycleEvent::ShuttingDown { unpinned }) => {
                    if shutdown::heard(state, monitor.glyphs, unpinned) {
                        state.rearm_page();
                    }
                    return Verdict::Live;
                }
                Ok(crate::wire::LifecycleEvent::State { name, state }) => {
                    tracing::debug!(target: LOG_TARGET, "{name} turned {}", status::state_text(state));
                }
                // The daemon's truth moved for ONE
                // process: that process's pane mirrors
                // it — holder or not — the others keep
                // their own stored geometries.
                Ok(crate::wire::LifecycleEvent::Resized {
                    process,
                    rows,
                    cols,
                }) => {
                    match (
                        std::num::NonZeroU16::new(rows),
                        std::num::NonZeroU16::new(cols),
                    ) {
                        (Some(rows), Some(cols)) => {
                            // The diary names whose
                            // geometry moved, the pane
                            // following.
                            tracing::info!(
                                target: LOG_TARGET,
                                screen = %format!("{}×{}", rows, cols),
                                "{process}'s geometry moved — its pane follows"
                            );
                            monitor.resize_pane(&process, rows, cols);
                        }
                        _ => {
                            tracing::warn!(target: LOG_TARGET, "a resize event lied: {rows}×{cols}");
                        }
                    }
                }
                // The config file changed under the daemon: a
                // PENDING change now exists — the footer note
                // NAMES THE KEYS (the note law: a keypress
                // acknowledges it away; `a` and `d` are the
                // acknowledges THAT DO — apply and discard).
                // An error pending shows the verdict verbatim;
                // the daemon is unaffected either way.
                Ok(crate::wire::LifecycleEvent::ConfigChanged {
                    digest,
                    kind,
                    message,
                }) => {
                    let prose = Monitor::config_note_prose(kind, &digest, message.as_deref());
                    tracing::info!(target: LOG_TARGET, "{prose}");
                    state.note = Some(Note::new(prose, tokio::time::Instant::now()));
                    state.rearm_note();
                    // THE GATE CLOSES: the world waits for
                    // `a` or `d` — every other keybind
                    // swallowed until the acknowledge.
                    state.config_gate = true;
                }
                // THE APPLY LANDED (ours or a rival's — the
                // event reaches every window): the diff
                // moves the world and the window keeps its
                // feet — released rows leave, added rows
                // warm, the chosen re-aims only if IT was
                // released. No re-bootstrap; the kept
                // subscriptions ride.
                Ok(crate::wire::LifecycleEvent::ConfigSealChanged { sealed }) => {
                    state.seal_event(cfg!(target_os = "macos") && sealed);
                }
                Ok(crate::wire::LifecycleEvent::ConfigApplied { diff }) => {
                    let prose = applied_receipt(&diff);
                    tracing::info!(target: LOG_TARGET, "{prose}");
                    monitor.refresh_world(&diff).await;
                    // THE APPLY REFRESHES THE WIRE: the
                    // applied config may re-cut the
                    // registry and the memberships — the
                    // sidebar's catalog re-fetches HERE,
                    // the event arm (ONE point: the
                    // broadcast reaches every window, the
                    // initiator included; the discard and
                    // the rescan touch nothing applied, so
                    // they re-fetch nothing). A refresh
                    // that removes the seated category
                    // resets the filter to `<no filter>`
                    // (the stale-seat trap). A failed
                    // re-fetch warns and keeps the old
                    // catalog — a transport death never
                    // blanks the face.
                    match client.get_json::<CategoriesResponse>("/categories").await {
                        Ok(reply) => dashboard_driver.apply_categories(reply.categories),
                        Err(err) => tracing::warn!(
                            target: LOG_TARGET,
                            "the category refresh did not land: {err}"
                        ),
                    }
                    // THE RIVAL'S ACKNOWLEDGE REACHES THIS
                    // WINDOW TOO: the gate lifts, the note
                    // speaks the receipt (the operator
                    // didn't initiate it — the prose says
                    // what happened), the keys answer
                    // again. The refresh already ran above.
                    state.config_gate = false;
                    state.note = Some(Note::new(prose, tokio::time::Instant::now()));
                    state.rearm_note();
                }
                // THE RIVAL'S DISCARD: the pending is gone —
                // the gate lifts, the note retires (nothing
                // is left to choose); the daemon keeps the
                // old config, the file on disk untouched.
                Ok(crate::wire::LifecycleEvent::ConfigDiscarded { digest }) => {
                    tracing::info!(
                        target: LOG_TARGET,
                        "config discarded ({digest}) — the daemon keeps the old config"
                    );
                    state.config_gate = false;
                    state.note = Some(Note::new(
                        String::from("config discarded — the daemon keeps the old config"),
                        tokio::time::Instant::now(),
                    ));
                    state.rearm_note();
                }
                // The seat's handovers re-arm through the
                // shared ritual (hold_resize_seat parks on
                // the hub for freed and re-claims) — the
                // loop keeps no duplicate arm here.
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(target: LOG_TARGET, "a lifecycle frame lied about the wire: {err}");
                }
            }
            monitor.sync().await;
            herdr.observe(&monitor.summaries, state.background());
            // The beat re-arms from the fresh summaries (a spawn
            // starts the uptime ticking, a death retires it); THE
            // THROB's re-arm is the shared ritual below — the stage
            // law and the registry's background voice in one
            // derivation.
            match state.active {
                Tab::Monitor => {
                    monitor_driver.beat_at = beat_deadline(&monitor.summaries);
                }
                Tab::Dashboard => {
                    dashboard_driver.beat_at = dashboard_beat_deadline(&monitor.summaries);
                }
                // THE LOG PAGE OWNS NO BEAT: no uptime
                // renders on it.
                Tab::Logs => {}
                // THE SETTING PAGE OWNS NO BEAT either:
                // no uptime renders on it.
                Tab::Setting => {}
            }
            rearm_throb(monitor_driver, dashboard_driver, &monitor.summaries, state);
            Verdict::Live
        }
        // The transport died mid-stream — same retirement,
        // a different line in the diary.
        Some(Err(err)) => {
            tracing::warn!(target: LOG_TARGET, "the lifecycle stream failed: {err}");
            shutdown::stream_failed(state, Some(err.to_string()));
            Verdict::Retired
        }
        None => {
            if let Some(line) = shutdown::stream_ended(state) {
                return Verdict::Goodbye(line);
            }
            tracing::warn!(target: LOG_TARGET, "stream to /sse/events ended — the daemon shut down");
            Verdict::Retired
        }
    }
}
