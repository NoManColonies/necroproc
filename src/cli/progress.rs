//! The streamed verbs' progress face, two ways. Under a pipe (or CI)
//! the walk's frames print as plain dim lines on stdout — the wire's
//! own stage words, the vocabulary the protocol doc teaches. On a
//! terminal the face is the TREE: one throbber per validated target
//! (nested per the dep edges among the targets; a flat cast stays
//! flat), the dependency closure beneath as static rows — the
//! operation plus its living context, drawn on stderr while stdout
//! stays chrome-free for `tail`/`dump`.
//!
//! The tree is the two-stream mirror (the TUI dialog's own posture):
//! the verb's progress stream owns the bars' life — they rise at
//! `validated`, the walk's stage words annotate them (the closure's
//! spawns, checks, and hooks merge into the target's single dep
//! stage, so every bar advances together), and the terminal
//! (`success`/`failure`) dresses them: the rolled face's TERMINAL
//! glyph swaps in place — green success, red failure, the walk's own
//! verdict — and the bars STAY, a throbber that landed keeps
//! speaking (the receipt lines print beneath). A failure keeps the
//! failed node's line frozen at the red terminal — the verdict below
//! names it; the rest clear. The lifecycle hub
//! (`/sse/events`) feeds the rows' live truth — name · preset · state
//! · pid, the same synced summaries every surface reads; a hub beat
//! is only the knock, the refetch of `/processes` is the truth, and
//! a hub that goes dark freezes the garnish without ever touching the
//! verdict. The rows speak the status tree's own dialect (the `├─`
//! branches, the `↪` references, the fact chain) so the two never
//! drift.
//!
//! Nothing prints on either stdout stream while the bars own the
//! terminal — the receipt and the verdict land after the tree
//! concludes — so the suspend law holds without a call site.

use std::collections::HashSet;
use std::future::pending;
use std::path::Path;

use anstyle::Style;
use indicatif::MultiProgress;
use indicatif::ProgressBar;
use indicatif::ProgressStyle;
use tokio_stream::StreamExt;

use super::emit;
use crate::cli::glyphs::Spinner;
use crate::cli::status;
use crate::cli::style::Styles;
use crate::cli::throb;
use crate::entity::ProcessName;
use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::error::client::ClientError;
use crate::error::client::StreamEndedSnafu;
use crate::error::connect::ConnectError;
use crate::rpc;
use crate::rpc::Client;
use crate::rpc::sse::SseEvent;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::WalkProgress;
use crate::wire::WalkReceipt;
use crate::wire::sse::PROGRESS_EVENT;

/// The lifecycle hub — the mirror's second stream, feeding the rows'
/// live truth while the verb's own stream drives the bars.
const HUB_ROUTE: &str = "/sse/events";

/// The tree's gate: a real terminal on stderr (indicatif's own
/// face-choice — pipes, CI, and `TERM=dumb` hide the bars). The choice
/// is made BEFORE any stream beyond the verb's opens: a pipe never
/// subscribes to the hub.
fn stderr_is_tty() -> bool {
    !indicatif::ProgressDrawTarget::stderr().is_hidden()
}

/// The streamed verbs' connect: on a terminal ONE throbber rides the
/// ritual — a single affected process, no children (the connect has no
/// cast) — stilled the moment the daemon answers or refuses. It spins
/// the walk's own rolled face, so the connect and the bars breathe
/// alike. On a pipe, today's silent connect.
pub(super) async fn connect_streaming(
    config: Option<&Path>,
    face: &'static Spinner,
) -> Result<Client, ConnectError> {
    if !stderr_is_tty() {
        return super::connect(config).await;
    }
    let spinner = ProgressBar::new_spinner();
    spinner.set_style(spinner_style("", face, None));
    spinner.set_message("connecting");
    spinner.enable_steady_tick(throb::STEP);
    let connected = super::connect(config).await;
    spinner.finish_and_clear();
    connected
}

