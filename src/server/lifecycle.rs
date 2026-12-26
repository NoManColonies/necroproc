use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use axum::Json;
use axum::extract::Path;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::response::Response;
use tokio::sync::OnceCell;

use crate::entity::CategoryName;
use crate::entity::ProcessName;
use crate::entity::State as EntityState;
use crate::error::forest::EmptyCategorySnafu;
use crate::error::forest::ForestError;
use crate::error::forest::MixedAimSnafu;
use crate::error::forest::UnknownCategorySnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::error::forest::UnpinSwarmSnafu;
use crate::supervisor::GATE_TIMEOUT;
use crate::supervisor::Grimoire;
use crate::wire::CategoriesResponse;
use crate::wire::CategorySummary;
use crate::wire::DescribeResponse;
use crate::wire::PinOutcome;
use crate::wire::PinRequest;
use crate::wire::PinResponse;
use crate::wire::PresetDescription;
use crate::wire::ProcessDescription;
use crate::wire::RestartResponse;
use crate::wire::ReviveResponse;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;

use super::ConfigShared;
use super::Failure;
use super::Farewell;
use super::OperationsShared;
use super::Shared;
use super::sse::BatchFailure;
use super::sse::failure_node;
use super::sse::progress_response;
use super::sse::wants_stream;

/// The ONE shutdown path: `POST /shutdown` and the daemon's own ctrl-c
/// both arrive here, and whoever comes first runs the cascade while any
/// later arrival reuses its settle — two triggers, one path, no parallel
/// teardown. The routine is the endpoint's original cascade: release
/// every pin (the structural latches — the last release of each chain
/// fires Drop → kill → the prune cascade), then wait for the grimoire to
/// settle at rest. The stored count is the first (only) run's
/// released-pin total, so a second goodbye reports the same truth
/// without re-walking.
#[derive(Clone)]
pub struct Repose {
    once: Arc<OnceCell<usize>>,
}

impl Repose {
    /// An unarmed path — nothing has walked it yet.
    pub fn new() -> Self {
        Self {
            once: Arc::new(OnceCell::new()),
        }
    }

    /// Lay the crypt to rest — once. Returns the released-pin count of
    /// the run that actually walked; a concurrent or later caller waits
    /// on the same settle and reads the same truth. The FAREWELL is the
    /// caller's, never this routine's: the endpoint fires it from the
    /// settle task's tail into its reply, the daemon fires it into its
    /// exit — both only after this resolves, so the goodbye never
    /// outruns the kill ladders. The
    /// ritual's TAIL is the snapshot dump — after the grimoire rests
    /// (children reaped, screens quiet, captures final), before the
    /// farewell ends the streams and serve's epilogue unlinks the
    /// runtime files: both goodbye triggers walk this one path, so
    /// exactly one dump happens either way.
    pub async fn run(&self, grimoire: &Grimoire) -> usize {
        *self
            .once
            .get_or_init(|| async {
                let unpinned = lay_to_rest(grimoire).await;
                await_settled(grimoire).await;
                grimoire.dump_snapshots();
                unpinned
            })
            .await
    }
}

impl Default for Repose {
    fn default() -> Self {
        Self::new()
    }
}

