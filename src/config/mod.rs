//! Raw `necroproc.yaml` DTOs and the config pipeline: schemars derives +
//! schema emission (phase 2), yaml-serde parsing (phase 3), validation +
//! `TryFrom` → `ProcessInstruction` + pure `resolve_env` + preset defaults
//! (phase 4), envy/dotenvy layering over `[server]` (phase 7).
