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

use crate::secret::Key;
use axum::Json;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::response::Response;
use std::io::Read;
use std::time::Duration;
use std::time::Instant;

use super::ApiState;
use super::Failure;
use super::approval::Plan;
use super::approval::stale;
use crate::entity::ProcessName;

use crate::config::ResolvedConfig;
use crate::entity::State as EntityState;
use crate::supervisor::Grimoire;
use crate::wire::SecretReference;
use crate::wire::SecretReferencesResponse;

#[derive(serde::Deserialize)]
pub(super) struct Namespace {
    #[serde(default = "crate::secret::default_namespace")]
    namespace: String,
}

// The CLI alone holds the new value. Between approval and the write's
// acknowledgement the daemon retains only the exact, single-use plan.
pub(super) struct Rotation {
    names: Vec<Key>,
    targets: Vec<ProcessName>,
    plan: Plan,
    expires: Instant,
}

fn readers(api: &ApiState, names: &[Key]) -> Vec<ProcessName> {
    let rows = references_for(names, &api.config.current(), &api.grimoire);
    rows.live_names()
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Approval {
    Single(Vec<ProcessName>),
    Batch {
        names: Vec<String>,
        targets: Vec<ProcessName>,
    },
}

pub(super) async fn approve(
    State(api): State<ApiState>,
    Path(name): Path<String>,
    Query(Namespace { namespace }): Query<Namespace>,
    Json(request): Json<Approval>,
) -> Result<Json<[u8; 32]>, Failure> {
    let name = Key { namespace, name };
    let (names, targets) = match request {
        Approval::Single(targets) => (vec![name.clone()], targets),
        Approval::Batch { names, targets } => (
            names
                .into_iter()
                .map(|entry| Key {
                    namespace: name.namespace.clone(),
                    name: entry,
                })
                .collect(),
            targets,
        ),
    };
    if names.first() != Some(&name) || names.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(stale());
    }
    let current = api.config.current();
    if names
        .iter()
        .any(|key| key.namespace.is_empty() || key.name.is_empty())
        || targets.is_empty()
        || targets != readers(&api, &names)
    {
        return Err(stale());
    }
    let plan = api
        .approve(
            current,
            &format!(
                "Replace secret {} and restart",
                crate::secret::labels(&names).join(", ")
            ),
            &targets,
            super::approval::Scope::Overwrite,
        )
        .await?;
    let _guard = api.commit(&plan)?;
    if targets != readers(&api, &names) {
        return Err(stale());
    }
    let mut ticket = [0; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut ticket))
        .map_err(|_| stale())?;
    let ttl = Duration::from_secs(60);
    api.approval.rotations.lock().insert(
        ticket,
        Rotation {
            names,
            targets,
            plan,
            expires: Instant::now() + ttl,
        },
    );
    let gate = std::sync::Arc::downgrade(&api.approval);
    tokio::spawn(async move {
        tokio::time::sleep(ttl).await;
        if let Some(gate) = gate.upgrade() {
            gate.rotations.lock().remove(&ticket);
        }
    });
    Ok(Json(ticket))
}

pub(super) async fn restart(
    State(api): State<ApiState>,
    Path(name): Path<String>,
    Query(Namespace { namespace }): Query<Namespace>,
    Json(ticket): Json<[u8; 32]>,
) -> Result<Response, Failure> {
    let rotation = api
        .approval
        .rotations
        .lock()
        .remove(&ticket)
        .ok_or_else(stale)?;
    let guard = api.commit(&rotation.plan)?;
    if rotation.names.first() != Some(&Key { namespace, name })
        || Instant::now() >= rotation.expires
        || rotation.targets != readers(&api, &rotation.names)
    {
        return Err(stale());
    }
    let targets = rotation.targets;
    let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
    let cast = super::lifecycle::plain_targets(targets.clone());
    api.operations.register(
        crate::wire::OperationKind::Restart,
        cast.clone(),
        emitter.tap(),
    );
    emitter.validated(cast);
    tokio::spawn(async move {
        let _guard = guard;
        for target in &targets {
            if let Err(error) = api.grimoire.restart(target, Some(&emitter)) {
                emitter.failure(target.clone(), error.to_string());
                return;
            }
            if let Err(reason) =
                super::lifecycle::settle_restart(&api.grimoire, target, &emitter).await
            {
                emitter.failure(target.clone(), reason);
                return;
            }
        }
        emitter.success(crate::wire::WalkReceipt::Revive(
            crate::wire::ReviveResponse { kicked: targets },
        ));
    });
    Ok(super::sse::progress_response(rx))
}

/// `GET /secrets/{name}/references` — the walker's JSON face.
pub(super) async fn references(
    State(ledger): State<super::ConfigShared>,
    State(grimoire): State<super::Shared>,
    Path(name): Path<String>,
    Query(Namespace { namespace }): Query<Namespace>,
) -> Json<SecretReferencesResponse> {
    Json(references_of(
        Key { namespace, name },
        &ledger.current(),
        &grimoire,
    ))
}

/// The references walk: one row per (process, preset) whose
/// instruction declares the name, the rows sorted preset-major,
/// name-sorted within — the spec's "grouped by preset" kept literal
/// in a flat list. `pub(crate)`: the same law as `describe_of` — the
/// unit tests reach past the endpoint.
pub(crate) fn references_of(
    name: impl Into<Key>,
    config: &ResolvedConfig,
    grimoire: &Grimoire,
) -> SecretReferencesResponse {
    references_for(&[name.into()], config, grimoire)
}

fn references_for(
    names: &[Key],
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
                .any(|reference| names.binary_search(&reference.key()).is_ok())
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
