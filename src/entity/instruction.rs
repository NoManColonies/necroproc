//! The post-parse spawn instruction and lifecycle states — the
//! mapping targets config normalization produces and the runtime
//! structures wrap (`ProcessMetadata` + `ProcessHandle`). Structures
//! only: no registry, no logic beyond the newtypes.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

use super::duration::RawDuration;
use super::duration::humanize;
use crate::config::EnvMap;

/// The grace window between SIGTERM and SIGKILL when a preset leaves
/// `stop_timeout` unset. 5s matches the config example
/// example's explicit value. Tune here, one place.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// A process's unique identity, as declared in `necroproc.yaml`. serde
/// serializes the newtype transparently as its inner string (wire).
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ProcessName(String);

/// A preset's name within one process.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct PresetName(String);

impl ProcessName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PresetName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProcessName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for PresetName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lifecycle states: `Idle, Summoning, Rising, Alive, Degraded,
/// Crashed(reason), DepsFailed, RetryingDeps, Restarting,
/// SwappingPreset(preset), Banished, Dying`. (`Perished` dropped;
/// `Restless` deferred with auto-restart.) The state
/// `watch` that stores it arrives with the runtime structures.
/// serde: unit variants serialize as snake_case strings
/// (`"alive"`); `Crashed` as `{"crashed": <reason>}` — the wire `State`
/// IS this enum, not a mirror (the wire sits just above entity).
/// NOT `Copy`: `SwappingPreset` carries a `PresetName` — receivers
/// match by ref (`borrow_and_update` discipline).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Registered, configured, not yet spawned — metadata-only graph slot.
    Idle,
    /// Spawn attempt gated on deps being `Alive`, about to execute.
    Summoning,
    /// Spawn attempt executing (in-place restart passes back through here).
    Rising,
    /// Running.
    Alive,
    /// Running but unwell — a continuous check's probe just failed.
    /// Not a death: the child keeps running (same pid, the pump keeps
    /// feeding, `attempts` unchanged), no banner speaks, no herald
    /// fires. Self-recovery: the next passing probe returns it to
    /// `Alive`. Behaves EXACTLY like `Alive` for every action.
    Degraded,
    /// Unexpected death — needs user action.
    Crashed(CrashReason),
    /// The healthy-deps gate refused: the node holds its closure's
    /// deps and its (possibly swapped) preset. Covers a refused birth
    /// (the closure never came up) AND a killed life (a swap or apply
    /// whose walk ended the live attempt under the birth grace and
    /// then found the fresh closure refusing). A retained, retryable
    /// shape — the restart verb's retry cascade (flip to
    /// `RetryingDeps`) is the way out; the deps stay held until unpin,
    /// exactly like a corpse. serde renames to the hyphenated wire
    /// word.
    #[serde(rename = "deps-failed")]
    DepsFailed,
    /// The retry cascade's command state (a `*-ing` state): entered
    /// by the restart verb (or the batch rite, or a dependent's
    /// cascade flip), consumed by the process's own watchdog — flip
    /// unsatisfied deps, await the gate, raise. Transient: it lands
    /// `Alive`, `Crashed`, or back to `DepsFailed`. serde renames to
    /// the hyphenated wire word.
    #[serde(rename = "retrying-deps")]
    RetryingDeps,
    /// The one restart walk's command state: entered by the restart
    /// verb (or the batch sweep, or the file watcher's restart
    /// classification — every commanded voice), consumed by the
    /// process's own watchdog — capture the prior, secure the fresh
    /// body's deps, kill-if-live under the birth grace, gate, raise.
    /// Every outcome lands per the refusal table (`deps-failed`,
    /// `crashed(restart-failed)`, `crashed(spawn-failed)` — nothing
    /// reverts, dead is dead). serde renames to the hyphenated wire
    /// word.
    #[serde(rename = "restarting")]
    Restarting,
    /// The preset-swap walk's command state — the SAME walk body as
    /// `restarting`, the mark carrying the target preset (the swap
    /// voice's announce rides the mark plus the walk's entry rewrite).
    /// Entered by the pin verb's preset change. serde renames to the
    /// hyphenated wire word.
    #[serde(rename = "swapping-preset")]
    SwappingPreset(PresetName),
    /// Intentional death (unpin / stop / prune); pin may re-summon later.
    Banished,
    /// Kill enqueued; transient.
    Dying,
}

/// Why a process is `Crashed`. serde mirrors `State`'s conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashReason {
    /// A direct dependency died (transitive dependents stay `Alive`).
    LostDependency,
    /// A manual restart failed.
    RestartFailed,
    /// The spawn attempt itself failed (unreadable env_file, cmd not found,
    /// PTY open failure).
    SpawnFailed,
    /// The daemon ended the attempt: its readiness check never passed
    /// within the check's own timeout. The verdict is the daemon's —
    /// not the child's exit — so it carries its own variant, and the
    /// death banner speaks `healthcheck-failed`. A corpse like any
    /// other: revivable, its deps still held, its dependents heralded.
    HealthcheckFailed,
    /// A `pre_spawn` hook failed (non-zero exit, the script itself
    /// refusing to spawn, or its timeout group-killing it) — the whole
    /// raise crashed before the command ever exec'd. The corpse is
    /// revivable: a revive re-walks the hooks.
    PreSpawnFailed,
    /// The child exited on its own — any exit, no auto-respawn.
    Exited(Option<i32>),
}

impl CrashReason {
    /// The crash's words — the SHARED vocabulary (the one-vocabulary
    /// law): the status tree and the monitor strip have always spoken
    /// these, and the death banner joins them, so a corpse says
    /// the same thing on every surface. Never a fourth dialect.
    pub fn as_text(&self) -> String {
        match self {
            Self::LostDependency => String::from("dependency died"),
            Self::RestartFailed => String::from("restart failed"),
            Self::SpawnFailed => String::from("spawn failed"),
            Self::HealthcheckFailed => String::from("healthcheck-failed"),
            Self::PreSpawnFailed => String::from("pre-spawn failed"),
            Self::Exited(Some(code)) => format!("exited (code {code})"),
            Self::Exited(None) => String::from("killed by signal"),
        }
    }
}

