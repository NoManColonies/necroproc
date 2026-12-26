//! The status face's pins, byte-exact per shape: the header digest,
//! the forest walk (pinned roots, strays, the preset rows with their
//! `· selected`/`· default` markers, every preset's own deps), the
//! stop-at-name law (marked references),
//! the loosened promotion law (shared content-ful deps rise
//! behind the dim separator; shared bare leaves stay nested), the
//! unknown-process tail, the marker roles in styled bytes, and the
//! shared vocabulary (`state_text`, the humanize family) — pure
//! functions, plain bytes.

use super::Row;
use super::describe;
use super::humanize_bytes;
use super::humanize_pair;
use super::humanize_uptime;
use super::next_uptime_step_ms;
use super::render;
use super::render_focused;
use super::state_text;

mod cyclic;
mod deferred;

use crate::cli::glyphs::Glyphs;
use crate::cli::style::Styles;
use crate::entity::DegradedReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::PresetSummary;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;

/// A summary with only the interesting fields set; everything else at
/// its never-spawned default. The IMPLICIT-DEFAULT shape: no explicit
/// presets (the launcher shorthand speaks at top level).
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
        presets: Vec::new(),
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

/// One explicit preset row's payload: the name and the edges a raise
/// on it would gate on.
fn preset(name: &str, deps: &[&str]) -> PresetSummary {
    PresetSummary {
        name: PresetName::new(name),
        depends_on: deps.iter().map(|dep| ProcessName::new(*dep)).collect(),
        deferred: false,
    }
}

fn snapshot(processes: Vec<ProcessSummary>) -> ProcessesSnapshot {
    ProcessesSnapshot {
        naming: Default::default(),
        processes,
    }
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
    describe(&mut out, &api, &Styles::PLAIN, Row::Nested);
    assert_eq!(out, "● api · alive · pid 4211 · pending", "{out:?}");

    // Healthy is the latch's good news — the row stays clean.
    api.health = crate::entity::Health::Healthy;
    let mut out = String::new();
    describe(&mut out, &api, &Styles::PLAIN, Row::Nested);
    assert_eq!(out, "● api · alive · pid 4211", "{out:?}");

    // No check configured: nothing to say.
    api.health = crate::entity::Health::None;
    let mut out = String::new();
    describe(&mut out, &api, &Styles::PLAIN, Row::Nested);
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
    api.presets = vec![preset("production", &["postgres"])];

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
         \u{f08d} ● api · alive · pid 4211 · up 5m · attempt #3\n\
         └─ [production] · selected · default\n\
         \x20  └─ ● postgres · alive · pid 99 · up 4m\n\
         ◌ redis · idle · unpinned\n"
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
         ◉ ghost · crashed — exited (code 7) · unpinned\n\
         ○ pending · summoning · unpinned\n\
         ○ stopping · stopping · unpinned\n\
         ○ resting · stopped · unpinned\n\
         ○ rising · rising · unpinned\n"
    );
}

#[test]
fn a_pinned_dep_is_its_own_root_never_a_nested_copy() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.depends_on = vec![ProcessName::new("postgres")];
    let mut postgres = summary("postgres", State::Alive);
    postgres.pinned = true;

    // Snapshot order api-first: api's edge meets the root the second
    // pass draws — the edge stays a bare one-liner, two roots total.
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
         └─ ● postgres ↩ · alive\n\
         \u{f08d} ● postgres · alive\n"
    );
}

/// THE SHARED LEAF: a dep named by two roots with no content of its
/// own never promotes — it nests under each referent as the bare
/// one-liner, behind no separator.
#[test]
fn a_shared_leaf_stays_nested_everywhere() {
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
         └─ ● cache ↩ · alive\n"
    );
}

