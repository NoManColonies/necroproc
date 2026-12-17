use std::collections::HashMap;
use std::time::Duration;

use parking_lot::Mutex;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use tokio::sync::watch;
use vt100::Parser;

use super::Monitor;
use super::beat_after;
use super::bottom_border;
use super::cycle_neighbor;
use super::horde_spans;
use super::pick_chosen;
use super::process_hints;
use super::render::scrolled;
use super::scroll_parser;
use super::state_style;
use super::strip;
use super::top_border;
use super::truncate_spans;
use crate::cli::glyphs::Glyphs;
use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::rpc::Client;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

mod render;

#[cfg(test)]
impl Monitor {
    /// A raised-looking monitor without a daemon: empty parsers, no
    /// lifecycle stream, the given summaries and aim — the dispatch
    /// tests' stand-in (`raise` needs a live daemon; the keybinding
    /// laws do not). `Client::bind` does no I/O.
    pub(crate) fn fixture(summaries: Vec<ProcessSummary>, chosen: Option<ProcessName>) -> Self {
        Self {
            client: Client::bind(std::path::Path::new("/necroproc-fixture.sock"))
                .expect("bind does no I/O"),
            glyphs: &Glyphs::ASCII,
            horde_face: crate::cli::throb::roll(Glyphs::ASCII.spinners),
            swap: super::swap::SwapState::new(),
            summaries,
            parsers: HashMap::new(),
            lifecycle: None,
            aim: watch::channel(chosen.clone()).0,
            tee: RingTee::new(1),
            chosen,
            config_pending_prose: None,
            tasks: HashMap::new(),
        }
    }

    /// A pane behind the named process — the view-output dispatch's
    /// stand-in (`switch_to` moves the aim only where a parser
    /// speaks; the bare fixture has none).
    pub(crate) fn attach_parser(&mut self, name: &ProcessName) {
        self.parsers.insert(
            name.clone(),
            std::sync::Arc::new(Mutex::new(Parser::new(
                24.try_into().expect("test rows fit"),
                80.try_into().expect("test cols fit"),
                1000,
            ))),
        );
    }
}