/// The default verdict window when a check leaves `timeout` unset:
/// ten seconds — long enough for a booting service's banner, short
/// enough that a failed check declares itself well inside the action
/// gate's 30s window (the dependent's gate refuses on the crash, not
/// on the burn). Tune here, one place.
pub const DEFAULT_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// A preset's readiness check — the gate predicate beyond `Alive`:
/// what makes an UP process READY (the banner printed, the port
/// bound, the migration done). One method per variant; the daemon
/// executes the probe (it is the localhost control plane). The union
/// is the config author's surface AND the daemon's instruction — one
/// definition, rendered into the YAML schema from here.
///
/// Evaluation semantics: attempt-scoped. Evaluation begins when the
/// attempt starts executing (`Rising`); the pass IS the `rising →
/// alive` transition (the check GATES it — alive means READY, not
/// merely executing); a new attempt re-evaluates from scratch.
/// LATCHED by default — once passed, the verdict stands for that
/// attempt's life. The PROBE methods (`http`, `port`, `uds`) may
/// declare a `frequency`, which extends the latch
/// into a continuous watch: the first success opens the gates (the
/// latch is the ENTRY) and the probe keeps re-running at that
/// cadence for the attempt's life, degrading the attempt on a
/// failed probe (`degraded`, health `failed`) and self-recovering
/// on the next pass. `log` stays edge-triggered forever (a line
/// said once stays said) and `timeout` is a one-shot deadline —
/// neither accepts `frequency`. Every method carries its own
/// `timeout` — the verdict window: an attempt whose check has not
/// passed within it draws the daemon's verdict
/// `healthcheck-failed`, and the daemon ends the attempt itself
/// (`crashed #N (healthcheck-failed)`) rather than leave an unready
/// process holding the world's gates shut. (On a probe with a
/// `frequency`, the window governs the LATCH; past it, the same
/// value bounds each probe — the dual role.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// The attempt's output feed grows a line containing this text —
    /// evaluated against the PTY-merged feed the pump already fans
    /// out, no new taps. A literal substring; a pattern dialect
    /// stays backlogged.
    Log {
        /// The substring an output line must contain for the attempt
        /// to count as ready (e.g. postgres's `database system is
        /// ready to accept connections`).
        pattern: String,
        /// The verdict window — bare seconds (`10`) or humanized
        /// (`"10s"`, `"500ms"`) — the attempt may stay pending before
        /// the daemon declares the check failed and ends the attempt
        /// (`healthcheck-failed`). Unset: 10s.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        timeout: Option<Duration>,
    },
    /// The attempt survives this long — healthy at the deadline. The
    /// cheap proxy for "didn't crash on boot": a service with no
    /// banner to watch and no port to probe proves itself by still
    /// running when the window closes. The check passes at the
    /// deadline provided the attempt is still alive to meet it; a
    /// death before it is the crash path's ending (the survival gate
    /// never opens on a corpse). The payload is the window itself —
    /// `timeout: "3s"` (bare `3` = seconds) — on every surface.
    #[serde(serialize_with = "crate::entity::duration::serialize")]
    #[schemars(schema_with = "crate::entity::duration::schema")]
    Timeout(Duration),
    /// A TCP connect probe: the daemon attempts the connection and
    /// the check passes when someone is listening — a bare connect
    /// proves the port served (the protocol above it says nothing
    /// about readiness). The daemon executes the probe (it is the
    /// localhost control plane), re-asking at the shared probe
    /// interval while the verdict window is open: a refused connect
    /// (nobody bound yet) keeps the check pending until the daemon
    /// declares it (`healthcheck-failed`). Each connect is bounded
    /// by the shared per-probe deadline — a black-hole address is a
    /// failed probe, not a parked one.
    Port {
        /// The host the daemon connects to (e.g. `127.0.0.1` —
        /// localhost is the intended surface).
        host: String,
        /// The TCP port someone must be listening on.
        port: u16,
        /// Dual role. During the LATCH: the verdict window — bare
        /// seconds (`10`) or humanized (`"10s"`, `"500ms"`) — the
        /// attempt may stay pending before the daemon declares the
        /// check failed and ends the attempt (`healthcheck-failed`).
        /// In CONTINUOUS mode (`frequency` present): the per-connect
        /// deadline — how long ONE connect may take before it counts
        /// as a failed probe (which degrades). Unset: 10s.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        timeout: Option<Duration>,
        /// The continuous cadence — bare seconds (`1`) or humanized
        /// (`"250ms"`, `"1s"`) — the probe re-connects at, for the
        /// attempt's whole life. PRESENCE is the continuous switch;
        /// unset = latch-once. Zero is refused at load. Unset
        /// default: none (not continuous).
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        frequency: Option<Duration>,
    },
    /// A daemon-side HTTP probe: the daemon GETs the URL and the
    /// check passes when the response carries the expected status.
    /// The daemon executes the probe (it is the localhost control
    /// plane — the child's exposed surface is local by
    /// construction), polling at the shared probe interval while
    /// the verdict window is open: an endpoint that answers the
    /// wrong status (or nothing) keeps the check pending until the
    /// daemon declares it (`healthcheck-failed`). Localhost is the
    /// intended surface; the probe speaks plain HTTP only.
    ///
    /// CONTINUOUS MODE: `frequency` present means the check never
    /// latches and falls silent — the first success opens the gates
    /// (the latch is the ENTRY) and the probe keeps re-running at
    /// that cadence for the attempt's whole life. A failed probe
    /// then DEGRADES the attempt (`Alive → degraded`, health
    /// `failed`); a passing probe self-recovers it (`degraded →
    /// alive`); death paths always win through the existing
    /// watcher. Absent `frequency` = the latch-once behavior,
    /// unchanged. Zero is refused (a zero cadence is a hot loop,
    /// not a schedule).
    Http {
        /// The URL the daemon GETs (e.g. a booting service's
        /// `http://127.0.0.1:8080/healthz`).
        url: String,
        /// The status the response must carry. Unset: 200.
        #[serde(skip_serializing_if = "Option::is_none")]
        status: Option<u16>,
        /// Dual role. During the LATCH: the verdict window — bare
        /// seconds (`10`) or humanized (`"10s"`, `"500ms"`) — the
        /// attempt may stay pending before the daemon declares the
        /// check failed and ends the attempt (`healthcheck-failed`).
        /// In CONTINUOUS mode (`frequency` present): the per-probe
        /// deadline — how long ONE probe may take before it counts
        /// as a failed probe (which degrades). Unset: 10s.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        timeout: Option<Duration>,
        /// The continuous cadence — bare seconds (`1`) or humanized
        /// (`"250ms"`, `"1s"`) — the probe re-asks at, for the
        /// attempt's whole life. PRESENCE is the continuous switch;
        /// unset = latch-once. Zero is refused at load. Unset
        /// default: none (not continuous).
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        frequency: Option<Duration>,
    },
    /// A Unix-socket connect probe: the daemon attempts the
    /// connection (SOCK_STREAM) and the check passes when the path
    /// accepts it — a bare connect proves the socket served. The
    /// path's EXISTENCE alone proves nothing: a socket file can
    /// outlive its listener (the exists-but-deaf trap), so the
    /// check gates on the connect, never a stat. The daemon
    /// executes the probe (it is the localhost control plane),
    /// re-asking at the shared probe interval while the verdict
    /// window is open: an unbound path — or a deaf file wearing the
    /// socket's name — keeps the check pending until the daemon
    /// declares it (`healthcheck-failed`). Each connect is bounded
    /// by the shared per-probe deadline — a black-hole path is a
    /// failed probe, not a parked one.
    Uds {
        /// The socket path the daemon connects to.
        path: String,
        /// Dual role. During the LATCH: the verdict window — bare
        /// seconds (`10`) or humanized (`"10s"`, `"500ms"`) — the
        /// attempt may stay pending before the daemon declares the
        /// check failed and ends the attempt (`healthcheck-failed`).
        /// In CONTINUOUS mode (`frequency` present): the per-connect
        /// deadline — how long ONE connect may take before it counts
        /// as a failed probe (which degrades). Unset: 10s.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        timeout: Option<Duration>,
        /// The continuous cadence — bare seconds (`1`) or humanized
        /// (`"250ms"`, `"1s"`) — the probe re-connects at, for the
        /// attempt's whole life. PRESENCE is the continuous switch;
        /// unset = latch-once. Zero is refused at load. Unset
        /// default: none (not continuous).
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::entity::duration::serialize_opt"
        )]
        #[schemars(schema_with = "crate::entity::duration::schema_opt")]
        frequency: Option<Duration>,
    },
}

