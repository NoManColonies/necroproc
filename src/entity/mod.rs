//! Core structures (§14): name newtypes, `State`, `ProcessInstruction`
//! (phase 4, as the config-mapping targets), then the runtime-only
//! `ProcessMetadata` + `ProcessHandle` (+ Drop) with state & selection
//! watches (phase 6). Structures only — no registry lives here.

mod instruction;

pub use instruction::CrashReason;
pub use instruction::DEFAULT_STOP_TIMEOUT;
pub use instruction::EnvLayers;
pub use instruction::PresetName;
pub use instruction::ProcessInstruction;
pub use instruction::ProcessName;
pub use instruction::State;