fn summary(name: &str, state: State) -> crate::wire::ProcessSummary {
    crate::wire::ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: PresetName::new("default"),
        default_dep_preset: PresetName::new("default"),
        presets: vec![
            crate::wire::PresetSummary {
                name: PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            },
            crate::wire::PresetSummary {
                name: PresetName::new("pool"),
                depends_on: Vec::new(),
                deferred: false,
            },
        ],
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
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

/// The hint legs as plain text — the template's `<key> <action>`
/// joined by the template's separator; the legs are what
/// [`crate::tui::monitor::process_hints`] and the gates speak now.
pub(super) fn leg_words(legs: &[(&str, &str)]) -> String {
    legs.iter()
        .map(|(key, action)| format!("{key} {action}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The rule as plain text — the glyphs are what the tests name.
fn glyphs(line: &Line<'static>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.to_string())
        .collect()
}

/// The information the rules carve out — three styled spans, the
/// strip's own shape.
fn info() -> Vec<Span<'static>> {
    vec![
        Span::styled("api", Style::new().add_modifier(Modifier::BOLD)),
        Span::raw(" · "),
        Span::styled("alive", Style::new().fg(Color::Green)),
    ]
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

/// THE SWAP'S ARM: only a real swap arms the sweep — the pane
/// visibly leaving one process for another. A same-name pick (the
/// glass re-answered with the same truth) and an unknown name (the
/// modal answered from an older snapshot) stay instant; the arm
/// lands nowhere else at the switch.
#[test]
fn the_switch_arms_only_a_real_swap() {
    let mut monitor = Monitor::fixture(
        vec![summary("api", State::Idle), summary("web", State::Idle)],
        Some(ProcessName::new("api")),
    );
    monitor.attach_parser(&ProcessName::new("api"));
    monitor.attach_parser(&ProcessName::new("web"));

    // The same name: the body never changes — no sweep.
    monitor.switch_to(&ProcessName::new("api"));
    assert!(
        !monitor.swap.armed_stands(),
        "a same-name pick stays instant"
    );

    // A real swap: the arm stands, the next paint sweeps.
    monitor.switch_to(&ProcessName::new("web"));
    assert!(monitor.swap.armed_stands(), "a real swap arms");

    // The paint consumes the arm — begin() — here without a stash
    // (no fixture glass), so it goes instant: the arm is one swap's
    // worth, spent by the one paint.
    monitor.swap.begin();
    assert!(!monitor.swap.armed_stands(), "the arm is one swap's worth");

    // An unknown name: ignored whole — the chosen stands, no arm.
    monitor.switch_to(&ProcessName::new("ghost"));
    assert!(!monitor.swap.armed_stands(), "a ghost arms nothing");
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "the ghost left the chosen alone"
    );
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

/// A 6-row parser with 50 rows of scrollback, fed `lines` numbered
/// verses — the wheel's testbed. The cursor rests on the last line's
/// end.
fn history(lines: usize) -> Parser {
    let mut parser = Parser::new(
        6.try_into().expect("test rows fit"),
        20.try_into().expect("test cols fit"),
        50,
    );
    let fed: Vec<String> = (1..=lines).map(|i| format!("line {i:02}")).collect();
    parser.process(fed.join("\r\n").as_bytes());
    parser
}

fn top_left(parser: &Parser) -> String {
    parser
        .screen()
        .cell(0, 0)
        .map(|cell| cell.contents().to_owned())
        .expect("the window's top-left holds a cell")
}

/// THE ARROWS' NEIGHBOR: the pure cycle — wrap both ends of the
/// catalog's world order, `None` chosen claims the first (forward)
/// or the last (backward), and a one-process (or empty) catalog is
/// a no-op: the pane already sits where the ring would put it.
#[test]
fn the_cycle_walks_the_ring_and_wraps_both_ends() {
    let catalog = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("web", State::Idle),
    ];
    let name = |catalog: &[crate::wire::ProcessSummary], which: &str| {
        catalog
            .iter()
            .find(|summary| summary.name.as_str() == which)
            .map(|summary| summary.name.clone())
            .expect("the catalog holds the name")
    };

    // The plain steps: api → postgres → web, backward web → postgres.
    assert_eq!(
        cycle_neighbor(&catalog, Some(&name(&catalog, "api")), true),
        Some(name(&catalog, "postgres")),
        "forward steps to the next seat"
    );
    assert_eq!(
        cycle_neighbor(&catalog, Some(&name(&catalog, "postgres")), true),
        Some(name(&catalog, "web")),
    );
    assert_eq!(
        cycle_neighbor(&catalog, Some(&name(&catalog, "web")), true),
        Some(name(&catalog, "api")),
        "forward off the last WRAPS to the first"
    );
    assert_eq!(
        cycle_neighbor(&catalog, Some(&name(&catalog, "api")), false),
        Some(name(&catalog, "web")),
        "backward off the first WRAPS to the last"
    );
    assert_eq!(
        cycle_neighbor(&catalog, Some(&name(&catalog, "web")), false),
        Some(name(&catalog, "postgres")),
    );

    // `None` chosen: forward claims the first, backward the last —
    // and a STALE name (the catalog moved on) reads the same.
    assert_eq!(
        cycle_neighbor(&catalog, None, true),
        Some(name(&catalog, "api")),
    );
    assert_eq!(
        cycle_neighbor(&catalog, None, false),
        Some(name(&catalog, "web")),
    );
    assert_eq!(
        cycle_neighbor(&catalog, Some(&ProcessName::new("retired")), true),
        Some(name(&catalog, "api")),
        "a stale seat reads as no seat"
    );

    // The no-ops: one process cycles to itself (well — to nothing:
    // the walk refuses), and the empty catalog has nothing to walk.
    let solo = vec![summary("api", State::Idle)];
    assert_eq!(cycle_neighbor(&solo, Some(&name(&solo, "api")), true), None);
    assert_eq!(cycle_neighbor(&solo, None, false), None);
    assert_eq!(cycle_neighbor(&[], None, true), None);
}
