//! Shared HTTP DTOs: request/response types + the SSE event enum. Imported
//! by `server` (serialize) AND `rpc` (deserialize) so the two halves can
//! never lie about the protocol; sits just above `entity` since snapshots
//! embed `State` and names. Pure serde shapes — no axum here.
//!
//! Wire conventions (frozen; clients depend on them):
//! - JSON responses are serde-default serializations of these types.
//! - Errors are [`ApiError`] with an HTTP status; the body names the cause.
//! - `State` serializes as snake_case (`"alive"`, `{"crashed": ...}`) — the
//!   entity enum itself, not a mirror.
//! - SSE: named events per [`sse`]; output bytes travel base64-encoded
//!   (raw PTY bytes base64 into events).

pub mod sse;
pub mod stream;

/// Encode one path segment or query value, including the workspace delimiter.
pub(crate) fn encoded(name: &str) -> String {
    let mut encoded = String::new();
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

use serde::Deserialize;
use serde::Serialize;
use std::path::PathBuf;

use crate::entity::CategoryName;
use crate::entity::LastDeath;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AbortTaskResponse {
    pub state: State,
    pub stopped: bool,
}

/// `GET /health` — the liveness route's frame: the daemon's self-named
/// version riding the probe's answer, so a client can tell WHICH
/// daemon it is speaking to (the version mismatch checker's wire).
/// `version` defaults on deserialize by design: an OLD daemon answering
/// the pre-version body (or any body that never parses) reads as
/// [`None`] — UNKNOWN — and unknown IS divergence, so the check
/// catches the pre-upgrade daemon in both directions. The unrelated
/// per-attempt verdict is [`crate::entity::Health`].
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct HealthFrame {
    /// An intact seal covers the applied configuration.
    #[serde(default)]
    pub sealed: bool,
    /// The daemon's `CARGO_PKG_VERSION` at boot; `None` when the
    /// answer carries no version (the pre-check wire).
    #[serde(default)]
    pub version: Option<String>,
}

/// `GET /processes` — the clients' single source of truth: every
/// configured process, spawned or not.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProcessesSnapshot {
    #[serde(flatten)]
    pub naming: crate::config::workspace::Naming,
    pub processes: Vec<ProcessSummary>,
}

/// `GET /tasks`, sorted by name, excluding dismissed outcomes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TasksSnapshot {
    pub tasks: Vec<TaskSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TaskSummary {
    pub name: ProcessName,
    pub state: State,
    pub pid: Option<u32>,
    pub categories: Vec<CategoryName>,
    /// Direct process dependencies held by this run, empty after release.
    #[serde(default)]
    pub depends_on: Vec<ProcessName>,
}

impl TaskSummary {
    pub fn refreshable(state: &State) -> bool {
        matches!(state, State::Done | State::Crashed(_) | State::DepsFailed)
    }
}