/// THE PIN SWARM, shared verbatim by both faces: every armed (name,
/// preset) pair walks CONCURRENTLY — each its own task, the stages
/// landing per-root as each passes (the frames interleaving on the
/// shared emitter, the registry's tap hearing the same mix) — and the
/// law is RIDE TO END: a walk's refusal never stops its peers. The
/// collection returns the landed and the refused together (both in the
/// armed set's order, whatever the completion order was); the verb's
/// verdict is the caller's cut — any refusal fails it, the aggregate
/// naming every refused root. `pub(crate)`: the swarm-law unit drives
/// it directly.
pub(crate) async fn run_pin(
    grimoire: &std::sync::Arc<Grimoire>,
    armed: Vec<(ProcessName, crate::entity::PresetName)>,
    progress: Option<&crate::supervisor::progress::Emitter>,
    reservation: Option<&crate::supervisor::admission::Reservation>,
) -> SwarmOutcome {
    // DEFERRED SWARM PRE-CLAIMING: when pinning multiple roots concurrently
    // (`pin A B`), plan every non-idempotent target's closure and pre-claim
    // all `(dependee, deferred_dep)` edges BEFORE spawning any root task —
    // guaranteeing that a shared deferred dep `C` holds permits for BOTH
    // `A` and `B` before either root can resolve and release `C`.
    let _swarm_preclaim = if armed.len() > 1 {
        let planned: Vec<(crate::supervisor::forest::Plan, ProcessName, bool)> = {
            let catalog = grimoire.metadata.read();
            let pins = grimoire.pins.read();
            armed
                .iter()
                .filter_map(|(name, preset)| {
                    if pins
                        .iter()
                        .find(|pin| &pin.name == name)
                        .is_some_and(|existing| &existing.preset == preset)
                    {
                        return None;
                    }
                    // A root may have entered flight since the route's
                    // dry pass. Leave its permits alone; pin reports it.
                    crate::supervisor::grimoire::check_flight(name, preset, catalog.get(name)?)
                        .ok()?;
                    let plan =
                        crate::supervisor::forest::plan_closure(&catalog, name, Some(preset))
                            .ok()?;
                    let swap_pending = catalog.get(name).is_some_and(|meta| {
                        let active = meta
                            .selection
                            .borrow()
                            .as_ref()
                            .map(|selected| selected.preset.clone());
                        active.is_some()
                            && active.as_ref() != Some(preset)
                            && matches!(
                                *meta.state.borrow(),
                                EntityState::Alive
                                    | EntityState::Degraded(_)
                                    | EntityState::Crashed(_)
                                    | EntityState::DepsFailed
                                    | EntityState::RetryingDeps
                            )
                    });
                    Some((plan, name.clone(), swap_pending))
                })
                .collect()
        };
        if planned.is_empty() {
            None
        } else {
            let refs: Vec<(&crate::supervisor::forest::Plan, &ProcessName, bool)> = planned
                .iter()
                .map(|(plan, root, swap)| (plan, root, *swap))
                .collect();
            Some(grimoire.preclaim_deferred(&refs).await)
        }
    } else {
        None
    };

    let mut joins = tokio::task::JoinSet::new();
    for (index, (name, preset)) in armed.into_iter().enumerate() {
        let grimoire = Arc::clone(grimoire);
        let progress = progress.cloned();
        let hold = reservation.map(|r| r.holds.get(&name).cloned().unwrap_or_default());
        joins.spawn(async move {
            let outcome = grimoire
                .pin_planned(&name, Some(&preset), GATE_TIMEOUT, progress.as_ref(), hold)
                .await;
            (index, name, preset, outcome)
        });
    }
    let mut rows = Vec::new();
    while let Some(joined) = joins.join_next().await {
        rows.push(joined.expect("the swarm's walk task never panics"));
    }
    // THE ARMED SET'S ORDER: the reply's rows and the aggregate's
    // names stay deterministic whatever the completion order was.
    rows.sort_by_key(|(index, _, _, _)| *index);
    let mut pinned = Vec::new();
    let mut failed = Vec::new();
    for (_, name, _armed, outcome) in rows {
        match outcome {
            Ok(resolved) => pinned.push(PinOutcome {
                name,
                preset: resolved,
            }),
            Err(err) => failed.push((name, err.to_string())),
        }
    }
    SwarmOutcome { pinned, failed }
}

/// The swarm's settled truth: the landed rows (the reply's own
/// `pinned`) and the refused (name + verdict, armed order) — the
/// ride-to-end law's collection.
pub(crate) struct SwarmOutcome {
    pub(crate) pinned: Vec<PinOutcome>,
    pub(crate) failed: Vec<(ProcessName, String)>,
}

/// The name list's plain cast — the verbs without a preset face
/// (restart, revive) speak `preset: None` on the validated frame.
pub(super) fn plain_targets(names: Vec<ProcessName>) -> Vec<crate::wire::ValidatedTarget> {
    names
        .into_iter()
        .map(|name| crate::wire::ValidatedTarget { name, preset: None })
        .collect()
}

/// The categories' resolution: each requested category resolves
/// against the RESPECTED world's memberships — the processes whose
/// memberships carry it, in the catalog's name order — into the name
/// list that feeds the existing pin/unpin path untouched. An unknown
/// category (declared nowhere) AND a declared-but-unmembered one both
/// refuse the verb, the category named: the operator aimed and hit
/// nothing.
fn resolve_categories(
    config: &crate::config::ResolvedConfig,
    categories: &[CategoryName],
) -> Result<Vec<ProcessName>, ForestError> {
    let mut names = Vec::new();
    for category in categories {
        if !config.categories.contains(category) {
            return UnknownCategorySnafu {
                category: category.clone(),
            }
            .fail();
        }
        let members: Vec<ProcessName> = config
            .processes
            .iter()
            .filter(|(_, node)| node.categories.contains(category))
            .map(|(name, _)| name.clone())
            .collect();
        if members.is_empty() {
            return EmptyCategorySnafu {
                category: category.clone(),
            }
            .fail();
        }
        names.extend(members);
    }
    Ok(names)
}

