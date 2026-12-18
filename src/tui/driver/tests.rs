//! The drivers' tests, beside the settle law's own file: the
//! throb beats, the selection ring, and the wake plumbing — moved
//! out of the parent under the file law (the child topic-file
//! pattern), one glob binding them back.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::task::Context;
use std::task::Poll;

use futures_core::Stream;
use tokio::sync::watch;

use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::client::ClientError;
use crate::rpc::sse::SseEvent;
use crate::wire::ProcessStats;
use crate::wire::ProcessSummary;

use super::*;

fn summary(name: &str, state: State, uptime_ms: Option<u64>) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        pid: None,
        uptime_ms,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: crate::entity::PresetName::new("default"),
        default_dep_preset: crate::entity::PresetName::new("default"),
        presets: vec![crate::wire::PresetSummary {
            name: crate::entity::PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        }],
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

/// A stream that counts its polls — the unpolled arm's witness.
#[derive(Clone)]
struct ProbeStream(Arc<AtomicUsize>);

impl ProbeStream {
    fn new() -> (Self, Self) {
        let counter = Arc::new(AtomicUsize::new(0));
        (Self(Arc::clone(&counter)), Self(counter))
    }

    fn polls(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Stream for ProbeStream {
    type Item = Result<SseEvent, ClientError>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Poll::Pending
    }
}

fn stats_row(name: &str) -> ProcessStats {
    ProcessStats {
        name: ProcessName::new(name),
        pid: 42,
        cpu_percent: 1.5,
        memory_bytes: 1024,
        disk_read_bytes: 0,
        disk_written_bytes: 0,
    }
}

/// ACTIVATION derives the deadlines fresh: a driver standing at
/// the idle-world silence arms its beat the moment an alive
/// summary arrives, and a stale deadline is replaced, not kept.
#[test]
fn activation_derives_the_beat_fresh() {
    let (tx, rx) = watch::channel(0u64);
    let mut monitor = MonitorDriver::new(rx, &[], 0);
    assert_eq!(monitor.beat_at, None, "an idle world owes no beat");

    let alive = [summary("api", State::Alive, Some(0))];
    monitor.activate(&alive, 0);
    assert!(monitor.beat_at.is_some(), "the fresh truth arms the beat");

    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    assert_eq!(dashboard.beat_at, None);
    dashboard.activate(&alive, 0);
    assert!(dashboard.beat_at.is_some());
    let _ = tx;
}

/// THE ROUND-TRIP LOSES NOTHING: activation re-derives the beat
/// and nothing else — the stored latest frame, the scroll offsets
/// and the half focus persist untouched.
#[test]
fn activation_keeps_the_dashboard_state() {
    let mut dashboard = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &[summary("api", State::Alive, Some(0))],
        0,
        Vec::new(),
    );
    dashboard.latest.processes.push(stats_row("api"));
    dashboard.latest.sampled_at_ms = 7;
    dashboard.tree_scroll = 3;
    dashboard.table_scroll = 5;
    dashboard.focus = super::Half::Table;

    dashboard.activate(&[], 0);

    assert_eq!(dashboard.latest.sampled_at_ms, 7);
    assert_eq!(dashboard.latest.processes.len(), 1);
    assert_eq!(dashboard.tree_scroll, 3);
    assert_eq!(dashboard.table_scroll, 5);
    assert_eq!(dashboard.focus, super::Half::Table);
}

/// THE TREE THROB'S RULE: armed exactly while a process is in
/// flight — a rising row holds the stage; the settled world owes
/// no pulse. ACTIVATION derives the deadline fresh, like the
/// beat's.
#[test]
fn the_tree_throb_counts_only_in_flight_work() {
    let rising = summary("api", State::Rising, None);
    let alive = summary("pg", State::Alive, Some(0));
    let corpse = summary(
        "corpse",
        State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        None,
    );

    assert!(
        super::throb_deadline(std::slice::from_ref(&rising), 0).is_some(),
        "the rising row holds the stage"
    );
    assert_eq!(
        super::throb_deadline(&[alive.clone(), corpse], 0),
        None,
        "the settled world owes no pulse"
    );

    // The driver raised in a settled world stands disarmed; the
    // fresh truth of an in-flight summary arms it.
    let mut dashboard =
        DashboardDriver::new(Box::pin(tokio_stream::pending()), &[alive], 0, Vec::new());
    assert_eq!(dashboard.throb_at, None);
    assert_eq!(dashboard.throb_tick, 0, "the counter starts at rest");
    dashboard.activate(std::slice::from_ref(&rising), 0);
    assert!(dashboard.throb_at.is_some());
}