/// One configured process, as the read surface reports it. Fields that
/// belong to a live attempt (`pid`, `uptime_ms`) are `None` unless
/// `Alive`; `pinned` is real (the forest root set).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProcessSummary {
    pub name: ProcessName,
    pub state: State,
    /// The CURRENT attempt's readiness verdict ([`Health`]): the
    /// preset check's fact — `none` when no check is configured (the
    /// implicit default: `alive` is ready), `pending` while the live
    /// attempt is still proving itself, `healthy` once latched for
    /// the attempt's life. The spawn gate reads the same fact.
    pub health: crate::entity::Health,
    /// Child pid of the current attempt; `None` unless the attempt
    /// is live (`alive` or `degraded` — a degraded child is still a
    /// running child).
    pub pid: Option<u32>,
    /// Milliseconds since the current attempt's spawn; `None` unless
    /// the attempt is live (`alive` or `degraded`).
    pub uptime_ms: Option<u64>,
    /// Completed spawn attempts beyond the first.
    pub restarts: u32,
    /// The last ending the daemon WITNESSED: the death banner's
    /// twin record — the attempt number that ended and why, in the
    /// banner's own vocabulary. `None` until a first death; a revive
    /// does not erase it (the history is the point).
    pub last_death: Option<LastDeath>,
    /// Whether a pin holds this process (the forest root set).
    pub pinned: bool,
    /// The selected preset's instruction is on the selection watch; `None`
    /// while unselected.
    pub active_preset: Option<PresetName>,
    /// The preset a pin would select (explicit or first-in-list).
    pub default_pin_preset: PresetName,
    /// The preset a dependency-role spawn would select.
    pub default_dep_preset: PresetName,
    /// The EXPLICIT presets, name + edges per preset — the TUI picker's
    /// catalog and the status tree's preset rows. An implicit-default
    /// process (the launcher shorthand) serves an empty vec: its facts
    /// speak at top level, there is no catalog to choose from.
    pub presets: Vec<PresetSummary>,
    /// The dependency edges that matter right now: the selected
    /// instruction's if selected, else the default-pin preset's (what a
    /// pin would gate on). Redundant with [`ProcessSummary::presets`]
    /// when explicit presets exist (it names one of their lists) — the
    /// vocabulary an implicit-default process speaks alone.
    pub depends_on: Vec<ProcessName>,
    /// Direct dependencies of this process that participate in a cycle
    /// in the catalog's UNION dependency graph (top-level shorthand +
    /// every preset's `depends_on`), sorted by name. This is a graph
    /// fact independent of how a client displays repeated names.
    #[serde(default)]
    pub cyclic: Vec<ProcessName>,
    /// Whether the active (or default-pin when unselected) preset is a
    /// deferred dependency (`deferred: true`).
    #[serde(default)]
    pub deferred: bool,
    /// The working directory that matters right now, under the same rule
    /// as [`ProcessSummary::depends_on`]: the selected instruction's if
    /// selected, else the default-pin preset's. The CONFIG's vocabulary —
    /// as written, inline `$VAR` references and relative forms intact;
    /// the expansion + anchoring happen at spawn time. `None` when the
    /// process spawns in the daemon's cwd.
    pub cwd: Option<PathBuf>,
    /// The process's stored geometry — its own truth, seeded from the
    /// layered `[server]` settings and moved only by its own seat
    /// holder's resizes. The TUI seeds THIS process's client parser
    /// from it (mixed geometries are representable; the boot default
    /// alone no longer describes the world).
    pub geometry: ScreenGeometry,
}

/// One explicit preset, as the read surface reports it: the name, the
/// dependency edges a raise on THIS preset would gate on, and whether
/// this preset is deferred.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PresetSummary {
    pub name: PresetName,
    pub depends_on: Vec<ProcessName>,
    /// Whether this preset is a deferred dependency (`deferred: true`).
    #[serde(default)]
    pub deferred: bool,
}

/// `GET /secrets/{name}/references?namespace=...` — one row of the rotated secret's
/// readers: the process, the preset whose instruction names the
/// secret, and the process's CURRENT state, read at query time (the
/// client filters the rests against its own excluded set). A
/// multi-preset process yields one row per referencing preset; the
/// hooks never appear — they live outside the forest, their secrets
/// read at their own run.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SecretReference {
    pub process: ProcessName,
    pub preset: PresetName,
    pub state: State,
}

/// The references answer: the rows sorted preset-major, name-sorted
/// within — the spec's "grouped by preset" kept literal in a flat
/// list. An unknown secret name walks to an empty list, never a
/// refusal (the keychain's truth is not the daemon's to check).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SecretReferencesResponse {
    pub references: Vec<SecretReference>,
}

impl SecretReference {
    pub(crate) fn rides_restart(&self) -> bool {
        !matches!(
            self.state,
            State::Idle | State::Banished | State::Crashed(_) | State::DepsFailed
        )
    }
}