/// `GET /categories` — the respected config's merged registry as the
/// client's category dialog reads it: one summary per declared
/// category, in the registry's resolved order, each with its member
/// processes (the catalog's name order — [`resolve_categories`]' own
/// membership read, without the refusals: an empty membership is a
/// row the dialog still speaks, the count `0` telling the truth).
pub(super) async fn categories(State(config): State<ConfigShared>) -> Json<CategoriesResponse> {
    let config = config.current();
    let categories = config
        .categories
        .iter()
        .map(|category| CategorySummary {
            name: category.clone(),
            members: config
                .processes
                .iter()
                .filter(|(_, node)| node.categories.contains(category))
                .map(|(name, _)| name.clone())
                .collect(),
        })
        .collect();
    Json(CategoriesResponse { categories })
}

/// Processes in name order, then tasks in declaration order, the serving laws
/// applied — see the wire type. Pure so the pins drive it directly;
/// the endpoint is its thin JSON face. `pub(crate)`: the same law as
/// `run_pin` — the unit tests reach past the endpoint.
pub(crate) fn describe_of(config: &crate::config::ResolvedConfig) -> DescribeResponse {
    let processes = config
        .processes
        .iter()
        .map(|(name, node)| {
            // THE PROSE SEAT: the default-pin instruction carries it —
            // the implicit default's own facts when the process is one
            // (the shorthand route), else the preset a bare pin raises
            // (the fallback that deliberately duplicates its `###`
            // section). Absent only when that preset declares neither.
            let pin_default = &node.presets[&node.default_pin_preset];
            ProcessDescription {
                name: name.clone(),
                summary: pin_default.summary.clone(),
                description: pin_default.description.clone(),
                categories: node.categories.clone(),
                // THE SECRET NAMES (132): the default-pin
                // instruction's — the prose seat's law, the keychain
                // names alone (never the env var names, never a
                // value).
                secrets: pin_default
                    .secrets
                    .iter()
                    .map(|reference| reference.key().to_string())
                    .collect(),
                // THE LAUNCH FACTS are `implicit_default`-only: a
                // multi-preset process speaks per-preset below.
                command: node
                    .implicit_default
                    .then(|| command_line(&pin_default.cmd, &pin_default.args)),
                depends_on: if node.implicit_default {
                    pin_default.depends_on.clone()
                } else {
                    Vec::new()
                },
                deferred: node.implicit_default && pin_default.deferred,
                // THE EXPLICIT PRESETS only — an implicit-default
                // process serves an empty vec (its facts spoke at top
                // level; no duplicate `### default`).
                presets: if node.implicit_default {
                    Vec::new()
                } else {
                    node.presets
                        .values()
                        .map(|preset| PresetDescription {
                            name: preset.preset.clone(),
                            summary: preset.summary.clone(),
                            description: preset.description.clone(),
                            command: command_line(&preset.cmd, &preset.args),
                            depends_on: preset.depends_on.clone(),
                            // THIS preset's own names — the same
                            // names-only law.
                            secrets: preset
                                .secrets
                                .iter()
                                .map(|reference| reference.key().to_string())
                                .collect(),
                            deferred: preset.deferred,
                        })
                        .collect()
                },
            }
        })
        .collect();
    DescribeResponse {
        processes,
        tasks: super::tasks::descriptions(config),
    }
}

/// The launch line AS WRITTEN: `cmd + " " + args.join(" ")`, inline
/// `$VAR` references intact; no args yields the bare command (no
/// trailing space).
pub(super) fn command_line(cmd: &str, args: &[String]) -> String {
    if args.is_empty() {
        cmd.to_owned()
    } else {
        format!("{cmd} {}", args.join(" "))
    }
}

/// `GET /describe` — the catalog's self-description (the describe
/// verb's payload). A pure read of the CURRENT `ResolvedConfig`: sync
/// included, nothing running required.
pub(super) async fn describe(State(config): State<ConfigShared>) -> Json<DescribeResponse> {
    Json(describe_of(&config.current()))
}

