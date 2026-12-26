//! The streamed control verbs' plumbing: the READY-future aliases,
//! the [`Settled`] verdicts, the detach-at-`validated` pump, and the
//! per-process output [`subscription`].

use std::future::Future;
use std::pin::Pin;

use tokio::sync::watch;
use tokio_stream::StreamExt;

use crate::cli::throb::Outcome;
use crate::error::client::ClientError;
use crate::error::client::DecodeSnafu;
use crate::error::client::StreamEndedSnafu;
use crate::rpc::Client;
use crate::rpc::output::Output;
use crate::rpc::sse::SseStream;
use crate::tui::monitor::pane::PaneHandle;
use crate::tui::progress::ProgressSeed;
use crate::util::logging::RingTee;
use crate::wire::ApplyConfigResponse;
use crate::wire::CategoriesResponse;
use crate::wire::DiscardConfigResponse;
use crate::wire::PendingConfigResponse;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinResponse;
use snafu::IntoError;

/// The unpin call's own alias — the reply type differs from the pin's,
/// so the streamed verbs' one shape can't carry both.
pub(crate) type UnpinCall =
    Pin<Box<dyn Future<Output = Result<UnpinResponse, ClientError>> + Send>>;

/// The streamed control verb's READY future: the POST rides the stream
/// face, the future resolves at `validated` — the detached pump owns the
/// walk's story from there ([`Settled::Streaming`]) — or earlier at a
/// refusal ([`Settled::StreamFailed`], the verdict verbatim) or the
/// transport's death (`Err`). Pin, restart, and the batch rite share
/// the one shape.
pub(crate) type StreamCall = Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>;

/// The config-apply call's alias — the acknowledge's reply type.
pub(crate) type ConfigApplyCall =
    Pin<Box<dyn Future<Output = Result<ApplyConfigResponse, ClientError>> + Send>>;

/// The config-discard call's alias.
pub(crate) type ConfigDiscardCall =
    Pin<Box<dyn Future<Output = Result<DiscardConfigResponse, ClientError>> + Send>>;

/// The config-rescan call's alias — the manual stroke's reply type.
pub(crate) type ConfigRescanCall =
    Pin<Box<dyn Future<Output = Result<PendingConfigResponse, ClientError>> + Send>>;

/// The category fetch's own alias — the dialog's snapshot reply type.
pub(crate) type CategoriesCall =
    Pin<Box<dyn Future<Output = Result<CategoriesResponse, ClientError>> + Send>>;