impl SecretReferencesResponse {
    pub(crate) fn live_names(&self) -> Vec<ProcessName> {
        self.references
            .iter()
            .filter(|row| row.rides_restart())
            .map(|row| row.process.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

/// An API error: non-2xx status + this body. `rpc` decodes it;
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

/// `POST /pin` — pin each named process (the preset-selection verb):
/// `preset` applies to every name; `None` selects each root's
/// `default_pin_preset`. OR aim by category: `categories` names
/// entries of the respected config's merged registry, each resolving
/// to its member processes (the catalog's name order) — names and
/// categories are exclusive (both non-empty refuses).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PinRequest {
    pub names: Vec<ProcessName>,
    pub preset: Option<PresetName>,
    #[serde(default)]
    pub categories: Vec<CategoryName>,
}

/// One pinned root and the preset the pin RESOLVED to (explicit or the
/// default-pin preset).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct PinOutcome {
    pub name: ProcessName,
    pub preset: PresetName,
}

/// `POST /pin` success. Names are processed in request order and fail
/// fast: a refused name aborts the rest (earlier names stay pinned).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct PinResponse {
    pub pinned: Vec<PinOutcome>,
}

/// `POST /unpin` — release each named process's pin ref; the process
/// stops only when nothing else holds it (the unpin latch). OR aim by
/// category (each resolving to its members, the catalog's name
/// order) — names and categories are exclusive (both non-empty
/// refuses).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UnpinRequest {
    pub names: Vec<ProcessName>,
    #[serde(default)]
    pub categories: Vec<CategoryName>,
}

/// `POST /unpin` success.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UnpinResponse {
    pub unpinned: Vec<ProcessName>,
}

/// `GET /workspaces` — distinct directories in name, then path order.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct WorkspacesResponse {
    pub workspaces: Vec<WorkspaceSummary>,
}

#[derive(
    Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, schemars::JsonSchema,
)]
pub struct WorkspaceSummary {
    pub name: String,
    pub cwd: std::path::PathBuf,
}

/// `GET /categories` — the respected config's MERGED registry in its
/// resolved order (walk order, first declaration keeping its seat),
/// one summary per category. The dialog's snapshot material: fetched
/// fresh at every open, the counts DERIVING from the members.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct CategoriesResponse {
    pub categories: Vec<CategorySummary>,
}

/// One category's face: its name and the processes whose memberships
/// carry it — the catalog's name order (the resolution's deterministic
/// order, the same list a category pin walks).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct CategorySummary {
    pub name: CategoryName,
    pub members: Vec<ProcessName>,
}

/// `GET /describe` — processes in name order and tasks in declaration
/// order. The describe verb filters by name client-side.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct DescribeResponse {
    #[serde(flatten)]
    pub naming: crate::config::workspace::Naming,
    pub processes: Vec<ProcessDescription>,
    #[serde(default)]
    pub tasks: Vec<TaskDescription>,
}

/// A task's static command and the positional values appended at execution.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct TaskDescription {
    pub name: ProcessName,
    pub command: String,
    pub parameters: Vec<ParameterDescription>,
    pub depends_on: Vec<ProcessName>,
    pub categories: Vec<CategoryName>,
    /// Keychain names only, qualified outside the default namespace.
    pub secrets: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ParameterDescription {
    Required {
        name: String,
    },
    Optional {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<String>,
    },
    Wildcard {
        name: String,
    },
}

/// One configured process's description. The top-level prose is the
/// IMPLICIT default preset's when the process is one (no explicit
/// `presets` — its shorthand spoke), else the DEFAULT-PIN preset's
/// (the variant a bare pin raises): `summary`/`description` appear
/// whenever data exists, a fallback deliberately duplicating its `###`
/// section. Top-level `command`/`depends_on` ride ONLY for an
/// implicit-default process — a multi-preset process speaks per-preset
/// below.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ProcessDescription {
    pub name: ProcessName,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<CategoryName>,
    /// The launch line AS WRITTEN — `cmd + " " + args.join(" ")`,
    /// inline `$VAR` references intact (the expansion happens at spawn
    /// time; the config's vocabulary, not the resolved strings).
    pub command: Option<String>,
    pub depends_on: Vec<ProcessName>,
    /// Secret names (`namespace/name` outside `default`) on the default-pin instruction — the
    /// keychain names alone, never the env var names, never a value
    /// (the injection reads at raise time; the surface speaks the
    /// references).
    #[serde(default)]
    pub secrets: Vec<String>,
    /// Whether this process's implicit default preset is a deferred
    /// dependency (always `false` for explicit multi-preset processes,
    /// which speak per-preset below).
    #[serde(default)]
    pub deferred: bool,
    /// The EXPLICIT presets only — an implicit-default process serves
    /// an empty vec (its facts spoke at top level; no duplicate
    /// `### default`).
    pub presets: Vec<PresetDescription>,
}

