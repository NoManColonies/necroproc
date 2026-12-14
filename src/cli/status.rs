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
//! - a process with EXPLICIT presets grows preset rows beneath it, in
//!   the payload's order — `[development]`, the bracket template — each
//!   wearing `· selected` (cyan) when it is the running preset and
//!   `· default` (dim) when it is the default-pin preset, both when
//!   both; ALL of ALL the presets' deps nest under their own preset
//!   row, regardless of which is running. A full block of an
//!   explicit-preset process retires the row's own `[active-preset]`
//!   tail — the preset rows carry it (`[development] · selected`);
//! - an implicit-default process has no preset rows: its `depends_on`
//!   nests directly beneath the row, and the `[active-preset]` tail
//!   stays (the row's own fact);
//! - STOP-AT-NAME: a dep renders fully only at its first occurrence;
//!   every later occurrence is the bare one-liner (glyph, name, state
//!   facts) with no children and no annotation — the `↪` glyph is
//!   retired. A cyclic dep (in the owner's `cyclic` mark) that was
//!   ALREADY RENDERED ABOVE adds a dim `· (deduped)` tail. An unknown
//!   process renders its name with a dim `· unknown process` tail;
//! - PROMOTION (the loosened dashboard law): a dep named by TWO OR
//!   MORE rendering contexts (implicit-default `depends_on` lists and
//!   preset rows — the lists the tree actually draws) that itself has
//!   CONTENT (explicit presets or its own deps) never expands in
//!   place: every occurrence is a bare one-liner, and the process's
//!   full block rises TOP-LEVEL behind the dim `─` separator, after
//!   the strays, in snapshot order. A shared bare leaf never promotes
//!   (it nests everywhere as one-liners); a pinned process never
//!   promotes (it already roots);
//! - unpinned strays stand as full roots too — their closure nests
//!   beneath them — with the explicit `unpinned` word (the `pin would
//!   use […]` tail is retired: the `· default` marker on the preset
//!   rows answers it). A stray that another walk already drew (or a
//!   promoted name) does not re-root; `status` itself stays exit-0
//!   whatever the digest says.
//! - THE FOCUSED VIEW (`status [NAME]`): a NAME renders the chosen
//!   process's closure alone — the chosen is the view's single root, a
//!   full block (the preset rows or the direct deps), everything
//!   unreachable from it omitted. The snapshot is still fetched whole
//!   (the walk needs the full graph); the header digest stays,
//!   whole-catalog. A pinned process nested inside keeps its pin
//!   glyph on its row (the fact marker rides the row wherever it
//!   lands) but never re-roots; there is no strays walk and no `·
//!   unpinned` word; promotion reads only the closure's rendering
//!   contexts, its blocks still behind the dim separator after the
//!   tree; an unknown NAME refuses with the daemon's own words.

use std::collections::HashMap;
use std::collections::HashSet;

use crate::cli::glyphs::Glyphs;
use crate::cli::style::Styles;
use crate::cli::style::styled;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::wire::PresetSummary;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;

/// Snapshot index for the tree walk.
type Index<'a> = HashMap<&'a ProcessName, &'a ProcessSummary>;

