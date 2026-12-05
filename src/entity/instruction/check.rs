//! A preset's readiness check — the gate predicate beyond `Alive`:
//! the method-keyed union, the hand-written YAML deserializer the
//! derive cannot speak, and the shared verdict vocabulary (the
//! describe words, the windows, the continuous dimension).

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

use crate::entity::duration::RawDuration;
use crate::entity::duration::humanize;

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
