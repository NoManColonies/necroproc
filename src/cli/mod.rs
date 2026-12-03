//! Client verbs: connect (auto-summoning on first use), the
//! read-only surface — `status`, `tail [--history]`,
//! `dump`, `attach` — the control verbs — `pin`, `unpin`,
//! `restart`, `shutdown` — and the config family — `config
//! verify/apply/discard/rescan`, the daemon-bound four sharing the
//! does-nothing posture (a one-probe connection, no summon: nothing
//! to act on without a daemon, exit 0) while `verify` falls back to
//! judging the file alone — thin rides over the rpc client. Every line
//! is plain English; the only decoration is the
//! glyph palette (`glyphs.rs`: ASCII by default, `--nerd-font` opt-in)
//! on state icons, pin markers, per-name verb lines, and the error
//! prefix — headers and tallies stay glyph-less. The status
//! tree, the control verbs' per-name lines, and the error prefix also
//! carry the role styles (`style.rs`), written through an
//! `anstream::AutoStream` that adapts to the terminal's conventions and
//! strips the codes when the destination is a pipe or file. Throbbers
//! are backlogged: verbs are too fast to need one.
//!
//! Verbs are async and return [`cli::Error`]; `main` owns the runtime and
//! maps the result onto the exit code (main stays a dispatcher).
//! Streams write straight to stdout — raw PTY bytes, ANSI intact —
//! and never buffer a whole follow.
//! THE STYLED-CHROME BOUNDARY: the styled stream wraps ONLY chrome (the status
//! tree); the passthrough verbs (`tail`/`dump`/`attach`) keep writing
//! raw bytes to std stdout, because AutoStream would strip the CHILD's
//! ANSI when stdout is a pipe — `dump | cat` must keep the child's
//! colors. The one input rule holds everywhere: nothing here
//! reads stdin; ctrl-c on a follower is the user ending their own view.

pub mod glyphs;
pub mod status;
pub mod style;
pub mod throb;

use std::io::Write;
use std::io::stdout;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::LeaveAlternateScreen;
use snafu::IntoError;
use snafu::prelude::*;
use tokio_stream::StreamExt;

use crate::cli::glyphs::Glyphs;
use crate::cli::style::Styles;
use crate::config;
use crate::entity::OutputChunk;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::error::cli::Error;
use crate::error::cli::FrameSnafu;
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
use crate::wire::ApplyConfigResponse;
use crate::wire::DiscardConfigResponse;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::PinRequest;
use crate::wire::ProcessesSnapshot;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::WalkProgress;
use crate::wire::WalkReceipt;
use crate::wire::sse::OUTPUT_EVENT;
use crate::wire::sse::PROGRESS_EVENT;
use crate::wire::sse::SNAPSHOT_EVENT;
use crate::wire::sse::decode_output;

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
/// once a daemon answers, it is the authority (a broken on-disk catalog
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

/// `status` — fetch the snapshot, render the forest tree, print it.
/// The styled table renders the roles in; the anstream stdout decides
/// whether the codes ship (a TTY keeps them, a pipe strips them — the
/// goldens and greps all see plain bytes).
pub async fn status(glyphs: &'static Glyphs, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
    let tree = status::render(&snapshot, glyphs, &Styles::STYLED);
    let mut out = anstream::stdout();
    emit(&mut out, tree.as_bytes())
}

