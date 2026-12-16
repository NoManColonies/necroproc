//! Client verbs: connect (auto-summoning on first use), the
//! read-only surface — `status`, `describe [NAME]`, `tail
//! [--history]`, `dump`, `attach` — the control verbs — `pin`, `unpin`,
//! `restart`, `shutdown` — and the config family — `config
//! verify/apply/discard/rescan`, the daemon-bound four sharing the
//! does-nothing posture (a one-probe connection, no summon: nothing
//! to act on without a daemon, exit 0) while `verify` falls back to
//! judging the file alone — thin rides over the rpc client. Every line
//! is plain English; the only decoration is the
//! glyph palette (`glyphs.rs`: ASCII by default, `--nerd-font` opt-in)
//! on state icons, pin markers, per-name verb lines, and the error
//! prefix — headers and tallies stay glyph-less; the palette's
//! spinner set is the throbbers' faces, the walk rolling one face
//! per invocation (`throb.rs`). The status
//! tree, the control verbs' per-name lines, and the error prefix also
//! carry the role styles (`style.rs`), written through an
//! `anstream::AutoStream` that adapts to the terminal's conventions and
//! strips the codes when the destination is a pipe or file. The
//! streamed verbs' progress face lives in `progress.rs` — plain dim
//! lines under a pipe; on a terminal, the walk's tree on stderr (one
//! throbber per validated target, the closure beneath as the
//! lifecycle hub's live rows).
//!
//! Verbs are async and return [`cli::Error`]; `main` owns the runtime and
//! maps the result onto the exit code (main stays a dispatcher).
//! Streams write straight to stdout — raw PTY bytes, ANSI intact —
//! and never buffer a whole follow.
//! THE STYLED-CHROME BOUNDARY: the styled stream wraps ONLY chrome (the status
//! tree); the passthrough verbs (`tail`/`dump`) keep writing
//! raw bytes to std stdout, because AutoStream would strip the CHILD's
//! ANSI when stdout is a pipe — `dump | cat` must keep the child's
//! colors (attach renders instead — the parser's screen, chrome-free).
//! The input rule: no stdin FORWARDING anywhere — the verbs never
//! speak to the child; attach's viewer handles its LOCAL keys (wheel
//! scroll, ctrl-c/q quit), everything else stays input-free.

pub mod describe;
pub mod glyphs;
pub mod progress;
pub mod status;
pub mod style;
pub mod throb;

use std::io::Write;
use std::io::stdout;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::EnableMouseCapture;
use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyCode;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::enable_raw_mode;
use snafu::IntoError;
use snafu::prelude::*;
use tokio_stream::StreamExt;

use crate::cli::glyphs::Glyphs;
use crate::cli::progress::connect_streaming;
use crate::cli::progress::pump_progress;
use crate::cli::style::Styles;
use crate::config;
use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::tui::PaneScreen;
use crate::tui::fresh_parser;
use crate::tui::restore_shell;
use crate::tui::scrolled;
use crate::tui::wheel_delta;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::prelude::Widget;
use tui_term::widget::PseudoTerminal;
use vt100::Parser;

use crate::error::cli::Error;
use crate::error::cli::IoSnafu;
use crate::error::cli::VerdictSnafu;
use crate::error::client::ClientError;
use crate::error::client::StreamEndedSnafu;
use crate::error::client::SummonSnafu;
use crate::error::connect::ConnectError;
use crate::rpc;
use crate::rpc::Client;
use crate::rpc::ConnectOptions;
use crate::rpc::SummonSpec;
use crate::rpc::VersionVerdict;
use crate::wire::ApplyConfigResponse;
use crate::wire::DiscardConfigResponse;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::PinRequest;
use crate::wire::ProcessesSnapshot;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ScreenGeometry;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::WalkReceipt;

/// Connect to the daemon, raising it on first use: every client
/// surface auto-summons. The socket is DISCOVERED, not assumed — the
/// client resolves the config file with the same search the daemon
/// boots by, reads only its `server.socket` field, and layers it through
/// the same env > YAML > default chain (`config::client`), so a custom
/// socket never strands the client (or summons a rival daemon). An
/// explicit `--config` pins the whole story (daemon parity): that file
/// is both the discovery answer and the summon's boot file — and like
/// `daemon --config`, a file that cannot be read fails the surface.
/// The catalog stays server-owned: the summoner judges the file ONCE,
/// as a boot pre-flight (the shared pipeline, nothing read out of it) —
/// a fault the daemon would die on is named before anything execs, and
/// a search that found nothing is named too (the XDG slot's absence,
/// the seed taught — `rpc::summon`'s never-found verdict), and once a
/// daemon answers, it is the authority (a broken on-disk catalog
/// never blocks connecting).
///
/// The error is the shared [`ConnectError`] pair — the verbs' `?` maps it
/// through the `From` beside `cli::Error`, and the TUI rides
/// the same bare `?` onto its own enum: one story, two voices, no
/// per-surface drift.
pub async fn connect(config: Option<&Path>) -> Result<Client, ConnectError> {
    let target = config::resolve_client_target(config)?;
    let exe = std::env::current_exe().context(SummonSnafu)?;
    let options = ConnectOptions {
        summon: Some(SummonSpec {
            exe,
            config: target.config,
            env_files: Vec::new(),
        }),
        ..ConnectOptions::default()
    };
    Ok(rpc::connect(&target.socket, &options).await?)
}