/// Render the snapshot as the forest tree (plain language; glyphs
/// from the palette, styles from the role table). Ends with a
/// newline; never panics on shapes validation would reject (unknown or
/// cyclic deps degrade to bare one-liners).
pub fn render(snapshot: &ProcessesSnapshot, glyphs: &Glyphs, styles: &Styles) -> String {
    let processes = &snapshot.processes;
    if processes.is_empty() {
        return String::from("No processes configured.\n");
    }
    let mut out = String::new();
    write_header(&mut out, processes, styles);

    let index: Index<'_> = processes.iter().map(|p| (&p.name, p)).collect();
    // THE PRE-PASS: the reference counts and the promoted set, decided
    // before any drawing. Only the RENDERING contexts count — an
    // implicit-default process's `depends_on` (which nests directly
    // beneath its row) and every explicit preset row's list; an
    // explicit-preset process's own top-level `depends_on` draws
    // nowhere (the preset rows carry its edges), so it counts nowhere.
    // A dep named twice or more that holds CONTENT (presets or deps of
    // its own) never expands in place — its block rises top-level.
    let mut refs: HashMap<&ProcessName, usize> = HashMap::new();
    for process in processes {
        if process.presets.is_empty() {
            for dep in &process.depends_on {
                *refs.entry(dep).or_insert(0) += 1;
            }
        }
        for preset in &process.presets {
            for dep in &preset.depends_on {
                *refs.entry(dep).or_insert(0) += 1;
            }
        }
    }
    let promoted: HashSet<&ProcessName> = processes
        .iter()
        .filter(|p| {
            !p.pinned
                && refs.get(&p.name).copied().unwrap_or(0) >= 2
                && (!p.presets.is_empty() || !p.depends_on.is_empty())
        })
        .map(|p| &p.name)
        .collect();
    // Pinned and promoted names are marked BEFORE any drawing: every
    // pin lands at root level exactly once, a promoted name never
    // expands under anyone (its block owns the bottom), and every dep
    // edge into either becomes a bare one-liner.
    let drawn: HashSet<&ProcessName> = processes
        .iter()
        .filter(|p| p.pinned || promoted.contains(&p.name))
        .map(|p| &p.name)
        .collect();
    // THE CLAIMED SET: everything the promoted blocks will draw — the
    // transitive closure of their children (every rendering dep list,
    // promoted names stopping the descent: their own blocks claim
    // their own). Decided BEFORE the strays walk, because the blocks
    // draw AFTER it: a process whose only referent is a promoted
    // closure (delta under gamma) would otherwise re-root as a stray
    // and instantiate twice. The strays skip the claimed; a stray's
    // own edge into a claimed name still draws it fully there (its
    // occurrence walks first — the stop-at-name law), and the block's
    // later row degrades to the one-liner.
    let mut claimed: HashSet<&ProcessName> = promoted.clone();
    let mut seeds: Vec<&ProcessSummary> = processes
        .iter()
        .filter(|p| promoted.contains(&p.name))
        .collect();
    while let Some(owner) = seeds.pop() {
        let mut lists: Vec<&[ProcessName]> = vec![&owner.depends_on];
        lists.extend(owner.presets.iter().map(|preset| &preset.depends_on[..]));
        for list in lists {
            for dep in list {
                if promoted.contains(dep) || !claimed.insert(dep) {
                    continue;
                }
                if let Some(child) = index.get(dep) {
                    seeds.push(child);
                }
            }
        }
    }
    let mut walk = Walk {
        index,
        drawn,
        rendered: HashSet::new(),
        promoted: &promoted,
    };
    for process in processes.iter().filter(|p| p.pinned) {
        draw_block(&mut out, process, false, glyphs, styles, &mut walk);
    }
    // Strays are roots too: a pin-less forest still reads as a tree.
    // Each draws its closure (the preset rows or the mattering-now
    // edges); the drawn set makes a stray that another walk reached
    // nest there instead of re-rooting, a promoted name never strays
    // (its block owns the bottom), and a claimed name does not either
    // (it draws inside the promoted closure). The candidate list
    // collects eagerly (the filter's borrow of `drawn` can't span the
    // mutation below); the re-check restores the per-visit semantics —
    // a stray drawn since collection is skipped.
    let strays: Vec<&ProcessSummary> = processes
        .iter()
        .filter(|p| !p.pinned && !claimed.contains(&p.name))
        .collect();
    for process in strays {
        if walk.drawn.contains(&process.name) {
            continue;
        }
        draw_block(&mut out, process, true, glyphs, styles, &mut walk);
    }
    // THE PROMOTED BLOCK: each shared content-ful owner's full block,
    // snapshot order, behind the dim separator — where its presets and
    // deps render ONCE.
    let blocks: Vec<&ProcessSummary> = processes
        .iter()
        .filter(|p| promoted.contains(&p.name))
        .collect();
    if !blocks.is_empty() {
        styled(&mut out, styles.tree, "─");
        out.push('\n');
        for process in blocks {
            draw_block(&mut out, process, false, glyphs, styles, &mut walk);
        }
    }
    out
}

