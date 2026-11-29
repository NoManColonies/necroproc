//! The monitor (phase 16): the read-only view of one chosen process —
//! its screen (a client-side `vt100::Parser` fed by `/sse/output`,
//! rendered by tui-term through [`super::term::PaneScreen`]) and its
//! live state (the `/sse/events` lifecycle + the humanize-boundary
//! `/processes` beat, spoken through the status vocabulary). No
//! controls, no switching — that is phase 17/18's craft.
//!
//! The §13 law this module exists for: at startup the TUI subscribes to
//! EVERY configured process at once, started or not, one stream each,
//! each feeding its own parser — so a later monitor switch (phase 18)
//! re-renders from an already-warm parser instead of waiting on a new
//! connection. The daemon's screens exist from t=0 (§5's eager
//! allocation), so every subscription is valid immediately.
//!
//! The chosen process is the first of the server's list (§11 sorts by
//! name) — deterministic, explainable, and replaced by the picker in
//! phase 18. The geometry comes from `GET /screen` (§6: the daemon owns
//! the numbers; the wire is how clients learn them) because a snapshot
//! replay is only faithful into an equal-sized parser.
//!
//! Tasks hold [`Client`] clones and never hold a parser lock across an
//! await — bytes are fed under a per-event lock, the draw takes the
//! same lock per frame. Stream ends speak the §12 lore line into the
//! ring: the daemon went dark, and the pane keeps the last truth.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use tokio_stream::StreamExt;
use vt100::Parser;

use crate::cli::status;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseStream;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::ScreenGeometry;
use crate::wire::sse::OUTPUT_EVENT;
use crate::wire::sse::SNAPSHOT_EVENT;
use crate::wire::sse::decode_output;

/// The monitor's whole world: one parser per configured process, the
/// geometry they were sized by, the summaries that name the states, and
/// the lifecycle stream the loop drains for transitions.
pub struct Monitor {
    client: Client,
    /// Server-sorted summaries — `/processes`'s own order, so the
    /// chosen process is simply the first.
    pub summaries: Vec<ProcessSummary>,
    /// The process the pane shows (phase 16: fixed at the first name;
    /// phase 18's picker rewrites this).
    pub chosen: Option<ProcessName>,
    /// The chosen parser lives here too — every parser stays warm
    /// (§13's fan-out), only one renders.
    parsers: HashMap<ProcessName, Arc<Mutex<Parser>>>,
    /// The daemon-wide lifecycle stream, drained by the window loop.
    /// `None` once it ends — the daemon went dark and the arm retires.
    pub lifecycle: Option<SseStream>,
}

impl Monitor {
    /// Raise the monitor: learn the geometry, learn the catalog, choose
    /// the observed process, open a subscription per process, open the
    /// lifecycle stream. Part of the window's ritual — it runs BEFORE
    /// the alternate screen, so a vanished daemon or a named-but-absent
    /// process fails on the ordinary terminal (the 15 attach rule, one
    /// name deeper).
    ///
    /// `chosen_flag` is `tui --process`: the picker is phase 18, so the
    /// flag is how an operator aims the pane until then. `None` keeps
    /// the default: the first of the server's sorted list. `tee` is the
    /// ring handle whose redraw wake the subscription tasks bump — new
    /// output bytes are one of the loop's four render triggers.
    pub async fn raise(
        client: &Client,
        chosen_flag: Option<&str>,
        tee: &RingTee,
    ) -> Result<Self, tui::Error> {
        let geometry: ScreenGeometry = client.get_json("/screen").await?;
        let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
        let summaries = snapshot.processes;
        let chosen = pick_chosen(chosen_flag, &summaries)?;

        let mut parsers = HashMap::new();
        for name in summaries.iter().map(|summary| &summary.name) {
            let parser = Parser::new(
                geometry
                    .rows
                    .try_into()
                    .expect("the daemon's geometry is non-zero"),
                geometry
                    .cols
                    .try_into()
                    .expect("the daemon's geometry is non-zero"),
                geometry.scrollback as usize,
            );
            parsers.insert(name.clone(), Arc::new(Mutex::new(parser)));
        }
        for name in parsers.keys() {
            let task = subscription(
                name.clone(),
                client.clone(),
                Arc::clone(&parsers[name]),
                tee.clone(),
            );
            tokio::spawn(task);
        }
        let lifecycle = Some(client.sse("/sse/events").await?);

        Ok(Self {
            client: client.clone(),
            chosen,
            summaries,
            parsers,
            lifecycle,
        })
    }