#[test]
fn a_cycle_terminates_as_one_liners() {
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
         \x20  └─ ◌ alpha ↩ · idle\n"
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

/// THE BRACKET TEMPLATE (item 57, grown): every preset mention renders
/// `[<name>]` — now the preset ROW's own face — with the running one
/// marked `· selected` and the default-pin one `· default`; the
/// `pin would use […]` stray tail is retired, and the word `preset`
/// itself appears nowhere in a render (the quotes retired with the
/// prefix, long ago).
#[test]
fn the_preset_mentions_speak_the_bracket_template() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.pid = Some(4211);
    api.active_preset = Some(PresetName::new("production"));
    api.default_pin_preset = PresetName::new("production");
    api.presets = vec![preset("production", &[])];
    let lonely = summary("lonely", State::Idle);

    let tree = render(&snapshot(vec![api, lonely]), &Glyphs::ASCII, &Styles::PLAIN);
    assert_eq!(
        tree,
        "2 processes — 1 healthy · 1 not running\n\
         \n\
         * ● api · alive · pid 4211\n\
         └─ [production] · selected · default\n\
         ◌ lonely · idle · unpinned\n"
    );
    assert!(
        !tree.contains("preset"),
        "the word itself is retired from the tree: {tree}"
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
         ◉ ghost · crashed — exited (code 7) · attempt #2 · unpinned\n\
         ● anchor · degraded deps · unpinned\n\
         ○ resting · stopped · unpinned\n"
    );
}

#[test]
fn a_stray_grows_its_dependency_tree() {
    // Zero pins, still a tree: the stray root's closure (the
    // mattering-now edges) nests beneath it.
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
         ● api · alive · unpinned\n\
         └─ ◌ postgres · idle\n"
    );
}

#[test]
fn a_stray_edge_into_a_pinned_root_is_a_one_liner() {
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
         ● api · alive · unpinned\n\
         └─ ● cache ↩ · alive\n"
    );
}

#[test]
fn a_stray_nested_in_a_stray_is_not_re_rooted() {
    // api's closure draws postgres, whose closure draws redis; api's
    // second edge meets redis already drawn and stays a bare
    // one-liner — one instantiation per name.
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
         ● api · alive · unpinned\n\
         ├─ ◌ postgres · idle\n\
         │  └─ ◌ redis · idle\n\
         └─ ◌ redis ↩ · idle\n"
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
         ● up · alive · unpinned\n\
         ● unwell · degraded health · unpinned\n\
         ◉ ghost · crashed — exited (code 7) · unpinned\n\
         ○ resting · stopped · unpinned\n\
         ○ pending · summoning · unpinned\n"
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
         ● lone · alive · unpinned\n"
    );
}

#[test]
fn the_empty_grimoire_is_one_line() {
    let tree = render(&snapshot(Vec::new()), &Glyphs::NERD, &Styles::PLAIN);
    assert_eq!(tree, "No processes configured.\n");
}

#[test]
fn an_unknown_dep_speaks_its_dim_tail() {
    let mut lone = summary("lone", State::Alive);
    lone.pinned = true;
    lone.depends_on = vec![ProcessName::new("phantom")];

    let tree = render(&snapshot(vec![lone]), &Glyphs::NERD, &Styles::PLAIN);
    assert_eq!(
        tree,
        "1 process — 1 healthy\n\
         \n\
         \u{f08d} ● lone · alive\n\
         └─ phantom · unknown process\n"
    );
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

/// THE PRESET DIMENSION, byte-pinned: two explicit presets in payload
/// order, the running AND default-pin one wearing both markers in the
/// settled order, the other bare — and EVERY preset's own deps nested
/// beneath its row, selected or not.
#[test]
fn the_preset_rows_carry_the_markers_and_every_presets_deps() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.active_preset = Some(PresetName::new("dev"));
    api.default_pin_preset = PresetName::new("dev");
    api.presets = vec![preset("dev", &["postgres"]), preset("staging", &["redis"])];

    let mut postgres = summary("postgres", State::Alive);
    postgres.pid = Some(99);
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
         \u{f08d} ● api · alive\n\
         ├─ [dev] · selected · default\n\
         │  └─ ● postgres · alive · pid 99\n\
         └─ [staging]\n\
         \x20  └─ ◌ redis · idle\n"
    );
}