impl<'de> Deserialize<'de> for Check {
    // The YAML shape is the method-keyed map — `check: { log: {
    // pattern: … } }` — which yaml_serde's `!Tag`-based enum syntax
    // cannot speak, so the visitor reads the map directly: exactly one
    // method key per check, unknown methods refused with the known
    // list, each variant's own fields denied by its payload struct.
    // (The derive still owns Serialize and the JsonSchema, so the
    // emitted schema renders the union as `anyOf` — one truth.)
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct LogPattern {
            pattern: String,
            timeout: Option<RawDuration>,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct HttpProbe {
            url: String,
            status: Option<u16>,
            timeout: Option<RawDuration>,
            frequency: Option<RawDuration>,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PortProbe {
            host: String,
            port: u16,
            timeout: Option<RawDuration>,
            frequency: Option<RawDuration>,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct UdsProbe {
            path: String,
            timeout: Option<RawDuration>,
            frequency: Option<RawDuration>,
        }

        struct CheckVisitor;

        impl<'de> serde::de::Visitor<'de> for CheckVisitor {
            type Value = Check;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(
                    "a check map with one method key (`log`, `timeout`, `http`, `port`, or `uds`)",
                )
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut check: Option<Check> = None;
                while let Some(method) = map.next_key::<String>()? {
                    let parsed = match method.as_str() {
                        "log" => {
                            let LogPattern { pattern, timeout } = map.next_value::<LogPattern>()?;
                            Check::Log {
                                pattern,
                                timeout: timeout.map(|raw| raw.0),
                            }
                        }
                        // The survival proxy: the method's payload is
                        // the window itself — bare seconds or
                        // humanized (`timeout: 3`, `timeout: "500ms"`).
                        "timeout" => {
                            let raw = map.next_value::<RawDuration>()?;
                            Check::Timeout(raw.0)
                        }
                        // The http probe: the method's payload is its
                        // own struct — the URL is required, the
                        // expected status, the window, and the
                        // continuous cadence optional. A zero cadence
                        // is refused HERE, at load: config that means
                        // nothing fails fast (a zero frequency is a
                        // hot loop hammering the endpoint, not a
                        // schedule).
                        "http" => {
                            let probe = map.next_value::<HttpProbe>()?;
                            if probe.frequency.as_ref().is_some_and(|raw| raw.0.is_zero()) {
                                return Err(serde::de::Error::custom(
                                    "a check's `frequency` must be greater than zero",
                                ));
                            }
                            Check::Http {
                                url: probe.url,
                                status: probe.status,
                                timeout: probe.timeout.map(|raw| raw.0),
                                frequency: probe.frequency.map(|raw| raw.0),
                            }
                        }
                        // The port probe: the method's payload is its
                        // own struct — host + port, the window and
                        // the continuous cadence optional. The same
                        // zero-cadence refusal as http: config that
                        // means nothing fails fast at load.
                        "port" => {
                            let probe = map.next_value::<PortProbe>()?;
                            if probe.frequency.as_ref().is_some_and(|raw| raw.0.is_zero()) {
                                return Err(serde::de::Error::custom(
                                    "a check's `frequency` must be greater than zero",
                                ));
                            }
                            Check::Port {
                                host: probe.host,
                                port: probe.port,
                                timeout: probe.timeout.map(|raw| raw.0),
                                frequency: probe.frequency.map(|raw| raw.0),
                            }
                        }
                        // The uds probe: the method's payload is its
                        // own struct — the path required, the window
                        // and the continuous cadence optional. The
                        // same zero-cadence refusal as http and
                        // port: config that means nothing fails
                        // fast at load.
                        "uds" => {
                            let probe = map.next_value::<UdsProbe>()?;
                            if probe.frequency.as_ref().is_some_and(|raw| raw.0.is_zero()) {
                                return Err(serde::de::Error::custom(
                                    "a check's `frequency` must be greater than zero",
                                ));
                            }
                            Check::Uds {
                                path: probe.path,
                                timeout: probe.timeout.map(|raw| raw.0),
                                frequency: probe.frequency.map(|raw| raw.0),
                            }
                        }
                        other => {
                            return Err(serde::de::Error::unknown_field(
                                other,
                                &["log", "timeout", "http", "port", "uds"],
                            ));
                        }
                    };
                    if check.is_some() {
                        return Err(serde::de::Error::custom(
                            "a check declares at most one method",
                        ));
                    }
                    check = Some(parsed);
                }
                check.ok_or_else(|| serde::de::Error::custom("a check declares one method"))
            }
        }

        deserializer.deserialize_map(CheckVisitor)
    }
}

impl Check {
    /// The check's words — the pending fact's phrase: the gate's
    /// timeout refusal names the check with them ("postgres: waiting
    /// for log line '…'"). The shared vocabulary, spoken on the wire
    /// refusal and in the logs alike.
    pub fn describe(&self) -> String {
        match self {
            Self::Log { pattern, .. } => format!("waiting for log line '{pattern}'"),
            Self::Timeout(window) => format!("surviving {}", humanize(*window)),
            Self::Http { url, status, .. } => {
                format!("waiting for {url} to answer {}", status.unwrap_or(200))
            }
            Self::Port { host, port, .. } => format!("waiting for {host}:{port} to listen"),
            Self::Uds { path, .. } => format!("waiting for {path} to listen"),
        }
    }