/// THE VERSION FACE — the mismatch checker's CLI warning, spoken by
/// every daemon-bound verb right after its connect (the ONE skip is
/// `shutdown`: the warning never gates its own remedy). SOFT: the verb
/// proceeds; stderr carries the yellow warning — the daemon's
/// self-named version diverging from this client's own (UNKNOWN — no
/// version named — diverges too) — then the remedy as two commands,
/// the socket-selecting arg inlined when the caller holds one
/// (`--config X` targets the same daemon by the same pinned file; a
/// bare remedy runs the same search and finds the same daemon).
pub(crate) fn warn_version_mismatch(client: &Client, config: Option<&Path>, command: &str) {
    if let Some(prose) = version_warning_prose(client.daemon_version(), config, command) {
        anstream::eprint!("{}", Styles::STYLED.warn_line(prose));
    }
}

/// The warning's PROSE — `None` is the matched world (the faces' only
/// silence). Pure in `(daemon_version, config, command)` so the pin
/// speaks the exact face: the fact line (both versions named; UNKNOWN
/// says so), then the remedy's two commands with the `--config` arg
/// inlined when held, bare otherwise.
fn version_warning_prose(
    daemon_version: Option<&str>,
    config: Option<&Path>,
    command: &str,
) -> Option<String> {
    let own = env!("CARGO_PKG_VERSION");
    let fact = match crate::rpc::version_verdict(own, daemon_version) {
        VersionVerdict::Matched => return None,
        VersionVerdict::Diverged { daemon } => format!(
            "version mismatch — the daemon answers from {daemon}, this client is {own}; restart it:"
        ),
        VersionVerdict::Unknown => format!(
            "version mismatch — the daemon answers from an unknown version (older than this check), this client is {own}; restart it:"
        ),
    };
    let select = config
        .map(|path| format!(" --config {}", path.display()))
        .unwrap_or_default();
    Some(format!(
        "{fact}\n  necroproc{select} shutdown\n  necroproc{select} {command}"
    ))
}

/// `status [NAME]` — fetch the snapshot, render the forest tree (the
/// whole forest, or one NAME's closure alone), print it. The styled
/// table renders the roles in; the anstream stdout decides
/// whether the codes ship (a TTY keeps them, a pipe strips them — the
/// goldens and greps all see plain bytes).
pub async fn status(
    name: Option<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    let client = connect(config).await?;
    warn_version_mismatch(&client, config, "status");
    let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
    let tree = match name.as_deref() {
        None => status::render(&snapshot, glyphs, &Styles::STYLED),
        Some(name) => status::render_focused(&snapshot, name, glyphs, &Styles::STYLED)?,
    };
    let mut out = anstream::stdout();
    emit(&mut out, tree.as_bytes())
}

/// `pin <names…> [--preset]` — the preset-selection verb: pin each
/// root, and the daemon walks the whole gated topological raise. The
/// verb rides the progress stream: the walk's stages annotate its
/// face as it passes them (the closure's merged dep stage once, no
/// matter how deep), and the conclusion carries the per-root lines —
/// the preset the pin RESOLVED to — plus one finish line. When the
/// lines print, the circle is already standing. A walk that fails
/// mid-air ends the verb on its verdict (exit non-zero).
/// The categories aim's parse: comma-delimited, entries
/// whitespace-trimmed. Positional names beside the flag refuse the
/// mix — the verb takes ONE aim; a list that parses to nothing
/// refuses too (`--categories ,` aimed at nothing).
fn parse_categories(
    verb: &'static str,
    names: &[String],
    categories: Option<String>,
) -> Result<Vec<String>, Error> {
    let Some(list) = categories else {
        return Ok(Vec::new());
    };
    if !names.is_empty() {
        return Err(VerdictSnafu {
            message: format!("{verb} takes names or categories, not both"),
        }
        .build());
    }
    let parsed: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(String::from)
        .collect();
    if parsed.is_empty() {
        return Err(VerdictSnafu {
            message: format!("--categories named nothing to {verb}"),
        }
        .build());
    }
    Ok(parsed)
}