/// `POST /pin` — THE preset-selection verb: pin each named process
/// and auto-start its transitive closure. Names are validated before
/// the first mutation; the explicit `--preset` seats ONLY on the
/// single-name aim (a multi-name or category pin drops the flag — no
/// single preset can be known to fit every process), and the arming
/// sweep resolves every targeted name its own preset before the swarm
/// starts.
///
/// TWO FACES: the plain POST holds and replies the JSON; `Accept:
/// text/event-stream` streams the walk instead — `validated` names the
/// resolved set with each name's own armed preset, the stages land
/// per-root as the walks pass them (the frames interleaving on the
/// swarm), and the terminal frame carries the same reply — or the
/// aggregate failure naming every refused root: the law is RIDE TO
/// END, a walk's refusal never stops its peers, the landed staying
/// pinned (the early declaration's own law). The walks run in their
/// own task either way: a client dying mid-walk never interrupts the
/// daemon.
pub(super) async fn pin(
    State(api): State<super::ApiState>,
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
    State(operations): State<OperationsShared>,
    axum::extract::Query(query): axum::extract::Query<super::conflicts::StartQuery>,
    headers: axum::http::HeaderMap,
    Json(request): Json<PinRequest>,
) -> Response {
    // THE ONE-AIM LAW: names and categories are exclusive — both
    // non-empty refuses (the CLI refuses the mix before the wire; the
    // daemon refuses it regardless).
    if !request.names.is_empty() && !request.categories.is_empty() {
        return Failure::from(MixedAimSnafu { verb: "pin" }.build()).into_response();
    }
    // THE RESOLUTION: category aims resolve against the respected
    // world's memberships into the name list; the EXISTING path
    // (pre-validation, the arming sweep, the registry entry, the
    // swarm, the aggregate reply) runs beneath it — the `validated`
    // frame and the operations registry name the RESOLVED set.
    let current = config.current();
    let names = if request.names.is_empty() && !request.categories.is_empty() {
        match resolve_categories(&current, &request.categories) {
            Ok(names) => names,
            Err(err) => return Failure::from(err).into_response(),
        }
    } else {
        request.names
    };
    // Pre-validate every name before touching the first pin, so a typo
    // fails the whole request instead of half-applying it — on both
    // faces (nothing has streamed yet, so the plain HTTP error stands).
    for name in &names {
        if grimoire.metadata(name).is_none() {
            return Failure::from(ForestUnknownSnafu { name: name.clone() }.build())
                .into_response();
        }
    }
    // THE AIM LAW: the explicit preset seats only on the single-name
    // aim — a multi-name or category pin drops the flag, and the sweep
    // arms every non-pinned target its own default instead.
    let choice = if request.categories.is_empty() && names.len() == 1 {
        request.preset
    } else {
        None
    };
    // THE ARMING SWEEP: every targeted name resolves its own preset
    // before anything walks — the explicit seats after its validation
    // (an unknown preset refuses whole, nothing armed, nothing walked),
    // a pinned name keeps its armed preset, an unpinned one arms its
    // own default-pin preset, duplicates dedupe.
    let armed = match grimoire.arm_pin(&names, choice.as_ref()) {
        Ok(armed) => armed,
        Err(err) => return Failure::from(err).into_response(),
    };
    for (name, preset) in &armed {
        if let Err(err) = grimoire.check_pin(name, preset) {
            return Failure::from(err).into_response();
        }
    }
    let roots = armed.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    let scope = super::approval::Scope::Pin(&armed);
    if let Err(err) = api.starts(scope, &roots, query.force, false) {
        return err.into_response();
    }
    let guard = match api
        .approve(current, "Pin processes", &roots, scope)
        .await
        .and_then(|plan| api.commit_selection(&plan))
    {
        Ok(guard) => guard,
        Err(err) => return err.into_response(),
    };
    if grimoire.arm_pin(&names, choice.as_ref()).ok().as_ref() != Some(&armed) {
        return super::approval::stale().into_response();
    }
    let reservation = match api.starts(scope, &roots, query.force, true) {
        Ok(claim) => claim,
        Err(err) => return err.into_response(),
    };
    let targets = armed
        .iter()
        .map(|(name, preset)| crate::wire::ValidatedTarget {
            name: name.clone(),
            preset: Some(preset.clone()),
        })
        .collect::<Vec<_>>();
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        // THE REGISTRY, entered after validation: the registry only ever
        // receives a valid task — a refused name never registers. The
        // tap rides the emitter: every frame the issuer's stream hears,
        // the feed hears too. The entry carries the resolved set with
        // each name's own armed preset.
        operations.register(
            crate::wire::OperationKind::Pin,
            targets.clone(),
            emitter.tap(),
        );
        let task_grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move {
            // The validated frame names the operation's
            // directly-affected set, each target with its armed preset —
            // the sweep's resolution, visible before anything walks.
            emitter.validated(targets);
            let outcome = run_pin(
                &task_grimoire,
                armed,
                Some(&emitter),
                reservation.as_deref(),
            )
            .await;
            drop((guard, reservation));
            if outcome.failed.is_empty() {
                emitter.success(crate::wire::WalkReceipt::Pin(PinResponse {
                    pinned: outcome.pinned,
                }));
            } else {
                let err = crate::error::forest::PinSwarmSnafu {
                    failures: outcome.failed,
                }
                .build();
                let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                emitter.failure(node, err.to_string());
            }
        });
        progress_response(rx)
    } else {
        let outcome = tokio::spawn(async move {
            let _guard = guard;
            run_pin(&grimoire, armed, None, reservation.as_deref()).await
        })
        .await
        .expect("pin task");
        if outcome.failed.is_empty() {
            Json(PinResponse {
                pinned: outcome.pinned,
            })
            .into_response()
        } else {
            Failure::from(
                crate::error::forest::PinSwarmSnafu {
                    failures: outcome.failed,
                }
                .build(),
            )
            .into_response()
        }
    }
}