    /// The chosen process's parser — the pane renders this one screen.
    /// `None` with an empty catalog (no processes configured).
    pub fn chosen_screen(&self) -> Option<Arc<Mutex<Parser>>> {
        let chosen = self.chosen.as_ref()?;
        self.parsers.get(chosen).cloned()
    }

    /// Re-read `/processes`: the state strip's truth. Rides every
    /// lifecycle event and the humanize-boundary beat (the uptime
    /// ticks), so the title never shows yesterday's pid.
    pub async fn sync(&mut self) {
        match self
            .client
            .get_json::<ProcessesSnapshot>("/processes")
            .await
        {
            Ok(snapshot) => self.summaries = snapshot.processes,
            Err(err) => tracing::warn!("the process sync failed: {err}"),
        }
    }

    /// The chosen process's summary, for the strip.
    fn chosen_summary(&self) -> Option<&ProcessSummary> {
        let chosen = self.chosen.as_ref()?;
        self.summaries
            .iter()
            .find(|summary| &summary.name == chosen)
    }

    /// The live-state strip as the pane's title (§13): the name bold,
    /// the state colored, then the live-attempt facts — pid, uptime,
    /// attempt number, active preset — dim, exactly the status tree's
    /// field order. An empty catalog names the emptiness instead.
    pub fn title(&self) -> Line<'static> {
        match self.chosen_summary() {
            Some(summary) => Line::from(strip(summary)),
            None => Line::styled(
                "no processes configured",
                Style::new().add_modifier(Modifier::DIM),
            ),
        }
    }
}

/// The strip's spans for one summary — pure, so the words stay
/// unit-tested. Field gating mirrors `cli::status::describe` exactly
/// (pid iff alive, uptime iff alive, attempt iff restarted, preset iff
/// selected): one vocabulary, two surfaces.
fn strip(summary: &ProcessSummary) -> Vec<Span<'static>> {
    let mut spans = vec![
        Span::styled(
            summary.name.to_string(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Span::raw(" · "),
        Span::styled(
            status::state_text(summary.state),
            state_style(summary.state),
        ),
    ];
    let mut fact = |text: String| {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(text, Style::new().add_modifier(Modifier::DIM)));
    };
    if let Some(pid) = summary.pid {
        fact(format!("pid {pid}"));
    }
    if let Some(ms) = summary.uptime_ms {
        fact(format!("up {}", status::humanize_uptime(ms)));
    }
    if summary.restarts > 0 {
        fact(format!("attempt #{}", summary.restarts + 1));
    }
    if let Some(preset) = &summary.active_preset {
        fact(format!("preset {preset}"));
    }
    spans
}

/// The state's color (§13): alive speaks green, the summoning/rising
/// transits speak cyan, a crash speaks amber (the warning-yellow — the
/// process needs a human), the quiet and dying states recede grey.
/// Roles, not surfaces; phase 21's theming revisits.
fn state_style(state: State) -> Style {
    match state {
        State::Alive => Style::new().fg(Color::Green),
        State::Summoning | State::Rising => Style::new().fg(Color::Cyan),
        State::Crashed(_) => Style::new().fg(Color::Yellow),
        State::Idle | State::Banished | State::Dying => Style::new().add_modifier(Modifier::DIM),
    }
}

/// The choice the pane renders: `--process` names it (and a name the
/// catalog does not hold fails the ritual — a window aimed at nothing
/// is a lie), `None` falls to the first of the server's sorted list,
/// and an empty catalog aims at nothing, honestly.
fn pick_chosen(
    chosen_flag: Option<&str>,
    summaries: &[ProcessSummary],
) -> Result<Option<ProcessName>, tui::Error> {
    match chosen_flag {
        Some(name) => summaries
            .iter()
            .map(|summary| &summary.name)
            .find(|candidate| candidate.as_str() == name)
            .cloned()
            .map(Some)
            .ok_or_else(|| {
                tui::UnknownProcessSnafu {
                    name: name.to_owned(),
                }
                .build()
            }),
        None => Ok(summaries.first().map(|summary| summary.name.clone())),
    }
}

