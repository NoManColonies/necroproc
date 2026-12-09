//! `status` — the forest tree view: the pin tree with states, from
//! the `GET /processes` snapshot alone (clients never read the YAML). The
//! renderer is pure — snapshot in, themed+styled text out (`glyphs` for
//! the icons, `styles` for the roles; the plain table renders zero codes,
//! so plain-mode output is glyph-less verbatim) — so the tree's shape laws
//! are unit-tested here and the verb stays a fetch + print.
//!
//! Shape laws (the forest semantics + the health digest):
//! - the header is ONE line: the count and the health digest —
//!   `3 processes — 2 healthy · 1 down` — over the four classes
//!   (healthy = `Alive`; down = `Crashed`; not running = `Idle`+
//!   `Banished`; in transit = `Summoning`+`Rising`+`Dying`), non-zero
//!   classes only, in that order;
//! - every PINNED process is a top-level root (the pin glyph), drawn in
//!   snapshot (config) order, exactly once;
//! - a root's `depends_on` closure nests beneath it; unpinned deps that
//!   nobody drew yet render as full subtrees, so the pin's plan is
//!   visible (idle deps included — they are what the gate waits on);
//! - an edge into an ALREADY-drawn process (a pinned root, a shared dep,
//!   or — defensively — a cycle validation would never allow) renders as
//!   a `↪` reference: one instantiation per name, never duplicated;
//! - unpinned strays stand as full roots too — their `depends_on`
//!   closure (what a pin WOULD start) nests beneath them — with the
//!   explicit `unpinned` word and the chosen-preset tail (`pin would
//!   use […]` — the bracket template). A stray that another stray's
//!   closure already drew nests there instead of re-rooting; `status`
//!   itself stays exit-0 whatever the digest says.

use std::collections::HashMap;
use std::collections::HashSet;

use crate::cli::glyphs::Glyphs;
use crate::cli::style::Styles;
use crate::cli::style::styled;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;

/// Snapshot index for the tree walk.
type Index<'a> = HashMap<&'a ProcessName, &'a ProcessSummary>;

/// Render the snapshot as the forest tree (plain language; glyphs
/// from the palette, styles from the role table). Ends with a
/// newline; never panics on shapes validation would reject (unknown or
/// cyclic deps degrade to `↪` references).
pub fn render(snapshot: &ProcessesSnapshot, glyphs: &Glyphs, styles: &Styles) -> String {
    let processes = &snapshot.processes;
    if processes.is_empty() {
        return String::from("No processes configured.\n");
    }
    let count = processes.len();
    let mut out = String::new();
    styled(&mut out, styles.header_count, &count.to_string());
    out.push_str(&format!(
        " process{} — ",
        if count == 1 { "" } else { "es" }
    ));
    health_digest(&mut out, processes, styles);
    out.push_str("\n\n");

    let index: Index<'_> = processes.iter().map(|p| (&p.name, p)).collect();
    // Pinned names are marked BEFORE any drawing: every pin lands at root
    // level exactly once, and every dep edge into a pin becomes a
    // reference instead of a nested copy (the pin is the root).
    let mut drawn: HashSet<&ProcessName> = processes
        .iter()
        .filter(|p| p.pinned)
        .map(|p| &p.name)
        .collect();
    for process in processes.iter().filter(|p| p.pinned) {
        styled(&mut out, styles.pin, glyphs.pin);
        describe(&mut out, process, styles);
        out.push('\n');
        draw_deps(
            &mut out,
            &process.depends_on,
            &index,
            &mut drawn,
            &mut Vec::new(),
            styles,
        );
    }
    // Strays are roots too: a pin-less forest still reads as a
    // tree. Each draws its would-be closure (the default-pin preset's
    // edges — the summary already carries them); the drawn set makes a
    // stray that another stray's closure reached nest there instead of
    // re-rooting, and edges into anything drawn degrade to references.
    // The candidate list collects eagerly (the filter's borrow of
    // `drawn` can't span the mutation below); the re-check restores the
    // per-visit semantics — a stray drawn since collection is skipped.
    let strays: Vec<&ProcessSummary> = processes
        .iter()
        .filter(|p| !drawn.contains(&p.name))
        .collect();
    for process in strays {
        if drawn.contains(&process.name) {
            continue;
        }
        describe(&mut out, process, styles);
        // The hypothetical tail is one dim annotation; the bracketed
        // preset wears its own italic role (the template: the whole
        // bracketed form, the `preset ` prefix and the quotes retired).
        styled(&mut out, styles.tree, " · unpinned · pin would use ");
        styled(
            &mut out,
            styles.preset,
            &format!("[{}]", process.default_pin_preset),
        );
        out.push('\n');
        draw_deps(
            &mut out,
            &process.depends_on,
            &index,
            &mut drawn,
            &mut Vec::new(),
            styles,
        );
    }
    out
}