/// What a settled control verb reports. The streamed verbs (pin,
/// restart, the batch rite) resolve early — at `validated`, or the
/// refusal that stopped the walk — and their conclusions land as ring
/// lines from the detached pump (`conclude_stream`, the settled arms'
/// own words), the terminal swapping the dialog's throbber to its
/// terminal face. The rest
/// settle whole: the unpin's released names, and the config verbs'
/// receipts. The strip speaks the successes (the lifecycle stream
/// re-syncs it as the state flips; a restart's new attempt rides the
/// separator into the pane; each batch walk speaks its own banners);
/// the footer note speaks the refusals. The dialog seed the detach
/// beat carries — verb, targets, conclusion watch — lives with the
/// dialog ([`super::progress::ProgressSeed`]); the monitor only
/// produces it.
pub(crate) enum Settled {
    TasksRefreshed,
    SealChanged(Option<String>),
    Unpinned(UnpinResponse),
    /// The streamed walk DETACHED mid-flight: the dialog rises on the
    /// seed (the daemon named the operation's targets), and the pump
    /// task owns the story from here — each stage a ring line, the
    /// terminal the throbber's still. The control slot is free for the
    /// next verb.
    Streaming(ProgressSeed),
    /// The streamed walk concluded BEFORE it could detach (the
    /// instant conclusion — an idempotent re-pin): the receipt's ring
    /// lines already spoke, and there is nothing left to watch — no
    /// dialog.
    StreamConcluded,
    /// The streamed walk FAILED before it could detach (a validation
    /// verdict — a cycle, an unknown preset — arrived as the first
    /// frame): the verdict, verbatim, for the footer note.
    StreamFailed(String),
    /// The pending config was ACCEPTED (nothing runs; the views
    /// synced — a manual restart speaks the new body).
    ConfigApplied(ApplyConfigResponse),
    /// The pending config was thrown away (the file on disk
    /// untouched).
    ConfigDiscarded(DiscardConfigResponse),
    /// The manual stroke's verdict (`c`): the POST-scan pending
    /// state, the same three faces the pending GET speaks. The
    /// `none` face speaks the CLI's own line and lifts a standing
    /// gate (the reply IS the truth, no re-probe); the pending/error
    /// faces stay quiet — the handler's `announce()` already fired
    /// the SSE and the arrival arm speaks and gates.
    ConfigRescanned(PendingConfigResponse),
    /// The category registry landed (`g`'s fetch): the dialog rises
    /// on the snapshot — the picker's fetch-at-open law, the dialog
    /// owning its rows from open (no cache, no invalidation law).
    /// An empty registry speaks the refusal note instead of raising
    /// a dead glass.
    Categories(CategoriesResponse),
    /// A config verb REFUSED — carried separately from the loop's
    /// `Err` arm so the gate's truth re-check can run (a refusal that
    /// means the pending is gone lifts it; an invalid-pending refusal
    /// keeps it — `d` is the escape).
    ConfigRefused(ClientError),
    /// The daemon's goodbye SETTLED: the pins were released, the
    /// cascade has run to its end (every child dead and reaped), and
    /// the daemon is on its way out — the reply's arrival IS the
    /// settle, exactly the CLI shutdown's law. The window composes
    /// its goodbye line and closes (the settle arm breaks the loop).
    Shutdown(ShutdownResponse),
}

/// One decoded progress frame off a streamed verb's body. `Decode`:
/// the frame lied about the wire — the daemon and this client disagree.
async fn next_progress(
    stream: &mut SseStream,
    route: &str,
) -> Result<crate::wire::WalkProgress, ClientError> {
    let Some(event) = stream.next().await else {
        return Err(StreamEndedSnafu {
            route: route.to_owned(),
        }
        .build());
    };
    let event = event?;
    serde_json::from_str(&event.data).map_err(|source| {
        DecodeSnafu {
            route: route.to_owned(),
        }
        .into_error(source)
    })
}

/// The stage's ring word — the wire's own hyphenated vocabulary, so the
/// diary and the protocol doc never disagree about the names.
fn stage_word(frame: &crate::wire::WalkProgress) -> Option<&'static str> {
    match frame {
        crate::wire::WalkProgress::WaitingHealthyDeps => Some("waiting-healthy-deps"),
        crate::wire::WalkProgress::WaitingNewDeps => Some("waiting-new-deps"),
        crate::wire::WalkProgress::WaitingKill => Some("waiting-kill"),
        crate::wire::WalkProgress::WaitingPostmortem => Some("waiting-postmortem"),
        crate::wire::WalkProgress::WaitingPreSpawn => Some("waiting-pre-spawn"),
        crate::wire::WalkProgress::WaitingSpawn => Some("waiting-spawn"),
        _ => None,
    }
}