/// One explicit preset's description — the variant's own facts. The
/// launch line is the same AS-WRITTEN cast (a preset always has its
/// `cmd`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct PresetDescription {
    pub name: PresetName,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub command: String,
    pub depends_on: Vec<ProcessName>,
    /// THIS preset's own secret NAMES — the same names-only law.
    #[serde(default)]
    pub secrets: Vec<String>,
    /// Whether this preset is a deferred dependency (`deferred: true`).
    #[serde(default)]
    pub deferred: bool,
}

/// `POST /processes/{name}/restart` success — the attempt number that
/// just started (the summary's `restarts` + 1).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct RestartResponse {
    pub name: ProcessName,
    pub attempt: u32,
}

/// `POST /processes/revive` success — the batch rite
/// kicked one walk per failed process found in its single pass
/// (`Crashed` corpses through the rite; `deps-failed` holds through
/// the retry command — their own watchdogs run the cascades).
/// The walks proceed independently (each writes its own death
/// banners); this list is only the keypress's receipt. Server-sorted,
/// so the order is stable.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ReviveResponse {
    pub kicked: Vec<ProcessName>,
}

/// `POST /shutdown` success — the pins were released, the cascade has
/// settled (every child dead and reaped), and the daemon is on its way
/// out. `unpinned` counts the pins the goodbye released, so a client can
/// say what the closing cost.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ShutdownResponse {
    pub unpinned: usize,
}

// ---- THE PROGRESS STREAM ----
// The control verbs' second face: the same POST with
// `Accept: text/event-stream` streams the walk instead of holding it —
// intermediate frames while the walk runs, the conclusion as the terminal
// frame. The conclusion payload IS the verb's reply DTO (one definition,
// two faces); the plain JSON reply is untouched.

/// One frame of a control verb's progress stream. The dialect follows
/// `State`'s house shape (externally tagged): the walk's stages are bare
/// kebab-case strings (`"waiting-kill"`), and the terminals carry their
/// payloads as objects (`{"failure": {...}}`) — a stage names no node
/// because the steps concern the operation's directly-affected set as a
/// whole, while a failure names the node that actually failed, dep or not.
///
/// [`WalkProgress::Validated`] is the one stage with a payload: the
/// operation's DIRECTLY-AFFECTED set — the processes the verb itself
/// targets, each with the preset its walk arms (the pin swarm's
/// per-name resolution — `None` for the verbs without a preset face:
/// restart, revive) — so a client can render the operation's rows
/// before anything waits. Every target's dependency closure rides the
/// snapshot's dep edges, never this stream: the closure's own spawns,
/// checks, and hooks merge into the target's single dep stage, and the
/// per-process truth stays with the lifecycle stream.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WalkProgress {
    /// The walk validated and named its targets — the first frame of
    /// every streamed operation. Each target carries the preset its
    /// walk arms (the pin swarm's resolution; `None` on the
    /// preset-less verbs).
    Validated(Vec<ValidatedTarget>),
    /// The walk is waiting for a dependency closure to prove itself
    /// healthy — ONE stage no matter how deep the closure runs or how
    /// many nodes raise beneath it. `pin`'s closure stage.
    WaitingHealthyDeps,
    /// The same merged dep stage, for a preset swap's NEW closure: the
    /// fresh preset's dependencies proving themselves while the swap
    /// walks. `pin --preset`'s closure stage.
    WaitingNewDeps,
    /// The kill ladder is walking a live attempt (signals → grace →
    /// reap). Emitted only when there is a live child to take down — a
    /// corpse's rite skips the stage.
    WaitingKill,
    /// The death settled: the retiring attempt is dead and reaped, the
    /// walk stands between death and rebirth.
    WaitingPostmortem,
    /// The pre-spawn hook liturgy is walking before a raise.
    WaitingPreSpawn,
    /// The attempt window is opening: the exec, the adoption, the
    /// check's proof beginning.
    WaitingSpawn,
    /// The walk concluded in success; the payload is the verb's own
    /// reply DTO — the same JSON the plain POST face returns.
    Success(WalkReceipt),
    /// The walk concluded in failure. `node` names the process that
    /// actually failed (a dependency of the targets when a closure node
    /// fell); `reason` is the verdict verbatim.
    Failure { node: ProcessName, reason: String },
}

