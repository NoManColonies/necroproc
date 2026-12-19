//! The Herdr integration: the TUI reports itself an agent into the
//! Herdr pane it runs inside. Necroproc is not an agent harness, but
//! Herdr's own documented door invites the masquerade — a pane hands
//! every process four environment variables, and the agent reports
//! through the binary it was handed. No Herdr change, no PR, no
//! release wait.
//!
//! THE GATE (config first): `integration.herdr.enabled` — read FRESH
//! at every poll (a config apply flips it without restarting
//! anything), absent or unreadable reading disabled — AND the three
//! pane variables (`HERDR_ENV`, `HERDR_PANE_ID`, `HERDR_BIN_PATH`)
//! all present. Either half missing, nothing at all happens: disabled,
//! the tree never says Herdr's name; enabled outside a pane, a silent
//! no-op.
//!
//! THE ROLLUP: the driver's per-pass process summaries and the
//! operations registry fold to Herdr's three words. A crash or a deps
//! failure anywhere means `blocked` (a user must decide); motion means
//! `working` — a walk in flight (a summon, a restart, a dying) or a
//! background operation running; only a forest at rest reads `idle` —
//! parked, running, or empty, nothing in motion (a running service is
//! not progress; the word says IN PROGRESS or it says nothing). The
//! word leaves only on CHANGE: the same word twice is silence.
//!
//! THE SUMMARY: the pane's metadata token (`summary=…`) carries one
//! short phrase — `N crashed` (crashes and deps failures count
//! together), else `N degraded`, else `N progressing` (the in-flight
//! walks), else `idle/healthy` — refreshed with every state report and
//! given a short TTL, so nothing outlives the TUI.
//!
//! THE REPORTS: each report spawns the herdr CLI detached — short
//! timeout, output discarded, failures ignored — and only the latest
//! report ever waits in the queue slot: a stale report dies unsent.
//! A report never slows the TUI down. THE RELEASE: quitting sends
//! `pane release-agent` before the goodbye, so the pane clears at
//! once; a crashed TUI falls to Herdr's shell-prompt safety net. No
//! session identity, no resume command — a Herdr server restart
//! leaves the pane a plain shell; the TUI runs again by hand.
//!
//! THE SECOND DOOR: the same rollup word and summary phrase, spoken
//! again as OSC 7501 into the terminal for herdr-core's App — a
//! sibling flag opens it, its own file holds it
//! ([`super::herdr_app`]); this module keeps the gate, the rollup,
//! and the one reporter that fans out to every open door.

use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use crate::config;
use crate::entity::State;
use crate::wire::ProcessSummary;

/// The agent's source label: stable, unique, never `herdr:`-prefixed
/// — one source owns the state report and the summary token alike.
const SOURCE: &str = "necroproc";
/// The display name Herdr's sidebar shows for the agent.
const AGENT: &str = "necroproc";
/// A report's spawn waits this long at most, then the child dies —
/// Herdr's own etiquette, and never a slowdown for the TUI.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(2);
/// The summary token's lifetime: short, so a dead TUI's words expire
/// (a live TUI renews it with every state report).
const TOKEN_TTL_MS: u64 = 60_000;
/// The pane variables Herdr hands every process. All three must be
/// present; the fourth (`HERDR_SOCKET_PATH`) goes unread — the CLI
/// knows the socket itself.
const ENV_FLAG: &str = "HERDR_ENV";
const ENV_PANE: &str = "HERDR_PANE_ID";
const ENV_BIN: &str = "HERDR_BIN_PATH";

/// Herdr's whole state vocabulary — the only words it knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// A forest at rest: parked, running, or empty — nothing in
    /// motion.
    Idle,
    /// Something is in motion: a walk in flight or a background
    /// operation running.
    Working,
    /// Something needs a hand: a crash or a deps failure anywhere.
    Blocked,
}

impl Word {
    fn as_str(self) -> &'static str {
        match self {
            Word::Idle => "idle",
            Word::Working => "working",
            Word::Blocked => "blocked",
        }
    }
}

/// The pane facts Herdr handed this process at spawn, read once —
/// the environment never changes under a running process.
#[derive(Clone, Debug)]
struct Pane {
    pane_id: String,
    bin: PathBuf,
}

/// The pane environment's gate: all three variables present (the
/// pane id non-empty), else no pane at all. The env read is the
/// wrapper; the truth table lives in [`pane_facts_from`], pure.
fn pane_facts() -> Option<Pane> {
    pane_facts_from(
        std::env::var_os(ENV_FLAG),
        std::env::var_os(ENV_PANE),
        std::env::var_os(ENV_BIN),
    )
}

