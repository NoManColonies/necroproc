//! The Herdr App door: the same forest the CLI door speaks, spoken
//! again as OSC 7501 — the Program Status Protocol — into the
//! terminal itself, for herdr-core (the server herdr's App is built
//! on). One `write()` of the whole sequence to stdout: no subprocess,
//! no timeout, no CLI binary, nothing to coalesce — the latest state
//! is the only thing ever written, the pty stream is already ordered
//! (late reports cannot exist, so there is no sequence number), and
//! the program's exit clears the status (core's own reset), so a
//! quit carries no word at all.
//!
//! THE GATE (config first, the CLI door's law): the sibling flag
//! `integration.herdr.app.enabled` — read FRESH at every poll, a
//! config apply flips it without restarting anything, absent or
//! unreadable reading disabled — AND `HC_TERMINAL_ID` present and
//! non-empty (read once at the raise: the environment never changes
//! under a running process). Either half missing, nothing at all
//! happens: disabled, the tree never says core's name; enabled
//! outside a core terminal, a silent no-op. A door open at the raise
//! that a config apply shuts mid-session says `clear` ONCE — the
//! gate shutting is itself a change — then silence; core drops the
//! record at once instead of freezing the last word until exit.
//!
//! THE WORDS: the rollup's three words map onto the protocol's
//! vocabulary — idle to `idle`; working to `working`, a share of the
//! forest not at rest riding `progress` (the protocol's documented
//! contract for the field); blocked to `error`, the protocol's
//! honest failure word, which core counts as stuck — the summary
//! phrase rides base64 `msg` there, and `progress` is omitted.
//! `done` stays unused — the forest has no finished-turn word. The
//! word leaves only on CHANGE: the same word twice is silence.

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

use super::herdr::Word;
use crate::config;
use crate::entity::State;
use crate::wire::ProcessSummary;

/// The reporting program's name: the ruled title law's word, spoken
/// to the App's agents list.
const APP: &str = "necroproc";
/// The variable herdr-core hands every terminal it spawns. Its
/// presence is the env half of the gate; the socket variable goes
/// unread — the write is to stdout, and the emulator reads the pty.
const ENV_TERMINAL: &str = "HC_TERMINAL_ID";

/// The protocol's vocabulary as this door speaks it. `done` is a
/// word the forest never earns, `blocked` a word the door never
/// speaks (a crash says `error`) — they live in the protocol, not
/// here. Named apart from the rollup's [`Word`]: one folds the
/// forest, the other rides the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OscWord {
    /// A forest at rest.
    Idle,
    /// Something is in motion.
    Working,
    /// Something has crashed or its deps failed.
    Error,
    /// The door's goodbye on a mid-session gate shut: core removes
    /// the root record and every child.
    Clear,
}

impl OscWord {
    fn as_str(self) -> &'static str {
        match self {
            OscWord::Idle => "idle",
            OscWord::Working => "working",
            OscWord::Error => "error",
            OscWord::Clear => "clear",
        }
    }
}

/// THE MAPPING: the shared rollup's three words onto the protocol's.
/// A block (a crash or a deps failure anywhere) is `error` — the
/// honest failure word.
fn map(word: Word) -> OscWord {
    match word {
        Word::Idle => OscWord::Idle,
        Word::Working => OscWord::Working,
        Word::Blocked => OscWord::Error,
    }
}

/// THE SHARE: the share of processes not at rest in `State::Idle`
/// terms — the count of non-idle processes over the total, floored,
/// and an empty forest sharing nothing. It rides the working word
/// only, so the empty case never reaches the wire.
fn share(summaries: &[ProcessSummary]) -> u8 {
    if summaries.is_empty() {
        return 0;
    }
    let non_idle = summaries.iter().filter(|s| s.state != State::Idle).count();
    u8::try_from(non_idle * 100 / summaries.len()).unwrap_or(100)
}

/// One field of the sequence, encoded the way core's own encoder
/// writes it: `key=value`, the value base64 only where the protocol
/// says so.
fn field(key: &str, value: &str) -> String {
    format!("{key}={value}")
}

fn base64(text: &str) -> String {
    BASE64_STANDARD.encode(text.as_bytes())
}

/// THE SEQUENCE: the whole report in one write — the introducer, the
/// fields colon-joined in the protocol's field order (state, then
/// progress, then app, then msg; `id`, `kind` and `title` are faces
/// this door never speaks), the terminator. The clear word rides
/// alone — core ignores every other field on it. A body this small
/// can never meet the parser's size limit: the summary phrase is a
/// count and a word.
fn frame(state: OscWord, progress: Option<u8>, msg: Option<&str>) -> Vec<u8> {
    let mut fields = vec![field("state", state.as_str())];
    if let Some(progress) = progress {
        fields.push(field("progress", &progress.to_string()));
    }
    if state != OscWord::Clear {
        fields.push(field("app", APP));
    }
    if let Some(msg) = msg {
        fields.push(field("msg", &base64(msg)));
    }
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(b"\x1b]7501;");
    out.extend_from_slice(fields.join(":").as_bytes());
    out.extend_from_slice(b"\x1b\\");
    out
}