/// `POST /unpin` — release each named process's pin (the unpin latch: the
/// process stops only when nothing else holds it). OR aim by category:
/// each requested category resolves against the respected world's
/// memberships (the catalog's name order) into the name list — names
/// and categories are exclusive (both non-empty refuses), an unknown
/// category and a declared-but-unmembered one both refuse, named.
///
/// THE TOLERANT BATCH: every aimed name must exist — a stranger refuses
/// the whole request (the frozen 404) before any pin moves — then each
/// release attempts whole and a not-pinned target SKIPS (never in the
/// reply). The batch succeeds when at least one target released; only a
/// batch that released nothing fails, the aggregate naming every held
/// target in the request's order. The tolerance lives in this walk, so
/// every client inherits it.
pub(super) async fn unpin(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
    Json(request): Json<UnpinRequest>,
) -> Result<Json<UnpinResponse>, Failure> {
    // THE ONE-AIM LAW, the resolution — the pin handler's shape, the
    // latch walk beneath unchanged.
    if !request.names.is_empty() && !request.categories.is_empty() {
        return Err(MixedAimSnafu { verb: "unpin" }.build().into());
    }
    let names = if request.names.is_empty() && !request.categories.is_empty() {
        resolve_categories(&config.current(), &request.categories)?
    } else {
        request.names
    };
    // THE VALIDATION, before anything releases: every aimed name must
    // exist — the frozen 404, the whole batch refusing before any pin
    // moves (the pin verb's own shape: a stranger never half-applies).
    for name in &names {
        if grimoire.metadata(name).is_none() {
            return Err(ForestUnknownSnafu { name: name.clone() }.build().into());
        }
    }
    // THE TOLERANT WALK: each target's release attempts whole; a
    // not-pinned target skips; the batch succeeds when at least one
    // released — only a nothing-released batch fails, the aggregate
    // naming every held target in the request's order.
    let mut unpinned = Vec::new();
    let mut held = Vec::new();
    for name in names {
        // The reply lands at rest: the kill ladder walked to its end,
        // the child reaped (the unpin latch keeps a co-held node alive —
        // no mark, no wait).
        match grimoire.unpin(&name).await {
            Ok(()) => unpinned.push(name),
            Err(ForestError::NotPinned { .. }) => held.push((name, "not pinned".to_owned())),
            Err(err) => held.push((name, err.to_string())),
        }
    }
    if unpinned.is_empty() && !held.is_empty() {
        return Err(UnpinSwarmSnafu { held }.build().into());
    }
    Ok(Json(UnpinResponse { unpinned }))
}