impl WalkProgress {
    /// Whether the frame ends the stream — the emitter writes exactly
    /// one terminal per operation, and the stream body stops on it.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            WalkProgress::Success(_) | WalkProgress::Failure { .. }
        )
    }
}

/// One validated target of a streamed walk: the process the verb aims
/// at, and — when the verb arms one — the preset its walk resolves to.
/// The pin swarm's `validated` frame speaks each target's own resolved
/// preset (the sweep's per-name arming, visible before anything walks);
/// the preset-less verbs (restart, revive) speak `None`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ValidatedTarget {
    /// The process the verb itself targets.
    pub name: ProcessName,
    /// The preset the target's walk arms — the pin sweep's resolution
    /// (explicit, the armed keep, or the default-pin preset); `None`
    /// when the verb has no preset face.
    pub preset: Option<PresetName>,
}

/// A streamed operation's success payload: the verb's reply DTO, wrapped
/// so one frame vocabulary carries all three streamed verbs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WalkReceipt {
    /// `POST /pin`'s reply (the preset swap rides it too).
    Pin(PinResponse),
    /// `POST /processes/{name}/restart`'s reply.
    Restart(RestartResponse),
    /// `POST /processes/revive`'s reply — the kicked receipt.
    Revive(ReviveResponse),
}

/// The operations registry's verb vocabulary — the kinds that carry a
/// progress face (`POST /processes/{name}/restart`,
/// `POST /processes/revive`, `POST /pin`). Membership rides the
/// face: a verb registers on its streamed face — the face that broadcasts
/// [`WalkProgress`] — and a verb that gains a progress face later joins
/// by the same law; the verbs without one (unpin, apply, discard, rescan,
/// shutdown) never appear.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    /// `POST /processes/{name}/restart` — the corrective rite.
    Restart,
    /// `POST /processes/revive` — the batch rite.
    Revive,
    /// `POST /pin` — the preset-selection verb (the preset swap rides it).
    Pin,
}

/// One in-flight operation's registry entry — `/sse/operations`' snapshot
/// and `registered` events carry it. A client rendering a foreign
/// operation needs nothing more: the dialog's roots are the affected set,
/// the closure rides `/processes`' dep edges, the per-node truth stays
/// with the lifecycle stream. The `targets` are the streamed face's
/// `validated` payload — the processes the verb itself targets, each
/// with the preset its walk arms (the pin swarm's resolution; `None` on
/// the preset-less verbs); `stage`
/// is the latest walk frame (never a terminal — a terminal is the
/// conclusion, and the entry leaves the snapshot with it), `None` only in
/// the registered-to-first-frame instant.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct OperationView {
    /// The daemon-lifetime id — one counter, never reused.
    pub id: u64,
    /// The verb that owns the walk.
    pub kind: OperationKind,
    /// The affected set, each target with its armed preset.
    pub targets: Vec<ValidatedTarget>,
    /// The latest walk stage, in the streamed face's own vocabulary.
    pub stage: Option<WalkProgress>,
    /// The registration's stamp — ISO-8601 UTC at second precision, the
    /// separator's format.
    pub registered_at: String,
}