/// THE PROMOTED BLOCK: gamma is named by TWO strays' dep lists and
/// holds content of its own (an edge of its own) — every occurrence
/// stays a bare one-liner, and its full block rises top-level behind
/// the dim separator, where its closure renders once.
#[test]
fn the_promoted_block_rises_behind_the_separator() {
    let mut alpha = summary("alpha", State::Alive);
    alpha.depends_on = vec![ProcessName::new("gamma")];
    let mut beta = summary("beta", State::Alive);
    beta.depends_on = vec![ProcessName::new("gamma")];
    let mut gamma = summary("gamma", State::Alive);
    gamma.depends_on = vec![ProcessName::new("delta")];
    let delta = summary("delta", State::Idle);

    let tree = render(
        &snapshot(vec![alpha, beta, gamma, delta]),
        &Glyphs::NERD,
        &Styles::PLAIN,
    );
    assert_eq!(
        tree,
        "4 processes — 3 healthy · 1 not running\n\
         \n\
         ● alpha · alive · unpinned\n\
         └─ ● gamma ↩ · alive\n\
         ● beta · alive · unpinned\n\
         └─ ● gamma ↩ · alive\n\
         ─\n\
         ● gamma · alive\n\
         └─ ◌ delta · idle\n"
    );
}

/// THE REDUNDANT LIST COUNTS NOWHERE: an explicit-preset process's
/// own top-level `depends_on` draws nowhere (the preset rows carry
/// its edges), so it is no second context — a dep named by that row
/// alone never promotes, even when the field names it too.
#[test]
fn the_redundant_top_level_does_not_count_as_a_context() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.active_preset = Some(PresetName::new("production"));
    api.default_pin_preset = PresetName::new("production");
    api.presets = vec![preset("production", &["postgres"])];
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
         \u{f08d} ● api · alive\n\
         └─ [production] · selected · default\n\
         \x20  └─ ◌ postgres · idle\n"
    );
}

/// THE FOCUSED VIEW (item 101), byte-pinned: the chosen process's
/// closure alone — the single root, the preset rows with their
/// markers, both presets' deps nested — while the omitted side stays
/// silent (the stray AND the pinned outsider: no re-root, no row) and
/// the header digest still speaks the whole catalog.
#[test]
fn the_focused_tree_renders_the_chosen_closure_alone() {
    let mut api = summary("api", State::Alive);
    api.active_preset = Some(PresetName::new("production"));
    api.default_pin_preset = PresetName::new("production");
    api.presets = vec![
        preset("production", &["postgres"]),
        preset("debug", &["redis"]),
    ];

    let mut postgres = summary("postgres", State::Alive);
    postgres.pid = Some(99);
    let redis = summary("redis", State::Idle);
    let mailer = summary("mailer", State::Idle);
    let mut warden = summary("warden", State::Alive);
    warden.pinned = true;

    let tree = render_focused(
        &snapshot(vec![api, postgres, redis, mailer, warden]),
        "api",
        &Glyphs::NERD,
        &Styles::PLAIN,
    )
    .expect("the chosen answers");
    assert_eq!(
        tree,
        "5 processes — 3 healthy · 2 not running\n\
         \n\
         ● api · alive\n\
         ├─ [production] · selected · default\n\
         │  └─ ● postgres · alive · pid 99\n\
         └─ [debug]\n\
         \x20  └─ ◌ redis · idle\n"
    );
    assert!(
        !tree.contains("mailer"),
        "the outsider stray is omitted: {tree}"
    );
    assert!(
        !tree.contains("warden"),
        "the pinned outsider never re-roots: {tree}"
    );
    assert!(
        !tree.contains("unpinned"),
        "the single root speaks no stray word: {tree}"
    );
}

/// THE PIN GLYPH RIDES THE ROW: a pinned process nested inside the
/// chosen's closure renders its FULL block at the first occurrence —
/// glyph on the row, closure beneath — never flattened (not
/// pre-drawn), never re-rooted, and never promoted away. The pinned
/// process OUTSIDE the closure is not even a row.
#[test]
fn a_pinned_dep_inside_the_closure_keeps_its_glyph_and_never_re_roots() {
    let mut api = summary("api", State::Alive);
    api.depends_on = vec![ProcessName::new("db"), ProcessName::new("cache")];
    let mut db = summary("db", State::Alive);
    db.pinned = true;
    db.depends_on = vec![ProcessName::new("wal")];
    let wal = summary("wal", State::Alive);
    let cache = summary("cache", State::Idle);
    let mut outsider = summary("outsider", State::Alive);
    outsider.pinned = true;

    let tree = render_focused(
        &snapshot(vec![api, db, wal, cache, outsider]),
        "api",
        &Glyphs::NERD,
        &Styles::PLAIN,
    )
    .expect("the chosen answers");
    assert_eq!(
        tree,
        "5 processes — 4 healthy · 1 not running\n\
         \n\
         ● api · alive\n\
         ├─ \u{f08d} ● db · alive\n\
         │  └─ ● wal · alive\n\
         └─ ◌ cache · idle\n"
    );
    assert_eq!(tree.matches("db").count(), 1, "one instantiation: {tree}");
    assert_eq!(
        tree.matches('\u{f08d}').count(),
        1,
        "the glyph rides the nested row alone: {tree}"
    );
    assert!(!tree.contains("outsider"), "{tree}");
}

