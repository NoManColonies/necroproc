//! The bare window's tests, without a terminal: the shared
//! fixtures (the key event, the summary builder, the world) and
//! the topic files beside it — the footer's exact lines, the key
//! tables' flows, the bodies' renders (the file law).

use std::sync::Arc;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyEventState;
use crossterm::event::KeyModifiers;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::Line;

use crate::entity::CrashReason;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::SeatToken;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::MonitorDriver;
use crate::tui::driver::Tab;
use crate::tui::hint::HintSurface;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::session::Session;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

use super::*;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

fn summary(name: &str, state: State) -> ProcessSummary {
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
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: crate::entity::PresetName::new("default"),
        default_dep_preset: crate::entity::PresetName::new("default"),
        presets: vec![
            crate::wire::PresetSummary {
                name: crate::entity::PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            },
            crate::wire::PresetSummary {
                name: crate::entity::PresetName::new("pool"),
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

/// The bare dispatch's world: a raised-looking monitor (no daemon,
/// no chosen — the tree names every member itself), the session
/// landed on the dashboard (the bare window's one view), and the two
/// drivers (the dashboard's polled, the monitor's only riding the
/// shared signatures).
fn world() -> (Monitor, Session, RingTee, MonitorDriver, DashboardDriver) {
    let summaries = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let monitor = Monitor::fixture(summaries, None);
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let state = Session::new(seat, Tab::Dashboard);
    let monitor_driver = MonitorDriver::new(tee_redraw(), &monitor.summaries, 0);
    let dashboard_driver = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &monitor.summaries,
        0,
        Vec::new(),
    );
    (
        monitor,
        state,
        RingTee::new(8),
        monitor_driver,
        dashboard_driver,
    )
}

/// A redraw watch no sender ever bumps — the driver fixture's
/// quiet arm.
fn tee_redraw() -> tokio::sync::watch::Receiver<u64> {
    let (_tx, rx) = tokio::sync::watch::channel(0u64);
    rx
}

mod footer;
mod keys;
mod render;