/// THE BACKGROUND THROB'S RULE: the registry holding a task arms
/// the pulse on its OWN voice — a settled world (no summary in
/// flight) still walks while the daemon works; the empty registry
/// leaves the rule exactly as it stood (the stage alone decides).
/// And the driver raised against a counting registry arms from
/// the seed.
#[test]
fn the_background_throb_counts_the_registry() {
    let settled = summary("api", State::Alive, Some(0));

    assert!(
        super::throb_deadline(std::slice::from_ref(&settled), 1).is_some(),
        "one background task pulses a settled world"
    );
    assert!(
        super::throb_deadline(&[], 3).is_some(),
        "a counting registry alone arms the pulse"
    );
    assert_eq!(
        super::throb_deadline(&[], 0),
        None,
        "the empty registry adds no voice"
    );

    // The raise and the activation derive from the seed: a
    // registry already holding tasks (the feed's snapshot landed
    // before the boot truth was read) keeps the pulse armed from
    // frame one.
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 2, Vec::new());
    assert!(
        dashboard.throb_at.is_some(),
        "the seed arms the raise's pulse"
    );
    dashboard.activate(&[settled], 0);
    assert_eq!(
        dashboard.throb_at, None,
        "the empty registry settles the pulse back"
    );
}

/// THE HIDDEN SIDE'S ARMS STAND UNPOLLED: the monitor's wait
/// returns on its own trigger while the dashboard's stats stream
/// is never touched — not skipped, unpolled.
#[tokio::test]
async fn the_monitor_wake_polls_no_dashboard_arm() {
    let (tx, rx) = watch::channel(1u64);
    let (probe, witness) = ProbeStream::new();
    let mut monitor = MonitorDriver::new(rx, &[], 0);
    let mut dashboard = DashboardDriver::new(Box::pin(probe), &[], 0, Vec::new());

    // The bump: a fresh receiver has already seen the channel's
    // boot value, so `changed()` answers the NEXT send — exactly
    // the tee's discipline. Without it the wake waits forever.
    tx.send(2).expect("the tee bumps");
    let wake = monitor.wait().await;
    assert_eq!(wake, MonitorWake::Redraw, "the armed watch fires first");
    assert_eq!(witness.polls(), 0, "the hidden stream stood unpolled");
    let _ = &mut dashboard;
}

/// And the mirror: the dashboard's wait answers with a decoded
/// frame (the transport delivering full SSE events) while the
/// monitor's arms are simply not IN the future — the structure is
/// the guarantee; the frame's decode is the proof the arm works.
/// A lying frame is warned and skipped INSIDE the wake, and the
/// stream's end surfaces as the retirement.
#[tokio::test]
async fn the_dashboard_wake_decodes_a_frame_and_skips_a_lying_one() {
    // The SSE wire shape, exactly as the daemon writes it — a
    // good frame, then one the wire lies with (undecodable), then
    // the end.
    let frame_stream = tokio_stream::iter(vec![
        Ok::<SseEvent, ClientError>(SseEvent {
            name: String::from("stats"),
            data: String::from(
                r#"{"sampled_at_ms":11,"processes":[{"name":"api","pid":42,"cpu_percent":1.5,"memory_bytes":1024,"disk_read_bytes":0,"disk_written_bytes":0}]}"#,
            ),
        }),
        Ok(SseEvent {
            name: String::from("stats"),
            data: String::from("{not json"),
        }),
    ]);
    let mut dashboard = DashboardDriver::new(Box::pin(frame_stream), &[], 0, Vec::new());

    let wake = dashboard.wait().await;
    let DashboardWake::Frame(frame) = wake else {
        panic!("expected a frame, got {wake:?}");
    };
    assert_eq!(frame.sampled_at_ms, 11);
    assert_eq!(frame.processes.len(), 1);

    let wake = dashboard.wait().await;
    assert!(
        matches!(wake, DashboardWake::Ended),
        "end of stream retires: {wake:?}"
    );
}