/// The gate's truth table: the flag present, the pane id present and
/// non-empty, the bin path present.
fn pane_facts_from(
    flag: Option<std::ffi::OsString>,
    pane_id: Option<std::ffi::OsString>,
    bin: Option<std::ffi::OsString>,
) -> Option<Pane> {
    flag?;
    let pane_id = pane_id?;
    if pane_id.is_empty() {
        return None;
    }
    let bin = bin?;
    Some(Pane {
        pane_id: pane_id.into_string().ok()?,
        bin: PathBuf::from(bin),
    })
}

/// The config half of the gate, read fresh every poll through the
/// same config search the boot uses: absent, unreadable, or
/// non-true reads disabled — a cosmetic integration never fails a
/// window (the `skip_intro` law).
fn config_enabled(explicit: Option<&Path>) -> bool {
    let path = config::resolve_path(explicit);
    if !path.exists() {
        return false;
    }
    config::read_integration_herdr_enabled(&path).unwrap_or(None) == Some(true)
}

/// THE ROLLUP: the lifecycle states and the operations registry fold
/// to three words, strongest family first. A crash or a deps failure
/// anywhere is `blocked` (a user must decide); motion is `working` —
/// a walk in flight or a background operation running; only a forest
/// at rest reads `idle` — parked, running, or empty, nothing in
/// motion (a running service is not progress).
fn rollup(summaries: &[ProcessSummary], background: usize) -> Word {
    let mut word = Word::Idle;
    for summary in summaries {
        match &summary.state {
            State::Crashed(_) | State::DepsFailed => return Word::Blocked,
            state if state.is_in_flight() => word = Word::Working,
            _ => {}
        }
    }
    if background > 0 {
        word = Word::Working;
    }
    word
}

/// THE SUMMARY: one short phrase, strongest family first — the
/// crashes and the deps failures count together, then the degraded,
/// then the in-flight walks; a forest at rest (parked or running) is
/// the good case in one word.
fn summary_phrase(summaries: &[ProcessSummary]) -> String {
    let crashed = summaries
        .iter()
        .filter(|s| matches!(s.state, State::Crashed(_) | State::DepsFailed))
        .count();
    let degraded = summaries
        .iter()
        .filter(|s| matches!(s.state, State::Degraded(_)))
        .count();
    let progressing = summaries.iter().filter(|s| s.state.is_in_flight()).count();
    if crashed > 0 {
        format!("{crashed} crashed")
    } else if degraded > 0 {
        format!("{degraded} degraded")
    } else if progressing > 0 {
        format!("{progressing} progressing")
    } else {
        String::from("idle/healthy")
    }
}

/// The queued report: the word and the phrase captured together, the
/// sequence numbers minted at queue time (strictly increasing per
/// source, whatever the flush's timing).
struct Pending {
    word: Word,
    summary: String,
    state_seq: u64,
    meta_seq: u64,
}

/// The TUI's face toward Herdr: one per window raise, surviving the
/// version dialog's in-app restart (the sequence numbers must only
/// ever climb). The config flag and the pane env live in separate
/// seats — the flag reads fresh every poll, the env never changes.
pub(super) struct Reporter {
    pane: Option<Pane>,
    config: Option<PathBuf>,
    seq: u64,
    last: Option<Word>,
    pending: Option<Pending>,
    /// Whether a detached spawn is in flight: while one runs, the
    /// queue holds its latest report instead of stacking processes.
    sending: Arc<AtomicBool>,
    /// The App door: the same words, spoken as OSC 7501 into the
    /// terminal (its own gate, its own change-only law).
    app: super::herdr_app::AppReporter,
}

impl Reporter {
    /// The raise: the pane env read once, the sequence base minted
    /// from the clock (a boot-time millisecond base plus a per-report
    /// counter keeps the numbers climbing across restarts).
    pub(super) fn new(explicit_config: Option<&Path>) -> Self {
        let seq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        Self {
            pane: pane_facts(),
            config: explicit_config.map(PathBuf::from),
            seq,
            last: None,
            pending: None,
            sending: Arc::new(AtomicBool::new(false)),
            app: super::herdr_app::AppReporter::new(explicit_config),
        }
    }

    /// The whole gate: the config's fresh read says enabled AND the
    /// pane env was present at the raise.
    fn enabled(&self) -> bool {
        self.pane.is_some() && config_enabled(self.config.as_deref())
    }