pub async fn pin(
    names: Vec<String>,
    categories: Option<String>,
    preset: Option<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    // THE ONE-AIM LAW, then the spoken drop: `--preset` seats only on
    // the SINGLE-NAME pin — a category aim and a multi-name pin both
    // IGNORE it and speak the drop (no single preset can be known to
    // fit every process); the daemon drops the flag regardless, the
    // sweep arming every non-pinned target its own default.
    let categories = parse_categories("pin", &names, categories)?;
    let preset = if !categories.is_empty() {
        if let Some(spoken) = &preset {
            eprintln!("--preset {spoken} ignored — pinning by category");
        }
        None
    } else if names.len() > 1 {
        if let Some(spoken) = &preset {
            eprintln!(
                "--preset {spoken} ignored — pinning {} processes",
                names.len()
            );
        }
        None
    } else {
        preset
    };
    // One roll per walk: the connect throbber and every bar share the
    // face (the ASCII column's single template makes the roll the
    // identity under the default).
    let face = throb::roll(glyphs.spinners);
    let client = connect_streaming(config, face).await?;
    let mut command = format!("pin {}", names.join(" "));
    if !categories.is_empty() {
        command.push_str(&format!(" --categories {}", categories.join(",")));
    }
    if let Some(preset) = &preset {
        command.push_str(&format!(" --preset {preset}"));
    }
    warn_version_mismatch(&client, config, &command);
    let request = PinRequest {
        names: names.into_iter().map(ProcessName::new).collect(),
        preset: preset.map(PresetName::new),
        categories: categories.into_iter().map(CategoryName::new).collect(),
    };
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    let mut stream = client.post_sse("/pin", &request).await?;
    let receipt =
        pump_progress(&mut stream, &client, "pin", "/pin", &mut out, styles, face).await?;
    let WalkReceipt::Pin(reply) = receipt else {
        return Err(wrong_receipt("/pin"));
    };
    for pinned in &reply.pinned {
        emit(
            &mut out,
            styles
                .pinned_line(glyphs, &pinned.name, &pinned.preset)
                .as_bytes(),
        )?;
    }
    let count = reply.pinned.len();
    emit(
        &mut out,
        format!(
            "{count} process{} pinned\n",
            if count == 1 { "" } else { "es" }
        )
        .as_bytes(),
    )
}

/// `unpin <names…>` — release each pin (the unpin latch: the process stops only
/// when nothing else holds it, so a name may live on unpinned). The
/// lines ride the styled stream (names bold); the tally stays plain.
pub async fn unpin(
    names: Vec<String>,
    categories: Option<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    // THE ONE-AIM LAW: the pin handler's shape, the latch walk beneath.
    let categories = parse_categories("unpin", &names, categories)?;
    let client = connect(config).await?;
    let mut command = format!("unpin {}", names.join(" "));
    if !categories.is_empty() {
        command.push_str(&format!(" --categories {}", categories.join(",")));
    }
    warn_version_mismatch(&client, config, &command);
    let request = UnpinRequest {
        names: names.into_iter().map(ProcessName::new).collect(),
        categories: categories.into_iter().map(CategoryName::new).collect(),
    };
    let reply: UnpinResponse = client.post_json("/unpin", &request).await?;
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    for name in &reply.unpinned {
        emit(&mut out, styles.unpinned_line(glyphs, name).as_bytes())?;
    }
    let count = reply.unpinned.len();
    emit(
        &mut out,
        format!("{count} pin{} released\n", plural(count)).as_bytes(),
    )
}

/// `restart <names…>` — the corrective rite per name: kill, then
/// raise again with a fresh attempt on the same slot. Names run in
/// order and fail fast: a refused name ends the walk, earlier revivals
/// stand. Each rite rides its progress stream — the stages (kill,
/// postmortem, pre-spawn, spawn) annotate its face as the walk passes
/// them, then the attempt line (names bold, the attempt parenthetical
/// dim as a fact annotation).
pub async fn restart(
    names: Vec<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    // One roll per invocation: every walk of the batch breathes alike.
    let face = throb::roll(glyphs.spinners);
    let client = connect_streaming(config, face).await?;
    warn_version_mismatch(&client, config, &format!("restart {}", names.join(" ")));
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    for name in names {
        let route = format!("/processes/{name}/restart");
        let mut stream = client.post_sse(&route, &()).await?;
        let receipt = pump_progress(
            &mut stream,
            &client,
            "restart",
            &route,
            &mut out,
            styles,
            face,
        )
        .await?;
        let WalkReceipt::Restart(reply) = receipt else {
            return Err(wrong_receipt(&route));
        };
        emit(
            &mut out,
            styles.restarted_line(&reply.name, reply.attempt).as_bytes(),
        )?;
    }
    Ok(())
}

