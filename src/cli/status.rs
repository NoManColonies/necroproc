//! `status` — the forest tree view (§12): the pin tree with states, from
//! the `GET /processes` snapshot alone (clients never read the YAML). The
//! renderer is pure — snapshot in, themed text out — so the tree's shape
//! laws are unit-tested here and the verb stays a fetch + print.
//!
//! Shape laws (§6/§8 forest semantics + 13.1's health digest):
//! - the header is ONE line: the count and the health digest —
//!   `3 processes — 2 healthy · 1 down` — over the four classes
//!   (healthy = `Alive`; down = `Crashed`; not running = `Idle`+
//!   `Banished`; in transit = `Summoning`+`Rising`+`Dying`), non-zero
//!   classes only, in that order;
//! - every PINNED process is a top-level root (📌), drawn in snapshot
//!   (config) order, exactly once;
//! - a root's `depends_on` closure nests beneath it; unpinned deps that
//!   nobody drew yet render as full subtrees, so the pin's plan is
//!   visible (idle deps included — they are what the gate waits on);
//! - an edge into an ALREADY-drawn process (a pinned root, a shared dep,
//!   or — defensively — a cycle validation would never allow) renders as
//!   a `↪` reference: one instantiation per name, never duplicated;
//! - unpinned strays stand as full roots too — their `depends_on`
//!   closure (what a pin WOULD raise) nests beneath them — with the
//!   explicit `unpinned` word and what a pin would choose (their
//!   `default_pin_preset`). A stray that another stray's closure already
//!   drew nests there instead of re-rooting; `status` itself stays
//!   exit-0 whatever the digest says.

use std::collections::HashMap;
use std::collections::HashSet;

use crate::entity::CrashReason;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;

/// Snapshot index for the tree walk.
type Index<'a> = HashMap<&'a ProcessName, &'a ProcessSummary>;

/// Render the snapshot as the forest tree (§12 flavor). Ends with a
/// newline; never panics on shapes validation would reject (unknown or
/// cyclic deps degrade to `↪` references).
pub fn render(snapshot: &ProcessesSnapshot) -> String {
    let processes = &snapshot.processes;
    if processes.is_empty() {
        return String::from("The crypt lies empty — no spirits inscribed.\n");
    }
    let count = processes.len();
    let mut out = format!(
        "{count} process{} — {}\n\n",
        if count == 1 { "" } else { "es" },
        health_digest(processes),
    );

    let index: Index<'_> = processes.iter().map(|p| (&p.name, p)).collect();
    // Pinned names are marked BEFORE any drawing: every pin lands at root
    // level exactly once, and every dep edge into a pin becomes a
    // reference instead of a nested copy (§8 — the pin is the root).
    let mut drawn: HashSet<&ProcessName> = processes
        .iter()
        .filter(|p| p.pinned)
        .map(|p| &p.name)
        .collect();
    for process in processes.iter().filter(|p| p.pinned) {
        out.push_str("📌 ");
        out.push_str(&describe(process));
        out.push('\n');
        draw_deps(
            &mut out,
            &process.depends_on,
            &index,
            &mut drawn,
            &mut Vec::new(),
        );
    }
    // Strays are roots too (13.1): a pin-less forest still reads as a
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
        out.push_str(&describe(process));
        out.push_str(" · unpinned · a pin would choose ");
        out.push_str(process.default_pin_preset.as_str());
        out.push('\n');
        draw_deps(
            &mut out,
            &process.depends_on,
            &index,
            &mut drawn,
            &mut Vec::new(),
        );
    }
    out
}

/// The health digest (13.1): the four classes tallied over `State`, the
/// non-zero ones joined in class order — `2 healthy · 1 down`. Counts
/// only; the trees below name WHICH process is in each class.
fn health_digest(processes: &[ProcessSummary]) -> String {
    let mut healthy = 0usize;
    let mut down = 0usize;
    let mut not_running = 0usize;
    let mut in_transit = 0usize;
    for process in processes {
        match process.state {
            State::Alive => healthy += 1,
            State::Crashed(_) => down += 1,
            State::Idle | State::Banished => not_running += 1,
            State::Summoning | State::Rising | State::Dying => in_transit += 1,
        }
    }
    let mut digest = String::new();
    for (count, class) in [
        (healthy, "healthy"),
        (down, "down"),
        (not_running, "not running"),
        (in_transit, "in transit"),
    ] {
        if count > 0 {
            if !digest.is_empty() {
                digest.push_str(" · ");
            }
            digest.push_str(&format!("{count} {class}"));
        }
    }
    digest
}