/// The health digest: the five classes tallied over `State`, the
/// non-zero ones joined in class order — `2 healthy · 1 degraded`.
/// Counts only; the trees below name WHICH process is in each class.
/// The count stays plain; the class word takes its class's style.
fn health_digest(out: &mut String, processes: &[ProcessSummary], styles: &Styles) {
    let mut healthy = 0usize;
    let mut degraded = 0usize;
    let mut down = 0usize;
    let mut not_running = 0usize;
    let mut in_transit = 0usize;
    for process in processes {
        match &process.state {
            State::Alive => healthy += 1,
            State::Degraded(_) => degraded += 1,
            State::Crashed(_) | State::DepsFailed => down += 1,
            State::Idle | State::Banished => not_running += 1,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => in_transit += 1,
        }
    }
    let mut first = true;
    for (count, class, style) in [
        (healthy, "healthy", styles.alive),
        (degraded, "degraded", styles.degraded),
        (down, "down", styles.down),
        (not_running, "not running", styles.idle),
        (in_transit, "in transit", styles.transit),
    ] {
        if count > 0 {
            if !first {
                out.push_str(" · ");
            }
            first = false;
            out.push_str(&count.to_string());
            out.push(' ');
            styled(out, style, class);
        }
    }
}

/// The dependency edges under a drawn node: full subtrees for not-yet-
/// drawn deps, `↪` references for the rest. `prefixes` carries one
/// `is_last` bit per ancestor level for the continuation glyphs. The
/// box-drawing glyphs and the reference annotations are dim tree
/// glyphs; the referenced name stays a name (bold).
fn draw_deps<'a>(
    out: &mut String,
    deps: &'a [ProcessName],
    index: &Index<'a>,
    drawn: &mut HashSet<&'a ProcessName>,
    prefixes: &mut Vec<bool>,
    styles: &Styles,
) {
    for (position, dep) in deps.iter().enumerate() {
        let is_last = position + 1 == deps.len();
        for ancestor_last in prefixes.iter() {
            if *ancestor_last {
                out.push_str("   ");
            } else {
                styled(out, styles.tree, "│");
                out.push_str("  ");
            }
        }
        styled(out, styles.tree, if is_last { "└─" } else { "├─" });
        out.push(' ');
        let dep_process = index.get(dep);
        match dep_process {
            Some(dep_process) if !drawn.contains(dep) => {
                describe(out, dep_process, styles);
                out.push('\n');
                drawn.insert(dep);
                prefixes.push(is_last);
                draw_deps(out, &dep_process.depends_on, index, drawn, prefixes, styles);
                prefixes.pop();
            }
            Some(dep_process) => {
                let why = if dep_process.pinned {
                    "pinned root"
                } else {
                    "already drawn"
                };
                styled(out, styles.tree, "↪");
                out.push(' ');
                styled(out, styles.name, dep.as_str());
                styled(out, styles.tree, &format!(" ({why})"));
                out.push('\n');
            }
            None => {
                styled(out, styles.tree, "↪");
                out.push(' ');
                styled(out, styles.name, dep.as_str());
                styled(out, styles.tree, " (unknown process)");
                out.push('\n');
            }
        }
    }
}