/// `revive` — the batch rite: revive every failed process in
/// ONE daemon pass, each rite its own walk. The verb rides the
/// progress stream: `validated` names the kicked set, the walks'
/// stages annotate its face as they pass, and the batch's terminal
/// carries the kicked receipt's lines. A world with no corpses refuses
/// 409 before anything streams, and the error speaks it.
pub async fn revive(glyphs: &'static Glyphs, config: Option<&Path>) -> Result<(), Error> {
    let face = throb::roll(glyphs.spinners);
    let client = connect_streaming(config, face).await?;
    warn_version_mismatch(&client, config, "revive");
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    let route = "/processes/revive";
    let mut stream = client.post_sse(route, &()).await?;
    let receipt = pump_progress(
        &mut stream,
        &client,
        "batch revive",
        route,
        &mut out,
        styles,
        face,
    )
    .await?;
    let WalkReceipt::Revive(reply) = receipt else {
        return Err(wrong_receipt(route));
    };
    for name in &reply.kicked {
        emit(&mut out, styles.kicked_line(name).as_bytes())?;
    }
    let count = reply.kicked.len();
    emit(
        &mut out,
        format!("{count} walk{} kicked\n", plural(count)).as_bytes(),
    )
}

/// A terminal receipt the route could not have promised — a wire bug,
/// fail loud.
fn wrong_receipt(route: &str) -> Error {
    VerdictSnafu {
        message: format!("the daemon sent the wrong receipt for {route}"),
    }
    .build()
}

/// The daemon-bound family's probe: resolve the target, then ONE
/// health probe with NO summon and NO retry window — a daemon answers
/// or the verb has nothing to act on. `Ok(None)`: nothing is
/// listening; `Ok(Some(client))`: the daemon, live.
///
/// This is the does-nothing shape's foundation: `apply`, `discard`,
/// `rescan`, and `shutdown` skip the auto-summon — there is no pending
/// change without a daemon to hold one, and raising a daemon just to
/// no-op it would be absurd. `verify` probes the same way (its
/// fallback IS its no-daemon face): a pre-flight raising a daemon
/// could only ever hear "nothing pending" back.
async fn probe(config: Option<&Path>) -> Result<Option<Client>, Error> {
    let target = config::resolve_client_target(config)?;
    let options = ConnectOptions {
        window: Duration::ZERO,
        summon: None,
    };
    match rpc::connect(&target.socket, &options).await {
        Ok(client) => Ok(Some(client)),
        Err(ClientError::Connect { .. }) => Ok(None),
        Err(source) => Err(source.into()),
    }
}

/// The does-nothing face: one dim note on stdout, exit 0. The verb had
/// nothing to act on, and raised nothing to act on.
fn no_daemon(what: &str) -> Result<(), Error> {
    let mut out = anstream::stdout();
    emit(
        &mut out,
        Styles::STYLED
            .note_line(format!("no daemon is running — {what}"))
            .as_bytes(),
    )
}

/// The config family's refusal face: an Api refusal's message alone
/// rides the error line — the daemon's own words, no route or status
/// prose. Any other transport failure rides through unchanged.
fn refusal(error: ClientError) -> Error {
    match error {
        ClientError::Api { message, .. } => VerdictSnafu { message }.build(),
        other => other.into(),
    }
}

/// The pending story's three faces — `verify`'s and `rescan`'s shared
/// verdict renderer. NONE and PENDING print one plain line (exit 0 —
/// the scriptable law: valid, whatever the pending); ERROR is the
/// loader's verdict VERBATIM riding the error line, exit non-zero.
fn render_pending(pending: PendingConfig) -> Result<(), Error> {
    let mut out = anstream::stdout();
    match pending {
        PendingConfig::None => emit(&mut out, "config ok — nothing pending\n".as_bytes()),
        PendingConfig::Pending { digest } => emit(
            &mut out,
            format!("config ok — a change is pending (digest {digest})\n").as_bytes(),
        ),
        PendingConfig::Error { message } => Err(VerdictSnafu { message }.build()),
    }
}