/// The gate-shut word: core's own remover, the root record and its
/// children gone. Nothing else rides it.
fn clear_frame() -> Vec<u8> {
    frame(OscWord::Clear, None, None)
}

/// The env half of the gate's truth table: the variable present and
/// non-empty, else no terminal at all. The env read is the wrapper;
/// the table is pure.
fn terminal_facts_from(id: Option<std::ffi::OsString>) -> Option<String> {
    let id = id?;
    if id.is_empty() {
        return None;
    }
    id.into_string().ok()
}

/// The config half of the gate, read fresh every poll through the
/// same config search the boot uses: absent, unreadable, or
/// non-true reads disabled — a cosmetic integration never fails a
/// window (the `skip_intro` law).
fn app_enabled(explicit: Option<&Path>) -> bool {
    let path = config::resolve_path(explicit);
    if !path.exists() {
        return false;
    }
    config::read_integration_herdr_app_enabled(&path).unwrap_or(None) == Some(true)
}

/// The App door's face: one per window raise, beside the CLI door's
/// reporter in the shared `Reporter`. The config flag and the
/// terminal env live in separate seats — the flag reads fresh every
/// poll, the env never changes.
pub(super) struct AppReporter {
    terminal: Option<String>,
    config: Option<PathBuf>,
    /// The last word this door put on the wire: the change-only
    /// law's memory, and the clear-on-shut's trigger.
    last: Option<OscWord>,
}

impl AppReporter {
    /// The raise: the terminal env read once.
    pub(super) fn new(explicit_config: Option<&Path>) -> Self {
        Self {
            terminal: terminal_facts_from(std::env::var_os(ENV_TERMINAL)),
            config: explicit_config.map(PathBuf::from),
            last: None,
        }
    }

    /// THE POLL-TIME HOOK: the reporter's observe hands every door
    /// the same rollup word and the same summary phrase, computed
    /// once per pass. The gate reads fresh; whatever bytes come back
    /// go to stdout in one write, failures ignored — a cosmetic
    /// integration never fails a window.
    pub(super) fn observe(&mut self, word: Word, phrase: &str, summaries: &[ProcessSummary]) {
        let gate = self.terminal.is_some() && app_enabled(self.config.as_deref());
        if let Some(bytes) = self.update(gate, word, phrase, summaries) {
            write_bytes(&bytes);
        }
    }

    /// The door's pure core: the gate's verdict, the word's mapping,
    /// the change-only law, the clear-on-shut edge — and `None` for
    /// every silence.
    fn update(
        &mut self,
        gate: bool,
        word: Word,
        phrase: &str,
        summaries: &[ProcessSummary],
    ) -> Option<Vec<u8>> {
        if !gate {
            // THE GATE-FLIP EDGE: a word on the wire and the door
            // shut — one clear word, then silence (the memory
            // emptied, so the shut door never repeats itself).
            return if self.last.take().is_some() {
                Some(clear_frame())
            } else {
                None
            };
        }
        let word = map(word);
        if self.last == Some(word) {
            return None;
        }
        let progress = (word == OscWord::Working).then(|| share(summaries));
        let msg = (word == OscWord::Error).then_some(phrase);
        self.last = Some(word);
        Some(frame(word, progress, msg))
    }
}