    /// THE POLL-TIME HOOK: the driver calls this after every summary
    /// sync, after every operations-registry change, and once at the
    /// raise. Fresh config read, change-only word, the latest report
    /// in the queue slot, the queue pumped. The background count is
    /// the registry's length — the TUI's own view of the walks in
    /// flight. THE FANOUT: the rollup word and the summary phrase
    /// are computed once per pass and handed to EVERY door that is
    /// gated — a Herdr pane gets the CLI reports, a core terminal
    /// gets the OSC bytes, a nested terminal fans out to both.
    pub(super) fn observe(&mut self, summaries: &[ProcessSummary], background: usize) {
        let word = rollup(summaries, background);
        let phrase = summary_phrase(summaries);
        // THE CLI DOOR: its gate fresh, its change-only law, the
        // latest report in the queue slot.
        if self.enabled() && self.last != Some(word) {
            self.last = Some(word);
            self.pending = Some(Pending {
                word,
                summary: phrase.clone(),
                state_seq: self.seq,
                meta_seq: self.seq + 1,
            });
            self.seq += 2;
            self.flush();
        }
        // THE APP DOOR: its own gate, its own change-only, its clear
        // word on a mid-session shut.
        self.app.observe(word, &phrase, summaries);
    }

    /// The queue's pump: at most one detached spawn pair in flight;
    /// while one runs, the pending slot holds the latest report (a
    /// stale report dies unsent there) and the NEXT poll pumps it.
    fn flush(&mut self) {
        if self.sending.load(Ordering::SeqCst) {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        let Some(pane) = self.pane.clone() else {
            return;
        };
        self.sending.store(true, Ordering::SeqCst);
        let sending = Arc::clone(&self.sending);
        tokio::spawn(async move {
            spawn_detached(&pane.bin, &state_argv(&pane, &pending)).await;
            spawn_detached(&pane.bin, &meta_argv(&pane, &pending)).await;
            sending.store(false, Ordering::SeqCst);
        });
    }

    /// THE EXIT RITE: `pane release-agent` before the goodbye — the
    /// pane clears at once. Awaited (bounded by the spawn timeout)
    /// rather than detached, so the delivery lands before the window
    /// tears down; the gate reads fresh, so a config disabled at exit
    /// stays silent. THE APP DOOR CARRIES NO GOODBYE: the program's
    /// exit is core's own clear.
    pub(super) async fn release(&mut self) {
        if !self.enabled() {
            return;
        }
        let Some(pane) = self.pane.clone() else {
            return;
        };
        let argv = release_argv(&pane, self.seq);
        self.seq += 1;
        spawn_detached(&pane.bin, &argv).await;
    }
}

/// The `pane report-agent` argv: source, agent, state, sequence —
/// the message rides only on a block (the summary carries the words
/// a user must see).
fn state_argv(pane: &Pane, pending: &Pending) -> Vec<String> {
    let mut argv = vec![
        "pane".to_owned(),
        "report-agent".to_owned(),
        pane.pane_id.clone(),
        "--source".to_owned(),
        SOURCE.to_owned(),
        "--agent".to_owned(),
        AGENT.to_owned(),
        "--state".to_owned(),
        pending.word.as_str().to_owned(),
        "--seq".to_owned(),
        pending.state_seq.to_string(),
    ];
    if pending.word == Word::Blocked {
        argv.push("--message".to_owned());
        argv.push(pending.summary.clone());
    }
    argv
}

/// The `pane report-metadata` argv: the summary phrase as the token,
/// a short TTL so nothing outlives the TUI.
fn meta_argv(pane: &Pane, pending: &Pending) -> Vec<String> {
    vec![
        "pane".to_owned(),
        "report-metadata".to_owned(),
        pane.pane_id.clone(),
        "--source".to_owned(),
        SOURCE.to_owned(),
        "--token".to_owned(),
        format!("summary={}", pending.summary),
        "--seq".to_owned(),
        pending.meta_seq.to_string(),
        "--ttl-ms".to_owned(),
        TOKEN_TTL_MS.to_string(),
    ]
}

/// The `pane release-agent` argv.
fn release_argv(pane: &Pane, seq: u64) -> Vec<String> {
    vec![
        "pane".to_owned(),
        "release-agent".to_owned(),
        pane.pane_id.clone(),
        "--source".to_owned(),
        SOURCE.to_owned(),
        "--agent".to_owned(),
        AGENT.to_owned(),
        "--seq".to_owned(),
        seq.to_string(),
    ]
}

/// The detached spawn: the CLI runs with every pipe closed, waits at
/// most the spawn timeout, and every failure — spawn refused, nonzero
/// exit, timeout kill — is ignored. Herdr's absence is no error.
async fn spawn_detached(bin: &Path, argv: &[String]) {
    let spawned = tokio::process::Command::new(bin)
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    if let Ok(mut child) = spawned {
        let _ = tokio::time::timeout(SPAWN_TIMEOUT, child.wait()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::Pane;
    use super::Pending;
    use super::Word;
    use super::meta_argv;
    use super::pane_facts_from;
    use super::release_argv;
    use super::rollup;
    use super::state_argv;
    use super::summary_phrase;
    use crate::entity::CrashReason;
    use crate::entity::DegradedReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;
    use std::ffi::OsString;
    use std::path::PathBuf;

    /// A summary in the named state — the driver tests' own builder,
    /// the same shape.
    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![crate::wire::PresetSummary {
                name: PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            }],
            depends_on: Vec::new(),
            cyclic: Vec::new(),
            deferred: false,
            cwd: None,
        }
    }

    fn crashed() -> State {
        State::Crashed(CrashReason::Exited(None))
    }

    // — THE ROLLUP'S PINS: every state folds, strongest first. —

    #[test]
    fn a_crash_anywhere_blocks() {
        assert_eq!(
            rollup(&[summary("a", State::Idle), summary("b", crashed())], 0),
            Word::Blocked
        );
    }

    #[test]
    fn a_deps_failure_blocks() {
        assert_eq!(rollup(&[summary("a", State::DepsFailed)], 0), Word::Blocked);
    }

    #[test]
    fn every_in_flight_walk_works() {
        let states = [
            State::Summoning,
            State::Rising,
            State::RetryingDeps,
            State::Restarting,
            State::SwappingPreset(PresetName::new("default")),
            State::Dying,
        ];
        for state in &states {
            assert_eq!(
                rollup(&[summary("a", state.clone())], 0),
                Word::Working,
                "{state:?}"
            );
        }
    }

    // THE AMENDMENT'S PIN: a running service is not progress. Alive
    // and degraded rest — the word says IN PROGRESS or it says
    // nothing — and a background operation anywhere is motion.
    #[test]
    fn alive_and_degraded_rest() {
        assert_eq!(rollup(&[summary("a", State::Alive)], 0), Word::Idle);
        assert_eq!(
            rollup(&[summary("a", State::Degraded(DegradedReason::Check))], 0),
            Word::Idle
        );
        assert_eq!(
            rollup(
                &[
                    summary("a", State::Alive),
                    summary("b", State::Banished),
                    summary("c", State::Idle),
                ],
                0
            ),
            Word::Idle
        );
    }

    #[test]
    fn a_background_operation_is_motion() {
        assert_eq!(rollup(&[], 1), Word::Working);
        assert_eq!(rollup(&[summary("a", State::Idle)], 2), Word::Working);
        // A running forest with an operation in flight: motion.
        assert_eq!(rollup(&[summary("a", State::Alive)], 1), Word::Working);
        // And the crash still outranks it.
        assert_eq!(rollup(&[summary("a", crashed())], 1), Word::Blocked);
    }

    #[test]
    fn idle_banished_and_the_empty_forest_rest() {
        assert_eq!(rollup(&[], 0), Word::Idle);
        assert_eq!(rollup(&[summary("a", State::Idle)], 0), Word::Idle);
        assert_eq!(rollup(&[summary("a", State::Banished)], 0), Word::Idle);
        assert_eq!(
            rollup(
                &[summary("a", State::Idle), summary("b", State::Banished)],
                0
            ),
            Word::Idle
        );
    }

    #[test]
    fn the_strongest_family_wins_the_fold() {
        let at_rest = [
            summary("a", State::Alive),
            summary("b", State::Idle),
            summary("c", State::Banished),
        ];
        // At rest with nothing in flight: idle — even running.
        assert_eq!(rollup(&at_rest, 0), Word::Idle);
        // One operation anywhere: motion.
        assert_eq!(rollup(&at_rest, 1), Word::Working);
        let blocked = [summary("a", State::Alive), summary("b", crashed())];
        assert_eq!(rollup(&blocked, 0), Word::Blocked);
    }

    // — THE SUMMARY'S PINS: every family's word, the folds, the
    //    precedence, the good case. —

    #[test]
    fn the_good_case_is_one_word() {
        assert_eq!(summary_phrase(&[]), "idle/healthy");
        assert_eq!(summary_phrase(&[summary("a", State::Idle)]), "idle/healthy");
        assert_eq!(
            summary_phrase(&[summary("a", State::Alive), summary("b", State::Banished)]),
            "idle/healthy"
        );
    }

    #[test]
    fn the_families_speak_their_counts() {
        assert_eq!(
            summary_phrase(&[summary("a", crashed()), summary("b", State::DepsFailed)]),
            "2 crashed"
        );
        assert_eq!(
            summary_phrase(&[
                summary("a", State::Degraded(DegradedReason::Check)),
                summary("b", State::Degraded(DegradedReason::Dependency)),
                summary("c", State::Alive),
            ]),
            "2 degraded"
        );
        assert_eq!(
            summary_phrase(&[summary("a", State::Summoning), summary("b", State::Dying)]),
            "2 progressing"
        );
    }

    #[test]
    fn the_summary_folds_strongest_first() {
        // Crashes fold the degraded and the in-flight away.
        assert_eq!(
            summary_phrase(&[
                summary("a", crashed()),
                summary("b", State::Degraded(DegradedReason::Check)),
                summary("c", State::Rising),
            ]),
            "1 crashed"
        );
        // Degraded folds the in-flight away.
        assert_eq!(
            summary_phrase(&[
                summary("a", State::Degraded(DegradedReason::Check)),
                summary("b", State::Rising),
            ]),
            "1 degraded"
        );
    }

    // — THE ARGV'S SHAPES: the words Herdr's CLI speaks. —

    fn pane() -> Pane {
        Pane {
            pane_id: String::from("p1"),
            bin: PathBuf::from("/usr/local/bin/herdr"),
        }
    }

    fn pending(word: Word, summary: &str) -> Pending {
        Pending {
            word,
            summary: summary.to_owned(),
            state_seq: 7,
            meta_seq: 8,
        }
    }

    #[test]
    fn the_state_argv_names_its_faces() {
        assert_eq!(
            state_argv(&pane(), &pending(Word::Working, "1 progressing")),
            [
                "pane",
                "report-agent",
                "p1",
                "--source",
                "necroproc",
                "--agent",
                "necroproc",
                "--state",
                "working",
                "--seq",
                "7",
            ]
        );
    }

    #[test]
    fn the_block_rides_its_message() {
        assert_eq!(
            state_argv(&pane(), &pending(Word::Blocked, "2 crashed"))[11..],
            ["--message", "2 crashed"]
        );
        // Only the block carries it: the working report's argv has no
        // message face.
        assert!(
            !state_argv(&pane(), &pending(Word::Working, "x")).contains(&"--message".to_owned())
        );
    }

    #[test]
    fn the_meta_argv_carries_the_token_and_the_ttl() {
        assert_eq!(
            meta_argv(&pane(), &pending(Word::Idle, "idle/healthy")),
            [
                "pane",
                "report-metadata",
                "p1",
                "--source",
                "necroproc",
                "--token",
                "summary=idle/healthy",
                "--seq",
                "8",
                "--ttl-ms",
                "60000",
            ]
        );
    }

    #[test]
    fn the_release_argv_speaks_the_release_verb() {
        assert_eq!(
            release_argv(&pane(), 9),
            [
                "pane",
                "release-agent",
                "p1",
                "--source",
                "necroproc",
                "--agent",
                "necroproc",
                "--seq",
                "9",
            ]
        );
    }

    // — THE PANE GATE: the env's truth table, the pure core (the env
    //    reading stays the wrapper's; the table pins the layers). —

    #[test]
    fn the_pane_gate_needs_all_three() {
        // No variables at all: no pane.
        assert!(pane_facts_from(None, None, None).is_none());
        // The flag alone is no pane.
        assert!(pane_facts_from(Some(OsString::from("1")), None, None).is_none());
        // Flag + pane, no bin: no pane.
        assert!(
            pane_facts_from(Some(OsString::from("1")), Some(OsString::from("p9")), None).is_none()
        );
        // All three: the pane.
        let facts = pane_facts_from(
            Some(OsString::from("1")),
            Some(OsString::from("p9")),
            Some(OsString::from("/usr/local/bin/herdr")),
        )
        .expect("all three present");
        assert_eq!(facts.pane_id, "p9");
        assert_eq!(facts.bin, PathBuf::from("/usr/local/bin/herdr"));
        // An empty pane id is no pane.
        assert!(
            pane_facts_from(
                Some(OsString::from("1")),
                Some(OsString::from("")),
                Some(OsString::from("/usr/local/bin/herdr")),
            )
            .is_none()
        );
    }
}