/// THE FOCUSED VIEW: `status [NAME]` — the chosen process's closure
/// alone. The header stays whole-catalog (the digest speaks the whole
/// horde; a scoped digest is a non-goal); the body is the chosen's
/// tree as the view's single root, a full block per the laws above
/// (the preset rows or the direct deps), everything unreachable from
/// it omitted. The snapshot is fetched whole — the walk needs the
/// full graph; the omission is a render choice, never a smaller
/// fetch. Laws that compose unchanged: the preset rows with their
/// markers; stop-at-name; promotion — the ref counts read ONLY the
/// closure's rendering contexts (an out-of-closure process's dep
/// lists never vote: the outsiders draw nowhere, their votes are
/// noise), the promoted blocks stand behind the dim separator AFTER
/// the chosen's tree; the unknown-process tail. A pinned process
/// nested in the closure keeps its pin glyph on its row (the fact
/// marker rides the row wherever it lands) but never re-roots and
/// never promotes — the view is single-rooted by the chosen, so there
/// is no strays walk and no `· unpinned` word anywhere. An unknown
/// NAME refuses with the daemon's own words (`no such process: …`),
/// the error riding to `main`'s themed line.
pub fn render_focused(
    snapshot: &ProcessesSnapshot,
    name: &str,
    glyphs: &Glyphs,
    styles: &Styles,
) -> Result<String, Error> {
    let processes = &snapshot.processes;
    let Some(chosen) = processes.iter().find(|p| p.name.as_str() == name) else {
        return Err(VerdictSnafu {
            message: format!("no such process: {name}"),
        }
        .build());
    };
    let index: Index<'_> = processes.iter().map(|p| (&p.name, p)).collect();
    // THE CLOSURE: everything reachable from the chosen through the
    // RENDERING edges — an implicit-default `depends_on`, every
    // explicit preset row's list (the lists the tree draws; an
    // explicit-preset process's own top-level `depends_on` draws
    // nowhere, so it joins nothing). A visited set decides it before
    // any drawing — a cycle terminates here as anywhere.
    let mut closure: HashSet<&ProcessName> = HashSet::new();
    let mut queue: Vec<&ProcessSummary> = vec![chosen];
    while let Some(owner) = queue.pop() {
        if !closure.insert(&owner.name) {
            continue;
        }
        for list in rendering_lists(owner) {
            for dep in list {
                if let Some(child) = index.get(dep) {
                    queue.push(child);
                }
            }
        }
    }
    // THE PRE-PASS, closure-scoped: the same ref counting the whole
    // forest does, over the closure's members only.
    let mut refs: HashMap<&ProcessName, usize> = HashMap::new();
    for member in processes.iter().filter(|p| closure.contains(&p.name)) {
        for list in rendering_lists(member) {
            for dep in list {
                *refs.entry(dep).or_insert(0) += 1;
            }
        }
    }
    // THE PROMOTED SET, closure-scoped: today's shape (unpinned,
    // content-ful, named twice or more) minus the two roots that are
    // not roots here — never the chosen (the view is single-rooted),
    // never a pinned process (it renders in place, the glyph riding
    // its row; pre-drawing it would flatten its closure into
    // one-liners and silence the very fact marker the law keeps).
    let promoted: HashSet<&ProcessName> = processes
        .iter()
        .filter(|p| {
            closure.contains(&p.name)
                && p.name != chosen.name
                && !p.pinned
                && refs.get(&p.name).copied().unwrap_or(0) >= 2
                && (!p.presets.is_empty() || !p.depends_on.is_empty())
        })
        .map(|p| &p.name)
        .collect();
    let mut walk = Walk {
        index,
        drawn: promoted.clone(),
        rendered: HashSet::new(),
        promoted: &promoted,
    };
    let mut out = String::new();
    write_header(&mut out, processes, styles);
    // THE SINGLE ROOT: the chosen's block, the stray face never (no
    // `· unpinned` word — there is no stray walk here).
    draw_block(&mut out, chosen, false, glyphs, styles, &mut walk);
    // THE PROMOTED BLOCKS: the closure's shared content-ful owners,
    // snapshot order, behind the dim separator — after the chosen's
    // tree, where each renders once.
    let blocks: Vec<&ProcessSummary> = processes
        .iter()
        .filter(|p| promoted.contains(&p.name))
        .collect();
    if !blocks.is_empty() {
        styled(&mut out, styles.tree, "─");
        out.push('\n');
        for process in blocks {
            draw_block(&mut out, process, false, glyphs, styles, &mut walk);
        }
    }
    Ok(out)
}