/// The dependency edges under a drawn node: full subtrees for not-yet-
/// drawn deps, `↪` references for the rest. `prefixes` carries one
/// `is_last` bit per ancestor level for the continuation glyphs.
fn draw_deps<'a>(
    out: &mut String,
    deps: &'a [ProcessName],
    index: &Index<'a>,
    drawn: &mut HashSet<&'a ProcessName>,
    prefixes: &mut Vec<bool>,
) {
    for (position, dep) in deps.iter().enumerate() {
        let is_last = position + 1 == deps.len();
        for ancestor_last in prefixes.iter() {
            out.push_str(if *ancestor_last { "   " } else { "│  " });
        }
        out.push_str(if is_last { "└─ " } else { "├─ " });
        let dep_process = index.get(dep);
        match dep_process {
            Some(dep_process) if !drawn.contains(dep) => {
                out.push_str(&describe(dep_process));
                out.push('\n');
                drawn.insert(dep);
                prefixes.push(is_last);
                draw_deps(out, &dep_process.depends_on, index, drawn, prefixes);
                prefixes.pop();
            }
            Some(dep_process) => {
                let why = if dep_process.pinned {
                    "pinned root"
                } else {
                    "already drawn"
                };
                out.push_str(&format!("↪ {} ({why})\n", dep.as_str()));
            }
            None => out.push_str(&format!("↪ {} (not in the grimoire?)\n", dep.as_str())),
        }
    }
}

/// One process's story line: icon, name, state, and the live facts that
/// apply (`pid`/`up` only while alive, the attempt counter once restarts
/// happened, the selected preset when one is).
fn describe(process: &ProcessSummary) -> String {
    let mut line = String::new();
    line.push_str(icon(process.state));
    line.push(' ');
    line.push_str(process.name.as_str());
    line.push_str(" · ");
    line.push_str(&state_text(process.state));
    if let Some(pid) = process.pid {
        line.push_str(&format!(" · pid {pid}"));
    }
    if let Some(ms) = process.uptime_ms {
        line.push_str(" · up ");
        line.push_str(&humanize_uptime(ms));
    }
    if process.restarts > 0 {
        line.push_str(&format!(" · attempt #{}", process.restarts + 1));
    }
    if let Some(preset) = &process.active_preset {
        line.push_str(" · ");
        line.push_str(preset.as_str());
    }
    line
}

/// The state's sigil (§12 flavor: 🪦 rises, ⚰️ laid to rest, 💀 crashed).
fn icon(state: State) -> &'static str {
    match state {
        State::Idle => "🕯️",
        State::Summoning => "🧙",
        State::Rising => "⚡",
        State::Alive => "🪦",
        State::Crashed(_) => "💀",
        State::Banished => "⚰️",
        State::Dying => "⏳",
    }
}

/// The state's words; a crash names its cause (§7's `CrashReason`).
fn state_text(state: State) -> String {
    match state {
        State::Idle => String::from("idle"),
        State::Summoning => String::from("summoning"),
        State::Rising => String::from("rising"),
        State::Alive => String::from("alive"),
        State::Crashed(reason) => format!("crashed — {}", crash_text(reason)),
        State::Banished => String::from("banished"),
        State::Dying => String::from("laying to rest"),
    }
}

fn crash_text(reason: CrashReason) -> String {
    match reason {
        CrashReason::LostDependency => String::from("lost its anchor — a dependency died"),
        CrashReason::RestartFailed => String::from("its revival failed"),
        CrashReason::SpawnFailed => String::from("the summoning failed"),
        CrashReason::Exited(Some(code)) => format!("departed on its own (exit {code})"),
        CrashReason::Exited(None) => String::from("departed on its own (slain by a signal)"),
    }
}