/// `POST /processes/{name}/restart` — the corrective rite: revive a
/// `Crashed` process or bounce an `Alive` one, in place. TWO FACES: the
/// plain POST holds for the rite and replies the attempt number; the
/// streamed face names the affected cast at `validated` (the target,
/// plus for a `deps-failed` hold the closure its cascade will flip),
/// then follows the walk to its terminal — the rite's kill,
/// postmortem, pre-spawn, spawn; a hold's cascade via the settle watch
/// (the emitter riding the flip through the grimoire's slot), the
/// landed state the verdict. An unknown name refuses as plain 404 on
/// both faces (nothing streamed yet); every other refusal rides the
/// face the client chose.
pub(super) async fn restart(
    State(api): State<super::ApiState>,
    State(grimoire): State<Shared>,
    State(operations): State<OperationsShared>,
    headers: axum::http::HeaderMap,
    Path(name): Path<String>,
) -> Response {
    let name = ProcessName::new(name);
    if grimoire.metadata(&name).is_none() {
        return Failure::from(ForestUnknownSnafu { name: name.clone() }.build()).into_response();
    }
    let current = api.config.current();
    let cast = grimoire.retry_closure(&name);
    let _guard = match api
        .approve(
            current,
            "Restart processes",
            &cast,
            super::approval::Scope::Restart,
        )
        .await
        .and_then(|plan| api.commit(&plan))
    {
        Ok(guard) => guard,
        Err(err) => return err.into_response(),
    };
    if api.guarded() && cast != grimoire.retry_closure(&name) {
        return super::approval::stale().into_response();
    }
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        let task_grimoire = Arc::clone(&grimoire);
        let target = name.clone();
        // THE CAST, at the pre-flip truth: exactly the set the walk
        // will put to work — a crashed rite's cast is one, a hold's
        // names the deps its cascade will flip.
        // THE REGISTRY, entered after validation — the cast is the
        // affected set the entry carries.
        operations.register(
            crate::wire::OperationKind::Restart,
            plain_targets(cast.clone()),
            emitter.tap(),
        );
        emitter.validated(plain_targets(cast));
        let claimed = task_grimoire.restart(&target, Some(&emitter));
        tokio::spawn(async move {
            match claimed {
                Ok(attempt) => {
                    // THE FLIP: the walk runs detached in the process's
                    // own watchdog — the settle watch rides it to the
                    // landing, the refusal table's word shaping the
                    // terminal.
                    match settle_restart(&task_grimoire, &target, &emitter).await {
                        Ok(()) => {
                            emitter.success(crate::wire::WalkReceipt::Restart(RestartResponse {
                                name: target,
                                attempt,
                            }))
                        }
                        Err(reason) => emitter.failure(target, reason),
                    }
                }
                Err(err) => {
                    let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                    emitter.failure(node, err.to_string());
                }
            }
        });
        progress_response(rx)
    } else {
        match grimoire.restart(&name, None) {
            Ok(attempt) => Json(crate::wire::RestartResponse { name, attempt }).into_response(),
            Err(err) => Failure::from(err).into_response(),
        }
    }
}

/// `POST /processes/revive` — the batch rite: every
/// `Crashed` process claimed in ONE sweep, each rite kicked as its own
/// walk. The plain reply is the receipt, not the outcome — the walks
/// speak their own death banners and lifecycle events as they land.
/// Zero corpses refuses (409): the TUI's footer note speaks it, and the
/// picker's carousel feeds on the refusal.
///
/// The streamed face follows the walks: the sweep claims synchronously
/// (the refusal is a plain 409 on both faces), then the tracked walk
/// task reports `validated` (the kicked set), the stages as the corpse
/// rites and hold cascades pass them, and the terminal — the receipt
/// when every walk lands, the first failure's node otherwise.
pub(super) async fn revive(
    State(api): State<super::ApiState>,
    State(grimoire): State<Shared>,
    State(operations): State<OperationsShared>,
    headers: axum::http::HeaderMap,
) -> Response {
    // The refusal surface is a DRY sweep: zero candidates refuses
    // BEFORE the face split, so both faces speak the same plain 409 —
    // and the streamed face's `validated` can lead its dialog (the
    // claims flip inside the streamed task, with the hold seats down
    // first: the waking drive consumes the slot on the notify).
    let current = api.config.current();
    let candidates = grimoire.revive_candidates();
    if candidates.is_empty() {
        return Failure::from(crate::error::forest::NothingCrashedSnafu.build()).into_response();
    }
    let _guard = match api
        .approve(
            current,
            "Revive processes",
            &candidates,
            super::approval::Scope::Revive,
        )
        .await
        .and_then(|plan| api.commit(&plan))
    {
        Ok(guard) => guard,
        Err(err) => return err.into_response(),
    };
    if api.guarded() && candidates != grimoire.revive_candidates() {
        return super::approval::stale().into_response();
    }
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        let task_grimoire = Arc::clone(&grimoire);
        // THE REGISTRY, entered after the dry sweep — the candidates
        // are the affected set the entry carries.
        operations.register(
            crate::wire::OperationKind::Revive,
            plain_targets(candidates.clone()),
            emitter.tap(),
        );
        emitter.validated(plain_targets(candidates.clone()));
        let claimed = task_grimoire.revive_named(candidates, Some(&emitter));
        tokio::spawn(async move {
            let claims = match claimed {
                Ok(claims) => claims,
                Err(err) => {
                    let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                    emitter.failure(node, err.to_string());
                    return;
                }
            };
            run_batch_streamed(task_grimoire, claims, emitter).await;
        });
        progress_response(rx)
    } else {
        // The plain face's law stands: the walks kick detached (their
        // own watchdogs own them), the receipt answers immediately.
        let claims = match grimoire.revive_named(candidates, None) {
            Ok(claims) => claims,
            Err(err) => return Failure::from(err).into_response(),
        };
        Json(ReviveResponse {
            kicked: claims.kicked,
        })
        .into_response()
    }
}