/// One process's story line: glyph, name, state, and the live facts that
/// apply (`pid`/`up` only while alive, the attempt counter once restarts
/// happened, the selected preset when one is). The GLYPH and the WORD
/// share the state's class color (`for_state`: green success, yellow
/// warning, red failure — the crashed law: a colored mark always means
/// what its word says); names bold, facts dim, presets italic;
/// separators plain.
fn describe(out: &mut String, process: &ProcessSummary, styles: &Styles) {
    // The glyph string carries its own trailing blank (the static
    // set's spacing law), so the styled span covers glyph and blank
    // in one write.
    styled(
        out,
        styles.for_state(process.state.clone()),
        crate::cli::glyphs::state_glyph(&process.state),
    );
    styled(out, styles.name, process.name.as_str());
    out.push_str(" · ");
    styled(
        out,
        styles.for_state(process.state.clone()),
        &state_text(process.state.clone()),
    );
    if let Some(pid) = process.pid {
        out.push_str(" · ");
        styled(out, styles.fact, &format!("pid {pid}"));
    }
    if let Some(ms) = process.uptime_ms {
        out.push_str(" · ");
        styled(out, styles.fact, &format!("up {}", humanize_uptime(ms)));
    }
    if process.restarts > 0 {
        out.push_str(" · ");
        styled(
            out,
            styles.fact,
            &format!("attempt #{}", process.restarts + 1),
        );
    }
    if let Some(preset) = &process.active_preset {
        out.push_str(" · ");
        styled(out, styles.preset, &format!("[{preset}]"));
    }
    // The health fact: the row suffixes only the news (pending or
    // failed) — none and healthy are the quiet defaults. The same
    // rule the TUI strip speaks ([`Health::as_fact`]).
    if let Some(word) = process.health.as_fact() {
        out.push_str(" · ");
        styled(out, styles.fact, word);
    }
}

/// The state's words; a crash names its cause (`CrashReason`).
/// Shared vocabulary — the monitor's live strip, the dashboard table,
/// the TUI tree rows, and the progress rows speak the same words as
/// the status tree, never their own dialect. The degraded faces speak
/// the table's terse words (`DegradedReason::as_text` IS the state
/// phrase); the crash's words themselves live ON
/// [`crate::entity::CrashReason`] (`as_text`) so the death banner
/// speaks them too.
pub(crate) fn state_text(state: State) -> String {
    match state {
        State::Idle => String::from("idle"),
        State::Summoning => String::from("summoning"),
        State::Rising => String::from("rising"),
        State::Alive => String::from("alive"),
        State::Degraded(reason) => reason.as_text(),
        State::Crashed(reason) => format!("crashed — {}", reason.as_text()),
        State::DepsFailed => String::from("deps-failed"),
        State::RetryingDeps => String::from("retrying-deps"),
        State::Restarting => String::from("restarting"),
        State::SwappingPreset(_) => String::from("swapping-preset"),
        State::Banished => String::from("stopped"),
        State::Dying => String::from("stopping"),
    }
}

/// Uptime, compactly: the largest unit that fits, plus a remainder once
/// the hours are big enough to matter (`59s`, `5m`, `3h 12m`, `2d 4h`).
/// Duration formatting only — the calendar math stays in jiff. Shared
/// vocabulary with the monitor's live-state strip.
pub(crate) fn humanize_uptime(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m");
    }
    let hours = secs / 3600;
    if hours < 24 {
        return format!("{hours}h {}m", mins % 60);
    }
    format!("{}d {}h", secs / 86_400, hours % 24)
}

/// The wake hint the humanized form implies: the smallest delay after
/// which `humanize_uptime(ms)` is guaranteed to spell differently. The
/// format's own granularity decides — every second below the minute,
/// every minute below the day (the hour form carries a minute
/// remainder: `3h 12m` ticks per minute, not per hour), and every hour
/// beyond it (`2d 4h`). Shared vocabulary with the monitor's deferred
/// beat: the strip sleeps to this boundary instead of a
/// constant tick, because a string that cannot change needs no render.
pub(crate) fn next_uptime_step_ms(ms: u64) -> u64 {
    if ms < 60_000 {
        1000 - ms % 1000
    } else if ms < 86_400_000 {
        60_000 - ms % 60_000
    } else {
        3_600_000 - ms % 3_600_000
    }
}

