//! Core structures (docs/architecture.md): name newtypes, `State`,
//! `ProcessInstruction` (the config-mapping targets), then the runtime-only
//! `ProcessMetadata` + `ProcessHandle` (+ Drop) with state & selection
//! watches. Structures only — no registry lives here.

pub mod bytes;
pub mod duration;
mod instruction;
mod runtime;

pub use duration::humanize;
pub use duration::parse;
pub use instruction::CategoryName;
pub use instruction::Check;
pub use instruction::CrashReason;
pub use instruction::DEFAULT_CHECK_TIMEOUT;
pub use instruction::DEFAULT_STOP_TIMEOUT;
pub use instruction::DegradedReason;
pub use instruction::EnvLayers;
pub use instruction::Health;
pub use instruction::HookFailureMode;
pub use instruction::HookScript;
pub use instruction::LifecycleHook;
pub use instruction::PresetName;
pub use instruction::ProcessInstruction;
pub use instruction::ProcessName;
pub use instruction::SecretRef;
pub use instruction::State;
pub use instruction::StdoutPipe;
pub use instruction::WatchLayers;
pub use runtime::AttemptPump;
pub use runtime::DeathReason;
pub use runtime::DeferredClaim;
pub use runtime::DeferredGate;
pub use runtime::DeferredPermit;
pub use runtime::DeferredWait;
pub use runtime::DependencyEdge;
pub use runtime::DependencyEdgeKind;
pub use runtime::LastDeath;
pub use runtime::OutputChunk;
pub use runtime::ProcessHandle;
pub use runtime::ProcessMetadata;
pub use runtime::WatchEvent;
pub use runtime::land_alive;