/// How long the loop may sleep before any rendered fact can differ:
/// the nearest [`status::next_uptime_step_ms`] boundary among the ALIVE
/// processes. Uptime is the one strip fact that drifts without an
/// event — pid, preset, and state all arrive on the lifecycle stream —
/// so the beat is exactly the wait until a humanized form next changes
/// (`up 15s` → `up 16s`, `up 1m` → `up 2m`). `None` when nothing is
/// alive: an idle world has nothing to re-read and the beat goes
/// silent entirely — no timer wakeups, no transport chatter.
pub(crate) fn beat_after(summaries: &[ProcessSummary]) -> Option<Duration> {
    summaries
        .iter()
        .filter(|summary| summary.state == State::Alive)
        .filter_map(|summary| summary.uptime_ms)
        .map(|ms| Duration::from_millis(status::next_uptime_step_ms(ms)))
        .min()
}

/// The beat's absolute deadline — [`beat_after`] measured from now.
/// The loop sleeps to a fixed `Instant` re-armed only when the beat
/// fires or an event re-syncs, so wakeups from other arms never
/// restart the countdown.
pub(crate) fn beat_deadline(summaries: &[ProcessSummary]) -> Option<tokio::time::Instant> {
    beat_after(summaries).map(|delay| tokio::time::Instant::now() + delay)
}

/// One subscription: the SSE stream for `name`, fed into its parser
/// until the daemon goes dark. The opening snapshot seeds the parser
/// (subscribe-before-snapshot ordering is the server's §4 contract),
/// live bytes follow — each fed frame bumps the tee's redraw wake, one
/// of the loop's four render triggers. Ends speak the §12 lore line
/// into the ring.
async fn subscription(name: ProcessName, client: Client, parser: Arc<Mutex<Parser>>, tee: RingTee) {
    let route = format!("/sse/output/{name}");
    let mut stream = match client.sse(&route).await {
        Ok(stream) => stream,
        Err(err) => {
            tracing::warn!("could not subscribe to {name}: {err}");
            return;
        }
    };
    tracing::info!("subscribed to {name}");
    loop {
        let Some(event) = stream.next().await else {
            break;
        };
        let event = match event {
            Ok(event) => event,
            Err(err) => {
                tracing::warn!("the stream to {name} failed: {err}");
                return;
            }
        };
        let payload = match event.name.as_str() {
            SNAPSHOT_EVENT | OUTPUT_EVENT => match decode_output(&event.data) {
                Ok(bytes) => bytes,
                Err(err) => {
                    tracing::warn!("a frame to {name} lied about the wire: {err}");
                    continue;
                }
            },
            // Unknown names ride for forward compatibility.
            _ => continue,
        };
        // The lock spans the feed only — never an await (§16: the draw
        // takes the same lock per frame). The bump after the feed is
        // the wake: without it the loop would sleep until the next
        // boundary while the pane's bytes already changed.
        parser.lock().process(payload.as_slice());
        tee.bump();
    }
    tracing::warn!("stream to {route} ended — the daemon shut down");
}

#[cfg(test)]
mod tests {
    use super::beat_after;
    use super::pick_chosen;
    use super::state_style;
    use super::strip;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::text::Span;
    use std::time::Duration;