/// THE OMITTED SIDE IS SILENT, THE DIGEST STAYS WHOLE: pinned roots,
/// crashed strays, and would-be-promoted owners all stand outside the
/// chosen's closure — none renders, no separator rises — while the
/// header still tallies every one of them.
#[test]
fn the_omitted_side_is_silent_while_the_digest_stays_whole() {
    let mut lone = summary("lone", State::Idle);
    lone.depends_on = vec![ProcessName::new("dep")];
    let dep = summary("dep", State::Idle);
    let mut pinroot = summary("pinroot", State::Alive);
    pinroot.pinned = true;
    let corpse = summary(
        "corpse",
        State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
    );
    let mut shared = summary("shared", State::Idle);
    shared.depends_on = vec![ProcessName::new("inner")];
    let inner = summary("inner", State::Idle);

    let tree = render_focused(
        &snapshot(vec![lone, dep, pinroot, corpse, shared, inner]),
        "lone",
        &Glyphs::NERD,
        &Styles::PLAIN,
    )
    .expect("the chosen answers");
    assert_eq!(
        tree,
        "6 processes — 1 healthy · 1 down · 4 not running\n\
         \n\
         ◌ lone · idle\n\
         └─ ◌ dep · idle\n"
    );
    for outsider in ["pinroot", "corpse", "shared", "inner"] {
        assert!(!tree.contains(outsider), "{outsider} is omitted: {tree}");
    }
    assert!(
        !tree.lines().any(|line| line == "─"),
        "no promoted block, no separator: {tree}"
    );
}

/// PROMOTION COMPOSES, SCOPED: inside the closure the old law holds
/// whole (a dep named by two closure contexts rises behind the
/// separator) — while the outsiders' votes stay noise (the same dep
/// named thrice globally but once within the closure renders FULLY in
/// place, no separator, the namers omitted).
#[test]
fn promotion_counts_only_the_closures_contexts() {
    // Part A — the closure's own two contexts promote gamma.
    let mut alpha = summary("alpha", State::Alive);
    alpha.depends_on = vec![ProcessName::new("gamma"), ProcessName::new("delta")];
    let mut delta = summary("delta", State::Alive);
    delta.depends_on = vec![ProcessName::new("gamma")];
    let mut gamma = summary("gamma", State::Alive);
    gamma.depends_on = vec![ProcessName::new("epsilon")];
    let epsilon = summary("epsilon", State::Idle);

    let tree = render_focused(
        &snapshot(vec![alpha, delta, gamma, epsilon]),
        "alpha",
        &Glyphs::NERD,
        &Styles::PLAIN,
    )
    .expect("the chosen answers");
    assert_eq!(
        tree,
        "4 processes — 3 healthy · 1 not running\n\
         \n\
         ● alpha · alive\n\
         ├─ ● gamma ↩ · alive\n\
         └─ ● delta · alive\n\
         \x20  └─ ● gamma ↩ · alive\n\
         ─\n\
         ● gamma · alive\n\
         └─ ◌ epsilon · idle\n"
    );

    // Part B — the same closure edge alone: gamma renders in place;
    // beta and zeta's global votes never promote it, and they draw
    // nowhere themselves.
    let mut alpha = summary("alpha", State::Alive);
    alpha.depends_on = vec![ProcessName::new("gamma")];
    let mut gamma = summary("gamma", State::Alive);
    gamma.depends_on = vec![ProcessName::new("epsilon")];
    let epsilon = summary("epsilon", State::Idle);
    let mut beta = summary("beta", State::Idle);
    beta.depends_on = vec![ProcessName::new("gamma")];
    let mut zeta = summary("zeta", State::Idle);
    zeta.depends_on = vec![ProcessName::new("gamma")];

    let tree = render_focused(
        &snapshot(vec![alpha, gamma, epsilon, beta, zeta]),
        "alpha",
        &Glyphs::NERD,
        &Styles::PLAIN,
    )
    .expect("the chosen answers");
    assert_eq!(
        tree,
        "5 processes — 2 healthy · 3 not running\n\
         \n\
         ● alpha · alive\n\
         └─ ● gamma · alive\n\
         \x20  └─ ◌ epsilon · idle\n"
    );
    assert_eq!(tree.matches("gamma").count(), 1, "{tree}");
    for outsider in ["beta", "zeta"] {
        assert!(!tree.contains(outsider), "{outsider} is omitted: {tree}");
    }
}