/// `pin <names…> [--preset]` — the preset-selection verb: pin each
/// root, and the daemon walks the whole gated topological raise. The
/// verb rides the progress stream: the walk's stages print as plain
/// dim lines as it passes them (the closure's merged dep stage once,
/// no matter how deep), and the conclusion carries the per-root lines —
/// the preset the pin RESOLVED to — plus one finish line. When the
/// lines print, the circle is already standing. A walk that fails
/// mid-air ends the verb on its verdict (exit non-zero); the per-node
/// throbber view of the walk is 2.3's craft.
pub async fn pin(
    names: Vec<String>,
    preset: Option<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    let client = connect(config).await?;
    let request = PinRequest {
        names: names.into_iter().map(ProcessName::new).collect(),
        preset: preset.map(PresetName::new),
    };
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    let mut stream = client.post_sse("/pin", &request).await?;
    let receipt = pump_progress(&mut stream, "/pin", &mut out, styles).await?;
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
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    let client = connect(config).await?;
    let request = UnpinRequest {
        names: names.into_iter().map(ProcessName::new).collect(),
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
/// postmortem, pre-spawn, spawn) print as plain dim lines as the walk
/// passes them, then the attempt line (names bold, the attempt
/// parenthetical dim as a fact annotation).
pub async fn restart(
    names: Vec<String>,
    glyphs: &'static Glyphs,
    config: Option<&Path>,
) -> Result<(), Error> {
    let client = connect(config).await?;
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    for name in names {
        let route = format!("/processes/{name}/restart");
        let mut stream = client.post_sse(&route, &()).await?;
        let receipt = pump_progress(&mut stream, &route, &mut out, styles).await?;
        let WalkReceipt::Restart(reply) = receipt else {
            return Err(wrong_receipt(&route));
        };
        emit(
            &mut out,
            styles
                .restarted_line(glyphs, &reply.name, reply.attempt)
                .as_bytes(),
        )?;
    }
    Ok(())
}

/// `restart-crashed` — the batch rite: revive every failed process in
/// ONE daemon pass, each rite its own walk. The verb rides the
/// progress stream: `validated` names the kicked set, the walks'
/// stages print as they pass, and the batch's terminal carries the
/// kicked receipt's lines. A world with no corpses refuses 409 before
/// anything streams, and the error speaks it.
pub async fn restart_crashed(glyphs: &'static Glyphs, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    let route = "/processes/restart-crashed";
    let mut stream = client.post_sse(route, &()).await?;
    let receipt = pump_progress(&mut stream, route, &mut out, styles).await?;
    let WalkReceipt::RestartCrashed(reply) = receipt else {
        return Err(wrong_receipt(route));
    };
    for name in &reply.kicked {
        emit(&mut out, styles.kicked_line(glyphs, name).as_bytes())?;
    }
    let count = reply.kicked.len();
    emit(
        &mut out,
        format!("{count} walk{} kicked\n", plural(count)).as_bytes(),
    )
}

/// The streamed verb's raw pump: progress frames print as plain dim
/// lines (the wire's own stage words — the protocol doc is the
/// vocabulary's home) until the terminal lands. The receipt goes back
/// to the verb (its own reply DTO — the conclusion payload IS the
/// reply); a failure ends the verb on its verdict (the exit line,
/// non-zero). A stream that ends WITHOUT a terminal is the daemon
/// going dark mid-walk — the same story `tail` speaks.
async fn pump_progress(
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
                    .map(|name| name.as_str())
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

/// `config verify` — the pre-flight: is the edited config valid, and
/// is anything pending? With a daemon, the pending story's three
/// faces. Without one, the verdict covers the file alone (see
/// [`verify_file`]) — the family's one fallback.
pub async fn config_verify(config: Option<&Path>) -> Result<(), Error> {
    match probe(config).await? {
        Some(client) => {
            let reply: PendingConfigResponse = client.get_json("/config/pending").await?;
            render_pending(reply.pending)
        }
        None => verify_file(config),
    }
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
    config::boot_pipeline(&path)?;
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
fn plural(count: usize) -> &'static str {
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
    ));

    let route = format!("/sse/output/{name}");
    let mut stream = client.sse(&route).await?;
    let mut out = stdout();

    // SIGWINCH: the viewport moved — the holder speaks the new truth.
    // The SIGINT default stands (the kernel still kills the follower);
    // only the resize interleaves with the follow.
    let mut winch = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())
        .context(IoSnafu)?;
    let mut followed = Box::pin(follow(&mut stream, &route, &mut out, history));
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

/// `dump <name>` — fetch the stored screen (screen + scrollback,
/// ANSI-colored) and print it. One reply, one write; the stream's
/// trailing cursor restore is part of the render, not an error.
pub async fn dump(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let bytes = client
        .get_bytes(&format!("/processes/{name}/output"))
        .await?;
    emit(&mut stdout(), &bytes)
}

/// `attach <name>` — the minimal viewer: the raw render on the
/// alternate screen. The terminal itself is the client — the snapshot's
/// replayable ANSI paints history + live viewport, the trailing cursor
/// restore seats the cursor where the child sits, and every subsequent
/// chunk continues seamlessly. Read-only by nature (no stdin
/// forwarding, ever) — ctrl-c ends the viewer, restoring the shell's
/// view first. No raw mode, no alt-screen resize handshake: that is the
/// TUI's craft; the daemon's server-side screen size is the summon
/// truth until a seat holder moves it.
pub async fn attach(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let route = format!("/sse/output/{name}");
    let mut stream = client.sse(&route).await?;
    let mut out = stdout();
    // Subscribe BEFORE entering the alternate screen: a 404 for an
    // unknown name must fail on the ordinary terminal, with the ordinary
    // error line.
    execute!(&mut out, EnterAlternateScreen).context(IoSnafu)?;

    let outcome = tokio::select! {
        followed = follow(&mut stream, &route, &mut out, true) => Some(followed),
        _ = tokio::signal::ctrl_c() => None,
    };
    // The shell gets its view back no matter how the vision ended; after
    // a broken pipe even the restore fails — best effort from here on.
    let _ = execute!(&mut out, LeaveAlternateScreen);
    let _ = out.flush();
    match outcome {
        Some(Ok(())) => Ok(()),
        Some(Err(err)) => Err(err),
        None => {
            eprintln!("detached");
            Ok(())
        }
    }
}

/// The shared output-stream loop (tail + attach): decode each frame and
/// write it raw. The snapshot prints only under `history`; live chunks
/// always. A clean end-of-body is the daemon closing its side —
/// [`ClientError::StreamEnded`]; a broken stdout pipe is the consumer
/// ending the follow on purpose, and quits quietly.
async fn follow(
    stream: &mut rpc::sse::SseStream,
    route: &str,
    out: &mut impl Write,
    history: bool,
) -> Result<(), Error> {
    loop {
        let Some(event) = stream.next().await else {
            return Err(StreamEndedSnafu {
                route: route.to_owned(),
            }
            .build()
            .into());
        };
        let event = event?;
        let payload = match event.name.as_str() {
            SNAPSHOT_EVENT => {
                if history {
                    Some(decode(&event.data)?)
                } else {
                    None
                }
            }
            OUTPUT_EVENT => Some(decode(&event.data)?),
            _ => None, // unknown names ride for forward compatibility
        };
        if let Some(bytes) = payload {
            emit(out, bytes.as_slice())?;
        }
    }
}

/// A frame's base64 payload → the raw output bytes. Failing here means a
/// decoded frame lied about the wire — a version mismatch, fail
/// loud.
fn decode(data: &str) -> Result<OutputChunk, Error> {
    decode_output(data).context(FrameSnafu)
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