/// The control future's half of the stream pump: read the walk's
/// opening — `validated`, then the walk's first real move. A refusal
/// before that move (a cycle, a never-summoned name, a busy state —
/// the walk died before its first stage) resolves
/// [`Settled::StreamFailed`], the verdict verbatim for the footer
/// note. An instant conclusion (the idempotent re-pin) speaks its
/// receipt right here and resolves [`Settled::StreamConcluded`] —
/// nothing left to watch, no dialog. Otherwise the first stage is
/// the detach beat: the tail pump takes the stream AND the dialog's
/// conclusion watch (spawned; it lives to the terminal regardless of
/// this future, firing the watch with the verdict so the dialog's
/// throbber swaps to its terminal face), the future
/// resolves [`Settled::Streaming`] carrying the dialog's seed, and
/// the control slot is free. A transport death propagates as the
/// `Err` the footer note speaks. The watch carries the VERDICT, not
/// a bare flag: `Some(Succeeded)` on the terminal, `Some(Failed)` on
/// a failure frame — and on a stream that broke mid-walk, whose fate
/// is unknowable from here, the failure face too (the glass stills
/// speaking red; the diary names the break).
pub(super) async fn detach_at_validated(
    verb: &str,
    mut stream: SseStream,
) -> Result<Settled, ClientError> {
    // Frame one: the operation named — or the handshake's refusal.
    // The named targets are the dialog's tree roots.
    let frame = next_progress(&mut stream, verb).await?;
    let mut roots = Vec::new();
    match &frame {
        crate::wire::WalkProgress::Failure { reason, .. } => {
            return Ok(Settled::StreamFailed(reason.clone()));
        }
        crate::wire::WalkProgress::Success(receipt) => {
            conclude_stream(verb, receipt);
            return Ok(Settled::StreamConcluded);
        }
        crate::wire::WalkProgress::Validated(named) => {
            roots = named.iter().map(|target| target.name.clone()).collect()
        }
        _ => {}
    }
    // Frame two: the walk's first move — the last beat the control
    // slot holds (the daemon's stages flow from here). A verdict in
    // this frame is still a pre-walk refusal: the footer speaks it.
    let frame = next_progress(&mut stream, verb).await?;
    match &frame {
        crate::wire::WalkProgress::Failure { reason, .. } => {
            return Ok(Settled::StreamFailed(reason.clone()));
        }
        crate::wire::WalkProgress::Success(receipt) => {
            conclude_stream(verb, receipt);
            return Ok(Settled::StreamConcluded);
        }
        _ => {}
    }
    // THE DETACH: the dialog's seed rides out — verb, targets,
    // conclusion watch — and the pump owns the story from here.
    let (sender, concluded) = watch::channel(None);
    let verb = verb.to_owned();
    let pump_verb = verb.clone();
    tokio::spawn(async move { pump_stream_tail(pump_verb, frame, stream, sender).await });
    Ok(Settled::Streaming(ProgressSeed {
        verb,
        roots,
        concluded,
    }))
}

/// The detached tail of a streamed control verb: the walk's story,
/// ring-line by ring-line, opening on the stage the future already
/// carried. Every stage lands as the wire names it (`pin api:
/// waiting-kill`); the conclusion lands in the settled arm's own words
/// — the pinned/restarted/batch lines the diary always spoke — and a
/// failure names the verdict verbatim. The terminal (and a stream
/// that broke mid-walk — the story is unknowable from here, the
/// daemon logs the outcome) fires the dialog's conclusion watch with
/// the verdict, so the throbber swaps to its terminal face; every
/// exit fires it, the send riding the last frame. The pump owns the stream to the terminal; the window
/// never waits on it.
async fn pump_stream_tail(
    verb: String,
    first: crate::wire::WalkProgress,
    mut stream: SseStream,
    concluded: watch::Sender<Option<Outcome>>,
) {
    // The stage the future already carried opens the story; the rest
    // flow off the stream.
    let mut pending = Some(first);
    loop {
        let frame = match pending.take() {
            Some(frame) => frame,
            None => match next_progress(&mut stream, &verb).await {
                Ok(frame) => frame,
                Err(err) => {
                    tracing::warn!(target: super::LOG_TARGET, "{verb}: the walk's stream broke: {err}");
                    let _ = concluded.send(Some(Outcome::Failed));
                    return;
                }
            },
        };
        match frame {
            crate::wire::WalkProgress::Validated(_) => {}
            crate::wire::WalkProgress::Success(receipt) => {
                let _ = concluded.send(Some(Outcome::Succeeded));
                conclude_stream(&verb, &receipt);
                return;
            }
            crate::wire::WalkProgress::Failure { reason, .. } => {
                let _ = concluded.send(Some(Outcome::Failed));
                tracing::warn!(target: super::LOG_TARGET, "{verb} failed: {reason}");
                return;
            }
            step => {
                if let Some(word) = stage_word(&step) {
                    tracing::info!(target: super::LOG_TARGET, "{verb}: {word}");
                }
            }
        }
    }
}