/// Bytes, compactly: binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`),
/// one decimal once the units grow past bytes — the dashboard table's
/// telemetry vocabulary, shared with any future client surface that
/// carries the stats frame's byte counts.
pub(crate) fn humanize_bytes(bytes: u64) -> String {
    const KI: f64 = 1024.0;
    let value = bytes as f64;
    if value < KI {
        return format!("{bytes} B");
    }
    for (divisor, unit) in [
        (KI * KI * KI * KI, "TiB"),
        (KI * KI * KI, "GiB"),
        (KI * KI, "MiB"),
    ] {
        if value >= divisor {
            return format!("{:.1} {}", value / divisor, unit);
        }
    }
    format!("{:.1} KiB", value / KI)
}

/// The telemetry PAIR's face: two humanized byte counts joined by `/`,
/// their spaces dropped (`5.3MiB/1.2GiB`) — a pair column spends its
/// budget on digits, not on air. The single-value face
/// ([`humanize_bytes`]) keeps its space; only pairs compact.
pub(crate) fn humanize_pair(read: u64, written: u64) -> String {
    let compact = |bytes: u64| humanize_bytes(bytes).replace(' ', "");
    format!("{}/{}", compact(read), compact(written))
}

#[cfg(test)]
mod tests {
    use super::describe;
    use super::humanize_bytes;
    use super::humanize_pair;
    use super::humanize_uptime;
    use super::next_uptime_step_ms;
    use super::render;
    use super::state_text;

    use crate::cli::glyphs::Glyphs;
    use crate::cli::style::Styles;
    use crate::entity::DegradedReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;
    use crate::wire::ProcessesSnapshot;

    /// A summary with only the interesting fields set; everything else at
    /// its never-spawned default.
    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    fn snapshot(processes: Vec<ProcessSummary>) -> ProcessesSnapshot {
        ProcessesSnapshot { processes }
    }

