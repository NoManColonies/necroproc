use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::config::reload::ConfigLedger;
use crate::config::reload::PendingState;
use crate::daemon::config_watch;
use crate::supervisor::GATE_TIMEOUT;
use crate::wire::ApiError;
use crate::wire::ApplyConfigResponse;
use crate::wire::DiscardConfigResponse;
use crate::wire::LifecycleEvent;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::SealConfigResponse;
use crate::wire::UnsealConfigResponse;

use super::ConfigShared;
use super::Failure;
use super::Shared;

pub(super) async fn config_seal(
    State(api): State<super::ApiState>,
) -> Result<Json<SealConfigResponse>, Failure> {
    let revision = api.config.seal_state().0;
    if !matches!(api.config.state(), PendingState::None) {
        return Err(Failure(
            ApiError::new("a config change is pending — apply or discard it first"),
            StatusCode::CONFLICT,
        ));
    }
    api.authenticate("Seal configuration".into()).await?;
    let entries = api
        .config
        .capture_entries(api.config.current())
        .await
        .map_err(|_| super::approval::stale())?;
    let _guard = api
        .approval
        .commits
        .try_write()
        .map_err(|_| super::approval::stale())?;
    if *api.going_down.borrow() {
        return Err(super::approval::stale());
    }
    let digest = api
        .config
        .seal(revision, entries)
        .ok_or_else(super::approval::stale)?;
    Ok(Json(SealConfigResponse { digest }))
}

pub(super) async fn config_unseal(
    State(api): State<super::ApiState>,
) -> Json<UnsealConfigResponse> {
    let _guard = api.approval.commits.write().await;
    api.config.unseal();
    Json(UnsealConfigResponse {})
}

/// `GET /config/pending` — the pending state's three faces: `none`,
/// `pending {digest}`, or `error {message}` (the loader's verdict
/// verbatim). For pollers and reconnectors; stream clients learn
/// changes from the `ConfigChanged` lifecycle event.
pub(super) async fn config_pending(
    State(config): State<ConfigShared>,
) -> Json<PendingConfigResponse> {
    Json(pending_body(&config))
}

/// The pending state's reply shape — the pending GET's and the rescan's
/// shared face builder.
fn pending_body(config: &ConfigLedger) -> PendingConfigResponse {
    PendingConfigResponse {
        pending: match config.state() {
            PendingState::None => PendingConfig::None,
            PendingState::Pending { digest } => PendingConfig::Pending { digest },
            PendingState::Error { message } => PendingConfig::Error { message },
        },
    }
}

/// `POST /config/rescan` — the watcher's stroke ON DEMAND: read the file → the ledger's observe (the no-op gate, the
/// broken-file verdict, the unreadable verdict — every law a settled
/// edit obeys) → the lifecycle announcement. The watcher's own body,
/// minus the debounce; the reply is the POST-scan pending state, the
/// same three faces the pending GET speaks. THE ACCIDENTAL-DISCARD
/// RESCUE: the discard never moves the no-op gate's baseline (only
/// the apply does), so re-observing the same bytes RE-DERIVES the
/// pending — while a re-observe of what the daemon respects is
/// silent (`none` = in sync, nothing announced).
pub(super) async fn config_rescan(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
) -> Json<PendingConfigResponse> {
    config_watch::announce(&config, &grimoire.events);
    Json(pending_body(&config))
}

