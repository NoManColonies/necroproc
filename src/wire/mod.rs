//! Shared HTTP DTOs: request/response types + the SSE event enum. Imported
//! by `server` (serialize) AND `rpc` (deserialize) so the two halves can
//! never lie about the protocol; sits just above `entity` since snapshots
//! embed `State` and names (§14). Pure serde shapes — no axum here.
//!
//! Wire conventions (frozen from phase 8; clients depend on them):
//! - JSON responses are serde-default serializations of these types.
//! - Errors are [`ApiError`] with an HTTP status; the body names the cause.
//! - `State` serializes as snake_case (`"alive"`, `{"crashed": ...}`) — the
//!   entity enum itself, not a mirror.
//! - SSE: named events per [`sse`]; output bytes travel base64-encoded
//!   (§1: raw PTY bytes base64 into events).

pub mod sse;

use serde::Deserialize;
use serde::Serialize;
use std::path::PathBuf;

use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;

/// `GET /processes` — the clients' single source of truth (§11): every
/// configured process, spawned or not.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProcessesSnapshot {
    pub processes: Vec<ProcessSummary>,
}

/// One configured process, as the read surface reports it. Fields that
/// belong to a live attempt (`pid`, `uptime_ms`) are `None` unless
/// `Alive`; `pinned` turns real with the pin registry (phase 10).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProcessSummary {
    pub name: ProcessName,
    pub state: State,
    /// Child pid of the current attempt; `None` unless `Alive`.
    pub pid: Option<u32>,
    /// Milliseconds since the current attempt's spawn; `None` unless `Alive`.
    pub uptime_ms: Option<u64>,
    /// Completed spawn attempts beyond the first.
    pub restarts: u32,
    /// Whether a pin holds this process (the forest root set, phase 10).
    pub pinned: bool,
    /// The selected preset's instruction is on the selection watch; `None`
    /// while unselected.
    pub active_preset: Option<PresetName>,
    /// The preset a pin would select (explicit or first-in-list, §6).
    pub default_pin_preset: PresetName,
    /// The preset a dependency-role spawn would select.
    pub default_dep_preset: PresetName,
    /// Every declared preset — the TUI picker's catalog (§13).
    pub presets: Vec<PresetName>,
    /// The dependency edges that matter right now: the selected
    /// instruction's if selected, else the default-pin preset's (what a
    /// pin would gate on).
    pub depends_on: Vec<ProcessName>,
    /// The working directory that matters right now, under the same rule
    /// as [`ProcessSummary::depends_on`]: the selected instruction's if
    /// selected, else the default-pin preset's. Absolute (anchored at the
    /// config dir at load); `None` when the process spawns in the daemon's
    /// cwd.
    pub cwd: Option<PathBuf>,
}

/// An API error: non-2xx status + this body. `rpc` (phase 11) decodes it;
/// the server's `IntoResponse` renders it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ApiError {
    pub error: String,
}

impl ApiError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            error: message.into(),
        }
    }
}

/// `GET /sse/events` — daemon-wide lifecycle events (§11), JSON-encoded as
/// one SSE `data:` per event. No `Recovered` event (v1): the state sequence
/// tells the story, and `Crashed` rides inside [`State`] with its reason —
/// which is why there is no separate `Crashed` variant either.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LifecycleEvent {
    /// A process left its previous state. Every transition lands here —
    /// including `Summoning`, `Crashed(reason)`, `Banished`.
    State { name: ProcessName, state: State },
    /// Pin established (or preset-swapped onto a live root, phase 10).
    Pinned {
        name: ProcessName,
        preset: PresetName,
    },
    /// Pin released — the process dies only when nothing else holds it (§8).
    Unpinned { name: ProcessName },
    /// An auto-raised dependency was reaped by the prune cascade.
    Pruned { name: ProcessName },
    /// Selection changed: preset chosen (`Some`), cleared (`None`), or
    /// swapped (new `Some`) — the selection watch is the authoritative
    /// mirror.
    Selection {
        name: ProcessName,
        preset: Option<PresetName>,
    },
}