/// The streamed verb's pump, either face: the walk's frames until the
/// terminal lands. The receipt goes back to the verb (its own reply
/// DTO — the conclusion payload IS the reply); a failure ends the verb
/// on its verdict (the exit line, non-zero). A stream that ends
/// WITHOUT a terminal is the daemon going dark mid-walk — the same
/// story `tail` speaks.
pub(super) async fn pump_progress(
    stream: &mut rpc::sse::SseStream,
    client: &Client,
    verb: &str,
    route: &str,
    out: &mut anstream::Stdout,
    styles: Styles,
    face: &'static Spinner,
) -> Result<WalkReceipt, Error> {
    if stderr_is_tty() {
        tree(stream, client, verb, route, face).await
    } else {
        plain(stream, route, out, styles).await
    }
}

/// The plain face — progress frames as plain dim lines on stdout (the
/// wire's own stage words — the protocol doc is the vocabulary's
/// home) until the terminal lands. A stream that ends WITHOUT a
/// terminal is the daemon going dark mid-walk — the same story `tail`
/// speaks.
async fn plain(
    stream: &mut rpc::sse::SseStream,
    route: &str,
    out: &mut anstream::Stdout,
    styles: Styles,
) -> Result<WalkReceipt, Error> {
    loop {
        let Some(event) = stream.next().await else {
            return Err(StreamEndedSnafu {
                route: route.to_owned(),
            }
            .build()
            .into());
        };
        let event = event?;
        if event.name != PROGRESS_EVENT {
            continue; // unknown names ride for forward compatibility
        }
        let frame: WalkProgress = serde_json::from_str(&event.data).map_err(|err| {
            VerdictSnafu {
                message: format!("the daemon sent a malformed progress frame: {err}"),
            }
            .build()
        })?;
        match frame {
            WalkProgress::Validated(targets) => {
                let names = targets
                    .iter()
                    .map(|target| target.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                emit(
                    out,
                    styles.note_line(format!("validated: {names}")).as_bytes(),
                )?;
            }
            WalkProgress::Success(receipt) => return Ok(receipt),
            WalkProgress::Failure { reason, .. } => {
                return Err(VerdictSnafu { message: reason }.build());
            }
            step => {
                if let Some(word) = stage_word(&step) {
                    emit(out, styles.note_line(word).as_bytes())?;
                }
            }
        }
    }
}

/// The tree face — the two-stream mirror: the verb's progress stream
/// drives the bars (rise at `validated`, the stage words annotate,
/// the terminal concludes), the hub repaints the closure rows. The
/// hub's own death freezes the garnish; only the verb's stream can
/// end the story.
async fn tree(
    stream: &mut rpc::sse::SseStream,
    client: &Client,
    verb: &str,
    route: &str,
    face: &'static Spinner,
) -> Result<WalkReceipt, Error> {
    // The mirror's second stream. A live daemon answers like any
    // subscription; events the walk emitted before this subscribe are
    // simply not ours — the skeleton's refetch at `validated` carries
    // the then-current truth, and the hub keeps it live from there.
    let mut hub = Some(client.sse(HUB_ROUTE).await?);
    let multi = MultiProgress::new();
    let mut tree = Tree::default();
    let mut summaries: Vec<ProcessSummary> = Vec::new();
    let verb_ing = verb_ing(verb);
    let mut darken = false;
    loop {
        tokio::select! {
            frame = stream.next() => {
                match frame {
                    // The daemon went dark mid-walk: the bars wear
                    // the failure terminal and stay (a dead walk must
                    // not keep spinning, and a story that lost its
                    // ending wears the failure face) and the verb
                    // speaks the same story `tail` does.
                    None => {
                        tree.abandon(None, face);
                        return Err(StreamEndedSnafu {
                            route: route.to_owned(),
                        }
                        .build()
                        .into());
                    }
                    Some(Err(err)) => {
                        tree.abandon(None, face);
                        return Err(err.into());
                    }
                    Some(Ok(event)) => {
                        if event.name != PROGRESS_EVENT {
                            continue; // unknown names ride for forward compatibility
                        }
                        let frame: WalkProgress = serde_json::from_str(&event.data).map_err(|err| {
                            VerdictSnafu {
                                message: format!(
                                    "the daemon sent a malformed progress frame: {err}"
                                ),
                            }
                            .build()
                        })?;
                        match frame {
                            WalkProgress::Validated(targets) => {
                                if let Some(latest) = refetch(client).await {
                                    summaries = latest;
                                }
                                let names: Vec<ProcessName> =
                                    targets.into_iter().map(|target| target.name).collect();
                                tree = rise(&multi, &summaries, &names, &verb_ing, face);
                            }
                            WalkProgress::Success(receipt) => {
                                tree.conclude(face, &verb_ing);
                                return Ok(receipt);
                            }
                            WalkProgress::Failure { node, reason } => {
                                tree.abandon(Some(&node), face);
                                return Err(VerdictSnafu { message: reason }.build());
                            }
                            step => {
                                if let Some(word) = stage_word(&step) {
                                    // The stages concern the affected set
                                    // as a whole — every bar annotates
                                    // together.
                                    for (name, _, bar) in &tree.bars {
                                        bar.set_message(bar_message(
                                            &verb_ing,
                                            name,
                                            Some(word),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            event = hub_next(hub.as_mut()) => {
                match event {
                    // Any lifecycle frame is only the knock — the
                    // refetch is the truth. The rows repaint frame by
                    // frame, live all the way.
                    Some(Ok(_)) => {
                        if let Some(latest) = refetch(client).await {
                            summaries = latest;
                            tree.repaint(&summaries);
                        }
                    }
                    // The hub went dark: the garnish freezes, the bars
                    // keep riding the verb's stream.
                    _ => darken = true,
                }
            }
        }
        if darken {
            hub = None;
            darken = false;
        }
    }
}

/// The hub's next event — or never, once the hub has gone dark (the
/// select arm must stay pollable without owning a stream).
async fn hub_next(hub: Option<&mut rpc::sse::SseStream>) -> Option<Result<SseEvent, ClientError>> {
    match hub {
        Some(hub) => hub.next().await,
        None => pending().await,
    }
}

/// The world's current truth — `None` when the refetch itself fails
/// (a dying daemon): the caller keeps what it had; the verb's own
/// stream will name the death.
async fn refetch(client: &Client) -> Option<Vec<ProcessSummary>> {
    client
        .get_json::<ProcessesSnapshot>("/processes")
        .await
        .ok()
        .map(|snapshot| snapshot.processes)
}

// ---- THE SKELETON ----
// The tree's shape, decided before any drawing — pure, so the golden
// lines stay unit-tested and indicatif only renders the plan.

/// One planned line: whether it spins, its tree prefix, the word it
/// carries, and the live name when the hub repaints it.
#[derive(Debug)]
struct PlanLine {
    bar: bool,
    prefix: String,
    text: String,
    name: ProcessName,
    live: bool,
}

/// The tree's shape, decided once at `validated`: the validated set
/// as bars in the daemon's own order, nested per the dep edges AMONG
/// the targets (a flat cast stays flat), and every target's
/// dependency closure beneath it as static rows — bars where a dep is
/// itself a target, references where the walk already drew the name,
/// each process exactly once. Children sort by name; the roots keep
/// the daemon's own order; the closure rows walk the full subtree
/// (the operation's living context, whatever the stage words
/// aggregate over it).
fn skeleton(
    summaries: &[ProcessSummary],
    targets: &[ProcessName],
    verb_ing: &str,
    stage: Option<&str>,
) -> Vec<PlanLine> {
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    let cast: HashSet<&ProcessName> = targets.iter().collect();
    for target in targets {
        push_line(
            &mut lines,
            &mut seen,
            summaries,
            &cast,
            target,
            &[],
            None,
            true,
            verb_ing,
            stage,
        );
    }
    lines
}

/// One depth-first visit: the line (a bar for a validated target, a
/// row otherwise), then the children — sorted by name, full subtree,
/// references for the already-drawn.
#[allow(clippy::too_many_arguments)]
fn push_line(
    lines: &mut Vec<PlanLine>,
    seen: &mut HashSet<ProcessName>,
    summaries: &[ProcessSummary],
    cast: &HashSet<&ProcessName>,
    name: &ProcessName,
    prefixes: &[bool],
    branch: Option<bool>,
    bar: bool,
    verb_ing: &str,
    stage: Option<&str>,
) {
    if !seen.insert(name.clone()) {
        return;
    }
    let prefix = tree_prefix(prefixes, branch);
    let summary = summaries.iter().find(|summary| &summary.name == name);
    if bar {
        lines.push(PlanLine {
            bar: true,
            prefix: prefix.clone(),
            text: bar_message(verb_ing, name, stage),
            name: name.clone(),
            live: false,
        });
    } else {
        let (text, live) = match summary {
            Some(summary) => (row_text(summary), true),
            None => (reference(name, "unknown process"), false),
        };
        lines.push(PlanLine {
            bar: false,
            prefix,
            text,
            name: name.clone(),
            live,
        });
    }
    let Some(summary) = summary else { return };
    let mut deps = summary.depends_on.clone();
    deps.sort();
    let count = deps.len();
    let mut deeper = prefixes.to_vec();
    deeper.push(branch.unwrap_or(true));
    for (position, dep) in deps.iter().enumerate() {
        let is_last = position + 1 == count;
        if seen.contains(dep) {
            let text = if summary.cyclic.contains(dep) {
                format!("{dep} · (deduped)")
            } else {
                reference(dep, "already drawn")
            };
            lines.push(PlanLine {
                bar: false,
                prefix: tree_prefix(&deeper, Some(is_last)),
                text,
                name: dep.clone(),
                live: false,
            });
            continue;
        }
        push_line(
            lines,
            seen,
            summaries,
            cast,
            dep,
            &deeper,
            Some(is_last),
            cast.contains(dep),
            verb_ing,
            stage,
        );
    }
}

/// The status tree's own prefix arithmetic: one continuation per
/// ancestor level (`│  `, or three spaces past a last), then the
/// branch (`├─`/`└─`) when the line hangs under a parent. Roots carry
/// neither.
fn tree_prefix(prefixes: &[bool], branch: Option<bool>) -> String {
    let mut prefix = String::new();
    for last in prefixes {
        prefix.push_str(if *last { "   " } else { "│  " });
    }
    if let Some(last) = branch {
        prefix.push_str(if last { "└─ " } else { "├─ " });
    }
    prefix
}

/// The bar's words: the verb's -ing form, the name, the stage in
/// parens once the walk names one — the tree's own line.
fn bar_message(verb_ing: &str, name: &ProcessName, stage: Option<&str>) -> String {
    match stage {
        Some(stage) => format!("{verb_ing} {name} ({stage})"),
        None => format!("{verb_ing} {name}"),
    }
}

/// A row's words — the status tree's fact chain (name · preset ·
/// state · pid), the absent facts spending no cells.
fn row_text(summary: &ProcessSummary) -> String {
    let mut text = summary.name.to_string();
    if let Some(preset) = &summary.active_preset {
        text.push_str(&format!(" · [{preset}]"));
    }
    text.push_str(" · ");
    text.push_str(&status::state_text(summary.state.clone()));
    if let Some(pid) = summary.pid {
        text.push_str(&format!(" · pid {pid}"));
    }
    if summary.deferred {
        text.push_str(" · deferred");
    }
    text
}

/// A reference row: the name drawn elsewhere (the status tree's own
/// dialect), never a second copy of the truth.
fn reference(name: &ProcessName, why: &str) -> String {
    format!("↪ {name} ({why})")
}

/// The bar's word for a verb — the -ing form the tree speaks
/// (`restarting web`). The strings are the streamed verbs' own names
/// (`pin`, `restart`, and the batch's `batch revive` — the batch's
/// own name still means a restart: each rite is a kill and a fresh
/// attempt).
fn verb_ing(verb: &str) -> String {
    match verb {
        "pin" => "pinning".to_owned(),
        "restart" | "batch revive" => "restarting".to_owned(),
        other => other.to_owned(),
    }
}

// ---- THE DRAWING ----

/// The risen tree: the target bars in tree order (each with the
/// prefix its template rode, so the conclusion can re-cut the style
/// around the verdict's terminal), the closure rows that repaint
/// from the hub, and the frozen ones (references and unknown names —
/// drawn once, never moving).
#[derive(Default)]
struct Tree {
    bars: Vec<(ProcessName, String, ProgressBar)>,
    live: Vec<(ProcessName, ProgressBar)>,
    frozen: Vec<ProgressBar>,
}

impl Tree {
    /// The SUCCESS's face: every bar swaps to the green terminal and
    /// STAYS — a walk that landed keeps speaking — its line speaking
    /// the verb's bare words (the stage annotation leaves with the
    /// walk; the world's state at the terminal is still mid-flip, no
    /// truth to re-state), the receipt lines printing beneath. The
    /// text rows clear: the receipt owns the words.
    fn conclude(&self, face: &'static Spinner, verb_ing: &str) {
        for (name, prefix, bar) in &self.bars {
            bar.set_style(spinner_style(prefix, face, Some(throb::Outcome::Succeeded)));
            bar.finish_with_message(bar_message(verb_ing, name, None));
        }
        for (_, row) in &self.live {
            row.finish_and_clear();
        }
        for row in &self.frozen {
            row.finish_and_clear();
        }
    }

    /// The failure's shape: the node that actually failed KEEPS its
    /// line — frozen at the red terminal, the verdict below naming it
    /// — the rest clear. `None` is the daemon's own death mid-walk:
    /// no verdict ever names a node, so every bar wears the failure
    /// face and stays (the story died under the whole tree).
    fn abandon(&self, node: Option<&ProcessName>, face: &'static Spinner) {
        let failed = |name: &ProcessName| node.is_none_or(|failed| name == failed);
        for (name, prefix, bar) in &self.bars {
            if failed(name) {
                bar.set_style(spinner_style(prefix, face, Some(throb::Outcome::Failed)));
                bar.abandon();
            } else {
                bar.finish_and_clear();
            }
        }
        for (name, row) in &self.live {
            if node.is_some() && failed(name) {
                row.abandon();
            } else {
                row.finish_and_clear();
            }
        }
        for row in &self.frozen {
            row.finish_and_clear();
        }
    }

    /// The hub's garnish beat: the live rows re-read their truth.
    fn repaint(&self, summaries: &[ProcessSummary]) {
        for (name, row) in &self.live {
            if let Some(summary) = summaries.iter().find(|summary| &summary.name == name) {
                row.set_message(row_text(summary));
            }
        }
    }
}

/// Draw the plan onto the multi-bar: bars spin (the shared throbber's
/// glyphs, the prefix riding the template so the messages stay pure
/// words), rows stand still.
fn rise(
    multi: &MultiProgress,
    summaries: &[ProcessSummary],
    targets: &[ProcessName],
    verb_ing: &str,
    face: &'static Spinner,
) -> Tree {
    let mut tree = Tree::default();
    for line in skeleton(summaries, targets, verb_ing, None) {
        if line.bar {
            let bar = multi.add(ProgressBar::new_spinner());
            bar.set_style(spinner_style(&line.prefix, face, None));
            bar.set_message(line.text);
            bar.enable_steady_tick(throb::STEP);
            tree.bars
                .push((line.name.clone(), line.prefix.clone(), bar));
        } else {
            let row = multi.add(ProgressBar::hidden());
            row.set_style(row_style(&line.prefix));
            row.set_message(line.text);
            if line.live {
                tree.live.push((line.name, row));
            } else {
                tree.frozen.push(row);
            }
        }
    }
    tree
}

/// The bar's face: the walk's rolled template — its glyphs tick the
/// spinner while the prefix rides the template so the messages stay
/// pure words. Each tick string carries its own glyph's color codes
/// (anstyle renders; the draw target is a real terminal — the tree
/// face never draws on a pipe, so the codes can't leak). The face's
/// TERMINAL glyph closes the list: indicatif's finish shows the last
/// tick string and its live walk cycles all the others, so the
/// conclusion swaps the glyph in place — green success or red
/// failure per the verdict — without a stroke ever disappearing
/// mid-arc.
fn spinner_style(
    prefix: &str,
    face: &'static Spinner,
    finish: Option<throb::Outcome>,
) -> ProgressStyle {
    let ticks: Vec<String> = face
        .glyphs
        .iter()
        .enumerate()
        .map(|(tick, glyph)| match face.color(tick) {
            None => glyph.to_string(),
            Some(color) => {
                let style = Style::new().fg_color(Some(color));
                format!("{}{glyph}{}", style.render(), style.render_reset())
            }
        })
        .collect();
    // The finish slot: the verdict's terminal glyph in its semantic
    // color, riding last where indicatif's finish reads it. A live
    // style (no verdict yet) parks the success terminal there — the
    // live cycle never reaches the last entry, and the conclusion
    // re-cuts the style with the verdict's own before finishing.
    let (glyph, color) = face.terminal(finish.unwrap_or(throb::Outcome::Succeeded));
    let terminal = {
        let style = Style::new().fg_color(Some(color));
        format!("{}{glyph}{}", style.render(), style.render_reset())
    };
    let mut all = ticks;
    all.push(terminal);
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    ProgressStyle::with_template(&format!("{{spinner}} {prefix}{{msg}}"))
        .expect("the bar template is static")
        .tick_strings(&refs)
}

/// A row's face: the prefix and the message, no tick — the line moves
/// only when the hub knocks.
fn row_style(prefix: &str) -> ProgressStyle {
    ProgressStyle::with_template(&format!("{prefix}{{msg}}")).expect("the row template is static")
}

/// The stage's word — the wire's hyphenated vocabulary, verbatim.
fn stage_word(frame: &WalkProgress) -> Option<&'static str> {
    match frame {
        WalkProgress::WaitingHealthyDeps => Some("waiting-healthy-deps"),
        WalkProgress::WaitingNewDeps => Some("waiting-new-deps"),
        WalkProgress::WaitingKill => Some("waiting-kill"),
        WalkProgress::WaitingPostmortem => Some("waiting-postmortem"),
        WalkProgress::WaitingPreSpawn => Some("waiting-pre-spawn"),
        WalkProgress::WaitingSpawn => Some("waiting-spawn"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::skeleton;
    use super::verb_ing;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;

    /// One projected line — (spins, prefix, words) — the assertion
    /// shape for the golden lines below.
    fn golden(lines: &[super::PlanLine]) -> Vec<(bool, String, String)> {
        lines
            .iter()
            .map(|line| (line.bar, line.prefix.clone(), line.text.clone()))
            .collect()
    }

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

    fn dep(name: &str, deps: &[&str]) -> ProcessSummary {
        let mut summary = summary(name, State::Alive);
        summary.depends_on = deps.iter().map(|dep| ProcessName::new(*dep)).collect();
        summary
    }

    fn targets(names: &[&str]) -> Vec<ProcessName> {
        names.iter().map(|name| ProcessName::new(*name)).collect()
    }

    /// The sketch's own shape: a target's bar, its dependency closure
    /// beneath as static rows — branch glyphs, one indent, the facts
    /// the summaries carry.
    #[test]
    fn the_closure_rows_render_the_sketch() {
        let summaries = vec![
            dep("web", &["postgres", "redis"]),
            summary("postgres", State::Alive),
            summary("redis", State::Summoning),
        ];
        let lines = skeleton(&summaries, &targets(&["web"]), "restarting", None);
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting web".to_owned()),
                (false, "   ├─ ".to_owned(), "postgres · alive".to_owned()),
                (false, "   └─ ".to_owned(), "redis · summoning".to_owned()),
            ],
            "the sketch: the bar, then the closure's rows: {lines:?}"
        );
        // The rows are the hub's garnish; the bar is not.
        assert!(lines[1].live && lines[2].live && !lines[0].live);
    }

    /// The cast law: dep edges among the validated targets nest the
    /// bars — the nested target spins under its dependent.
    #[test]
    fn the_bars_nest_per_the_edges_among_the_targets() {
        let summaries = vec![dep("api", &["postgres"]), summary("postgres", State::Alive)];
        let lines = skeleton(
            &summaries,
            &targets(&["api", "postgres"]),
            "restarting",
            None,
        );
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting api".to_owned()),
                (true, "   └─ ".to_owned(), "restarting postgres".to_owned()),
            ],
            "the edge among the targets nests the bars: {lines:?}"
        );
    }

    /// No edges among the targets: the bars stay flat, each followed
    /// by its own closure's rows.
    #[test]
    fn flat_without_edges() {
        let summaries = vec![
            dep("alpha", &["db1"]),
            dep("beta", &["db2"]),
            summary("db1", State::Alive),
            summary("db2", State::Alive),
        ];
        let lines = skeleton(&summaries, &targets(&["alpha", "beta"]), "restarting", None);
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting alpha".to_owned()),
                (false, "   └─ ".to_owned(), "db1 · alive".to_owned()),
                (true, "".to_owned(), "restarting beta".to_owned()),
                (false, "   └─ ".to_owned(), "db2 · alive".to_owned()),
            ],
            "a flat cast: bars beside each other, rows beneath: {lines:?}"
        );
    }

    /// A dep shared by two targets draws once — under the first — and
    /// the second references it, the status tree's own dialect.
    #[test]
    fn a_shared_dep_draws_once_and_references_the_rest() {
        let summaries = vec![
            dep("api", &["redis"]),
            dep("web", &["redis"]),
            summary("redis", State::Alive),
        ];
        let lines = skeleton(&summaries, &targets(&["api", "web"]), "restarting", None);
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting api".to_owned()),
                (false, "   └─ ".to_owned(), "redis · alive".to_owned()),
                (true, "".to_owned(), "restarting web".to_owned()),
                (
                    false,
                    "   └─ ".to_owned(),
                    "↪ redis (already drawn)".to_owned()
                ),
            ],
            "each process exactly once; the rest reference: {lines:?}"
        );
        assert!(!lines[3].live, "the reference never repaints");
    }

    /// A validated root that is also another root's dep renders at
    /// its own top level — the root beats the nested mention.
    #[test]
    fn a_root_that_is_also_a_dep_renders_at_its_own_level() {
        let summaries = vec![dep("api", &["postgres"]), summary("postgres", State::Alive)];
        let lines = skeleton(
            &summaries,
            &targets(&["postgres", "api"]),
            "restarting",
            None,
        );
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting postgres".to_owned()),
                (true, "".to_owned(), "restarting api".to_owned()),
                (
                    false,
                    "   └─ ".to_owned(),
                    "↪ postgres (already drawn)".to_owned()
                ),
            ],
            "the root keeps its own level: {lines:?}"
        );
    }

    /// A dep the snapshot does not know names itself — never a panic,
    /// never a silence.
    #[test]
    fn an_unknown_dep_names_itself() {
        let summaries = vec![dep("alpha", &["ghost"])];
        let lines = skeleton(&summaries, &targets(&["alpha"]), "restarting", None);
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting alpha".to_owned()),
                (
                    false,
                    "   └─ ".to_owned(),
                    "↪ ghost (unknown process)".to_owned()
                ),
            ],
            "the unknown dep is named, not drawn: {lines:?}"
        );
    }

    /// The walk's stages aggregate over the whole affected set — the
    /// word annotates EVERY bar together.
    #[test]
    fn the_stage_word_annotates_every_target_bar() {
        let summaries = vec![dep("api", &["postgres"]), summary("postgres", State::Alive)];
        let lines = skeleton(
            &summaries,
            &targets(&["api", "postgres"]),
            "restarting",
            Some("waiting-spawn"),
        );
        assert_eq!(
            golden(&lines),
            vec![
                (
                    true,
                    "".to_owned(),
                    "restarting api (waiting-spawn)".to_owned()
                ),
                (
                    true,
                    "   └─ ".to_owned(),
                    "restarting postgres (waiting-spawn)".to_owned()
                ),
            ],
            "all bars advance together: {lines:?}"
        );
    }

    /// The continuation glyphs follow the status tree's arithmetic:
    /// an ancestor that keeps siblings carries `│` past its subtree.
    #[test]
    fn the_continuation_glyphs_follow_the_status_tree() {
        let summaries = vec![
            dep("api", &["postgres", "redis"]),
            dep("postgres", &["dbctl"]),
            summary("dbctl", State::Alive),
            summary("redis", State::Alive),
        ];
        let lines = skeleton(
            &summaries,
            &targets(&["api", "postgres"]),
            "restarting",
            None,
        );
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "restarting api".to_owned()),
                (true, "   ├─ ".to_owned(), "restarting postgres".to_owned()),
                (false, "   │  └─ ".to_owned(), "dbctl · alive".to_owned()),
                (false, "   └─ ".to_owned(), "redis · alive".to_owned()),
            ],
            "the nested bar's subtree carries the ancestor's `│`: {lines:?}"
        );
    }

    /// A row speaks the facts the summary carries — preset, state,
    /// pid — and the absent ones spend no cells.
    #[test]
    fn rows_speak_the_facts_the_summary_carries() {
        let mut dressed = summary("postgres", State::Alive);
        dressed.active_preset = Some(PresetName::new("production"));
        dressed.pid = Some(4121);
        let idle = summary("api", State::Idle);
        let summaries = vec![dep("web", &["postgres", "api"]), dressed, idle];
        let lines = skeleton(&summaries, &targets(&["web"]), "restarting", None);
        let words: Vec<String> = lines.iter().map(|line| line.text.clone()).collect();
        assert_eq!(
            words,
            vec![
                "restarting web".to_owned(),
                "api · idle".to_owned(),
                "postgres · [production] · alive · pid 4121".to_owned(),
            ],
            "the fact chain, the absent facts spent no cells: {words:?}"
        );
    }

    /// The bar's word follows the verb: `pinning`, `restarting`, and
    /// the batch's own name still means a restart.
    #[test]
    fn the_ing_word_follows_the_verb() {
        assert_eq!(verb_ing("pin"), "pinning");
        assert_eq!(verb_ing("restart"), "restarting");
        assert_eq!(verb_ing("batch revive"), "restarting");
    }

    /// A cyclic return edge already seen above speaks `name · (deduped)`
    /// (distinct from a non-cyclic repeat's `already drawn`).
    #[test]
    fn a_cyclic_back_edge_speaks_deduped() {
        let mut a = dep("a", &["b"]);
        a.cyclic = vec![ProcessName::new("b")];
        let mut b = dep("b", &["a"]);
        b.cyclic = vec![ProcessName::new("a")];
        let lines = skeleton(&[a, b], &targets(&["a"]), "pinning", None);
        assert_eq!(
            golden(&lines),
            vec![
                (true, "".to_owned(), "pinning a".to_owned()),
                (false, "   └─ ".to_owned(), "b · alive".to_owned()),
                (false, "      └─ ".to_owned(), "a · (deduped)".to_owned()),
            ],
            "cyclic back-edge speaks (deduped): {lines:?}"
        );
    }
}
