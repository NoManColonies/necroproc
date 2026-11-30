//! Pin & forest errors (§6/§7): the closure walk's validation failures and
//! the action refusals the write endpoints surface. The server maps
//! [`ForestError::Unknown`] to 404 and everything else to 409 (§11's
//! frozen two-status convention); this layer knows no HTTP.

use snafu::Snafu;

use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;

/// Everything the pin/unpin/restart orchestration can refuse or fail with.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum ForestError {
    /// The name is not in the grimoire at all — 404.
    #[snafu(display("no such process: {name}"))]
    Unknown {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// The pin's explicit preset does not exist on that process.
    #[snafu(display("{name} has no preset `{preset}`"))]
    UnknownPreset {
        name: ProcessName,
        preset: PresetName,
        backtrace: snafu::Backtrace,
    },

    /// A closure edge points at a name that is not configured (or, at
    /// spawn time, not instantiated — the topo order guarantees it should
    /// be, so this is also the internal-invariant breach type).
    #[snafu(display("{node} depends on {dep}, which is not available"))]
    MissingDep {
        node: ProcessName,
        dep: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// The resolved closure contains a dependency loop; the chain names
    /// the full path (`A → B → C → A`).
    #[snafu(display("dependency cycle: {}", chain.join(" → ")))]
    Cycle {
        chain: Vec<String>,
        backtrace: snafu::Backtrace,
    },

    /// The §7 whitelist refused the action: the process's state does not
    /// allow it (transient states, or `Crashed` where only `restart` may
    /// act).
    #[snafu(display("{name} is {state:?} — the gate refuses the rite"))]
    Gate {
        name: ProcessName,
        state: State,
        backtrace: snafu::Backtrace,
    },

    /// A spawn gate never opened: the deps did not all reach `Alive`
    /// within the window.
    #[snafu(display("the gate for {name} never opened — its deps were not all Alive in time"))]
    GateTimeout {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// Restart on a slot that was never started (no handle — nothing to
    /// restart); pin first.
    #[snafu(display("{name} has never been started — pin it first"))]
    NotSummoned {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// Unpin of a process no pin holds.
    #[snafu(display("{name} is not pinned"))]
    NotPinned {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// The batch rite (22.2) on a world with no crashed corpses —
    /// nothing to kick. The one refusal the batch can speak on its own
    /// (every per-process failure rides its own walk instead); the
    /// server maps it 409 like the rest.
    #[snafu(display("nothing is crashed — no walk to kick"))]
    NothingCrashed { backtrace: snafu::Backtrace },

    /// The raise attempt itself failed — the process sits as a corpse
    /// (`Crashed(SpawnFailed)` or `Crashed(RestartFailed)` per the rite).
    /// The source is boxed so the enum stays small enough to move through
    /// `Result`s without clippy's large-err warning.
    #[snafu(display("{name} could not be raised: {source}"))]
    Spawn {
        name: ProcessName,
        #[snafu(source(from(super::spawn::SpawnError, Box::new)))]
        source: Box<super::spawn::SpawnError>,
        backtrace: snafu::Backtrace,
    },
}