/// The dashboard beat's rule: every attempt that renders an
/// uptime — alive AND degraded — counts; the rested, the dead and
/// the never-summoned do not, and a world without live attempts
/// owes no beat at all.
#[test]
fn the_dashboard_beat_counts_every_live_attempt() {
    let alive = summary("api", State::Alive, Some(30_000));
    let degraded = summary(
        "pg",
        State::Degraded(crate::entity::DegradedReason::Check),
        Some(90_000),
    );
    let corpse = summary(
        "corpse",
        State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        None,
    );
    let rested = summary("rested", State::Banished, None);
    let never = summary("never", State::Idle, None);

    // The alive child: `up 30s` flips every second below the
    // minute — one second to the next change. The degraded's
    // `up 1m` holds a whole minute — thirty seconds to `up 2m`.
    // The nearest of the two RENDERS, so the beat exists.
    let both = super::dashboard_beat_after(&[alive.clone(), degraded]);
    assert!(both.is_some(), "degraded renders an uptime: {both:?}");

    // Only alive, half a minute in: the next change is
    // `up 31s`, one second away.
    assert_eq!(
        super::dashboard_beat_after(&[alive]),
        Some(std::time::Duration::from_secs(1)),
    );

    // No live attempt anywhere: the beat is silent.
    let quiet = super::dashboard_beat_after(&[corpse, rested, never]);
    assert_eq!(quiet, None, "the rested and dead owe no beat");
}

/// THE GOODBYE PAGE'S SECOND EXCEPTION: while the page stands a
/// settled world disarms nothing — the re-arm skips both drivers
/// (the page's own pulse is the carousel's third tenant, the
/// dashboard's throb no transition site's to stomp mid-drain);
/// without the page the settled world's law stands unchanged.
#[test]
fn the_page_holds_the_pulse_over_a_settled_world() {
    let settled = [summary("api", State::Alive, Some(0))];
    let (_tx, rx) = watch::channel(0u64);
    let mut monitor_driver = MonitorDriver::new(rx, &settled, 0);
    let mut dashboard =
        DashboardDriver::new(Box::pin(tokio_stream::pending()), &settled, 0, Vec::new());
    let mut state = Session::new(Arc::new(parking_lot::Mutex::new(None)), Tab::Dashboard);

    // THE CONTROL HALF, unpinned world: the settled world disarms.
    let armed = Some(tokio::time::Instant::now());
    dashboard.throb_at = armed;
    super::rearm_throb(&mut monitor_driver, &mut dashboard, &settled, &state);
    assert_eq!(
        dashboard.throb_at, None,
        "the settled world disarms without the page"
    );

    // THE PAGE: the same settled truth, the pulse HELD.
    dashboard.throb_at = armed;
    state.shutdown = Some(crate::tui::shutdown::Page::new(
        &crate::cli::glyphs::Glyphs::ASCII,
        tokio::time::Instant::now(),
    ));
    super::rearm_throb(&mut monitor_driver, &mut dashboard, &settled, &state);
    assert_eq!(
        dashboard.throb_at, armed,
        "the page holds the pulse over a settled world"
    );
}

/// THE TABLE'S SELECTION WALK: the first press lights row 0 (the
/// step applies only once a cursor exists), both edges WRAP —
/// the ring turns over the catalog — and an empty catalog has no
/// cursor at all.
#[test]
fn the_selection_walks_the_ring_and_lights_on_first_press() {
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    assert_eq!(dashboard.table_selected, None, "an untouched half is dark");

    dashboard.move_selection(3, 1);
    assert_eq!(
        dashboard.table_selected,
        Some(0),
        "the first press lights row 0"
    );
    dashboard.move_selection(3, 1);
    dashboard.move_selection(3, 1);
    assert_eq!(dashboard.table_selected, Some(2));
    dashboard.move_selection(3, 1);
    assert_eq!(
        dashboard.table_selected,
        Some(0),
        "the bottom wraps to the top"
    );
    dashboard.move_selection(3, -1);
    assert_eq!(
        dashboard.table_selected,
        Some(2),
        "the top wraps back to the bottom"
    );

    dashboard.move_selection(0, 1);
    assert_eq!(
        dashboard.table_selected, None,
        "an empty catalog has no cursor"
    );
}