/// Uptime, compactly: the largest unit that fits, plus a remainder once
/// the hours are big enough to matter (`59s`, `5m`, `3h 12m`, `2d 4h`).
/// Duration formatting only — the calendar math stays in jiff.
fn humanize_uptime(ms: u64) -> String {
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

#[cfg(test)]
mod tests {
    use super::humanize_uptime;
    use super::render;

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
            pid: None,
            uptime_ms: None,
            restarts: 0,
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

        let tree = render(&snapshot(vec![api, postgres, redis]));
        assert_eq!(
            tree,
            "3 processes — 2 healthy · 1 not running\n\
             \n\
             📌 🪦 api · alive · pid 4211 · up 5m · attempt #3 · production\n\
             └─ 🪦 postgres · alive · pid 99 · up 4m\n\
             🕯️ redis · idle · unpinned · a pin would choose default\n"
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
        let tree = render(&snapshot(vec![api, postgres]));
        assert_eq!(
            tree,
            "2 processes — 2 healthy\n\
             \n\
             📌 🪦 api · alive\n\
             └─ ↪ postgres (pinned root)\n\
             📌 🪦 postgres · alive\n"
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

        let tree = render(&snapshot(vec![first, second, cache]));
        assert_eq!(
            tree,
            "3 processes — 3 healthy\n\
             \n\
             📌 🪦 first · alive\n\
             └─ 🪦 cache · alive\n\
             📌 🪦 second · alive\n\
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

        let tree = render(&snapshot(vec![alpha, beta]));
        assert_eq!(
            tree,
            "2 processes — 2 not running\n\
             \n\
             📌 🕯️ alpha · idle\n\
             └─ 🕯️ beta · idle\n\
             \u{20}\u{20}\u{20}└─ ↪ alpha (pinned root)\n"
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
            State::Crashed(crate::entity::CrashReason::LostDependency),
        );
        let resting = summary("resting", State::Banished);

        let tree = render(&snapshot(vec![ghost, anchor, resting]));
        assert_eq!(
            tree,
            "3 processes — 2 down · 1 not running\n\
             \n\
             💀 ghost · crashed — departed on its own (exit 7) · attempt #2 · unpinned · a pin would choose default\n\
             💀 anchor · crashed — lost its anchor — a dependency died · unpinned · a pin would choose default\n\
             ⚰️ resting · banished · unpinned · a pin would choose default\n"
        );
    }

    #[test]
    fn a_stray_grows_its_dependency_tree() {
        // Zero pins, still a tree: the stray root's would-be closure (the
        // default-pin preset's edges) nests beneath it.
        let mut api = summary("api", State::Alive);
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Idle);

        let tree = render(&snapshot(vec![api, postgres]));
        assert_eq!(
            tree,
            "2 processes — 1 healthy · 1 not running\n\
             \n\
             🪦 api · alive · unpinned · a pin would choose default\n\
             └─ 🕯️ postgres · idle\n"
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

        let tree = render(&snapshot(vec![web, api, cache]));
        assert_eq!(
            tree,
            "3 processes — 3 healthy\n\
             \n\
             📌 🪦 web · alive\n\
             └─ 🪦 cache · alive\n\
             🪦 api · alive · unpinned · a pin would choose default\n\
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

        let tree = render(&snapshot(vec![api, postgres, redis]));
        assert_eq!(
            tree,
            "3 processes — 1 healthy · 2 not running\n\
             \n\
             🪦 api · alive · unpinned · a pin would choose default\n\
             ├─ 🕯️ postgres · idle\n\
             │  └─ 🕯️ redis · idle\n\
             └─ ↪ redis (already drawn)\n"
        );
    }

    #[test]
    fn the_digest_counts_every_health_class() {
        let up = summary("up", State::Alive);
        let ghost = summary(
            "ghost",
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        );
        let resting = summary("resting", State::Banished);
        let pending = summary("pending", State::Summoning);

        let tree = render(&snapshot(vec![up, ghost, resting, pending]));
        assert_eq!(
            tree,
            "4 processes — 1 healthy · 1 down · 1 not running · 1 in transit\n\
             \n\
             🪦 up · alive · unpinned · a pin would choose default\n\
             💀 ghost · crashed — departed on its own (exit 7) · unpinned · a pin would choose default\n\
             ⚰️ resting · banished · unpinned · a pin would choose default\n\
             🧙 pending · summoning · unpinned · a pin would choose default\n"
        );
    }

    #[test]
    fn one_process_reads_singular() {
        let tree = render(&snapshot(vec![summary("lone", State::Alive)]));
        assert_eq!(
            tree,
            "1 process — 1 healthy\n\
             \n\
             🪦 lone · alive · unpinned · a pin would choose default\n"
        );
    }

    #[test]
    fn the_empty_grimoire_is_one_line() {
        let tree = render(&snapshot(Vec::new()));
        assert_eq!(tree, "The crypt lies empty — no spirits inscribed.\n");
    }

    #[test]
    fn an_unknown_dep_degrades_to_a_reference() {
        let mut lone = summary("lone", State::Alive);
        lone.pinned = true;
        lone.depends_on = vec![ProcessName::new("phantom")];

        let tree = render(&snapshot(vec![lone]));
        assert!(tree.contains("↪ phantom (not in the grimoire?)"), "{tree}");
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
}