/// One `/sse/operations` change event (the snapshot rides its own event).
/// The conclusion broadcasts ONCE — the terminal frame (receipt or
/// failure; the payload IS the reply DTO, today's law) — and the entry
/// leaves the snapshot at that stroke; late subscribers see what is still
/// running, the settled truth reads from `GET /processes`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OperationEvent {
    /// An operation registered — the entry is on the record. Spoken only
    /// to subscribers attached before the entry left; the snapshot is
    /// the latecomer's face.
    Registered {
        /// The entry, as it stands at registration.
        operation: OperationView,
    },
    /// A walk stage landed — the frame verbatim, the issuer's streamed
    /// face's own vocabulary.
    Progress {
        /// The operation the stage belongs to.
        id: u64,
        /// The stage frame.
        stage: WalkProgress,
    },
    /// The walk concluded. The last event an operation ever speaks.
    Concluded {
        /// The operation that concluded.
        id: u64,
        /// The terminal frame — the verb's reply DTO.
        terminal: WalkProgress,
    },
}

/// The pending config's KIND — the [`LifecycleEvent::ConfigChanged`]
/// event and `GET /config/pending`'s vocabulary. An appliable change
/// (`pending`) parses, validates, and resolves; a broken one (`error`)
/// carries the loader's verdict VERBATIM and is the discard's to take.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigPendingKind {
    Pending,
    Error,
}

/// `GET /config/pending` — the pending state, three faces: `none`
/// (the daemon respects the file as-is), `pending` (an appliable
/// change awaits the acknowledge), `error` (a broken file awaits the
/// discard or a newer edit; the message is the loader's own words).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PendingConfig {
    None,
    Pending { digest: String },
    Error { message: String },
}

/// The body of `GET /config/pending`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct PendingConfigResponse {
    pub pending: PendingConfig,
}

/// THE DIFF DTO — the apply's name-level facts, spoken on the apply
/// response AND the `ConfigApplied` lifecycle event (one vocabulary:
/// every client that did not initiate the apply learns the same
/// facts). `released`: names the new config dropped — released
/// surgically (unpin, kill ladder, metadata gone; the catalog no
/// longer speaks them). `restarted`: names the apply restarted
/// IN-PLACE (execution fields changed in a selected-and-running
/// preset, or the running preset's name vanished — role-re-derived).
/// `added`: names installed fresh `Idle` (never auto-pinned, never
/// started by the apply itself — a kept dependent's added dep raises
/// them through the standard machinery).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ConfigDiff {
    pub released: Vec<ProcessName>,
    pub restarted: Vec<ProcessName>,
    pub added: Vec<ProcessName>,
}

/// `POST /config/apply` success — the pending change was ACCEPTED:
/// the pointer moved, the DIFF ran over the catalog (the first real
/// apply: removals released, additions installed, execution changes
/// restarted in-place under the `config-apply` raise voice, the
/// sync-only family swapped silently). `digest` echoes what was
/// applied; `diff` names what the apply DID.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ApplyConfigResponse {
    pub digest: String,
    pub diff: ConfigDiff,
}

/// `POST /config/discard` success — the pending change was thrown
/// away (the FILE ON DISK STAYS AS THE USER WROTE IT; the daemon
/// simply keeps respecting the old config). Empty by design: nothing
/// to report.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct DiscardConfigResponse {}

/// `POST /config/seal` returns the digest of the running composition.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct SealConfigResponse {
    pub digest: String,
}

/// `POST /config/unseal` succeeds even when already unsealed.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct UnsealConfigResponse {}