/// The streamed conclusion's ring lines — the settled arms' own words,
/// so the diary reads identically whichever way a verb's story arrives.
fn conclude_stream(verb: &str, receipt: &crate::wire::WalkReceipt) {
    let _ = verb;
    match receipt {
        crate::wire::WalkReceipt::Pin(reply) => {
            for outcome in &reply.pinned {
                tracing::info!(
                    target: super::LOG_TARGET,
                    "{} pinned [{}]",
                    outcome.name,
                    outcome.preset
                );
            }
        }
        crate::wire::WalkReceipt::Restart(reply) => {
            tracing::info!(
                target: super::LOG_TARGET,
                "{} restarted (attempt {}",
                reply.name,
                reply.attempt
            );
        }
        crate::wire::WalkReceipt::Revive(reply) => {
            let names = reply
                .kicked
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            tracing::info!(
                target: super::LOG_TARGET,
                "batch revive: {} kicked ({names})",
                reply.kicked.len()
            );
        }
    }
}

/// One subscription: the process's output stream, handed to its
/// terminal's owner until the daemon goes dark. The opening snapshot
/// seeds the terminal (subscribe-before-snapshot ordering is the
/// server's no-gaps contract), live bytes follow — each handed frame
/// bumps the tee's redraw wake, one of the loop's four render
/// triggers, and the wake's ask stands in the owner's queue behind the
/// bytes that raised it. The terminal is a faithful MIRROR of the
/// daemon's screen (the persistence rule: the screen is never reset
/// across attempts — the separators mark the boundaries in a
/// continuous history, and the mirror keeps snapshot replays,
/// attach-time screens, and scrollback depth honest). The hand-off is
/// bounded: a stream that outruns the owner waits for the room, and
/// holds nothing across the wait. The stream's own recovery rides
/// inside: a dropped body whose daemon still answers lands as a RESET
/// — the terminal is reset on its owner (the engine's own `reset()`,
/// 129.7) and the new body's snapshot re-seeds it — and one ring line
/// speaks the gap; the mirror law survives the drop. Ends speak the
/// lore line into the ring. A frame that lies about the wire warns and
/// rides on — the mirror keeps the frames that did not lie.
pub(super) async fn subscription(
    target: crate::config::workspace::StreamTarget,
    client: Client,
    pane: PaneHandle,
    tee: RingTee,
) {
    let name = target.name;
    let mut stream = match client.output_frames(target.operand.as_str()).await {
        Ok(stream) => stream,
        Err(err) => {
            tracing::warn!("could not subscribe to {name}: {err}");
            return;
        }
    };
    tracing::info!("subscribed to {name}");
    loop {
        match stream.next().await {
            Some(Ok(Output::Feed(bytes))) => {
                pane.feed(bytes);
                tee.bump();
            }
            Some(Ok(Output::Reset)) => {
                // THE GAP: the daemon dropped the body and its recovery
                // reopened it — the terminal is cleared on its owner and
                // the new body's snapshot re-seeds it; the next frame
                // redraws.
                pane.reset();
                tracing::info!(
                    target: super::LOG_TARGET,
                    "{name}: the output stream dropped — resuming; the gap's bytes are lost"
                );
                tee.bump();
            }
            // A frame lied about the wire — a version-skewed daemon.
            // The mirror keeps the frames that did not lie.
            Some(Err(err)) => {
                tracing::warn!("a frame to {name} lied about the wire: {err}");
                continue;
            }
            None => break,
        }
    }
    tracing::warn!("the output stream to {name} ended — the daemon shut down");
}