/// `POST /config/apply` — THE acknowledge: the pending change swaps
/// into CURRENT and the DIFF runs over the catalog: removals
/// RELEASED surgically, additions
/// INSTALLED fresh-Idle, execution changes in selected-and-running
/// presets restarted IN-PLACE under the `config-apply` voice,
/// continuous watches turning over instead of restarting, the
/// sync-only family swapping
/// silently). The response AND a `ConfigApplied` lifecycle event
/// carry the same diff DTO — every client re-targets from it.
/// THE SERVER SECTION'S OWN LAW (122): the `env_files` and `env`
/// keys are the daemon-wide env layer — the applied section
/// re-installs the cell (the ledger's storage stroke) and the diff
/// sees no instruction change, so an env-only `[server]` edit reads
/// as an EMPTY diff: synced, nothing restarted. The warn is what
/// remains of "cannot hot-reload" — the socket and the geometry
/// (`EffectiveServer`'s four fields exactly): they cannot move
/// mid-flight; the change is warned and takes effect at the next
/// daemon restart. 409: nothing pending,
/// or a pending ERROR (nothing appliable — the discard is the error's
/// escape, the next edit supersedes it).
pub(super) async fn config_apply(
    State(api): State<super::ApiState>,
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
    axum::extract::Query(query): axum::extract::Query<super::conflicts::StartQuery>,
) -> Result<Json<ApplyConfigResponse>, Failure> {
    let current = config.current();
    let Some(fresh) = config.pending_config() else {
        let why = match config.state() {
            PendingState::Error { .. } => {
                "the pending config change is invalid — nothing to apply;                  discard it or edit the file"
            }
            _ => "no pending config change",
        };
        return Err(Failure(ApiError::new(why), StatusCode::CONFLICT));
    };
    let targets = grimoire.apply_targets(&fresh);
    let affected = api.apply_scope(&fresh, &targets);
    let scope = super::approval::Scope::Apply(&fresh, &targets);
    let revision = config.seal_state().0;
    api.starts(scope, &affected, query.force, false)?;
    let plan = api
        .approve(current, "Apply configuration", &affected, scope)
        .await?;
    let entries = if config.has_seal() {
        config
            .verify_seal(None)
            .await
            .map_err(|_| super::approval::stale())?;
        config
            .capture_entries(fresh.clone())
            .await
            .map_err(|_| super::approval::stale())?
    } else {
        Default::default()
    };
    if api.guarded() {
        // An edit during the dialog can still be inside the watcher's
        // debounce window. Reconcile it before claiming the pending slot.
        if (!affected.is_empty() || config.has_seal())
            && let Some(change) = config.reconcile()
        {
            config_watch::announce_landed(&grimoire.events, &change);
            return Err(super::approval::stale());
        }
    }
    let _guard = api
        .approval
        .commits
        .try_write()
        .map_err(|_| super::approval::stale())?;
    plan.check(&api)?;
    if config.seal_state().0 != revision {
        return Err(super::approval::stale());
    }
    if grimoire.apply_targets(&fresh) != targets || api.apply_scope(&fresh, &targets) != affected {
        return Err(super::approval::stale());
    }
    let reservation = api.starts(scope, &affected, query.force, true)?;
    let appliable = config
        .take_matching(Some(&fresh))
        .ok_or_else(super::approval::stale)?;
    // THE HONESTY WARN (122's narrowing): `EffectiveServer` carries the
    // socket and the geometry alone — the env keys' change never
    // reaches here (it synced: the cell re-installed in
    // `store_applied`, the diff empty).
    if config.server() != appliable.server {
        tracing::warn!(
            "[server] changed in the applied config — server settings do not              hot-reload (the socket cannot move mid-flight); the change takes              effect at the next daemon restart"
        );
    }
    let diff = grimoire.apply_planned(&appliable.resolved, GATE_TIMEOUT, &targets, reservation);
    grimoire.tasks.sync(&appliable.resolved);
    config.store_applied(
        appliable.server,
        appliable.digest.clone(),
        appliable.files,
        appliable.resolved,
        entries,
    );
    // THE DIFF SPEAKS: the event reaches every client that did not
    // initiate the apply — the TUI re-targets (subscriptions drop for
    // released names, warm for added ones), a CLI `tail` on a released
    // name meets its stream's end.
    let _ = grimoire
        .events
        .send(LifecycleEvent::ConfigApplied { diff: diff.clone() });
    tracing::info!(
        digest = %appliable.digest,
        released = diff.released.len(),
        restarted = diff.restarted.len(),
        added = diff.added.len(),
        "config applied — the diff ran"
    );
    Ok(Json(ApplyConfigResponse {
        digest: appliable.digest,
        diff,
    }))
}

/// `POST /config/discard` — throw the pending change away; the FILE
/// ON DISK STAYS AS THE USER WROTE IT and the daemon simply keeps
/// respecting the old config. Takes an appliable or a broken-file
/// pending alike (the discard is the error's escape). 409: nothing
/// pending.
pub(super) async fn config_discard(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
) -> Result<Json<DiscardConfigResponse>, Failure> {
    let Some(taken) = config.take_any() else {
        return Err(Failure(
            ApiError::new("no pending config change"),
            StatusCode::CONFLICT,
        ));
    };
    let digest = match taken {
        crate::config::reload::Taken::New { digest, .. } => digest,
        crate::config::reload::Taken::Error { digest, .. } => digest,
    };
    tracing::info!(
        digest = %digest,
        "the pending config change was discarded — the daemon keeps          respecting the old config; the file on disk is untouched"
    );
    // THE DISCARD SPEAKS: every window hears it — the config gate
    // lifts, the pending note retires (nothing is left to choose).
    // The apply's twin: a rival's `d` is a world fact, not a private
    // one.
    let _ = grimoire.events.send(LifecycleEvent::ConfigDiscarded {
        digest: digest.clone(),
    });
    Ok(Json(DiscardConfigResponse {}))
}