/// The dep lists a walk DRAWS beneath one process: an implicit-default
/// `depends_on` alone, or every explicit preset row's list (the
/// process's own top-level list draws nowhere beside explicit preset
/// rows — it joins closures and ref counts nowhere either). The one
/// definition of a "rendering context", shared by the focused walk's
/// closure and its ref counts.
fn rendering_lists(process: &ProcessSummary) -> Vec<&[ProcessName]> {
    if process.presets.is_empty() {
        return vec![&process.depends_on];
    }
    process
        .presets
        .iter()
        .map(|preset| &preset.depends_on[..])
        .collect()
}

/// THE HEADER, one line over the WHOLE catalog — the count and the
/// health digest — then the blank line. Shared by the whole-forest
/// view and the focused one (the digest speaks the whole horde either
/// way).
fn write_header(out: &mut String, processes: &[ProcessSummary], styles: &Styles) {
    let count = processes.len();
    styled(out, styles.header_count, &count.to_string());
    out.push_str(&format!(
        " process{} — ",
        if count == 1 { "" } else { "es" }
    ));
    health_digest(out, processes, styles);
    out.push_str("\n\n");
}

/// One walk's furniture: the snapshot index, the drawn set (the
/// one-instantiation guard — pre-seeded with roots/promoted so they
/// never expand in place), the rendered set (names ACTUALLY emitted
/// above — gates the cyclic `· (deduped)` tail), and the promoted set
/// — shared by every draw, the recursion's context as one.
struct Walk<'a> {
    index: Index<'a>,
    drawn: HashSet<&'a ProcessName>,
    rendered: HashSet<&'a ProcessName>,
    promoted: &'a HashSet<&'a ProcessName>,
}

/// One TOP-LEVEL block: the row (glyph, name, state facts — an
/// explicit-preset process retires its `[active-preset]` tail to the
/// preset rows), the pin glyph on a root, the stray's `· unpinned`
/// word (strays only — a promoted block is unpinned but speaks
/// nothing), then the children — the preset rows or the direct deps.
/// Marks the process drawn and rendered.
fn draw_block<'a>(
    out: &mut String,
    process: &'a ProcessSummary,
    stray: bool,
    glyphs: &Glyphs,
    styles: &Styles,
    walk: &mut Walk<'a>,
) {
    if process.pinned {
        styled(out, styles.pin, glyphs.pin);
    }
    describe(
        out,
        process,
        styles,
        process.presets.is_empty(),
        process.presets.is_empty(),
    );
    if stray {
        // The one dim annotation — the explicit word alone (the
        // `pin would use […]` tail is retired: the preset rows' own
        // `· default` marker answers it).
        styled(out, styles.tree, " · unpinned");
    }
    out.push('\n');
    walk.drawn.insert(&process.name);
    walk.rendered.insert(&process.name);
    draw_children(out, process, glyphs, walk, &mut Vec::new(), styles);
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

/// The dependency edges under a drawn node: a full subtree for a
/// not-yet-drawn, not-promoted dep; the bare one-liner for the rest —
/// already-drawn names, pinned roots, and promoted owners alike (the
/// `↪` glyph and its annotations are retired: the childless row
/// speaks). `prefixes` carries one `is_last` bit per ancestor level
/// for the continuation glyphs; the box-drawing glyphs are dim tree
/// glyphs.
fn draw_deps<'a>(
    out: &mut String,
    owner_cyclic: &[ProcessName],
    deps: &'a [ProcessName],
    glyphs: &Glyphs,
    walk: &mut Walk<'a>,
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
        match walk.index.get(dep) {
            Some(dep_process) if !walk.drawn.contains(dep) && !walk.promoted.contains(dep) => {
                // The pin glyph rides the row wherever it lands (the
                // fact marker, the focused view's nested-pin law). In
                // the whole-forest view this arm is unreachable for a
                // pinned dep — every pin pre-seeds the drawn set — so
                // the bare face's bytes never change.
                if dep_process.pinned {
                    styled(out, styles.pin, glyphs.pin);
                }
                describe(
                    out,
                    dep_process,
                    styles,
                    true,
                    dep_process.presets.is_empty(),
                );
                out.push('\n');
                walk.drawn.insert(dep);
                walk.rendered.insert(dep);
                prefixes.push(is_last);
                draw_children(out, dep_process, glyphs, walk, prefixes, styles);
                prefixes.pop();
            }
            Some(dep_process) => {
                describe(out, dep_process, styles, true, true);
                // Cyclic edge to an ALREADY-RENDERED target speaks the
                // dim `· (deduped)` tail; non-cyclic repeats and
                // not-yet-rendered targets keep the bare one-liner.
                if owner_cyclic.contains(dep) && walk.rendered.contains(dep) {
                    styled(out, styles.tree, " · (deduped)");
                }
                out.push('\n');
            }
            None => {
                styled(out, styles.name, dep.as_str());
                styled(out, styles.tree, " · unknown process");
                out.push('\n');
            }
        }
    }
}