    /// The method's verdict window — how long the attempt may stay
    /// pending before the daemon ends it. Every method carries one;
    /// unset falls to [`DEFAULT_CHECK_TIMEOUT`]. The survival proxy's
    /// window IS its pass — the check fires exactly at the deadline,
    /// so the `healthcheck-failed` verdict can never draw first: the
    /// attempt either dies before it (the crash path's ending, no
    /// verdict named) or is alive to meet it (the pass).
    pub fn timeout(&self) -> Duration {
        match self {
            Self::Log { timeout, .. } => timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
            Self::Timeout(window) => *window,
            Self::Http { timeout, .. } => timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
            Self::Port { timeout, .. } => timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
            Self::Uds { timeout, .. } => timeout.unwrap_or(DEFAULT_CHECK_TIMEOUT),
        }
    }

    /// THE CONTINUOUS DIMENSION: does this check
    /// carry a `frequency` — a cadence the probe re-asks at for the
    /// attempt's whole life? `http`/`port`/`uds` answer by their
    /// `frequency`'s presence; `log` (edge-triggered forever) and
    /// `timeout` (a one-shot deadline) are never continuous. A diff's
    /// change to THIS dimension turns the attempt's watch over instead
    /// of restarting it; a change to a non-continuous check is config
    /// sync only (the latch spoke at raise; the next raise speaks new).
    pub fn is_continuous(&self) -> bool {
        matches!(
            self,
            Self::Http {
                frequency: Some(_),
                ..
            } | Self::Port {
                frequency: Some(_),
                ..
            } | Self::Uds {
                frequency: Some(_),
                ..
            }
        )
    }
}

/// The attempt-scoped health fact — the check's verdict for the
/// CURRENT attempt, as the summary reports it and the gate reads it.
/// `None` is the implicit default: no check configured, `Alive` IS
/// healthy — byte-for-byte yesterday's behavior. `Pending` is the
/// live attempt still proving itself; `Healthy` is LATCHED for the
/// attempt's life; `Failed` is reserved for the continuous checks
/// (a latched gate never un-latches, so the log watch never speaks
/// it). Death unhealthies trivially — the state machine owns life
/// and death, and the fact speaks only for a live attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// No check configured on the attempt's instruction.
    #[default]
    None,
    /// The executing attempt (`Rising`) has not yet proved itself —
    /// its pass is the `rising → alive` transition, and the gates it
    /// feeds stay shut until then.
    Pending,
    /// The check passed: the attempt is ready, and stays ready.
    /// (In CONTINUOUS mode "stays" means until a probe fails — see
    /// `Failed`.)
    Healthy,
    /// A continuous check's failing verdict: the live attempt's
    /// probe failed, the state rode to `degraded` in the same
    /// stroke (the twin-fact law — one writer, two facts), and the
    /// next passing probe returns both to `Healthy`/`alive`. The
    /// spawn gate reads the fact: a degraded dep is not healthy, so
    /// a pending gate keeps waiting.
    Failed,
}

impl Health {
    /// The summary fact's word — `None` when there is no news (no
    /// check configured, or healthy): `pending` and `failed` are the
    /// only facts the surfaces suffix. The one-vocabulary law: the
    /// status row and the TUI strip speak the same word.
    pub fn as_fact(&self) -> Option<&'static str> {
        match self {
            Self::None | Self::Healthy => None,
            Self::Pending => Some("pending"),
            Self::Failed => Some("failed"),
        }
    }
}

/// The RAW env layers an instruction carries — file paths stay
/// unresolved-on-purpose (config vocabulary, `$VAR` left for spawn
/// time) so every spawn attempt re-reads them fresh AND re-expands
/// them (`crate::config::expand`); [`crate::config::env::resolve_env`]
/// merges them at spawn time. The SAME layers, in THIS order, are the
/// sequential expansion's inputs: each joins the agg as it loads, so a
/// preset's own env feeds its own preset's fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvLayers {
    /// KEY=VALUE file at process level — AS WRITTEN in the config
    /// (relative and `$VAR` forms intact), re-expanded + re-read fresh
    /// at every spawn. Its path expands against the daemon env only —
    /// the first layer to load.
    pub process_env_file: Option<PathBuf>,
    /// Hardcoded process-level env — the layer that outranks the
    /// process file. Its values expand SEQUENTIALLY in declaration
    /// order as the layer joins the agg.
    pub process_env: EnvMap,
    /// KEY=VALUE file at preset level — AS WRITTEN, re-expanded +
    /// re-read fresh at every spawn. Its path expands against
    /// everything beneath it (daemon + process layers).
    pub preset_env_file: Option<PathBuf>,
    /// Hardcoded preset-level env — highest precedence of all layers,
    /// and the last to join the expansion agg: a preset's own env
    /// feeds that preset's launcher fields. Its values expand
    /// SEQUENTIALLY in declaration order as the layer joins.
    pub preset_env: EnvMap,
}