/// THE REFUSAL: an unknown name is the daemon's own words, riding to
/// `main`'s themed error line — over any catalog, the empty one
/// included.
#[test]
fn an_unknown_name_refuses() {
    let alone = snapshot(vec![summary("lone", State::Idle)]);
    let verdict = render_focused(&alone, "ghost", &Glyphs::NERD, &Styles::PLAIN);
    let err = verdict.expect_err("the unknown name refuses");
    assert!(
        err.to_string().contains("no such process: ghost"),
        "the daemon's own words: {err}"
    );

    let empty = snapshot(Vec::new());
    let verdict = render_focused(&empty, "ghost", &Glyphs::NERD, &Styles::PLAIN);
    assert!(
        verdict.is_err(),
        "the empty catalog refuses a name too: {:?}",
        verdict
    );
}

#[test]
fn the_styled_tree_carries_the_role_codes() {
    // The styled tree's composition, in exact bytes: header count
    // bold with class-colored digest words, bold names, state words
    // in their class's color, the icons in their own pictogram
    // colors, dim facts, the preset row's italic brackets, the
    // `selected` marker in its own cyan, the `default` marker dim,
    // dim tree glyphs and the stray's dim word.
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.pid = Some(4211);
    api.uptime_ms = Some(302_000);
    api.restarts = 2;
    api.active_preset = Some(PresetName::new("production"));
    api.default_pin_preset = PresetName::new("production");
    api.presets = vec![preset("production", &["postgres"])];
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
         \u{1b}[34m* \u{1b}[0m\u{1b}[1m\u{1b}[32m● \u{1b}[0m\u{1b}[1mapi\u{1b}[0m · \u{1b}[32malive\u{1b}[0m · \u{1b}[2mpid 4211\u{1b}[0m · \u{1b}[2mup 5m\u{1b}[0m · \u{1b}[2mattempt #3\u{1b}[0m\n\
         \u{1b}[2m└─\u{1b}[0m \u{1b}[3m[production]\u{1b}[0m · \u{1b}[36mselected\u{1b}[0m · \u{1b}[2mdefault\u{1b}[0m\n\
         \x20  \u{1b}[2m└─\u{1b}[0m \u{1b}[1m\u{1b}[2m◌ \u{1b}[0m\u{1b}[1mpostgres\u{1b}[0m · \u{1b}[2midle\u{1b}[0m\n\
         \u{1b}[1m\u{1b}[31m◉ \u{1b}[0m\u{1b}[1mghost\u{1b}[0m · \u{1b}[31mcrashed — exited (code 7)\u{1b}[0m\u{1b}[2m · unpinned\u{1b}[0m\n"
    );
}

/// THE STOP-AT-NAME ROW takes the dep's OWN state roles — glyph and
/// word in the state's class color, exactly the full row's face
/// (nothing to nest): the dim reference annotation is gone.
#[test]
fn stop_at_name_rows_take_the_dep_state_roles() {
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
         \u{1b}[34m* \u{1b}[0m\u{1b}[1m\u{1b}[32m● \u{1b}[0m\u{1b}[1mweb\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
         \u{1b}[2m└─\u{1b}[0m \u{1b}[1m\u{1b}[32m● \u{1b}[0m\u{1b}[1mcache\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
         \u{1b}[34m* \u{1b}[0m\u{1b}[1m\u{1b}[32m● \u{1b}[0m\u{1b}[1mapi\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n\
         \u{1b}[2m└─\u{1b}[0m \u{1b}[1m\u{1b}[32m● \u{1b}[0m\u{1b}[1mcache\u{1b}[0m\u{1b}[2m ↩\u{1b}[0m · \u{1b}[32malive\u{1b}[0m\n"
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