/// `GET /screen` — the geometry every process screen shares: the
/// layered `[server]` rows/cols and the scrollback capacity in BYTES,
/// as the daemon itself built them. The TUI's client-side terminals
/// MUST match the rows and cols exactly — the snapshot replay is only
/// faithful into an equal-sized terminal. The scrollback law keeps the
/// client's readership at zero: the daemon remains the sole config
/// owner, and the client-side scrollback holds at least the history
/// the server keeps. THE CAPACITY IS A BUDGET, NOT A COUNT (127.2): the
/// engine prunes history a whole page at a time and re-wraps it at
/// every resize, so no line count can be promised — the wire carries
/// the bytes, and since 129 the clients seat them on the daemon's own
/// engine, converting nothing. This is a wire fact, not a config peek.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ScreenGeometry {
    pub rows: u16,
    pub cols: u16,
    /// The scrollback budget of one process screen, in bytes.
    pub scrollback_capacity: u64,
}

impl<'de> Deserialize<'de> for ScreenGeometry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The wire's two generations, read at once: this daemon speaks
        // the capacity; a daemon from before 127.2 speaks `scrollback`
        // in LINES. The capacity is read when it is spoken and the
        // lines only when it is not — an older daemon's count is taken
        // as the count it is (126's direction: in the client, for
        // older daemons).
        #[derive(Deserialize)]
        struct Wire {
            rows: u16,
            cols: u16,
            scrollback_capacity: Option<u64>,
            scrollback: Option<u32>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let scrollback_capacity = match (wire.scrollback_capacity, wire.scrollback) {
            (Some(capacity), _) => capacity,
            (None, Some(lines)) => {
                let row_bytes = u64::from(wire.cols) * 8 + 8;
                u64::from(lines) * row_bytes
            }
            (None, None) => {
                return Err(<D::Error as serde::de::Error>::missing_field(
                    "scrollback_capacity",
                ));
            }
        };
        Ok(Self {
            rows: wire.rows,
            cols: wire.cols,
            scrollback_capacity,
        })
    }
}

/// `GET /sse/events` — daemon-wide lifecycle events, JSON-encoded as
/// one SSE `data:` per event. No `Recovered` event: the state sequence
/// tells the story, and `Crashed` rides inside [`State`] with its reason —
/// which is why there is no separate `Crashed` variant either.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LifecycleEvent {
    /// Pins present before either shutdown trigger starts the cascade.
    ShuttingDown { unpinned: usize },
    /// A task changed state, or its outcome was dismissed (`idle`).
    TaskState { name: ProcessName, state: State },
    /// A process left its previous state. Every transition lands here —
    /// including `Summoning`, `Crashed(reason)`, `Banished`.
    State { name: ProcessName, state: State },
    /// Pin established (or preset-swapped onto a live root).
    Pinned {
        name: ProcessName,
        preset: PresetName,
    },
    /// Pin released — the process dies only when nothing else holds it.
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
    /// The holder's window resized the world: every screen's
    /// parser now stands at this child-sized geometry — every window
    /// (holder or not) mirrors its parsers, so panes stay faithful.
    /// `process` names the holder's aimed process — whose truth spoke —
    /// while the resize itself stays world-wide (the seat names the
    /// conversation; the geometry is the world's).
    Resized {
        process: ProcessName,
        rows: u16,
        cols: u16,
    },
    /// The resize seat's holder went away: the stream dropped —
    /// clean quit or crash alike — and `process` names the lease that
    /// died. Every window that wants the seat re-attempts the claim at
    /// once; the registry grants exactly one.
    ResizeSeatFreed { process: ProcessName },
    /// The config file changed under the daemon: a new PENDING change
    /// now exists (or replaced the old one — last one wins). `kind`
    /// says whether it parses (`pending`, appliable) or not (`error`,
    /// `message` = the loader's verdict verbatim — the daemon is
    /// unaffected either way). `digest` fingerprints the file's bytes.
    /// Nothing RUNS on this event: the acknowledge is a deliberate
    /// apply (the TUI's `a` key or `POST /config/apply`); the discard
    /// is the `d` key or `POST /config/discard`.
    ConfigChanged {
        digest: String,
        kind: ConfigPendingKind,
        /// The verbatim verdict — `Some` exactly when `kind` is
        /// `error`.
        message: Option<String>,
    },
    /// A pending change was APPLIED: the diff ran and the catalog
    /// moved. `diff` is the name-level fact sheet — released /
    /// restarted / added — the same DTO the apply verb's response
    /// carried. Every client re-targets from it: the TUI drops
    /// released subscriptions, warms added parsers, re-syncs
    /// summaries; a CLI `tail` on a released name meets its stream's
    /// end.
    ConfigApplied { diff: ConfigDiff },
    /// The seal was set, removed, reapplied or broken.
    ConfigSealChanged { sealed: bool },
    /// A pending change was THROWN AWAY (the `d` key,
    /// `POST /config/discard` — ours or a rival's): the daemon keeps
    /// respecting the old config; the file on disk is untouched.
    /// `digest` names the discarded pending. Every window lifts the
    /// config gate and retires the pending note — nothing is left to
    /// choose (the apply's twin: an acknowledge is a world fact, not
    /// a private one).
    ConfigDiscarded { digest: String },
}