    /// The health fact's row law: a checked attempt's pending (and,
    /// once continuous checks land, failed) suffixes the row in the
    /// fact style; none and healthy are the quiet defaults — no news,
    /// no cells. The same word the TUI strip speaks.
    #[test]
    fn the_byte_vocabulary_climbs_the_binary_ladder() {
        assert_eq!(humanize_bytes(0), "0 B");
        assert_eq!(humanize_bytes(512), "512 B");
        assert_eq!(humanize_bytes(1024), "1.0 KiB");
        assert_eq!(humanize_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(humanize_bytes(5 * 1024 * 1024 + 300_000), "5.3 MiB");
        assert_eq!(humanize_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
        assert_eq!(humanize_bytes(2u64 * 1024 * 1024 * 1024 * 1024), "2.0 TiB");
    }

    #[test]
    fn the_row_suffixes_the_health_fact_only_when_it_is_news() {
        let mut api = summary("api", State::Alive);
        api.pid = Some(4211);
        api.health = crate::entity::Health::Pending;
        let mut out = String::new();
        describe(&mut out, &api, &Styles::PLAIN);
        assert_eq!(out, "● api · alive · pid 4211 · pending", "{out:?}");

        // Healthy is the latch's good news — the row stays clean.
        api.health = crate::entity::Health::Healthy;
        let mut out = String::new();
        describe(&mut out, &api, &Styles::PLAIN);
        assert_eq!(out, "● api · alive · pid 4211", "{out:?}");

        // No check configured: nothing to say.
        api.health = crate::entity::Health::None;
        let mut out = String::new();
        describe(&mut out, &api, &Styles::PLAIN);
        assert_eq!(out, "● api · alive · pid 4211", "{out:?}");
    }

    #[test]
    fn the_forest_renders_roots_deps_and_strays() {
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.pid = Some(4211);
        api.uptime_ms = Some(302_000);
        api.restarts = 2;
        api.active_preset = Some(PresetName::new("production"));
        api.default_pin_preset = PresetName::new("production");
        api.depends_on = vec![ProcessName::new("postgres")];

        let mut postgres = summary("postgres", State::Alive);
        postgres.pid = Some(99);
        postgres.uptime_ms = Some(299_000);

        let redis = summary("redis", State::Idle);

        let tree = render(
            &snapshot(vec![api, postgres, redis]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "3 processes — 2 healthy · 1 not running\n\
             \n\
             \u{f08d} ● api · alive · pid 4211 · up 5m · attempt #3 · [production]\n\
             └─ ● postgres · alive · pid 99 · up 4m\n\
             ◌ redis · idle · unpinned · pin would use [default]\n"
        );
    }

    #[test]
    fn the_ascii_theme_swaps_every_glyph() {
        // The same forest through the ASCII column — one swap point, the
        // whole palette: pin root, alive/idle states, a stray's tree.
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.pid = Some(4211);
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Idle);
        let ghost = summary(
            "ghost",
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        );
        let pending = summary("pending", State::Summoning);
        let stopping = summary("stopping", State::Dying);
        let resting = summary("resting", State::Banished);
        let rising = summary("rising", State::Rising);

        let tree = render(
            &snapshot(vec![
                api, postgres, ghost, pending, stopping, resting, rising,
            ]),
            &Glyphs::ASCII,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "7 processes — 1 healthy · 1 down · 2 not running · 3 in transit\n\
             \n\
             * ● api · alive · pid 4211\n\
             └─ ◌ postgres · idle\n\
             ◉ ghost · crashed — exited (code 7) · unpinned · pin would use [default]\n\
             ○ pending · summoning · unpinned · pin would use [default]\n\
             ○ stopping · stopping · unpinned · pin would use [default]\n\
             ○ resting · stopped · unpinned · pin would use [default]\n\
             ○ rising · rising · unpinned · pin would use [default]\n"
        );
    }

    #[test]
    fn a_pinned_dep_is_its_own_root_never_a_nested_copy() {
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.depends_on = vec![ProcessName::new("postgres")];
        let mut postgres = summary("postgres", State::Alive);
        postgres.pinned = true;

        // Snapshot order api-first: api's edge references the root that
        // the second pass draws — one instantiation, two roots.
        let tree = render(
            &snapshot(vec![api, postgres]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "2 processes — 2 healthy\n\
             \n\
             \u{f08d} ● api · alive\n\
             └─ ↪ postgres (pinned root)\n\
             \u{f08d} ● postgres · alive\n"
        );
    }

    #[test]
    fn a_shared_dep_renders_once_then_as_a_reference() {
        let mut first = summary("first", State::Alive);
        first.pinned = true;
        first.depends_on = vec![ProcessName::new("cache")];
        let mut second = summary("second", State::Alive);
        second.pinned = true;
        second.depends_on = vec![ProcessName::new("cache")];
        let cache = summary("cache", State::Alive);

        let tree = render(
            &snapshot(vec![first, second, cache]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "3 processes — 3 healthy\n\
             \n\
             \u{f08d} ● first · alive\n\
             └─ ● cache · alive\n\
             \u{f08d} ● second · alive\n\
             └─ ↪ cache (already drawn)\n"
        );
    }

    #[test]
    fn a_cycle_terminates_as_references() {
        let mut alpha = summary("alpha", State::Idle);
        alpha.pinned = true;
        alpha.depends_on = vec![ProcessName::new("beta")];
        let mut beta = summary("beta", State::Idle);
        beta.depends_on = vec![ProcessName::new("alpha")];

        let tree = render(&snapshot(vec![alpha, beta]), &Glyphs::NERD, &Styles::PLAIN);
        assert_eq!(
            tree,
            "2 processes — 2 not running\n\
             \n\
             \u{f08d} ◌ alpha · idle\n\
             └─ ◌ beta · idle\n\
             \u{20}\u{20}\u{20}└─ ↪ alpha (pinned root)\n"
        );
    }

    /// THE ONE VOCABULARY (item 56): the degraded state's words are the
    /// table's terse phrases, everywhere — `state_text` speaks exactly
    /// `degraded health` / `degraded deps`, and the crash keeps its own
    /// cause words (`crashed — exited (code 7)`): only the degraded
    /// lines changed, the crash dialect untouched.
    #[test]
    fn the_degraded_faces_speak_the_tables_terse_words() {
        assert_eq!(
            state_text(State::Degraded(DegradedReason::Check)),
            "degraded health",
            "the check face: the table's word, no em-dash cause"
        );
        assert_eq!(
            state_text(State::Degraded(DegradedReason::Dependency)),
            "degraded deps",
            "the dependency face: the table's word, no em-dash cause"
        );
        assert_eq!(
            state_text(State::Crashed(crate::entity::CrashReason::Exited(Some(7)))),
            "crashed — exited (code 7)",
            "the crash dialect keeps its cause words"
        );
    }

    /// THE BRACKET TEMPLATE (item 57): every preset mention renders
    /// `[<name>]` — the row's fact, the stray's hypothetical tail —
    /// and the `preset ` prefix retires from the tree entirely, the
    /// word itself no longer appearing anywhere in a render (the
    /// quotes retired with it).
    #[test]
    fn the_preset_mentions_speak_the_bracket_template() {
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.pid = Some(4211);
        api.active_preset = Some(PresetName::new("production"));
        let lonely = summary("lonely", State::Idle);

        let tree = render(&snapshot(vec![api, lonely]), &Glyphs::ASCII, &Styles::PLAIN);
        assert!(
            tree.contains("· [production]"),
            "the row's fact wears brackets: {tree}"
        );
        assert!(
            tree.contains("pin would use [default]"),
            "the stray's tail wears brackets: {tree}"
        );
        assert!(
            !tree.contains("preset"),
            "the prefix dialect is gone — the word itself retired: {tree}"
        );
        assert!(
            !tree.contains('"'),
            "the quotes retired with the prefix: {tree}"
        );
    }

    #[test]
    fn crashes_and_strays_tell_their_story() {
        let mut ghost = summary(
            "ghost",
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        );
        ghost.restarts = 1;
        let anchor = summary(
            "anchor",
            State::Degraded(crate::entity::DegradedReason::Dependency),
        );
        let resting = summary("resting", State::Banished);

        let tree = render(
            &snapshot(vec![ghost, anchor, resting]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        // THE DEGRADED MARK SAYS WHY: the dependency cause wears the
        // em-dash face on the tree — a live mark, the LIVE glyph, in
        // the degraded class (not the corpse's `down`).
        assert_eq!(
            tree,
            "3 processes — 1 degraded · 1 down · 1 not running\n\
             \n\
             ◉ ghost · crashed — exited (code 7) · attempt #2 · unpinned · pin would use [default]\n\
             ● anchor · degraded deps · unpinned · pin would use [default]\n\
             ○ resting · stopped · unpinned · pin would use [default]\n"
        );
    }

    #[test]
    fn a_stray_grows_its_dependency_tree() {
        // Zero pins, still a tree: the stray root's would-be closure (the
        // default-pin preset's edges) nests beneath it.
        let mut api = summary("api", State::Alive);
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Idle);

        let tree = render(
            &snapshot(vec![api, postgres]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "2 processes — 1 healthy · 1 not running\n\
             \n\
             ● api · alive · unpinned · pin would use [default]\n\
             └─ ◌ postgres · idle\n"
        );
    }

    #[test]
    fn a_stray_edge_into_a_pinned_root_is_a_reference() {
        let mut web = summary("web", State::Alive);
        web.pinned = true;
        web.depends_on = vec![ProcessName::new("cache")];
        let mut api = summary("api", State::Alive);
        api.depends_on = vec![ProcessName::new("cache")];
        let cache = summary("cache", State::Alive);

        let tree = render(
            &snapshot(vec![web, api, cache]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "3 processes — 3 healthy\n\
             \n\
             \u{f08d} ● web · alive\n\
             └─ ● cache · alive\n\
             ● api · alive · unpinned · pin would use [default]\n\
             └─ ↪ cache (already drawn)\n"
        );
    }

    #[test]
    fn a_stray_nested_in_a_stray_is_not_re_rooted() {
        // api's closure draws postgres, whose closure draws redis; api's
        // second edge meets redis already drawn and degrades to a
        // reference — one instantiation per name.
        let mut api = summary("api", State::Alive);
        api.depends_on = vec![ProcessName::new("postgres"), ProcessName::new("redis")];
        let mut postgres = summary("postgres", State::Idle);
        postgres.depends_on = vec![ProcessName::new("redis")];
        let redis = summary("redis", State::Idle);

        let tree = render(
            &snapshot(vec![api, postgres, redis]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "3 processes — 1 healthy · 2 not running\n\
             \n\
             ● api · alive · unpinned · pin would use [default]\n\
             ├─ ◌ postgres · idle\n\
             │  └─ ◌ redis · idle\n\
             └─ ↪ redis (already drawn)\n"
        );
    }

    #[test]
    fn the_digest_counts_every_health_class() {
        let up = summary("up", State::Alive);
        let unwell = summary("unwell", State::Degraded(DegradedReason::Check));
        let ghost = summary(
            "ghost",
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        );
        let resting = summary("resting", State::Banished);
        let pending = summary("pending", State::Summoning);

        let tree = render(
            &snapshot(vec![up, unwell, ghost, resting, pending]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "5 processes — 1 healthy · 1 degraded · 1 down · 1 not running · 1 in transit\n\
             \n\
             ● up · alive · unpinned · pin would use [default]\n\
             ● unwell · degraded health · unpinned · pin would use [default]\n\
             ◉ ghost · crashed — exited (code 7) · unpinned · pin would use [default]\n\
             ○ resting · stopped · unpinned · pin would use [default]\n\
             ○ pending · summoning · unpinned · pin would use [default]\n"
        );
    }

    #[test]
    fn one_process_reads_singular() {
        let tree = render(
            &snapshot(vec![summary("lone", State::Alive)]),
            &Glyphs::NERD,
            &Styles::PLAIN,
        );
        assert_eq!(
            tree,
            "1 process — 1 healthy\n\
             \n\
             ● lone · alive · unpinned · pin would use [default]\n"
        );
    }

    #[test]
    fn the_empty_grimoire_is_one_line() {
        let tree = render(&snapshot(Vec::new()), &Glyphs::NERD, &Styles::PLAIN);
        assert_eq!(tree, "No processes configured.\n");
    }

    #[test]
    fn an_unknown_dep_degrades_to_a_reference() {
        let mut lone = summary("lone", State::Alive);
        lone.pinned = true;
        lone.depends_on = vec![ProcessName::new("phantom")];

        let tree = render(&snapshot(vec![lone]), &Glyphs::NERD, &Styles::PLAIN);
        assert!(tree.contains("↪ phantom (unknown process)"), "{tree}");
    }

    #[test]
    fn uptime_formats_progressively() {
        assert_eq!(humanize_uptime(0), "0s");
        assert_eq!(humanize_uptime(59_999), "59s");
        assert_eq!(humanize_uptime(60_000), "1m");
        assert_eq!(humanize_uptime(3_599_999), "59m");
        assert_eq!(humanize_uptime(3_600_000), "1h 0m");
        assert_eq!(humanize_uptime(3_600_000 * 3 + 720_000), "3h 12m");
        assert_eq!(humanize_uptime(86_400_000), "1d 0h");
        assert_eq!(humanize_uptime(86_400_000 * 2 + 86_400_000 / 2), "2d 12h");
    }

    /// The deferred beat's law, at the unit level: the step lands
    /// EXACTLY on the next spelling change — `humanize` differs at
    /// `ms + step` and at no moment between. Sampled across every
    /// regime and every regime boundary (second → minute → hour → day).
    #[test]
    fn the_uptime_step_is_exactly_the_next_humanize_change() {
        let samples = [
            0,
            999,
            15_400,
            59_999,
            60_000,
            95_000,
            119_999,
            3_599_999,
            3_600_000,
            3_600_000 * 3 + 720_000,
            86_399_999,
            86_400_000,
            86_400_000 + 1,
            86_400_000 * 2 + 1_800_000,
        ];
        for ms in samples {
            let step = next_uptime_step_ms(ms);
            assert!(step >= 1, "the step never lands on its own instant: {ms}");
            assert_ne!(
                humanize_uptime(ms + step),
                humanize_uptime(ms),
                "the step must cross the change: {ms}"
            );
            for skip in 1..step {
                assert_eq!(
                    humanize_uptime(ms + skip),
                    humanize_uptime(ms),
                    "nothing may change before the step: {ms}+{skip}"
                );
            }
        }
    }

    #[test]
    fn the_styled_tree_carries_the_role_codes() {
        // The styled table's composition, in exact bytes: header count
        // bold with class-colored digest words, bold names, state words
        // in their class's color (green success / dim idle / red
        // failure), the icons in their own pictogram colors (heart red,
        // moon purple, skull dim — detached from the words), dim facts,
        // italic presets, dim tree glyphs and hypothetical tails (the
        // preset name inside keeps its italic role).
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.pid = Some(4211);
        api.uptime_ms = Some(302_000);
        api.restarts = 2;
        api.active_preset = Some(PresetName::new("production"));
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Idle);
        let ghost = summary(
            "ghost",
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        );

        let tree = render(
            &snapshot(vec![api, postgres, ghost]),
            &Glyphs::ASCII,
            &Styles::STYLED,
        );
        assert_eq!(
            tree,
            "\u{1b}[1m3\u{1b}[0m processes — 1 \u{1b}[32mhealthy\u{1b}[0m · 1 \u{1b}[31mdown\u{1b}[0m · 1 \u{1b}[2mnot running\u{1b}[0m\n\
             \n\
             \u{1b}[34m* \u{1b}[0m\u{1b}[32m● \u{1b}[0m\u{1b}[1mapi\u{1b}[0m · \u{1b}[32malive\u{1b}[0m · \u{1b}[2mpid 4211\u{1b}[0m · \u{1b}[2mup 5m\u{1b}[0m · \u{1b}[2mattempt #3\u{1b}[0m · \u{1b}[3m[production]\u{1b}[0m\n\
             \u{1b}[2m└─\u{1b}[0m \u{1b}[2m◌ \u{1b}[0m\u{1b}[1mpostgres\u{1b}[0m · \u{1b}[2midle\u{1b}[0m\n\
             \u{1b}[31m◉ \u{1b}[0m\u{1b}[1mghost\u{1b}[0m · \u{1b}[31mcrashed — exited (code 7)\u{1b}[0m\u{1b}[2m · unpinned · pin would use \u{1b}[0m\u{1b}[3m[default]\u{1b}[0m\n"
        );
    }

    #[test]
    fn references_take_the_tree_and_name_roles() {
        // A reference line: the ↪ glyph and its annotation dim, the
        // referenced name still bold — one instantiation per name, now
        // with codes.
        let mut web = summary("web", State::Alive);
        web.pinned = true;
        web.depends_on = vec![ProcessName::new("cache")];
        let mut api = summary("api", State::Alive);
        api.pinned = true;
        api.depends_on = vec![ProcessName::new("cache")];
        let cache = summary("cache", State::Alive);

        let tree = render(
            &snapshot(vec![web, api, cache]),
            &Glyphs::ASCII,
            &Styles::STYLED,
        );
        assert_eq!(
            tree,
            "\u{1b}[1m3\u{1b}[0m processes — 3 \u{1b}[32mhealthy\u{1b}[0m\n\
             \n\
             \u{1b}[34m* \u{1b}[0m\u{1b}[32m● \u{1b}[0m\u{1b}[1mweb\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
             \u{1b}[2m└─\u{1b}[0m \u{1b}[32m● \u{1b}[0m\u{1b}[1mcache\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
             \u{1b}[34m* \u{1b}[0m\u{1b}[32m● \u{1b}[0m\u{1b}[1mapi\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
             \u{1b}[2m└─\u{1b}[0m \u{1b}[2m↪\u{1b}[0m \u{1b}[1mcache\u{1b}[0m\u{1b}[2m (already drawn)\u{1b}[0m\n"
        );
    }

    /// THE PAIR COMPACTS: two humanized counts joined by `/`, their
    /// spaces dropped — a pair column spends its budget on digits,
    /// not on air. The single-value face keeps its space.
    #[test]
    fn the_pair_compacts_two_counts_into_one_slash_joined_face() {
        assert_eq!(humanize_pair(0, 0), "0B/0B");
        assert_eq!(
            humanize_pair(5 * 1024 * 1024 + 300_000, 0),
            "5.3MiB/0B",
            "the space drops from each side"
        );
        assert_eq!(
            humanize_pair(1024 * 1024, 3 * 1024 * 1024 + 200_000),
            "1.0MiB/3.2MiB"
        );
    }
}