/// One hook script: a MINI-INSTRUCTION the daemon execs beside the
/// process's own command — the unit of BOTH liturgies, the preset's
/// `pre_spawn` walk (before the command) and its `postmortem` walk
/// (after a witnessed death), run on the process's screen between the
/// daemon's stamped separators. Ad-hoc by ruling: hooks live OUTSIDE
/// the forest — no pinning, no deps, never summary rows. The launcher
/// fields are config vocabulary exactly like the main command's
/// (inline `$VAR` references expand at run time, `$$` escapes;
/// relative paths anchor against the config dir), carried AS WRITTEN
/// on the instruction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookScript {
    /// Program to execute — no shell involved (a hook needing shell
    /// context invokes it itself: `{cmd: "zsh", args: ["-c", "…"]}` —
    /// the daemon never wraps and never sources). Inline `$VAR` /
    /// `${VAR}` references expand at run time against the hook's
    /// layered env; `$$` escapes a literal `$`; an undefined variable
    /// fails the raise with the variable named.
    pub cmd: String,
    /// Arguments passed to the program; every element expands the same
    /// inline `$VAR` / `${VAR}` references (`$$` escapes).
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for this hook; relative paths resolve against
    /// the config file's directory. Absent: the hook runs in the
    /// process's own resolved cwd.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath this hook's `env` map —
    /// file then map, map wins (the main command's own convention).
    /// Relative paths resolve against the config file's directory;
    /// the path's inline `$VAR` / `${VAR}` references expand before
    /// the file's contents load. Shapes THIS hook's execution only.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars for this hook — its highest-precedence layer,
    /// values expanding SEQUENTIALLY in declaration order (shell-style).
    /// Shapes this hook's execution only; the process's and presets'
    /// env layers are never touched by it.
    #[serde(default)]
    #[schemars(schema_with = "crate::config::schema_env_map")]
    pub env: EnvMap,
    /// Bound on the hook's run — bare seconds (`5`) or humanized
    /// (`"2m"`, `"500ms"`). The deadline lands, the hook's whole
    /// process GROUP is killed (a daemonized pipe-holder dies with it)
    /// and the walk treats it as the hook's FAILURE: pre-spawn crashes
    /// the raise as `pre_spawn_failed`; postmortem warns and continues.
    /// Absent: the hook is unbounded — for pre-spawn, the kill of a
    /// dying process is the manual escape hatch (a postmortem walk is
    /// never aborted mid-hook; its `timeout` is the only bound).
    #[serde(
        default,
        deserialize_with = "crate::entity::duration::deserialize_opt",
        serialize_with = "crate::entity::duration::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::duration::schema_opt")]
    pub timeout: Option<Duration>,
    /// Opt-in env capture: the hook's STDOUT is the env bequest —
    /// consumed as protocol (env lines: plain `KEY=VALUE` or
    /// `export KEY=VALUE`), diffed against the env the hook was sent,
    /// and only the DELTAS bequeathed to the walk (later hooks see
    /// them; the main command runs on the daemon env ⊕ accumulated
    /// deltas, displacing the process/preset env layers). The hook's
    /// stderr stays the debugging channel. Default false: a plain
    /// script — BOTH channels echo between its separators and nothing
    /// is parsed.
    #[serde(default)]
    pub stdout_as_env_bequest: bool,
}

/// The RAW watchs layers an instruction carries — file paths AS
/// WRITTEN in the config (relative and `$VAR` forms intact), resolved
/// by the file watcher (`crate::supervisor::file_watch`), never by the
/// spawn path: a watchs path is not an env input. The resolution law
/// is the spawn walk's OWN (one resolution law, two consumers): each
/// layer position expands against the agg as of its position — the
/// process-level paths see the daemon env and the process env layers,
/// the preset-level paths see the preset's too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WatchLayers {
    /// Process-level watchs paths — AS WRITTEN (the config's
    /// vocabulary).
    pub process: Vec<PathBuf>,
    /// Preset-level watchs paths — AS WRITTEN; they join only while
    /// THIS preset holds the selection (a preset swap re-targets the
    /// watcher).
    pub preset: Vec<PathBuf>,
}