/// `GET /sse/stats` — one frame of the telemetry stream: the daemon-wide
/// sampler's latest sample. The frame carries ONLY live rows — the same
/// gate as a summary's `pid` (alive | degraded); a corpse or a rested
/// name has NO row here, and absence is the `None`. Telemetry is
/// latest-value (the watch chassis): a slow reader skips to now instead
/// of replaying stale frames; `sampled_at_ms` makes a frozen stream
/// distinguishable from a quiet one.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct StatsFrame {
    /// Epoch millis of the sample instant; `0` = nothing sampled yet
    /// (the boot frame every subscriber sees before the first tick).
    pub sampled_at_ms: u64,
    /// One row per live child, name-sorted.
    pub processes: Vec<ProcessStats>,
}

/// One process's live telemetry, as [`StatsFrame`] carries it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ProcessStats {
    pub name: ProcessName,
    /// The sampled child's pid — the same number `GET /processes`
    /// reports while the attempt stays live.
    pub pid: u32,
    /// CPU usage percent (0–100), averaged over the interval between
    /// the sampler's previous tick and this one. A row's FIRST sample
    /// reports an honest `0.0` — the interval has no earlier endpoint.
    pub cpu_percent: f32,
    /// Resident memory in bytes.
    pub memory_bytes: u64,
    /// Accumulated disk reads in bytes, counted since the attempt's
    /// start (the platform's per-process accounting).
    pub disk_read_bytes: u64,
    /// Accumulated disk writes in bytes, counted since the attempt's
    /// start (the platform's per-process accounting).
    pub disk_written_bytes: u64,
}

impl StatsFrame {
    /// The boot frame: nothing sampled yet and no live rows — what the
    /// watch holds before the sampler's first tick, and what every
    /// subscriber's opening value is.
    pub fn unsampled() -> Self {
        Self {
            sampled_at_ms: 0,
            processes: Vec::new(),
        }
    }
}

/// `POST /resize`: the resize-seat holder's window speaking its
/// truth. `rows`/`cols` are CHILD-sized — the window minus the client
/// chrome (the TUI subtracts `CHROME_ROWS`; the daemon stores what it
/// receives verbatim). `token` is the grant's echo — the wrong or
/// missing one refuses 409. `process` names the aimed process the
/// resize speaks for — every seat message names its process; the
/// resize still applies to the whole world.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ResizeRequest {
    pub process: ProcessName,
    pub rows: u16,
    pub cols: u16,
    pub token: String,
}

/// `POST /resize`'s receipt: the names whose live PTYs were re-winsized
/// (screens without a live attempt take the new geometry silently —
/// their next summon inherits it). World-wide regardless of whose
/// process the request named — the receipt is the truth, not the
/// conversation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ResizeResponse {
    pub resized: Vec<ProcessName>,
}

/// The `granted` event's payload — the seat's token and the process
/// the claim named, delivered once, to the holder only.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ResizeSeatGrant {
    pub process: ProcessName,
    pub token: String,
}

#[cfg(test)]
mod tests;