/// The write: stdout in one call, flushed, every failure ignored —
/// the emulator's absence is no error.
fn write_bytes(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::AppReporter;
    use super::OscWord;
    use super::Word;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;

    /// A summary in the named state — the same builder shape the
    /// CLI door's pins use.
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

    /// A fresh door with the gate's verdict predecided — the env and
    /// the config stay outside; the pins drive the pure core.
    fn door() -> AppReporter {
        AppReporter {
            terminal: Some(String::from("t1")),
            config: None,
            last: None,
        }
    }

    fn said(door: &mut AppReporter, gate: bool, word: Word) -> Option<Vec<u8>> {
        door.update(gate, word, "idle/healthy", &[summary("a", State::Alive)])
    }

    // — THE FRAME'S BYTES: the exact sequence, core's field order. —

    #[test]
    fn the_working_frame_carries_state_app_progress() {
        let mut door = door();
        assert_eq!(
            said(&mut door, true, Word::Working).expect("the frame"),
            b"\x1b]7501;state=working:progress=100:app=necroproc\x1b\\"
        );
    }

    #[test]
    fn the_error_frame_carries_the_msg_base64_and_no_progress() {
        let mut door = door();
        assert_eq!(
            door.update(
                true,
                Word::Blocked,
                "2 crashed",
                &[summary("a", crashed()), summary("b", crashed())],
            )
            .expect("the frame"),
            b"\x1b]7501;state=error:app=necroproc:msg=MiBjcmFzaGVk\x1b\\"
        );
    }

    #[test]
    fn the_idle_frame_carries_no_progress() {
        let mut door = door();
        assert_eq!(
            said(&mut door, true, Word::Idle).expect("the frame"),
            b"\x1b]7501;state=idle:app=necroproc\x1b\\"
        );
    }

    #[test]
    fn the_clear_frame_carries_state_alone() {
        assert_eq!(
            super::clear_frame(),
            b"\x1b]7501;state=clear\x1b\\".to_vec()
        );
    }

    // — THE MAPPING'S TABLE: every state through the rollup, the
    //    empty forest too. —

    #[test]
    fn every_crash_family_word_says_error_once() {
        // The rollup folds both crash faces into one word (its own
        // pins hold that); the door speaks error for the word once,
        // then the change-only law silences.
        let mut door = door();
        let frame = said(&mut door, true, Word::Blocked).expect("the frame");
        assert!(window_contains(&frame, b"state=error"));
        assert!(said(&mut door, true, Word::Blocked).is_none());
    }

    #[test]
    fn the_mapping_pin() {
        // The mapping's whole table, pinned through the rollup's
        // words: blocked is error, the rest ride as named.
        assert_eq!(super::map(Word::Blocked), OscWord::Error);
        assert_eq!(super::map(Word::Working), OscWord::Working);
        assert_eq!(super::map(Word::Idle), OscWord::Idle);
    }

    // — THE SHARE'S ARITHMETIC: zero, all parked, all in flight,
    //    the mixed forest. —

    #[test]
    fn the_share_counts_non_idle_over_total() {
        assert_eq!(super::share(&[]), 0);
        assert_eq!(super::share(&[summary("a", State::Idle)]), 0);
        assert_eq!(
            super::share(&[summary("a", State::Idle), summary("b", State::Idle)]),
            0
        );
        assert_eq!(super::share(&[summary("a", State::Summoning)]), 100);
        assert_eq!(
            super::share(&[
                summary("a", State::Summoning),
                summary("b", State::Dying),
                summary("c", State::Restarting),
            ]),
            100
        );
        // Half the forest moving, half parked or alive: the floor.
        assert_eq!(
            super::share(&[summary("a", State::Summoning), summary("b", State::Idle)]),
            50
        );
    }

    // — THE CHANGE-ONLY LAW AND THE GATE-FLIP EDGE. —

    #[test]
    fn the_same_word_twice_is_silence() {
        let mut door = door();
        assert!(said(&mut door, true, Word::Working).is_some());
        assert!(said(&mut door, true, Word::Working).is_none());
        // Still working, the forest changed beneath: the WORD is the
        // law, and the word has not changed.
        assert!(said(&mut door, true, Word::Working).is_none());
    }

    #[test]
    fn a_shut_door_with_a_word_on_the_wire_says_clear_once() {
        let mut door = door();
        assert!(said(&mut door, true, Word::Working).is_some());
        // The gate shuts: one clear, then silence forever.
        assert_eq!(
            said(&mut door, false, Word::Working).expect("the clear"),
            super::clear_frame()
        );
        assert!(said(&mut door, false, Word::Working).is_none());
        // The gate reopens: the first word writes again.
        assert!(said(&mut door, true, Word::Working).is_some());
    }

    #[test]
    fn a_door_that_never_opened_stays_silent_when_shut() {
        let mut door = door();
        assert!(said(&mut door, false, Word::Working).is_none());
        assert!(said(&mut door, false, Word::Idle).is_none());
    }

    // — THE ENV GATE'S TRUTH TABLE. —

    #[test]
    fn the_terminal_gate_needs_a_non_empty_id() {
        assert!(super::terminal_facts_from(None).is_none());
        assert!(super::terminal_facts_from(Some(std::ffi::OsString::from(""))).is_none());
        assert_eq!(
            super::terminal_facts_from(Some(std::ffi::OsString::from("t9"))),
            Some(String::from("t9"))
        );
    }

    // — THE PROGRESS RIDES THE WORKING WORD ONLY, THE MSG THE ERROR
    //    WORD ONLY: pinned through the frames above; this pin holds
    //    the pairing whole across a word's journey. —

    #[test]
    fn the_words_journey_carries_each_field_on_its_own_word() {
        let mut door = door();
        // Working: progress rides, no msg.
        let working = said(&mut door, true, Word::Working).expect("the frame");
        assert!(window_contains(&working, b"progress="));
        assert!(!window_contains(&working, b"msg="));
        // Error: msg rides, no progress.
        let error = door
            .update(true, Word::Blocked, "1 crashed", &[summary("a", crashed())])
            .expect("the frame");
        assert!(window_contains(&error, b"msg="));
        assert!(!window_contains(&error, b"progress="));
        // Idle: neither.
        let idle = said(&mut door, true, Word::Idle).expect("the frame");
        assert!(!window_contains(&idle, b"progress="));
        assert!(!window_contains(&idle, b"msg="));
    }

    fn window_contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }
}