/// One fully-resolved way to raise a process: what the spawn path
/// borrows per attempt. One instruction per (process, preset) — the full
/// catalog lives on the runtime node. The launcher fields (`cmd`,
/// `args`, `cwd`, `env`'s file paths) carry the CONFIG's vocabulary —
/// inline `$VAR` references and relative paths intact — and are
/// expanded + anchored at spawn time; the wire speaks the
/// same raw forms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProcessInstruction {
    /// The process this instruction raises.
    pub process: ProcessName,
    /// The preset this instruction was built from.
    pub preset: PresetName,
    /// Program to execute — AS WRITTEN in the config (inline `$VAR`
    /// references intact); expanded at spawn time, just before the
    /// exec. The wire (status/summary) speaks this raw form — the
    /// config's vocabulary, not the resolved strings.
    pub cmd: String,
    /// Arguments passed to the program — each element expanded at
    /// spawn time, as above; the raw forms ride the wire.
    pub args: Vec<String>,
    /// Working directory for the spawn — AS WRITTEN (relative and
    /// `$VAR` forms intact). At spawn time: expand, then anchor
    /// relative results against [`ProcessInstruction::config_dir`],
    /// then the existence check.
    pub cwd: Option<PathBuf>,
    /// The config file's directory — the anchor the spawn path applies
    /// to every relative path AFTER expansion (a `$VAR` may hold a
    /// relative path; the config-dir rule spans it).
    pub config_dir: PathBuf,
    /// RAW env layers — resolved fresh at EVERY spawn.
    pub env: EnvLayers,
    /// RAW watchs layers — the files whose settled changes restart the
    /// running attempt. AS WRITTEN; the file watcher
    /// resolves them against the same layered walk the spawn builds.
    /// NOT an execution field: a field edit is a config sync,
    /// never a restart.
    pub watchs: WatchLayers,
    /// Preset-specific dependency graph edges; the gate requires each of
    /// these `Alive` before the spawn attempt.
    pub depends_on: Vec<ProcessName>,
    /// Grace window between SIGTERM and SIGKILL.
    pub stop_timeout: Duration,
    /// The screen-snapshot destination, ABSOLUTE (resolved vs the
    /// config dir at load). A PROCESS-level fact — every preset of the
    /// process carries the same path, however many presets it declares:
    /// the screen is the metadata's, birth to banishment, and the
    /// snapshot is likewise one file per process. `None` = no
    /// snapshot; every existing config keeps its meaning untouched.
    pub snapshot_file: Option<PathBuf>,
    /// The preset's readiness check — the gate predicate beyond
    /// `Alive` for everything this instruction raises. `None` is the
    /// implicit default: the attempt is ready the moment it is `Alive`.
    pub check: Option<Check>,
    /// THIS preset's `pre_spawn` hook scripts, run in order before
    /// EVERY raise (bare summon, restart, revive, preset-swap root
    /// respawn — every raise re-walks the liturgy). Ad-hoc: outside the
    /// forest, no pinning, no deps, never summary rows. A preset swap
    /// swaps the liturgy.
    #[serde(default)]
    pub pre_spawn: Vec<HookScript>,
    /// THIS preset's `postmortem` hook scripts, run in order after
    /// EVERY WITNESSED death (the exact set that gets death banners —
    /// a crash the death poll reaps, a kill ladder's ending, a
    /// healthcheck verdict; never a retire). AFTER the death banner,
    /// with the state already landed — nothing a hook does can move
    /// it. Failure is warn-and-continue: the lifecycle state is
    /// untouched. `NECROPROC_DEATH_REASON` names the ending. Ad-hoc:
    /// outside the forest. A preset swap swaps the liturgy.
    #[serde(default)]
    pub postmortem: Vec<HookScript>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newtypes_display_and_compare_by_their_inner_string() {
        let name = ProcessName::new("api");
        assert_eq!(name.as_str(), "api");
        assert_eq!(name.to_string(), "api");
        assert_eq!(name, ProcessName::new("api"));
        assert!(PresetName::new("production").as_str().starts_with("prod"));
    }

    #[test]
    fn states_carry_their_reason_and_compare_structurally() {
        assert_eq!(State::Alive, State::Alive);
        assert_eq!(
            State::Crashed(CrashReason::Exited(Some(3))),
            State::Crashed(CrashReason::Exited(Some(3)))
        );
        // THE NEW WORD: degraded rides the wire as the bare snake_case
        // string beside `alive` — zero protocol shape change, the
        // state watch → SSE → surfaces fan-out carries it untouched.
        assert_eq!(
            serde_json::to_value(State::Degraded).expect("serializes"),
            serde_json::json!("degraded"),
            "the wire word is the state's word"
        );
        // THE HOLD WORDS: the holds and the retry command
        // ride the wire as the hyphenated strings beside `alive` —
        // zero protocol shape change, the state watch → SSE →
        // surfaces fan-out carries them untouched.
        assert_eq!(
            serde_json::to_value(State::DepsFailed).expect("serializes"),
            serde_json::json!("deps-failed"),
            "the hold's wire word is hyphenated"
        );
        assert_eq!(
            serde_json::to_value(State::RetryingDeps).expect("serializes"),
            serde_json::json!("retrying-deps"),
            "the retry command's wire word is hyphenated"
        );
        let back: State =
            serde_json::from_value(serde_json::json!("deps-failed")).expect("round-trips");
        assert_eq!(back, State::DepsFailed);
        let back: State =
            serde_json::from_value(serde_json::json!("retrying-deps")).expect("round-trips");
        assert_eq!(back, State::RetryingDeps);
        let back: State =
            serde_json::from_value(serde_json::json!("degraded")).expect("round-trips");
        assert_eq!(back, State::Degraded);
        assert_ne!(
            State::Crashed(CrashReason::Exited(Some(3))),
            State::Crashed(CrashReason::Exited(None))
        );
        assert_ne!(
            State::Crashed(CrashReason::SpawnFailed),
            State::Crashed(CrashReason::LostDependency)
        );
    }

    #[test]
    fn the_default_stop_timeout_is_five_seconds() {
        assert_eq!(DEFAULT_STOP_TIMEOUT, Duration::from_secs(5));
    }

    #[test]
    fn the_check_union_speaks_the_log_watch_and_names_its_waiting() {
        let check = Check::Log {
            pattern: "database system is ready".to_string(),
            timeout: None,
        };
        // The externally-tagged shape the YAML schema renders as a
        // union: one method key per variant; the unset timeout is
        // the default's business, not the wire's (skipped at rest).
        let json = serde_json::to_value(&check).expect("the check serializes");
        assert_eq!(
            json,
            serde_json::json!({"log": {"pattern": "database system is ready"}}),
            "{json}"
        );
        let back: Check = serde_json::from_value(json).expect("the check parses");
        assert_eq!(back, check);
        // The refusal's phrase: the pending check named with the
        // method's own words.
        assert_eq!(
            check.describe(),
            "waiting for log line 'database system is ready'"
        );
        // The verdict window: unset takes the default; explicit wins.
        assert_eq!(check.timeout(), DEFAULT_CHECK_TIMEOUT);
        assert_eq!(
            Check::Log {
                pattern: "x".to_string(),
                timeout: Some(Duration::from_secs(2)),
            }
            .timeout(),
            Duration::from_secs(2)
        );
    }

    #[test]
    fn the_check_timeout_parses_and_refuses_junk() {
        // Both input forms parse — the bare number is SECONDS, the
        // humanized string the same vocabulary; a typo'd or
        // unit-less spelling refuses.
        let explicit: Check =
            serde_json::from_str(r#"{"log": {"pattern": "ready", "timeout": 2}}"#)
                .expect("the bare form parses");
        assert_eq!(explicit.timeout(), Duration::from_secs(2));
        let humanized: Check =
            serde_json::from_str(r#"{"log": {"pattern": "ready", "timeout": "2s"}}"#)
                .expect("the humanized form parses");
        assert_eq!(humanized.timeout(), Duration::from_secs(2));
        assert!(
            serde_json::from_str::<Check>(r#"{"log": {"pattern": "r", "timeout": "soon"}}"#)
                .is_err(),
            "the timeout is a duration, not prose"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"log": {"pattern": "r", "timeout": "2x"}}"#).is_err(),
            "unknown unit units refuse"
        );
    }

    #[test]
    fn the_survival_proxy_parses_the_bare_seconds_and_names_its_window() {
        // The survival proxy's shape: the method key carries the
        // window itself — `timeout: 3` (bare = seconds) — no nested
        // map to spell. The newtype keeps the derive's wire rendering
        // collapsed to the same shape, the EMISSION humanized
        // (`"3s"`): YAML, wire, and schema all speak one vocabulary.
        let check: Check = serde_json::from_str(r#"{"timeout": 3}"#).expect("the proxy parses");
        assert_eq!(check, Check::Timeout(Duration::from_secs(3)));
        let json = serde_json::to_value(&check).expect("the check serializes");
        assert_eq!(json, serde_json::json!({"timeout": "3s"}), "{json}");
        // The humanized input form — same variant, sub-second able:
        let human: Check =
            serde_json::from_str(r#"{"timeout": "500ms"}"#).expect("the humanized form parses");
        assert_eq!(human, Check::Timeout(Duration::from_millis(500)));
        assert_eq!(
            serde_json::to_value(&human).expect("the check serializes"),
            serde_json::json!({"timeout": "500ms"}),
            "the emission round-trips"
        );
        // The refusal's phrase and the window: the survival window
        // IS the verdict window (the pass fires at the deadline; the
        // healthcheck-failed verdict can never draw first) — spoken
        // by the shared humanizer ("surviving 3s", "surviving
        // 500ms").
        assert_eq!(check.describe(), "surviving 3s");
        assert_eq!(check.timeout(), Duration::from_secs(3));
        assert_eq!(human.describe(), "surviving 500ms");
        assert_eq!(human.timeout(), Duration::from_millis(500));
        assert!(
            serde_json::from_str::<Check>(r#"{"timeout": -1}"#).is_err(),
            "durations are unsigned"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"timeout": {"seconds": 3}}"#).is_err(),
            "the payload is the bare count, not a map"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"timeout": "3x"}"#).is_err(),
            "the string form obeys the grammar"
        );
    }

    #[test]
    fn the_http_probe_parses_the_url_and_defaults_the_status() {
        // The http probe's shape: the method key carries the probe's
        // own struct — the URL required, the expected status and the
        // verdict window optional. Unset fields are SKIPPED on the
        // wire: the round-trip carries only what the author spelled.
        let check: Check =
            serde_json::from_str(r#"{"http": {"url": "http://127.0.0.1:8080/healthz"}}"#)
                .expect("the probe parses");
        assert_eq!(
            check,
            Check::Http {
                url: "http://127.0.0.1:8080/healthz".to_string(),
                status: None,
                timeout: None,
                frequency: None,
            }
        );
        let json = serde_json::to_value(&check).expect("the check serializes");
        assert_eq!(
            json,
            serde_json::json!({"http": {"url": "http://127.0.0.1:8080/healthz"}}),
            "{json}"
        );
        // The refusal's phrase names the URL and the EXPECTED status
        // (the default 200 spelled out — the phrase is what a gate
        // refusal renders, and "answer 200" beats "answer None").
        assert_eq!(
            check.describe(),
            "waiting for http://127.0.0.1:8080/healthz to answer 200"
        );
        assert_eq!(
            check.timeout(),
            DEFAULT_CHECK_TIMEOUT,
            "the window falls to the shared default"
        );
        // Explicit spellings parse and render.
        let explicit: Check = serde_json::from_str(
            r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "status": 204, "timeout": 5}}"#,
        )
        .expect("the explicit probe parses");
        assert_eq!(explicit.timeout(), Duration::from_secs(5));
        assert_eq!(
            serde_json::to_value(&explicit).expect("serializes"),
            serde_json::json!({
                "http": {
                    "url": "http://127.0.0.1:8080/healthz",
                    "status": 204,
                    "timeout": "5s",
                }
            }),
            "the emission is the humanized form"
        );
        assert_eq!(
            explicit.describe(),
            "waiting for http://127.0.0.1:8080/healthz to answer 204"
        );
        // Junk refuses: a negative status is not a status, an
        // unknown field inside the probe is a typo, and a bare URL
        // payload is not the method's shape.
        assert!(
            serde_json::from_str::<Check>(
                r#"{"http": {"url": "http://127.0.0.1:1/x", "status": -1}}"#
            )
            .is_err(),
            "statuses are unsigned"
        );
        assert!(
            serde_json::from_str::<Check>(
                r#"{"http": {"url": "http://127.0.0.1:1/x", "verb": "HEAD"}}"#
            )
            .is_err(),
            "the probe takes url/status/timeout, not a verb"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"http": "http://127.0.0.1:1/x"}"#).is_err(),
            "the payload is the probe's struct, not a bare string"
        );
    }

    #[test]
    fn the_frequency_speaks_both_duration_forms_and_refuses_zero() {
        // THE CONTINUOUS SWITCH: presence is the law — a frequency
        // means the probe never stops asking. Both duration forms
        // parse to the same value (bare 1 = seconds = "1s").
        let bare: Check = serde_json::from_str(
            r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "frequency": 1}}"#,
        )
        .expect("the bare form parses");
        let humanized: Check = serde_json::from_str(
            r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "frequency": "1s"}}"#,
        )
        .expect("the humanized form parses");
        assert_eq!(bare, humanized, "bare 1 and \"1s\" are one value");
        assert_eq!(
            bare,
            Check::Http {
                url: "http://127.0.0.1:8080/healthz".to_string(),
                status: None,
                timeout: None,
                frequency: Some(Duration::from_secs(1)),
            }
        );
        // The sub-second cadence — the flap-sampler's shape — and
        // the humanized emission (skipped when absent, spelled when
        // present).
        let subsecond: Check = serde_json::from_str(
            r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": "250ms"}}"#,
        )
        .expect("the sub-second cadence parses");
        assert_eq!(
            serde_json::to_value(&subsecond).expect("serializes"),
            serde_json::json!({
                "http": {
                    "url": "http://127.0.0.1:1/x",
                    "frequency": "250ms",
                }
            }),
            "the emission is the humanized form"
        );
        // ZERO REFUSES — the ruling: a zero cadence is a hot loop
        // hammering the endpoint, not a schedule; config that means
        // nothing fails fast at load. Both forms refuse.
        let zero_bare = serde_json::from_str::<Check>(
            r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": 0}}"#,
        )
        .expect_err("bare zero refuses")
        .to_string();
        assert!(
            zero_bare.contains("greater than zero"),
            "the refusal names the law: {zero_bare}"
        );
        assert!(
            serde_json::from_str::<Check>(
                r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": "0ms"}}"#
            )
            .is_err(),
            "humanized zero refuses too"
        );
        // THE PORT JOINS THE CLUB: the same vocabulary, the same
        // zero refusal — the port variant's cadence parses both
        // forms and refuses zero at load, byte-for-byte the http
        // law.
        let port_bare: Check = serde_json::from_str(
            r#"{"port": {"host": "127.0.0.1", "port": 5432, "frequency": 1}}"#,
        )
        .expect("the port cadence parses");
        assert_eq!(
            port_bare,
            Check::Port {
                host: "127.0.0.1".to_string(),
                port: 5432,
                timeout: None,
                frequency: Some(Duration::from_secs(1)),
            }
        );
        let port_zero = serde_json::from_str::<Check>(
            r#"{"port": {"host": "127.0.0.1", "port": 5432, "frequency": 0}}"#,
        )
        .expect_err("port zero refuses")
        .to_string();
        assert!(
            port_zero.contains("greater than zero"),
            "the refusal names the law: {port_zero}"
        );
        // AND THE UDS COMPLETES THE MENU: the same vocabulary, the
        // same zero refusal — all three probe methods speak the
        // continuous law identically.
        let uds_bare: Check =
            serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock", "frequency": 1}}"#)
                .expect("the uds cadence parses");
        assert_eq!(
            uds_bare,
            Check::Uds {
                path: "/tmp/pg.sock".to_string(),
                timeout: None,
                frequency: Some(Duration::from_secs(1)),
            }
        );
        let uds_zero =
            serde_json::from_str::<Check>(r#"{"uds": {"path": "/tmp/pg.sock", "frequency": 0}}"#)
                .expect_err("uds zero refuses")
                .to_string();
        assert!(
            uds_zero.contains("greater than zero"),
            "the refusal names the law: {uds_zero}"
        );
        // THE EDGE-TRIGGERED REFUSAL: `log` is a line said once — a
        // frequency on it means nothing, and the payload struct's
        // deny_unknown_fields refuses structurally (no validation
        // machinery to maintain).
        let log_refusal =
            serde_json::from_str::<Check>(r#"{"log": {"pattern": "ready", "frequency": "1s"}}"#)
                .expect_err("a frequency on log refuses");
        assert!(
            log_refusal.to_string().contains("frequency"),
            "the refusal names the unknown field: {log_refusal}"
        );
    }

    #[test]
    fn the_port_probe_parses_the_address_and_defaults_the_window() {
        // The port probe's shape: the method key carries the probe's
        // own struct — host + port required, the verdict window
        // optional. Unset fields are SKIPPED on the wire: the
        // round-trip carries only what the author spelled.
        let check: Check = serde_json::from_str(r#"{"port": {"host": "127.0.0.1", "port": 5432}}"#)
            .expect("the probe parses");
        assert_eq!(
            check,
            Check::Port {
                host: "127.0.0.1".to_string(),
                port: 5432,
                timeout: None,
                frequency: None,
            }
        );
        let json = serde_json::to_value(&check).expect("the check serializes");
        assert_eq!(
            json,
            serde_json::json!({"port": {"host": "127.0.0.1", "port": 5432}}),
            "{json}"
        );
        // The refusal's phrase names the address — the gate refusal
        // renders "postgres: waiting for 127.0.0.1:5432 to listen".
        assert_eq!(check.describe(), "waiting for 127.0.0.1:5432 to listen");
        assert_eq!(
            check.timeout(),
            DEFAULT_CHECK_TIMEOUT,
            "the window falls to the shared default"
        );
        // Explicit spellings parse and render.
        let explicit: Check =
            serde_json::from_str(r#"{"port": {"host": "127.0.0.1", "port": 5432, "timeout": 5}}"#)
                .expect("the explicit probe parses");
        assert_eq!(explicit.timeout(), Duration::from_secs(5));
        assert_eq!(
            serde_json::to_value(&explicit).expect("serializes"),
            serde_json::json!({
                "port": {
                    "host": "127.0.0.1",
                    "port": 5432,
                    "timeout": "5s",
                }
            }),
            "the emission is the humanized form"
        );
        // Junk refuses: a negative port is not a port, an unknown
        // field inside the probe is a typo, a missing host probes
        // nothing, and a bare payload is not the method's shape.
        assert!(
            serde_json::from_str::<Check>(r#"{"port": {"host": "h", "port": -1}}"#).is_err(),
            "ports are unsigned"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"port": {"host": "h", "port": 1, "udp": true}}"#)
                .is_err(),
            "the check connects TCP, not UDP"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"port": {"port": 1}}"#).is_err(),
            "the host is required"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"port": "127.0.0.1:5432"}"#).is_err(),
            "the payload is the probe's struct, not a bare string"
        );
    }

    #[test]
    fn the_uds_probe_parses_the_path_and_defaults_the_window() {
        // The uds probe's shape: the method key carries the probe's
        // own struct — the path required, the verdict window
        // optional. Unset fields are SKIPPED on the wire: the
        // round-trip carries only what the author spelled.
        let check: Check =
            serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock"}}"#).expect("the probe parses");
        assert_eq!(
            check,
            Check::Uds {
                path: "/tmp/pg.sock".to_string(),
                timeout: None,
                frequency: None,
            }
        );
        let json = serde_json::to_value(&check).expect("the check serializes");
        assert_eq!(
            json,
            serde_json::json!({"uds": {"path": "/tmp/pg.sock"}}),
            "{json}"
        );
        // The refusal's phrase names the path — the gate refusal
        // renders "postgres: waiting for /tmp/pg.sock to listen".
        assert_eq!(check.describe(), "waiting for /tmp/pg.sock to listen");
        assert_eq!(
            check.timeout(),
            DEFAULT_CHECK_TIMEOUT,
            "the window falls to the shared default"
        );
        // Explicit spellings parse and render.
        let explicit: Check =
            serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock", "timeout": 5}}"#)
                .expect("the explicit probe parses");
        assert_eq!(explicit.timeout(), Duration::from_secs(5));
        assert_eq!(
            serde_json::to_value(&explicit).expect("serializes"),
            serde_json::json!({
                "uds": {
                    "path": "/tmp/pg.sock",
                    "timeout": "5s",
                }
            }),
            "the emission is the humanized form"
        );
        // Junk refuses: an unknown field inside the probe is a typo,
        // a missing path probes nothing, and a bare payload is not
        // the method's shape.
        assert!(
            serde_json::from_str::<Check>(r#"{"uds": {"path": "/tmp/pg.sock", "host": "h"}}"#)
                .is_err(),
            "the probe takes path/timeout, not a host"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"uds": {"timeout": 5}}"#).is_err(),
            "the path is required"
        );
        assert!(
            serde_json::from_str::<Check>(r#"{"uds": "/tmp/pg.sock"}"#).is_err(),
            "the payload is the probe's struct, not a bare string"
        );
    }

    #[test]
    fn the_health_fact_suffixes_only_pending_and_failed() {
        // The one vocabulary: pending and failed are news; none and
        // healthy are the quiet defaults every surface stays silent on.
        assert_eq!(Health::None.as_fact(), None);
        assert_eq!(Health::Healthy.as_fact(), None);
        assert_eq!(Health::Pending.as_fact(), Some("pending"));
        assert_eq!(Health::Failed.as_fact(), Some("failed"));
        // The wire words are the enum's snake_case names.
        assert_eq!(
            serde_json::to_value(Health::Pending).expect("serializes"),
            serde_json::json!("pending")
        );
    }
}
