//! `GET /secrets/{name}/references` — the rotated value's readers, the
//! secret update's batch-restart query. THE DESCRIBE LAW: the walker
//! is pure over the CURRENT resolved config (the declarations' truth)
//! plus the grimoire's live states, and the endpoint is its thin JSON
//! face — the unit tests reach past the endpoint.
//!
//! THE SCAN: every process in the resolved map, EVERY preset's
//! instruction scanned for the name (the implicit default's
//! synthesized preset among them — its facts live under the
//! default-pin preset's name). The rows carry the process's CURRENT
//! state, read at query time — the client's excluded-set law (idle /
//! banished / crashed / deps-failed out) judges the same instant.
//! THE HOOKS NEVER SCAN: they live outside the forest (ad-hoc
//! mini-instructions beside one process's own command), their secrets
//! read at their own run — never in the answer. An unknown name walks
//! to an empty list, never a refusal — the keychain's truth is not
//! the daemon's to check.

use axum::Json;
use axum::extract::Path;
use axum::extract::State;

use crate::config::ResolvedConfig;
use crate::entity::State as EntityState;
use crate::supervisor::Grimoire;
use crate::wire::SecretReference;
use crate::wire::SecretReferencesResponse;

/// `GET /secrets/{name}/references` — the walker's JSON face.
pub(super) async fn references(
    State(ledger): State<super::ConfigShared>,
    State(grimoire): State<super::Shared>,
    Path(name): Path<String>,
) -> Json<SecretReferencesResponse> {
    Json(references_of(&name, &ledger.current(), &grimoire))
}

/// The references walk: one row per (process, preset) whose
/// instruction declares the name, the rows sorted preset-major,
/// name-sorted within — the spec's "grouped by preset" kept literal
/// in a flat list. `pub(crate)`: the same law as `describe_of` — the
/// unit tests reach past the endpoint.
pub(crate) fn references_of(
    name: &str,
    config: &ResolvedConfig,
    grimoire: &Grimoire,
) -> SecretReferencesResponse {
    let metadata = grimoire.metadata.read();
    let mut rows: Vec<SecretReference> = Vec::new();
    for (process, node) in &config.processes {
        // The process's CURRENT state, one read per process — every
        // referencing preset's row carries the same truth. A process
        // the grimoire holds no truth for (a reload's breath between
        // the config and the world) reads as idle: no live attempt
        // exists, and idle is the client's own excluded state — the
        // row is honest and the batch skips it.
        let state = metadata
            .get(process)
            .map(|meta| meta.state.borrow().clone())
            .unwrap_or(EntityState::Idle);
        for (preset, instruction) in &node.presets {
            // THE TOP-LEVEL LIST ONLY: the instruction's own
            // `secrets` — a hook's list is its own (never scanned).
            if instruction
                .secrets
                .iter()
                .any(|reference| reference.name == name)
            {
                rows.push(SecretReference {
                    process: process.clone(),
                    preset: preset.clone(),
                    state: state.clone(),
                });
            }
        }
    }
    rows.sort_by(|a, b| {
        a.preset
            .cmp(&b.preset)
            .then_with(|| a.process.cmp(&b.process))
    });
    SecretReferencesResponse { references: rows }
}