/// The streamed batch operation: the sweep's claimed walks, tracked to
/// their conclusion. The corpse rites run as their own tasks (the walks
/// proceed independently — a first failure ends the stream, never the
/// walks); the flipped holds settle on their state watches (their
/// cascades run in the holds' own watchdogs, the emitter riding the
/// command through the grimoire's slot). The terminal is the receipt
/// when every walk lands — or the first failure's node.
async fn run_batch_streamed(
    grimoire: Shared,
    claims: crate::supervisor::grimoire::BatchClaims,
    emitter: crate::supervisor::progress::Emitter,
) {
    // Every walk is DETACHED on its own watchdog — the emitters rode
    // their flips (seated before each claim, the waking drive consumes
    // the slot on the notify) and the dialog's `validated` already led
    // the stream. The batch's task only OBSERVES: each kicked name's
    // settle watch rides its walk to the landing. A first failure wins
    // the terminal; the remaining walks keep walking (detached — the
    // daemon's law).
    let mut settles = tokio::task::JoinSet::new();
    for name in &claims.kicked {
        let walk_grimoire = Arc::clone(&grimoire);
        let progress = emitter.clone();
        let name = name.clone();
        settles.spawn(async move {
            let outcome = settle_restart(&walk_grimoire, &name, &progress).await;
            (name, outcome)
        });
    }
    let mut failed: Option<BatchFailure> = None;
    while let Some(settled) = settles.join_next().await {
        match settled {
            Ok((_, Ok(()))) => {}
            Ok((name, Err(reason))) => {
                failed = Some(BatchFailure { node: name, reason });
                break;
            }
            Err(join_error) => {
                // A settle task panicked — the walk's own war is warned
                // by the runtime; the batch names the watch that died.
                failed = Some(BatchFailure {
                    node: ProcessName::new(""),
                    reason: format!("a batch settle task failed: {join_error}"),
                });
                break;
            }
        }
    }
    match failed {
        Some(failure) => emitter.failure(failure.node, failure.reason),
        None => emitter.success(crate::wire::WalkReceipt::Revive(ReviveResponse {
            kicked: claims.kicked,
        })),
    }
}

pub(super) async fn settle_restart(
    grimoire: &Grimoire,
    name: &ProcessName,
    progress: &crate::supervisor::progress::Emitter,
) -> Result<(), String> {
    let landing = settle_walk(grimoire, name).await;
    progress.restart_refusal(name).map_or(landing, Err)
}

/// One commanded walk's settle watch — THE UNIVERSAL SETTLE. The walk
/// (a restart, a revive, a retry cascade) runs detached in the
/// process's own watchdog; this watch rides the state to its landing.
/// The `*-ing` transients (`restarting`, the swap's `swapping-preset`,
/// `retrying-deps`, the raise's `summoning`/`rising`) are the walk
/// STILL WORKING — only a settled state concludes the wait. `dying`
/// waits with them: a concurrent kill's claim flips ANY state (the
/// walk's own transients included), and the kill ladder is bounded —
/// the wait rides the ladder to its `banished` landing instead of
/// mourning a word that is about to change. The landed state IS the
/// outcome: alive or degraded stands; a `banished` landing is the
/// preempt's own verdict — a concurrent kill owns the ending, and the
/// receipt never lies; any other refusal-table word (`deps-failed`, a
/// `crashed`) is the failure's verdict, still retryable.
pub(super) async fn settle_walk(grimoire: &Grimoire, name: &ProcessName) -> Result<(), String> {
    let Some(meta) = grimoire.metadata(name) else {
        return Err("the process vanished mid-walk".to_owned());
    };
    let mut rx = meta.state.subscribe();
    // The walk's own gate window plus slack for the raise and the
    // watchdog's poll beat. A `dying` mark rides the same bound: the
    // kill ladder is the established generous window, and a ladder
    // wedged past it is the deadline's warning either way.
    let deadline = Instant::now() + GATE_TIMEOUT + Duration::from_secs(10);
    loop {
        let state = rx.borrow_and_update().clone();
        if matches!(
            state,
            EntityState::Restarting
                | EntityState::SwappingPreset(_)
                | EntityState::RetryingDeps
                | EntityState::Summoning
                | EntityState::Rising
                | EntityState::Dying
        ) {
            if Instant::now() >= deadline {
                return Err("the walk did not settle in time".to_owned());
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), rx.changed()).await;
            continue;
        }
        return match state {
            EntityState::Alive | EntityState::Degraded(_) => Ok(()),
            EntityState::Banished => {
                Err("the walk landed banished — a concurrent kill owns the ending".to_owned())
            }
            other => Err(format!(
                "the walk landed {} — the prior shape stands, still retryable",
                crate::cli::status::state_text(other)
            )),
        };
    }
}