/// A diff class's names, comma-joined for the receipt line.
fn joined(names: &[ProcessName]) -> String {
    names
        .iter()
        .map(|name| name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `config verify` — the pre-flight: is the edited config valid, is
/// anything deprecated, and is anything pending? With a daemon, the
/// pending story's three faces (the deprecations judged LOCALLY and
/// best-effort — the daemon is the authority on the verdict, the file
/// is the authority on the registry). Without one, the verdict covers
/// the file alone (see [`verify_file`]) — the family's one fallback.
pub async fn config_verify(config: Option<&Path>) -> Result<(), Error> {
    match probe(config).await? {
        Some(client) => {
            warn_version_mismatch(&client, config, "config verify");
            // The local pipeline, run purely for the deprecations: the
            // same strokes the no-daemon face runs, so both faces teach
            // identically. Best-effort — a file the local pipeline
            // refuses is the DAEMON'S pending ERROR face to speak (the
            // verdict verbatim), never this lint's to preempt.
            let deprecations = local_deprecations(config);
            render_deprecations(&deprecations)?;
            let reply: PendingConfigResponse = client.get_json("/config/pending").await?;
            render_pending(reply.pending)
        }
        None => verify_file(config),
    }
}

/// The with-daemon face's local lint, best-effort: the config
/// discovery's file through the boot pipeline, the sightings kept.
/// A discovery or pipeline fault renders nothing — when a daemon is
/// up, its ledger holds the file's authoritative verdict, and a
/// pre-flight lint never outranks it. Nothing found anywhere in the
/// search? Nothing to lint.
fn local_deprecations(config: Option<&Path>) -> Vec<config::Deprecation> {
    let Ok(target) = config::resolve_client_target(config) else {
        return Vec::new();
    };
    let Some(path) = target.config else {
        return Vec::new();
    };
    config::boot_pipeline(&path).unwrap_or_default()
}

/// The registry's verify voice: one styled warning line per sighting,
/// stdout beside the verdict — exit 0, warnings never fail the
/// pre-flight.
fn render_deprecations(deprecations: &[config::Deprecation]) -> Result<(), Error> {
    if deprecations.is_empty() {
        return Ok(());
    }
    let mut out = anstream::stdout();
    for deprecation in deprecations {
        emit(&mut out, Styles::STYLED.warn_line(deprecation).as_bytes())?;
    }
    Ok(())
}

/// The no-daemon verdict: the boot pipeline over the file discovery
/// found — the shared [`config::boot_pipeline`], the ONE pipeline the
/// summon pre-flight speaks too, so the client's two judges of a config
/// file are literally the same strokes a daemon boot runs. No file
/// exists anywhere in the search? The daemon would boot the defaults —
/// the clean face stands. The `[server]` parser defaults are absent for
/// a pre-flight (no flags, no auto-exec'er) — the ladder's floor rules,
/// as an unscanned boot would.
fn verify_file(config: Option<&Path>) -> Result<(), Error> {
    let target = config::resolve_client_target(config)?;
    let Some(path) = target.config else {
        return render_pending(PendingConfig::None);
    };
    let deprecations = config::boot_pipeline(&path)?;
    render_deprecations(&deprecations)?;
    render_pending(PendingConfig::None)
}

/// `config apply` — the acknowledgement: the pending change swaps into
/// CURRENT and the diff runs over the catalog. The receipt is the
/// digest's finish line, then the diff's classes — a class line only
/// when it has names, so a sync-only apply is one line. 409 with
/// nothing pending (or a pending ERROR) renders as the themed
/// refusal. NO daemon → does nothing: no auto-summon, the note, exit 0.
pub async fn config_apply(config: Option<&Path>) -> Result<(), Error> {
    let Some(client) = probe(config).await? else {
        return no_daemon("there is no pending change to apply");
    };
    warn_version_mismatch(&client, config, "config apply");
    let reply: ApplyConfigResponse = client
        .post_json("/config/apply", &())
        .await
        .map_err(refusal)?;
    let diff = reply.diff;
    let mut out = anstream::stdout();
    emit(
        &mut out,
        format!("config applied (digest {})\n", reply.digest).as_bytes(),
    )?;
    for (label, names) in [
        ("released", &diff.released),
        ("restarted", &diff.restarted),
        ("added", &diff.added),
    ] {
        if names.is_empty() {
            continue;
        }
        emit(
            &mut out,
            Styles::STYLED
                .note_line(format!("{label}: {}", joined(names)))
                .as_bytes(),
        )?;
    }
    Ok(())
}

/// `config discard` — the rejection: the pending change is thrown away
/// (the file on disk untouched; the daemon keeps respecting the old
/// config). 409 with nothing pending → the themed refusal. NO daemon →
/// the does-nothing shape.
pub async fn config_discard(config: Option<&Path>) -> Result<(), Error> {
    let Some(client) = probe(config).await? else {
        return no_daemon("there is no pending change to discard");
    };
    warn_version_mismatch(&client, config, "config discard");
    client
        .post_json::<_, DiscardConfigResponse>("/config/discard", &())
        .await
        .map_err(refusal)?;
    emit(&mut stdout(), "config change discarded\n".as_bytes())
}

/// `config rescan` — the manual stroke: the daemon re-runs the
/// watcher's scan on demand — the accidental-discard rescue (the
/// pending was dropped from the daemon's memory; the file on disk
/// still speaks the new config). The reply is the POST-scan pending
/// state, rendered as verify's three faces. NO daemon → the
/// does-nothing shape: there is nothing to rescan but the daemon's own
/// memory of the file.
pub async fn config_rescan(config: Option<&Path>) -> Result<(), Error> {
    let Some(client) = probe(config).await? else {
        return no_daemon("there is nothing to rescan");
    };
    warn_version_mismatch(&client, config, "config rescan");
    let reply: PendingConfigResponse = client
        .post_json("/config/rescan", &())
        .await
        .map_err(refusal)?;
    render_pending(reply.pending)
}

/// `shutdown` — the polite goodbye: the daemon releases every pin,
/// lets the cascade run to its end (every child dead and reaped), then
/// exits. The reply's arrival IS the settle — the finish line is true
/// the moment it prints. NO daemon → the daemon-bound family's
/// does-nothing shape: you cannot shut down what does not exist, and
/// raising a daemon to lay it to rest would be the same absurdity
/// twice.
pub async fn shutdown(config: Option<&Path>) -> Result<(), Error> {
    let Some(client) = probe(config).await? else {
        return no_daemon("there is nothing to shut down");
    };
    let reply: ShutdownResponse = client.post_json("/shutdown", &()).await?;
    let line = match reply.unpinned {
        0 => String::from("daemon shut down\n"),
        count => format!("{count} pin{} released — daemon shut down\n", plural(count)),
    };
    emit(&mut stdout(), line.as_bytes())
}

/// The one/many suffix for a finish-line count.
pub(crate) fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// `tail <name> [--history]` — follow a process's PTY output
/// (docker-logs-follow style). The stream always opens with the snapshot;
/// `--history` prints it (screen + scrollback, replayable ANSI — history
/// lands in the terminal's scrollback, the viewport ends live), without
/// it only live bytes from subscribe time on. Follows until interrupted
/// or the daemon goes dark.
///
/// The terminal tail runs on is the child's viewport: it claims
/// the resize seat as a background task — `tail`'s chrome compute is
/// the TUI's logic with ZERO furniture rows (raw passthrough, the
/// child's screen IS the window) — and speaks its geometry when the
/// grant lands, refused silently when a window holds the seat. A
/// SIGWINCH on tail's own window re-speaks the truth while following.
/// The CLI keeps no tracing subscriber, so the ritual's log lines
/// vanish harmlessly — nothing can corrupt the followed stream.
pub async fn tail(name: String, history: bool, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let history_flag = if history { " --history" } else { "" };
    warn_version_mismatch(&client, config, &format!("tail {name}{history_flag}"));
    // The seat conversation names its process: tail follows exactly
    // one, so the aim is born seeded and never moves (the channel's
    // sender drops at once — the ritual parks on the connection alone).
    let (aim_tx, aim_rx) = tokio::sync::watch::channel(Some(ProcessName::new(name.clone())));
    drop(aim_tx);
    let seat_token: crate::tui::SeatToken = Arc::new(parking_lot::Mutex::new(None));
    tokio::spawn(crate::tui::hold_resize_seat(
        client.clone(),
        aim_rx,
        0,
        Some(Arc::clone(&seat_token)),
        // No refused-fact channel: the follower has no strip to
        // speak the contest on — the fact's voice is the window's.
        None,
    ));

    let route = crate::wire::stream::output_route(&name);
    let mut stream = client.output_stream(&name, history).await?;
    let mut out = stdout();

    // SIGWINCH: the viewport moved — the holder speaks the new truth.
    // The SIGINT default stands (the kernel still kills the follower);
    // only the resize interleaves with the follow.
    let mut winch = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())
        .context(IoSnafu)?;
    let mut followed = Box::pin(follow(&mut stream, &route, &name, &mut out));
    loop {
        tokio::select! {
            followed = followed.as_mut() => return followed,
            _ = winch.recv() => {
                // `terminal_size()` reads (rows, cols) — the
                // TIOCGWINSZ order. The token binds before anything
                // awaits: the guard never spans an await point.
                let held = seat_token.lock().clone();
                if let Some(token) = held
                    && let Some((rows, cols)) = crate::util::term::terminal_size()
                {
                    let request = ResizeRequest {
                        process: ProcessName::new(name.clone()),
                        rows: rows.max(1),
                        cols: cols.max(1),
                        token,
                    };
                    if let Err(err) = client
                        .post_json::<ResizeRequest, ResizeResponse>("/resize", &request)
                        .await
                    {
                        tracing::warn!("the resize did not land: {err}");
                    }
                }
            }
        }
    }
}

/// `dump <name>` — fetch the process's current screen (ANSI-colored)
/// and print it; `--history` prepends the stored scrollback. One
/// reply, one write; the stream's trailing cursor restore is part of
/// the render, not an error.
pub async fn dump(name: String, history: bool, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    warn_version_mismatch(&client, config, &format!("dump {name}"));
    let mut route = format!("/processes/{name}/output");
    if history {
        route.push_str("?history=true");
    }
    let bytes = client.get_bytes(&route).await?;
    emit(&mut stdout(), &bytes)
}

/// `attach <name>` — the minimal viewer: raw mode + the alternate
/// screen, a LOCAL vt100 parser seeded by the same SSE snapshot (the
/// replayable ANSI lands in its scrollback), live chunks feeding it —
/// the monitor pane's client-side model. tui-term's `PseudoTerminal`
/// fullscreen, NO chrome: no rules, no horde, no footer — the widget
/// alone. The wheel scrolls the parser's stored scrollback (the
/// monitor's exact math); `q` and ctrl-c end the viewer. No stdin
/// FORWARDING ever — the viewer stays read-only to the child; the
/// LOCAL keys are the viewer's own. The daemon's server-side screen
/// size is the summon truth (no seat, no PTY resize — tail holds the
/// seat, attach never asks); a client-side resize just redraws.
pub async fn attach(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    warn_version_mismatch(&client, config, &format!("attach {name}"));
    // Subscribe BEFORE entering the alternate screen: a 404 for an
    // unknown name must fail on the ordinary terminal, with the ordinary
    // error line. The output stream carries the recovery: attach's
    // parser is replaced on every reset, the new body's snapshot
    // re-seeds it.
    let mut stream = client.output_stream(&name, true).await?;
    let route = crate::wire::stream::output_route(&name);
    // The daemon's server-side screen size is the summon truth: the
    // parser is its exact shape — the same law the monitor's panes
    // wear (a client screen indistinguishable from the server's).
    let geometry: ScreenGeometry = client.get_json(&format!("/screen?process={name}")).await?;
    let mut parser = fresh_parser(&geometry);

    // The TUI's ritual — raw mode, the alternate screen, the mouse
    // wheel. Every fallible step stays on the ordinary terminal.
    enable_raw_mode().context(IoSnafu)?;
    execute!(std::io::stdout(), EnterAlternateScreen, EnableMouseCapture).context(IoSnafu)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout())).context(IoSnafu)?;

    let mut events = EventStream::new();
    let outcome = view(&mut stream, &route, &mut parser, &mut terminal, &mut events).await;
    // The shell gets its view back no matter how the vision ended; after
    // a broken pipe even the restore fails — best effort from here on.
    restore_shell();
    match outcome {
        Ok(()) => {
            eprintln!("detached");
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// The viewer's loop: draw the parser's pane fullscreen, then wait on
/// the three wakes — a fed frame (the snapshot seeds, live bytes
/// continue; drawn next pass), a local event (the wheel scrolls, `q`
/// and ctrl-c quit, a resize redraws), or the signal. The single owner
/// means no lock: the parser is this loop's alone, unlike the
/// monitor's (whose subscription tasks share it under a mutex).
async fn view(
    stream: &mut rpc::output::OutputStream,
    route: &str,
    parser: &mut Parser,
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    events: &mut EventStream,
) -> Result<(), Error> {
    loop {
        terminal
            .draw(|frame| {
                let area = frame.area();
                let pane = PaneScreen::new(parser.screen(), area.height, area.width);
                PseudoTerminal::new(&pane).render(area, frame.buffer_mut());
            })
            .context(IoSnafu)?;
        tokio::select! {
            frame = stream.next() => {
                let Some(item) = frame else {
                    return Err(StreamEndedSnafu {
                        route: route.to_owned(),
                    }
                    .build()
                    .into());
                };
                match item? {
                    rpc::output::Output::Feed(bytes) => parser.process(&bytes),
                    rpc::output::Output::Reset => {
                        // THE GAP: the daemon dropped the body and its
                        // recovery reopened it — the parser is rebuilt
                        // at the old screen's size and scrollback, and
                        // the new body's snapshot re-seeds it; the
                        // loop's top redraws.
                        let (rows, cols) = parser.screen().size();
                        let scrollback = parser.screen().scrollback_len();
                        *parser = Parser::new(rows, cols, scrollback);
                    }
                }
            }
            maybe_event = events.next() => {
                match maybe_event {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        if key.code == KeyCode::Char('q')
                            || (key.code == KeyCode::Char('c')
                                && key.modifiers.contains(KeyModifiers::CONTROL))
                        {
                            return Ok(());
                        }
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        if let Some(delta) = wheel_delta(mouse.kind) {
                            let current = parser.screen().scrollback();
                            parser.screen_mut().set_scrollback(scrolled(current, delta));
                        }
                    }
                    // A resize redraws (the loop top); every other
                    // gesture is nobody's.
                    Some(Ok(_)) => {}
                    // The event source died — detach quietly.
                    _ => return Ok(()),
                }
            }
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
    }
}

/// tail's output-stream loop: write each `Feed` out raw; on `Reset`
/// speak the gap — ONE line on stderr (stdout stays raw for the pipe)
/// — and keep following; the stream's own recovery reopens the body.
/// A stream's end is the daemon going dark — [`ClientError::
/// StreamEnded`]; a broken stdout pipe is the consumer ending the
/// follow on purpose, and quits quietly.
async fn follow(
    stream: &mut rpc::output::OutputStream,
    route: &str,
    name: &str,
    out: &mut impl Write,
) -> Result<(), Error> {
    loop {
        match stream.next().await {
            Some(Ok(rpc::output::Output::Feed(bytes))) => emit(out, &bytes)?,
            Some(Ok(rpc::output::Output::Reset)) => {
                eprintln!(
                    "necroproc: {name}'s output stream dropped — resuming; the bytes the drop took are lost"
                );
            }
            Some(Err(err)) => return Err(err.into()),
            None => {
                return Err(StreamEndedSnafu {
                    route: route.to_owned(),
                }
                .build()
                .into());
            }
        }
    }
}

/// Write + flush a chunk. `BrokenPipe` is the consumer's polite
/// good-bye (`… | head -1`) — an Ok end, not an error.
fn emit(out: &mut impl Write, bytes: &[u8]) -> Result<(), Error> {
    let written = out.write_all(bytes).and_then(|()| out.flush());
    match written {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(IoSnafu.into_error(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::version_warning_prose;

    /// The CLI warning's EXACT FACE: the fact line names both versions
    /// (or UNKNOWN says so), and the remedy teaches its two commands —
    /// `shutdown` first, the current command again — with the
    /// socket-selecting arg INLINED when the caller holds one, bare
    /// otherwise. The matched world is `None` (the faces' only
    /// silence).
    #[test]
    fn the_version_warning_teaches_the_remedy_with_the_arg_inlined() {
        let own = env!("CARGO_PKG_VERSION");
        // Matched: silent.
        assert!(version_warning_prose(Some(own), None, "status").is_none());
        // Diverged, bare: the two commands, no arg.
        let prose =
            version_warning_prose(Some("0.9.0"), None, "status").expect("the mismatch speaks");
        assert!(
            prose.contains(&format!(
                "the daemon answers from 0.9.0, this client is {own}"
            )),
            "the fact names both versions: {prose}"
        );
        assert!(
            prose.contains("\n  necroproc shutdown\n") && prose.contains("\n  necroproc status"),
            "the remedy's two commands, bare: {prose}"
        );
        // Diverged, a config held: the arg rides BOTH commands.
        let config = std::path::Path::new("/etc/necroproc/necroproc.yaml");
        let prose = version_warning_prose(Some("0.9.0"), Some(config), "pin api")
            .expect("the mismatch speaks");
        assert!(
            prose.contains("\n  necroproc --config /etc/necroproc/necroproc.yaml shutdown\n")
                && prose.contains("\n  necroproc --config /etc/necroproc/necroproc.yaml pin api"),
            "the arg inlined on both: {prose}"
        );
        // UNKNOWN: the pre-check wire's face, the divergence named.
        let prose = version_warning_prose(None, None, "config apply").expect("unknown speaks");
        assert!(
            prose.contains("an unknown version (older than this check)"),
            "unknown says so: {prose}"
        );
        assert!(
            prose.contains("\n  necroproc config apply"),
            "the current command, again: {prose}"
        );
    }
}