/// The children beneath a full row: an explicit-preset process draws
/// its preset rows (in the payload's order, the bracket template, the
/// `· selected`/`· default` markers) with EACH row's own deps nested
/// beneath it; an implicit-default process draws its `depends_on`
/// directly.
fn draw_children<'a>(
    out: &mut String,
    process: &'a ProcessSummary,
    glyphs: &Glyphs,
    walk: &mut Walk<'a>,
    prefixes: &mut Vec<bool>,
    styles: &Styles,
) {
    if process.presets.is_empty() {
        draw_deps(
            out,
            &process.cyclic,
            &process.depends_on,
            glyphs,
            walk,
            prefixes,
            styles,
        );
        return;
    }
    let presets: &[PresetSummary] = &process.presets;
    for (position, preset) in presets.iter().enumerate() {
        let is_last = position + 1 == presets.len();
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
        // The bracket template — the row's own face — then the
        // markers, in the settled order: the running preset first
        // (cyan), the default-pin preset second (dim).
        styled(out, styles.preset, &format!("[{}]", preset.name));
        if Some(&preset.name) == process.active_preset.as_ref() {
            out.push_str(" · ");
            styled(out, styles.selected, "selected");
        }
        if preset.name == process.default_pin_preset {
            out.push_str(" · ");
            styled(out, styles.fact, "default");
        }
        if preset.deferred {
            out.push_str(" · ");
            styled(out, styles.fact, "deferred");
        }
        out.push('\n');
        prefixes.push(is_last);
        draw_deps(
            out,
            &process.cyclic,
            &preset.depends_on,
            glyphs,
            walk,
            prefixes,
            styles,
        );
        prefixes.pop();
    }
}

/// One process's story line: glyph, name, state, and the live facts that
/// apply (`pid`/`up` only while alive, the attempt counter once restarts
/// happened, the selected preset when one is). The GLYPH and the WORD
/// share the state's class color (`for_state`: green success, yellow
/// warning, red failure — the crashed law: a colored mark always means
/// what its word says); names bold, facts dim, presets italic;
/// separators plain. A FULL block of an explicit-preset process passes
/// `with_active_preset = false` — the tail retires to the preset rows
/// (`[development] · selected`); every other row (a bare one-liner, an
/// implicit-default process) keeps it.
fn describe(
    out: &mut String,
    process: &ProcessSummary,
    styles: &Styles,
    with_active_preset: bool,
    with_deferred: bool,
) {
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
    if with_active_preset && let Some(preset) = &process.active_preset {
        out.push_str(" · ");
        styled(out, styles.preset, &format!("[{preset}]"));
    }
    // The health fact: the row suffixes only the news (pending or
    // failed) — none and healthy are the quiet defaults.
    if let Some(word) = process.health.as_fact() {
        out.push_str(" · ");
        styled(out, styles.fact, word);
    }
    if with_deferred && process.deferred {
        out.push_str(" · ");
        styled(out, styles.fact, "deferred");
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
#[cfg(test)]
mod tests;