    fn summary(name: &str, state: State) -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: ProcessName::new(name),
            state,
            pid: None,
            uptime_ms: None,
            restarts: 0,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    /// The strip as plain text — the words are what the tests name.
    fn words(spans: &[Span<'static>]) -> String {
        spans
            .iter()
            .map(|span| span.content.to_string())
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn an_idle_strip_is_just_the_name_and_the_state() {
        let text = words(&strip(&summary("api", State::Idle)));
        assert_eq!(text, "api · idle");
    }

    #[test]
    fn an_alive_strip_carries_the_live_facts() {
        let mut api = summary("api", State::Alive);
        api.pid = Some(4211);
        api.uptime_ms = Some(65_000);
        api.active_preset = Some(PresetName::new("production"));
        assert_eq!(
            words(&strip(&api)),
            "api · alive · pid 4211 · up 1m · preset production"
        );
    }

    #[test]
    fn a_restarted_strip_counts_its_attempts() {
        let mut ghost = summary("ghost", State::Crashed(CrashReason::Exited(Some(7))));
        ghost.restarts = 1;
        assert_eq!(
            words(&strip(&ghost)),
            "ghost · crashed — exited (code 7) · attempt #2"
        );
    }

    #[test]
    fn the_state_colors_speak_their_roles() {
        assert_eq!(state_style(State::Alive).fg, Some(Color::Green));
        assert_eq!(state_style(State::Summoning).fg, Some(Color::Cyan));
        assert_eq!(state_style(State::Rising).fg, Some(Color::Cyan));
        assert_eq!(
            state_style(State::Crashed(CrashReason::SpawnFailed)).fg,
            Some(Color::Yellow)
        );
        for quiet in [State::Idle, State::Banished, State::Dying] {
            let style = state_style(quiet);
            assert_eq!(style.fg, None);
            assert!(style.add_modifier.contains(Modifier::DIM));
        }
    }

    #[test]
    fn the_name_is_bold_and_the_state_carries_its_style() {
        let spans = strip(&summary("api", State::Alive));
        assert!(spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[2].style, state_style(State::Alive));
    }

    #[test]
    fn the_default_choice_is_the_first_of_the_sorted_list() {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        assert_eq!(
            pick_chosen(None, &summaries).expect("a catalog names a choice"),
            Some(ProcessName::new("api")),
            "no flag: the first name the server sorted to"
        );
    }

    #[test]
    fn the_flag_aims_the_pane_at_the_named_process() {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        assert_eq!(
            pick_chosen(Some("web"), &summaries).expect("web is configured"),
            Some(ProcessName::new("web")),
            "the flag wins over the list order"
        );
    }

    #[test]
    fn a_flag_the_catalog_does_not_hold_fails_the_ritual() {
        let summaries = vec![summary("api", State::Idle)];
        let err = pick_chosen(Some("ghost"), &summaries).expect_err("ghost is absent");
        assert!(
            err.to_string().contains("ghost"),
            "the error names the missing process: {err}"
        );
        // And an empty catalog cannot aim anywhere with a flag either.
        let err = pick_chosen(Some("api"), &[]).expect_err("no catalog, no target");
        assert!(err.to_string().contains("api"), "{err}");
    }

    #[test]
    fn an_empty_catalog_aims_at_nothing_honestly() {
        assert_eq!(pick_chosen(None, &[]).expect("no flag, no error"), None);
    }

    #[test]
    fn an_idle_world_schedules_no_beat() {
        // Uptime drifts only while alive; idle and crashed strips are
        // frozen facts, so the beat has nothing to tick — None means
        // the loop's timer arm sleeps forever.
        let mut api = summary("api", State::Idle);
        api.uptime_ms = Some(15_400);
        let mut ghost = summary("ghost", State::Crashed(CrashReason::Exited(Some(1))));
        ghost.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api, ghost]),
            None,
            "nothing alive, nothing to tick"
        );
    }

    #[test]
    fn the_beat_sleeps_to_the_next_humanize_boundary() {
        // The exact waits the strip's own words imply: `up 15s` turns
        // `up 16s` in 600ms; `up 1m` turns `up 2m` at the minute wall.
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(15_400);
        assert_eq!(
            beat_after(&[api]),
            Some(Duration::from_millis(600)),
            "second granularity below the minute"
        );
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api]),
            Some(Duration::from_millis(25_000)),
            "minute granularity above it"
        );
    }

    #[test]
    fn the_beat_takes_the_nearest_alive_boundary() {
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(15_400);
        let mut web = summary("web", State::Alive);
        web.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api, web]),
            Some(Duration::from_millis(600)),
            "the nearest boundary wins"
        );
        // An alive process whose uptime has not landed yet (a spawn in
        // flight) schedules nothing — the strip shows no uptime for it
        // to change.
        let bare = summary("bare", State::Alive);
        assert_eq!(beat_after(&[bare]), None);
    }
}
