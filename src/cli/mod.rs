//! Client verbs: connect (auto-summoning on first use), the
//! read-only surface — `status`, `tail [--history]`,
//! `dump`, `attach` — and the control verbs — `pin`, `unpin`,
//! `restart`, `shutdown` — thin rides over the rpc client. Every line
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

use std::io::Write;
use std::io::stdout;
use std::path::Path;
use std::sync::Arc;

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
use crate::error::client::StreamEndedSnafu;
use crate::error::client::SummonSnafu;
use crate::error::connect::ConnectError;
use crate::rpc;
use crate::rpc::Client;
use crate::rpc::ConnectOptions;
use crate::rpc::SummonSpec;
use crate::wire::PinRequest;
use crate::wire::PinResponse;
use crate::wire::ProcessesSnapshot;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::RestartCrashedResponse;
use crate::wire::RestartResponse;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::sse::OUTPUT_EVENT;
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
/// Clients never parse the catalog themselves.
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
/// root, and the daemon walks the whole gated topological raise before
/// the reply arrives. When the lines print, the circle is already
/// standing — hence the plain per-root lines and one finish line; the
/// per-node throbber view of the walk is unshipped craft. The lines
/// ride the styled stream (names bold, resolved presets italic); the
/// tally has no roles and stays plain.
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
    let reply: PinResponse = client.post_json("/pin", &request).await?;
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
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
/// stand. The lines ride the styled stream (names bold, the attempt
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
        let reply: RestartResponse = client.post_json(&route, &()).await?;
        emit(
            &mut out,
            styles
                .restarted_line(glyphs, &reply.name, reply.attempt)
                .as_bytes(),
        )?;
    }
    Ok(())
}

/// `restart-crashed` — the batch rite: revive every `Crashed`
/// corpse in ONE daemon pass, each rite its own walk. The reply is the
/// receipt (the kicked list); a world with no corpses refuses 409 and
/// the error speaks it.
pub async fn restart_crashed(glyphs: &'static Glyphs, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let reply: RestartCrashedResponse = client.post_json("/processes/restart-crashed", &()).await?;
    let styles = Styles::STYLED;
    let mut out = anstream::stdout();
    for name in &reply.kicked {
        emit(&mut out, styles.kicked_line(glyphs, name).as_bytes())?;
    }
    let count = reply.kicked.len();
    emit(
        &mut out,
        format!("{count} walk{} kicked\n", plural(count)).as_bytes(),
    )
}

/// `shutdown` — the polite goodbye: the daemon releases every pin,
/// lets the cascade run to its end (every child dead and reaped), then
/// exits. The reply's arrival IS the settle — the finish line is true
/// the moment it prints.
pub async fn shutdown(config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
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