/// `POST /shutdown` — lay the whole crypt to rest through the
/// once-guarded [`Repose`] path (release every pin → kill → the prune
/// cascade, wait for the grimoire to settle) — the SAME path the
/// daemon's own ctrl-c walks, whoever arrives first, no parallel
/// teardown — then fire the daemon's [`Farewell`]. The reply leaves
/// only after the children are actually dead and reaped, so the
/// client's finish line is true the moment it prints. Unpinning every
/// root with nothing running is a valid goodbye — the count is simply 0.
pub(super) async fn shutdown_endpoint(
    State(grimoire): State<Shared>,
    State(farewell): State<Farewell>,
    State(repose): State<Repose>,
) -> Json<ShutdownResponse> {
    // THE DETACHED SETTLE: the cascade runs in a task the daemon owns,
    // never in this request. A client dying mid-shutdown (the TUI killed
    // between the request and the reply) drops THIS future — the reply's
    // pipe rips — while the settle task finishes the once-guarded cascade
    // and fires the farewell from its own tail: the goodbye is true even
    // when nobody stays to read the reply. An inline settle would die
    // with the request and strand the daemon — farewell unsent, the
    // graceful shutdown never engaged, the daemon serving past its own
    // goodbye with its listener still answering.
    let settle = tokio::spawn({
        let grimoire = Arc::clone(&grimoire);
        let farewell = farewell.clone();
        async move {
            let unpinned = repose.run(&grimoire).await;
            // The goodbye fires only AFTER the settle (never racing live
            // children): every SSE body ends itself on this watch — a
            // body that never completes would hold the graceful shutdown
            // open forever.
            let _ = farewell.send(true);
            unpinned
        }
    });
    // The belt over the braces: a settle that PANICKED before its tail
    // (a bug, never a client) still fires the farewell from here — the
    // daemon exits rather than hanging past a broken goodbye.
    let unpinned = settle.await.unwrap_or_else(|_| {
        let _ = farewell.send(true);
        0
    });
    Json(ShutdownResponse { unpinned })
}

/// Lay the running horde to rest. Only LIVE nodes flip their `dying`
/// mark — the watchdogs (whose lifetime is their handles') walk the
/// ladders, the banners, the walks, and the cascades. `Idle` nodes
/// never lived: no handle, no watchdog, already at rest — a `dying`
/// mark on one would sit unconsumed and hold the settle open. Corpses
/// (`crashed`/`deps-failed`, seat alive under their pin) get the clean
/// banish. `await_settled` waits for the rest. The pin entries leave
/// (bookkeeping; the marks already command every death), and the
/// reply counts them.
async fn lay_to_rest(grimoire: &Grimoire) -> usize {
    grimoire.tasks.stop_all();
    let all: Vec<ProcessName> = grimoire.metadata.read().keys().cloned().collect();
    for name in &all {
        if let Some(meta) = grimoire.metadata(name) {
            meta.state.send_if_modified(|state| {
                if matches!(
                    state,
                    crate::entity::State::Idle
                        | crate::entity::State::Dying
                        | crate::entity::State::Banished
                ) {
                    false
                } else {
                    *state = crate::entity::State::Dying;
                    true
                }
            });
        }
    }
    let unpinned = grimoire.pins.read().len();
    grimoire.pins.write().clear();
    unpinned
}

/// The cascade's settle window. Kill ladders run in watcher threads
/// (signals → `stop_timeout` grace → SIGKILL → reap), one rung per
/// cascade link — [`GATE_TIMEOUT`] is the established generous bound for
/// a full rite. The deadline is a safety valve, not a policy: the daemon
/// is committed to exiting either way, and a child that outlives even
/// this is wedged past SIGKILL's reach.
const REPOSE: Duration = Duration::from_secs(30);
const REPOSE_POLL: Duration = Duration::from_millis(100);

/// Poll [`Grimoire::at_rest`] until the cascade has settled. Async sleep
/// — this runs on a serve-loop worker, never a blocking hold.
async fn await_settled(grimoire: &Grimoire) {
    let deadline = Instant::now() + REPOSE;
    while !grimoire.at_rest() {
        if Instant::now() >= deadline {
            tracing::warn!("the shutdown cascade did not settle in 30s; exiting anyway");
            return;
        }
        tokio::time::sleep(REPOSE_POLL).await;
    }
}
