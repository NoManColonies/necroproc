//! The monitor: the read-only view of one chosen process —
//! its screen (a client-side `vt100::Parser` fed by `/sse/output`,
//! rendered by tui-term through [`super::term::PaneScreen`]) and its
//! live state (the `/sse/events` lifecycle + the humanize-boundary
//! `/processes` beat, spoken through the status vocabulary). The
//! controls' aim: switching (the instant re-render from a
//! warm parser) and the pin/unpin verbs as ready futures the loop
//! runs outside its arms — plus the restart verb (`r`)
//! — and honors the persistence rule on the pane: the daemon's screen
//! is NEVER reset across attempts (the separators mark the
//! boundaries in a continuous history), so the client parser mirrors
//! it — a client that wiped its grid at every separator would desync
//! from the snapshot replays and the same-history scrollback the
//! server holds.
//!
//! The law this module exists for (the mirror law's warm side): at
//! startup the TUI subscribes to
//! EVERY configured process at once, started or not, one stream each,
//! each feeding its own parser — so a later monitor switch
//! re-renders from an already-warm parser instead of waiting on a new
//! connection. The daemon's screens exist from t=0 (eager
//! allocation), so every subscription is valid immediately.
//!
//! The chosen process is the first of the server's list (sorted by
//! name) unless `--process` named one or the dropdown switched. The
//! geometry comes from `GET /screen` (the wire law: the daemon owns
//! the numbers; the wire is how clients learn them) because a snapshot
//! replay is only faithful into an equal-sized parser.
//!
//! Tasks hold [`Client`] clones and never hold a parser lock across an
//! await — bytes are fed under a per-event lock, the draw and the wheel
//! take the same lock per frame. Stream ends speak the lore line
//! into the ring: the daemon went dark, and the pane keeps the last
//! truth.

use std::collections::HashMap;
use std::future::Future;
use std::num::NonZeroU16;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use tokio::sync::watch;
use tokio_stream::StreamExt;
use unicode_truncate::UnicodeTruncateStr;
use vt100::Parser;

use super::freeze;
use super::progress::ProgressSeed;
use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::client::ClientError;
use crate::error::client::DecodeSnafu;
use crate::error::client::StreamEndedSnafu;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseStream;
use crate::util::logging::RingTee;
use crate::wire::ApplyConfigResponse;
use crate::wire::ConfigPendingKind;
use crate::wire::DiscardConfigResponse;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::PinRequest;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::ScreenGeometry;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::sse::OUTPUT_EVENT;
use crate::wire::sse::SNAPSHOT_EVENT;
use crate::wire::sse::decode_output;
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

/// What a settled control verb reports. The streamed verbs (pin,
/// restart, the batch rite) resolve early — at `validated`, or the
/// refusal that stopped the walk — and their conclusions land as ring
/// lines from the detached pump (`conclude_stream`, the settled arms'
/// own words), the terminal stilling the dialog's throbber. The rest
/// settle whole: the unpin's released names, and the config verbs'
/// receipts. The strip speaks the successes (the lifecycle stream
/// re-syncs it as the state flips; a restart's new attempt rides the
/// separator into the pane; each batch walk speaks its own banners);
/// the footer note speaks the refusals. The dialog seed the detach
/// beat carries — verb, targets, conclusion watch — lives with the
/// dialog ([`super::progress::ProgressSeed`]); the monitor only
/// produces it.
pub(crate) enum Settled {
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
    /// A config verb REFUSED — carried separately from the loop's
    /// `Err` arm so the gate's truth re-check can run (a refusal that
    /// means the pending is gone lifts it; an invalid-pending refusal
    /// keeps it — `d` is the escape).
    ConfigRefused(ClientError),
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
/// this future, firing the watch so the dialog's throbber stills),
/// the future
/// resolves [`Settled::Streaming`] carrying the dialog's seed, and
/// the control slot is free. A transport death propagates as the
/// `Err` the footer note speaks.
async fn detach_at_validated(verb: &str, mut stream: SseStream) -> Result<Settled, ClientError> {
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
        crate::wire::WalkProgress::Validated(named) => roots = named.clone(),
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
    let (sender, concluded) = watch::channel(false);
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
/// daemon logs the outcome) fires the dialog's conclusion watch, so
/// the throbber stills; every exit fires it, the send riding the
/// last frame. The pump owns the stream to the terminal; the window
/// never waits on it.
async fn pump_stream_tail(
    verb: String,
    first: crate::wire::WalkProgress,
    mut stream: SseStream,
    concluded: watch::Sender<bool>,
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
                    let _ = concluded.send(true);
                    return;
                }
            },
        };
        match frame {
            crate::wire::WalkProgress::Validated(_) => {}
            crate::wire::WalkProgress::Success(receipt) => {
                let _ = concluded.send(true);
                conclude_stream(&verb, &receipt);
                return;
            }
            crate::wire::WalkProgress::Failure { reason, .. } => {
                let _ = concluded.send(true);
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
                    "{} pinned (preset {}",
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
        crate::wire::WalkReceipt::RestartCrashed(reply) => {
            let names = reply
                .kicked
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            tracing::info!(
                target: super::LOG_TARGET,
                "batch restart: {} kicked ({names})",
                reply.kicked.len()
            );
        }
    }
}

/// The monitor's whole world: one parser per configured process, the
/// geometry they were sized by, the summaries that name the states, and
/// the lifecycle stream the loop drains for transitions.
pub struct Monitor {
    client: Client,
    /// The glyph theme, resolved once in `main` and carried so
    /// the modals speak the same pictograms as the status tree. A
    /// `&'static` table — copying is a reference.
    pub glyphs: &'static Glyphs,
    /// Server-sorted summaries — `/processes`'s own order, so the
    /// chosen process is simply the first.
    pub summaries: Vec<ProcessSummary>,
    /// The process the pane shows (the first name, `--process`'s aim, or
    /// the dropdown's switch — `switch_to`).
    pub chosen: Option<ProcessName>,
    /// The chosen parser lives here too — every parser stays warm
    /// (the fan-out), only one renders.
    parsers: HashMap<ProcessName, Arc<Mutex<Parser>>>,
    /// The daemon-wide lifecycle stream, drained by the window loop.
    /// `None` once it ends — the daemon went dark and the arm retires.
    pub lifecycle: Option<SseStream>,
    /// The boot-time pending discovery (raise's `GET /config/pending`
    /// — the reconnector's audience): the config note's prose when a
    /// pending change PREDATES the window. `None` = nothing pending.
    /// Consumed by the loop's opening (the note rises, the gate
    /// closes).
    pub config_pending_prose: Option<String>,
    /// The aim, published: the seat conversation names its process, so
    /// the resize-seat claim ritual follows the pane —
    /// [`Monitor::switch_to`] sends, the claim task re-claims under
    /// the new name. Seeded with the boot aim (`chosen`).
    aim: watch::Sender<Option<ProcessName>>,
    /// The ring handle, kept so a config apply's ADDED rows can open
    /// subscriptions of their own (the boot fan-out's same task).
    tee: RingTee,
}

impl Monitor {
    /// Raise the monitor: learn the geometry, learn the catalog, choose
    /// the observed process, open a subscription per process, open the
    /// lifecycle stream. Part of the window's ritual — it runs BEFORE
    /// the alternate screen, so a vanished daemon or a named-but-absent
    /// process fails on the ordinary terminal (the 15 attach rule, one
    /// name deeper).
    ///
    /// `chosen_flag` is `tui --process`: an operator's pre-aimed pane
    /// (the dropdown switches at runtime). `None` keeps
    /// the default: the first of the server's sorted list. `tee` is the
    /// ring handle whose redraw wake the subscription tasks bump — new
    /// output bytes are one of the loop's four render triggers.
    pub async fn raise(
        client: &Client,
        chosen_flag: Option<&str>,
        tee: &RingTee,
        glyphs: &'static Glyphs,
    ) -> Result<Self, tui::Error> {
        let geometry: ScreenGeometry = client.get_json("/screen").await?;
        // The receipt is worth a ring line: the window's whole story —
        // parser geometry, replay fidelity, scrollback depth — rides on
        // these numbers, and the operator should see them at open.
        tracing::info!(
            scrollback = geometry.scrollback,
            "screen {}×{}",
            geometry.rows,
            geometry.cols
        );
        let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
        let summaries = snapshot.processes;
        let chosen = pick_chosen(chosen_flag, &summaries)?;

        // THE RECONNECTOR'S DISCOVERY: a pending change that predates
        // the window opens GATED — the note is the first thing the
        // operator sees, before any other key does anything.
        let pending: PendingConfigResponse = client.get_json("/config/pending").await?;
        let config_pending_prose = match pending.pending {
            PendingConfig::None => None,
            PendingConfig::Pending { digest } => Some(Self::config_note_prose(
                ConfigPendingKind::Pending,
                &digest,
                None,
            )),
            PendingConfig::Error { message } => Some(Self::config_note_prose(
                ConfigPendingKind::Error,
                "",
                Some(&message),
            )),
        };

        // Per-process parsers, seeded from each process's OWN stored
        // geometry — mixed geometries are representable, and the boot
        // default alone no longer describes the world (the summaries
        // carry each process's truth; `/screen` unnamed only names the
        // boot default).
        let mut parsers = HashMap::new();
        for summary in &summaries {
            parsers.insert(
                summary.name.clone(),
                Arc::new(Mutex::new(fresh_parser(&summary.geometry))),
            );
        }
        for name in parsers.keys() {
            let task = subscription(
                name.clone(),
                client.clone(),
                Arc::clone(&parsers[name]),
                tee.clone(),
            );
            tokio::spawn(task);
        }
        let lifecycle = Some(client.sse("/sse/events").await?);
        let aim = watch::channel(chosen.clone()).0;

        Ok(Self {
            client: client.clone(),
            glyphs,
            chosen,
            summaries,
            parsers,
            lifecycle,
            aim,
            tee: tee.clone(),
            config_pending_prose,
        })
    }

    /// THE TARGETED REFRESH: the apply's diff moved the
    /// world and the window keeps its feet. NO re-bootstrap — the
    /// summaries re-sync from the daemon (released rows gone, added
    /// rows in), the released parsers leave (their subscription tasks
    /// end on their own: the server closed their streams), the added
    /// names warm a parser and a subscription of their own, and the
    /// chosen process re-aims ONLY if it was released (the boot rule:
    /// same name else first). Existing subscriptions for surviving
    /// processes stay AS IS — the server-side screens did not change.
    pub async fn refresh_world(&mut self, diff: &crate::wire::ConfigDiff) {
        let snapshot: ProcessesSnapshot = match self.client.get_json("/processes").await {
            Ok(snapshot) => snapshot,
            Err(err) => {
                tracing::warn!("the post-apply refresh could not re-sync: {err}");
                return;
            }
        };
        // RELEASED: the parsers leave. (A released chosen re-aims
        // below; a subscription task for the name ends by itself.)
        for name in &diff.released {
            self.parsers.remove(name);
            tracing::info!("released {name} — its pane is gone");
        }
        // ADDED: fresh parser + subscription — the boot fan-out's
        // same ritual, one row at a time.
        for name in &diff.added {
            let Some(summary) = snapshot.processes.iter().find(|row| &row.name == name) else {
                continue;
            };
            let parser = Arc::new(parking_lot::Mutex::new(fresh_parser(&summary.geometry)));
            let task = subscription(
                name.clone(),
                self.client.clone(),
                Arc::clone(&parser),
                self.tee.clone(),
            );
            tokio::spawn(task);
            self.parsers.insert(name.clone(), parser);
            tracing::info!("added {name} — its pane warmed");
        }
        // The chosen re-aims ONLY if it was released (same rule as
        // boot: same name else first); the aim moves with the pane.
        let released = self
            .chosen
            .as_ref()
            .is_some_and(|chosen| diff.released.contains(chosen));
        if released {
            self.chosen = pick_chosen(None, &snapshot.processes).unwrap_or(None);
            self.aim.send_replace(self.chosen.clone());
        }
        self.summaries = snapshot.processes;
    }

    /// The aim as the claim ritual reads it: a receiver seeded with
    /// the boot aim and following every [`Monitor::switch_to`] — the
    /// resize seat's conversation names its process.
    pub fn aim(&self) -> watch::Receiver<Option<ProcessName>> {
        self.aim.subscribe()
    }

    /// The daemon's truth moved for ONE process (`Resized` on the
    /// lifecycle hub) — that process's parser mirrors it, holder or
    /// not, so the pane stays faithful to a child that now stands at
    /// its holder's window. The OTHER parsers keep their own stored
    /// geometries — mixed geometries are representable, and a resize
    /// on one process is no other process's truth. The scrollback rides
    /// unchanged (vt100 keeps it through set_size).
    pub fn resize_parser(&self, name: &ProcessName, rows: NonZeroU16, cols: NonZeroU16) {
        if let Some(parser) = self.parsers.get(name) {
            parser.lock().set_size(rows, cols);
        }
    }

    /// The chosen process's parser — the pane renders this one screen.
    /// `None` with an empty catalog (no processes configured).
    pub fn chosen_screen(&self) -> Option<Arc<Mutex<Parser>>> {
        let chosen = self.chosen.as_ref()?;
        self.parsers.get(chosen).cloned()
    }

    /// The instant switch: point the pane at another
    /// process. LOCAL — the parser is already warm (every configured
    /// process has been subscribed since the raise), so the next draw
    /// re-renders a screen that has been eating bytes all along: no new
    /// connection, no snapshot wait. The name comes from the dropdown's
    /// snapshot; a name the catalog no longer holds is ignored (the
    /// modal answered from an older truth — the live catalog is fixed
    /// anyway, no hot reload).
    pub fn switch_to(&mut self, name: &ProcessName) {
        if self.parsers.contains_key(name) {
            self.chosen = Some(name.clone());
            // The aim moves with the pane: the seat conversation
            // re-claims under the new name (the claim task watches).
            self.aim.send_replace(self.chosen.clone());
        }
    }

    /// The chosen process's preset catalog and the currently active
    /// preset — the picker's snapshot material. `None` with no
    /// chosen process.
    pub fn chosen_presets(&self) -> Option<(&[PresetName], Option<&PresetName>)> {
        let summary = self.chosen_summary()?;
        Some((&summary.presets, summary.active_preset.as_ref()))
    }

    /// Whether the chosen process sits under a pin right now:
    /// the state-adaptive `p` reads this to pick its verb — unpinned
    /// pins, pinned unpins. `false` with no chosen process (the key is
    /// unmapped, like `z`).
    pub fn chosen_is_pinned(&self) -> bool {
        self.chosen_summary().is_some_and(|summary| summary.pinned)
    }

    /// The chosen process's pin as a READY future (the
    /// state-adaptive `p` on an unpinned process, and the picker's
    /// Enter): `POST /pin` — THE preset-selection verb, on the stream
    /// face: the future resolves when the daemon names the operation's
    /// targets (`validated`) — the detached pump speaks the stages and
    /// the conclusion into the ring from there, and the control slot
    /// is free for the next keystroke. A verdict that refuses the walk
    /// before anything waits (a cycle, an unknown preset) resolves the
    /// future itself — the footer note speaks it. `preset` is the
    /// picker's choice; `None` is the default-pin preset. `None` with
    /// no chosen process (an empty catalog — the key is unmapped, like
    /// `z`).
    pub fn pin_chosen(&self, preset: Option<PresetName>) -> Option<StreamCall> {
        let name = self.chosen.clone()?;
        let client = self.client.clone();
        Some(Box::pin(async move {
            let stream = client
                .post_sse(
                    "/pin",
                    &PinRequest {
                        names: vec![name.clone()],
                        preset,
                    },
                )
                .await?;
            detach_at_validated("pin", stream).await
        }))
    }

    /// The chosen process's unpin as a READY future (the
    /// state-adaptive `p` on a pinned process): `POST /unpin` releases
    /// the pin-ref; the process stops only when nothing else holds it
    /// (the unpin latch). An unpinned process refuses — the verb key never
    /// asks for that refusal (the toggle checks the pin state first),
    /// but the server's law stands.
    pub fn unpin_chosen(&self) -> Option<UnpinCall> {
        let name = self.chosen.clone()?;
        let client = self.client.clone();
        Some(Box::pin(async move {
            client
                .post_json("/unpin", &UnpinRequest { names: vec![name] })
                .await
        }))
    }

    /// The chosen process's in-place restart as a READY future (
    /// `r`): `POST /processes/{name}/restart` on the stream face — the
    /// corrective rite (a bounce when alive, a revive when crashed),
    /// followed by the detached pump: the kill and postmortem stages,
    /// the pre-spawn liturgy, the attempt window, the conclusion —
    /// each a ring line as the walk passes it. `None` with no chosen
    /// process (an empty catalog — the key is unmapped).
    pub fn restart_chosen(&self) -> Option<StreamCall> {
        let name = self.chosen.clone()?;
        let client = self.client.clone();
        Some(Box::pin(async move {
            let stream = client
                .post_sse(&format!("/processes/{name}/restart"), &())
                .await?;
            detach_at_validated("restart", stream).await
        }))
    }

    /// The batch rite as a READY future (`R`): `POST
    /// /processes/restart-crashed` on the stream face — the daemon
    /// claims every crashed corpse and hold in ONE sweep and the pump
    /// follows the walks (the corpse rites' stages, the holds'
    /// cascades) to the batch's terminal. GLOBAL: no chosen dependence
    /// — the call carries no name, so even an empty-catalog window
    /// (the parsers' client is all it needs) can send it; zero corpses
    /// refuses 409 and the footer note speaks the refusal.
    pub fn restart_crashed(&self) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let stream = client.post_sse("/processes/restart-crashed", &()).await?;
            detach_at_validated("batch restart", stream).await
        })
    }

    /// The config acknowledge as a READY future (`a`): `POST
    /// /config/apply` — the pending change swaps into CURRENT and the
    /// catalog views sync. GLOBAL: no chosen dependence. Nothing runs
    /// — the world keeps its pids, screens, pins, followers; a manual
    /// restart speaks the new body. Nothing pending (or a broken-file
    /// pending) refuses 409 and the footer note speaks the refusal.
    pub fn apply_config(&self) -> ConfigApplyCall {
        let client = self.client.clone();
        Box::pin(async move { client.post_json("/config/apply", &()).await })
    }

    /// The config refusal as a READY future (`d`): `POST
    /// /config/discard` — the pending change is thrown away; the file
    /// on disk stays as the user wrote it. GLOBAL. Nothing pending
    /// refuses 409.
    pub fn discard_config(&self) -> ConfigDiscardCall {
        let client = self.client.clone();
        Box::pin(async move { client.post_json("/config/discard", &()).await })
    }

    /// The gate's truth re-check, post-refusal: `true` when the
    /// daemon holds NO pending change — consumed elsewhere (a CLI
    /// apply, a rival window) — so the gate can lift. A transport
    /// failure counts as gone (the window retires on a dark daemon
    /// anyway); an invalid-pending refusal keeps the gate (`d` is the
    /// escape).
    pub(crate) async fn config_pending_none(&self) -> bool {
        match self
            .client
            .get_json::<PendingConfigResponse>("/config/pending")
            .await
        {
            Ok(response) => matches!(response.pending, PendingConfig::None),
            Err(_) => true,
        }
    }

    /// The config note's prose — the lifecycle event's and the
    /// boot-time discovery's shared vocabulary. The appliable face
    /// names BOTH keys; the invalid face names the escape.
    pub(crate) fn config_note_prose(
        kind: ConfigPendingKind,
        digest: &str,
        message: Option<&str>,
    ) -> String {
        match kind {
            ConfigPendingKind::Pending => {
                format!("config change pending ({digest}) — a apply · d discard")
            }
            ConfigPendingKind::Error => {
                format!(
                    "config change invalid — {} (d discard)",
                    message.unwrap_or_default()
                )
            }
        }
    }

    /// How many summaries sit in a failed state (`Crashed` or the
    /// `deps-failed` hold) — the top
    /// rule's global segment and the footer's `R batch` leg. The batch
    /// rite sweeps both. Client-side
    /// arithmetic over the synced summaries: the states already ride
    /// the wire, so the batch rite costs no schema (the wire law satisfied by
    /// construction).
    pub fn failed_count(&self) -> usize {
        self.summaries
            .iter()
            .filter(|summary| matches!(summary.state, State::Crashed(_) | State::DepsFailed))
            .count()
    }

    /// Wheel the chosen pane's view: positive `lines` toward older
    /// output (into the history), negative toward newer (back to the
    /// live tail). One parser lock, the draw's own; the target clamps at
    /// zero here and at the history's depth inside vt100
    /// ([`Parser::screen`]`().set_scrollback`). A catalog-less monitor
    /// has nothing to scroll.
    pub fn scroll_chosen(&self, lines: isize) {
        if let Some(parser) = self.chosen_screen() {
            scroll_parser(&parser, lines);
        }
    }

    /// The freeze page: the chosen process's pane,
    /// windowed by the same anchor law the renderer uses
    /// ([`super::term::window_start`]), framed and hinted.
    /// `body_rows` × `body_cols` is the caller's truth — the window
    /// loop owns [`super::CHROME_ROWS`] and the terminal's live size —
    /// so the hardcopy is exactly the window the operator was looking
    /// at. The parser lock is held only for the render; SSE keeps
    /// feeding (and the parsers keep changing) while the page is on
    /// the real screen. `None` with an empty catalog — `z` is unmapped
    /// when there is nothing to freeze.
    pub fn freeze_page(&self, body_rows: u16, body_cols: u16) -> Option<String> {
        let parser = self.chosen_screen()?;
        let summary = self.chosen_summary()?;
        let guard = parser.lock();
        Some(freeze::page(&guard, summary, body_rows, body_cols))
    }

    /// Re-read `/processes`: the state strip's truth. Rides every
    /// lifecycle event and the humanize-boundary beat (the uptime
    /// ticks), so the title never shows yesterday's pid.
    pub async fn sync(&mut self) {
        match self
            .client
            .get_json::<ProcessesSnapshot>("/processes")
            .await
        {
            Ok(snapshot) => self.summaries = snapshot.processes,
            Err(err) => tracing::warn!("the process sync failed: {err}"),
        }
    }

    /// The chosen process's summary — the strip's and the footer's
    /// truth (the adaptive hints read it whole: presets, pin, state).
    pub(super) fn chosen_summary(&self) -> Option<&ProcessSummary> {
        let chosen = self.chosen.as_ref()?;
        self.summaries
            .iter()
            .find(|summary| &summary.name == chosen)
    }

    /// The top rule's information spans: the live-state strip
    /// exactly as it was — the name bold, the state colored, the
    /// live-attempt facts dim — carried into the `-== … ==-` rule by
    /// [`top_border`], which owns the chrome around them. An empty
    /// catalog names the emptiness instead. The batch census does NOT
    /// ride here any more (the horde row's move): the crash count speaks from
    /// the summary row, [`Monitor::summary_spans`].
    pub fn info_spans(&self) -> Vec<Span<'static>> {
        match self.chosen_summary() {
            Some(summary) => strip(summary),
            None => vec![Span::styled(
                "no processes configured",
                Style::new().add_modifier(Modifier::DIM),
            )],
        }
    }

    /// The horde summary row's spans: delegated to the pure
    /// composer — the draw feeds it nothing the monitor does not
    /// already hold.
    pub fn horde_spans(&self) -> Vec<Span<'static>> {
        horde_spans(&self.summaries)
    }
}

/// The horde summary's composer: one borderless line at the
/// very top of the frame — ABOVE the title rule — speaking the whole
/// world at a glance. Four buckets in fixed order, only the
/// non-empty ones spending cells: `N alive` green, `N in-progress`
/// yellow (the work-in-flight transits — `Summoning`, `Rising`,
/// `Dying` — something is happening right now), `N crashed` red
/// (the operator's palette for this row — louder than the strip's
/// amber; a summary is a glance, not a strip), `N idle` dim — the
/// WIDE quiet bucket: `Idle` AND the stopped (`Banished`) rest here.
/// The separators recede dim. An empty catalog renders an empty row
/// — the rule below names the emptiness. This row is the crashed
/// report's HOME (the horde row's move): the strip above it stays bare.
/// Pure — the unit tests own every shape.
pub(super) fn horde_spans(summaries: &[ProcessSummary]) -> Vec<Span<'static>> {
    let mut alive = 0usize;
    let mut busy = 0usize;
    let mut crashed = 0usize;
    let mut idle = 0usize;
    for summary in summaries {
        match &summary.state {
            // Degraded keeps the ALIVE bucket: running is running —
            // the horde row's arithmetic is unchanged (the
            // degradation rides the row's glyph and its word, not a
            // new bucket). A deps-failed hold is corpse-like: the
            // CRASHED bucket speaks for it.
            State::Alive | State::Degraded => alive += 1,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => busy += 1,
            State::Crashed(_) | State::DepsFailed => crashed += 1,
            State::Idle | State::Banished => idle += 1,
        }
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (count, word, style) in [
        (alive, "alive", Style::new().fg(Color::Green)),
        (busy, "in-progress", Style::new().fg(Color::Yellow)),
        (crashed, "crashed", Style::new().fg(Color::Red)),
        (idle, "idle", rule_style()),
    ] {
        if count == 0 {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", rule_style()));
        }
        spans.push(Span::styled(format!("{count} {word}"), style));
    }
    spans
}

/// The chrome style of a rule: the `─` caps and the `═` body
/// recede dim; only the information between them keeps its own styles.
fn rule_style() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

#[cfg(test)]
impl Monitor {
    /// A raised-looking monitor without a daemon: empty parsers, no
    /// lifecycle stream, the given summaries and aim — the dispatch
    /// tests' stand-in (`raise` needs a live daemon; the keybinding
    /// laws do not). `Client::bind` does no I/O.
    pub(crate) fn fixture(summaries: Vec<ProcessSummary>, chosen: Option<ProcessName>) -> Self {
        Self {
            client: Client::bind(std::path::Path::new("/necroproc-fixture.sock"))
                .expect("bind does no I/O"),
            glyphs: &Glyphs::ASCII,
            summaries,
            parsers: HashMap::new(),
            lifecycle: None,
            aim: watch::channel(chosen.clone()).0,
            tee: RingTee::new(1),
            chosen,
            config_pending_prose: None,
        }
    }
}

/// Which edge the information hugs (the ruling): the top rule
/// carries the strip at the LEFT, the bottom rule carries the scroll
/// state at the RIGHT — the fill takes the rest of the row either way.
#[derive(Clone, Copy)]
enum Anchor {
    Left,
    Right,
}

/// One rule row, anchored: `─══ <information> ═════════════─` with
/// the information hugging its edge behind a `══`, one space of air
/// each side, and the `═` body running the rest of the way to the far
/// cap (which always keeps at least `══` before it). The vocabulary
/// is the box-drawing pair: the caps are the SINGLE-line bar `─` —
/// the same light stroke as the logging pane's box below — and the
/// body is the DOUBLE-line bar `═`, the heavier chrome marking the
/// monitor's rules. Composed — no `Block`, no side junk. Caps
/// and body speak [`rule_style`]; the info spans ride in with their
/// own styles untouched. A narrow row truncates the information first
/// (`unicode_truncate` — the cut never splits a glyph; the freed cells
/// go back to the body), and below the rule's minimum shape
/// (`─══  ══─`, 8 cols) the mid zone retires and the body runs bare
/// between the caps. Pure — the draw hands it the words and the
/// pane's width; the tests own the arithmetic.
fn rule(info: Option<&[Span<'static>]>, width: u16, anchor: Anchor) -> Line<'static> {
    let mut spans = vec![Span::styled("─", rule_style())];
    if width < 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), rule_style()));
            spans.push(Span::styled("─", rule_style()));
        }
        return Line::from(spans);
    }
    let info = info
        .map(|spans| truncate_spans(spans, width - 8))
        .unwrap_or_default();
    let body = Span::styled(
        "═".repeat(width as usize - 6 - spans_width(&info)),
        rule_style(),
    );
    match anchor {
        Anchor::Left => {
            spans.push(Span::styled("══", rule_style()));
            spans.push(Span::styled(" ", rule_style()));
            spans.extend(info);
            spans.push(Span::styled(" ", rule_style()));
            spans.push(body);
        }
        Anchor::Right => {
            spans.push(body);
            spans.push(Span::styled(" ", rule_style()));
            spans.extend(info);
            spans.push(Span::styled(" ", rule_style()));
            spans.push(Span::styled("══", rule_style()));
        }
    }
    spans.push(Span::styled("─", rule_style()));
    Line::from(spans)
}

/// The top rule: the live-state strip hugs the LEFT edge —
/// `─══ api · alive ═════════──` — the `═` body running to the right
/// cap. The draw hands it [`Monitor::info_spans`] and the pane's
/// width.
pub(super) fn top_border(info: Option<&[Span<'static>]>, width: u16) -> Line<'static> {
    rule(info, width, Anchor::Left)
}

/// The bottom rule: the ruling gives it a job — the SCROLL
/// STATE — and it hugs the RIGHT edge, the mirror of [`top_border`]:
/// `─═══════════ live tail ══─`. `live tail` while the pane sits at
/// the parser's present (scrollback 0), `history ↑ N` once the wheel
/// has walked it back N rows. The draw reads the scrollback under its
/// own parser lock, so the rule names exactly the window the body
/// above it renders — never a beat stale. The state is chrome-speak:
/// dim, like the fill it interrupts.
pub(super) fn bottom_border(scrollback: usize, width: u16) -> Line<'static> {
    let text = if scrollback == 0 {
        "live tail".to_owned()
    } else {
        format!("history ↑ {scrollback}")
    };
    rule(
        Some(&[Span::styled(text, rule_style())]),
        width,
        Anchor::Right,
    )
}

/// The information's fit for the budget: whole spans while they fit,
/// then one `unicode_truncate` cut — the crate keeps whole glyphs, so
/// a wide `↑` or a CJK name never splits mid-character. The styles
/// ride along untouched. Shared with the draw: the summary row
/// pre-truncates through this same cut — one truncation law for the
/// whole frame.
pub(super) fn truncate_spans(spans: &[Span<'static>], budget: u16) -> Vec<Span<'static>> {
    let mut left = budget as usize;
    let mut out = Vec::new();
    for span in spans {
        if left == 0 {
            break;
        }
        if span.width() <= left {
            left -= span.width();
            out.push(span.clone());
        } else {
            let (text, _) = span.content.unicode_truncate(left);
            out.push(Span::styled(text.to_owned(), span.style));
            break;
        }
    }
    out
}

/// The spans' display width in cells — the rule's arithmetic is
/// cell-exact, not char-counted.
fn spans_width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// The wheel's arithmetic: the current scrollback position moved by
/// `delta` notches' worth of rows, never below zero. The upper clamp is
/// vt100's own — `set_scrollback` clamps to the history's depth — so
/// this stays one pure, honest saturating step.
fn scrolled(current: usize, delta: isize) -> usize {
    current.saturating_add_signed(delta)
}

/// A parser shaped by the daemon's geometry — the raise's grids
/// and any future re-seed's are the same shape, so a client screen is
/// indistinguishable from the server's: same rows, same cols, same
/// scrollback depth.
fn fresh_parser(geometry: &ScreenGeometry) -> Parser {
    Parser::new(
        geometry
            .rows
            .try_into()
            .expect("the daemon's geometry is non-zero"),
        geometry
            .cols
            .try_into()
            .expect("the daemon's geometry is non-zero"),
        geometry.scrollback as usize,
    )
}

/// Wheel one parser's view ([`Monitor::scroll_chosen`]'s engine, free
/// so the tests can drive a bare parser). One lock; the read of the
/// current position and the write of the new one share it, so a
/// subscription task's feed interleaves whole, never between.
fn scroll_parser(parser: &Mutex<Parser>, lines: isize) {
    let mut parser = parser.lock();
    let current = parser.screen().scrollback();
    parser.screen_mut().set_scrollback(scrolled(current, lines));
}

/// The strip's spans for one summary — pure, so the words stay
/// unit-tested. Field gating mirrors `cli::status::describe` exactly
/// (pid iff alive, uptime iff alive, attempt iff restarted, preset iff
/// selected): one vocabulary, two surfaces.
fn strip(summary: &ProcessSummary) -> Vec<Span<'static>> {
    let mut spans = vec![
        Span::styled(
            summary.name.to_string(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Span::raw(" · "),
        Span::styled(
            status::state_text(summary.state.clone()),
            state_style(summary.state.clone()),
        ),
    ];
    let mut fact = |text: String| {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(text, Style::new().add_modifier(Modifier::DIM)));
    };
    if let Some(pid) = summary.pid {
        fact(format!("pid {pid}"));
    }
    if let Some(ms) = summary.uptime_ms {
        fact(format!("up {}", status::humanize_uptime(ms)));
    }
    if summary.restarts > 0 {
        fact(format!("attempt #{}", summary.restarts + 1));
    }
    if let Some(preset) = &summary.active_preset {
        fact(format!("preset {preset}"));
    }
    // The health fact: the strip suffixes only the news — a checked
    // attempt's pending (or, once continuous checks land, failed)
    // rides at the row's end, the same word the status tree speaks
    // ([`crate::entity::Health::as_fact`]). The beat and the lifecycle
    // re-syncs repaint it.
    if let Some(word) = summary.health.as_fact() {
        fact(word.to_string());
    }
    spans
}

/// The state's color: alive speaks green, the summoning/rising
/// transits speak cyan, a crash speaks amber (the warning-yellow — the
/// process needs a human), DEGRADED speaks the same warning-yellow
/// (running, but a human should look — the plan's law: yellow in the
/// state palette; the glyph and the word tell crashed and degraded
/// apart), the quiet and dying states recede grey.
/// Roles, not surfaces. Shared with the
/// modals ([`super::modal`]): the dropdown's state dot is the strip's
/// palette.
pub(super) fn state_style(state: State) -> Style {
    match state {
        State::Alive => Style::new().fg(Color::Green),
        // The retry cascade's command state rides with the other
        // `*-ing` states (cyan): work in progress.
        State::Summoning
        | State::Rising
        | State::RetryingDeps
        | State::Restarting
        | State::SwappingPreset(_) => Style::new().fg(Color::Cyan),
        // The deps-failed hold is corpse-like: the failed palette.
        State::Degraded | State::Crashed(_) | State::DepsFailed => Style::new().fg(Color::Yellow),
        State::Idle | State::Banished | State::Dying => Style::new().add_modifier(Modifier::DIM),
    }
}

/// The choice the pane renders: `--process` names it (and a name the
/// catalog does not hold fails the ritual — a window aimed at nothing
/// is a lie), `None` falls to the first of the server's sorted list,
/// and an empty catalog aims at nothing, honestly.
fn pick_chosen(
    chosen_flag: Option<&str>,
    summaries: &[ProcessSummary],
) -> Result<Option<ProcessName>, tui::Error> {
    match chosen_flag {
        Some(name) => summaries
            .iter()
            .map(|summary| &summary.name)
            .find(|candidate| candidate.as_str() == name)
            .cloned()
            .map(Some)
            .ok_or_else(|| {
                tui::UnknownProcessSnafu {
                    name: name.to_owned(),
                }
                .build()
            }),
        None => Ok(summaries.first().map(|summary| summary.name.clone())),
    }
}

/// How long the loop may sleep before any rendered fact can differ:
/// the nearest [`status::next_uptime_step_ms`] boundary among the ALIVE
/// processes. Uptime is the one strip fact that drifts without an
/// event — pid, preset, and state all arrive on the lifecycle stream —
/// so the beat is exactly the wait until a humanized form next changes
/// (`up 15s` → `up 16s`, `up 1m` → `up 2m`). `None` when nothing is
/// alive: an idle world has nothing to re-read and the beat goes
/// silent entirely — no timer wakeups, no transport chatter.
pub(crate) fn beat_after(summaries: &[ProcessSummary]) -> Option<Duration> {
    summaries
        .iter()
        .filter(|summary| summary.state == State::Alive)
        .filter_map(|summary| summary.uptime_ms)
        .map(|ms| Duration::from_millis(status::next_uptime_step_ms(ms)))
        .min()
}

/// The beat's absolute deadline — [`beat_after`] measured from now.
/// The loop sleeps to a fixed `Instant` re-armed only when the beat
/// fires or an event re-syncs, so wakeups from other arms never
/// restart the countdown.
pub(crate) fn beat_deadline(summaries: &[ProcessSummary]) -> Option<tokio::time::Instant> {
    beat_after(summaries).map(|delay| tokio::time::Instant::now() + delay)
}

/// One subscription: the SSE stream for `name`, fed into its parser
/// until the daemon goes dark. The opening snapshot seeds the parser
/// (subscribe-before-snapshot ordering is the server's no-gaps contract),
/// live bytes follow — each fed frame bumps the tee's redraw wake, one
/// of the loop's four render triggers. The parser is a faithful MIRROR
/// of the daemon's screen (the persistence rule: the screen is never
/// reset across attempts — the separators mark the boundaries in a
/// continuous history, and the mirror keeps snapshot replays,
/// attach-time screens, and scrollback depth honest). Ends speak the
/// lore line into the ring.
async fn subscription(name: ProcessName, client: Client, parser: Arc<Mutex<Parser>>, tee: RingTee) {
    let route = format!("/sse/output/{name}");
    let mut stream = match client.sse(&route).await {
        Ok(stream) => stream,
        Err(err) => {
            tracing::warn!("could not subscribe to {name}: {err}");
            return;
        }
    };
    tracing::info!("subscribed to {name}");
    loop {
        let Some(event) = stream.next().await else {
            break;
        };
        let event = match event {
            Ok(event) => event,
            Err(err) => {
                tracing::warn!("the stream to {name} failed: {err}");
                return;
            }
        };
        let payload = match event.name.as_str() {
            SNAPSHOT_EVENT | OUTPUT_EVENT => match decode_output(&event.data) {
                Ok(bytes) => bytes,
                Err(err) => {
                    tracing::warn!("a frame to {name} lied about the wire: {err}");
                    continue;
                }
            },
            // Unknown names ride for forward compatibility.
            _ => continue,
        };
        parser.lock().process(payload.as_slice());
        tee.bump();
    }
    tracing::warn!("stream to {route} ended — the daemon shut down");
}

#[cfg(test)]
mod tests {
    use super::beat_after;
    use super::bottom_border;
    use super::pick_chosen;
    use super::scroll_parser;
    use super::scrolled;
    use super::state_style;
    use super::strip;
    use super::top_border;
    use super::truncate_spans;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use parking_lot::Mutex;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::style::Style;
    use ratatui::text::Line;
    use ratatui::text::Span;
    use std::time::Duration;
    use vt100::Parser;

    fn summary(name: &str, state: State) -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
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

    /// The strip as plain text — the words are what the tests name.
    fn words(spans: &[Span<'static>]) -> String {
        spans
            .iter()
            .map(|span| span.content.to_string())
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn an_idle_strip_is_just_the_name_and_the_state() {
        let text = words(&strip(&summary("api", State::Idle)));
        assert_eq!(text, "api · idle");
    }

    /// The health fact's strip law: a checked attempt's pending (and,
    /// once continuous checks land, failed) rides the row's end in
    /// the dim fact style; none and healthy are the quiet defaults.
    /// The same word the status tree speaks.
    #[test]
    fn the_strip_suffixes_the_health_fact_only_when_it_is_news() {
        let mut alive = summary("api", State::Alive);
        alive.pid = Some(4211);
        alive.health = crate::entity::Health::Pending;
        assert_eq!(
            words(&strip(&alive)),
            "api · alive · pid 4211 · pending",
            "the pending attempt carries its fact"
        );
        alive.health = crate::entity::Health::Healthy;
        assert_eq!(
            words(&strip(&alive)),
            "api · alive · pid 4211",
            "the latch is the quiet default"
        );
        alive.health = crate::entity::Health::None;
        assert_eq!(words(&strip(&alive)), "api · alive · pid 4211");
    }

    /// The horde summary: the whole world at a glance, in
    /// three buckets, only the non-empty ones spending cells — alive
    /// green, crashed RED (the operator's palette for the glance),
    /// idle dim with the stopped and the transits resting there. The
    /// crashed report lives HERE (the horde row's move); the strip above stays
    /// bare.
    #[test]
    fn the_horde_summary_speaks_the_world_in_three_buckets() {
        use super::horde_spans;

        // An empty catalog: silence — the rule below names it.
        assert!(horde_spans(&[]).is_empty());

        // Elision: only the living, no empty buckets.
        assert_eq!(
            words(&horde_spans(&[summary("api", State::Alive)])),
            "1 alive"
        );

        // The mixed world, in the fixed bucket order: alive green,
        // then the work-in-flight transits yellow (`Summoning`,
        // `Rising`, `Dying` — something is happening), crashed red,
        // and the WIDE idle bucket dim (the stopped `Banished` rests
        // there). DEGRADED keeps the alive bucket — running is
        // running; the horde row's arithmetic is unchanged.
        let mut stopped = summary("choir", State::Banished);
        stopped.restarts = 1;
        let world = [
            summary("api", State::Alive),
            summary("web", State::Alive),
            summary("unwell", State::Degraded),
            summary("seed", State::Summoning),
            summary("sprout", State::Rising),
            summary("ghost", State::Dying),
            summary("db", State::Crashed(CrashReason::Exited(None))),
            summary("monk", State::Idle),
            summary("hut", State::Idle),
            stopped,
        ];
        assert_eq!(
            words(&horde_spans(&world)),
            "3 alive · 3 in-progress · 1 crashed · 3 idle",
            "degraded counts in the alive bucket"
        );

        // The buckets wear their colors: alive green, in-progress
        // yellow, crashed red, idle dim.
        let spans = horde_spans(&world);
        let find = |needle: &str| {
            spans
                .iter()
                .find(|span| span.content.contains(needle))
                .expect("the bucket speaks")
                .style
        };
        assert_eq!(find("alive").fg, Some(ratatui::style::Color::Green));
        assert_eq!(
            find("in-progress").fg,
            Some(ratatui::style::Color::Yellow),
            "the transits speak yellow — work in flight"
        );
        assert_eq!(
            find("crashed").fg,
            Some(ratatui::style::Color::Red),
            "the glance speaks red, not the strip's amber"
        );
        assert!(find("idle").fg.is_none() && find("idle").add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn an_alive_strip_carries_the_live_facts() {
        let mut api = summary("api", State::Alive);
        api.pid = Some(4211);
        api.uptime_ms = Some(65_000);
        api.active_preset = Some(PresetName::new("production"));
        assert_eq!(
            words(&strip(&api)),
            "api · alive · pid 4211 · up 1m · preset production"
        );
    }

    /// A degraded strip: the word is the state's word, the pid and
    /// uptime STILL FLOW (the child runs), and the failing fact
    /// suffixes — `failed` is news, `healthy` is not.
    #[test]
    fn a_degraded_strip_keeps_the_live_facts_and_speaks_the_fact() {
        let mut api = summary("api", State::Degraded);
        api.pid = Some(4211);
        api.uptime_ms = Some(65_000);
        api.health = crate::entity::Health::Failed;
        assert_eq!(
            words(&strip(&api)),
            "api · degraded · pid 4211 · up 1m · failed",
            "yellow word, live facts, failing fact"
        );
        // The palette: degraded speaks the warning yellow (shared
        // with crashed — the glyph and the word tell them apart).
        assert_eq!(
            state_style(State::Degraded),
            state_style(State::Crashed(CrashReason::Exited(None))),
            "degraded and crashed share the warning yellow"
        );
        assert_ne!(
            state_style(State::Degraded),
            state_style(State::Alive),
            "degraded is not the green glance"
        );
    }

    #[test]
    fn a_restarted_strip_counts_its_attempts() {
        let mut ghost = summary("ghost", State::Crashed(CrashReason::Exited(Some(7))));
        ghost.restarts = 1;
        assert_eq!(
            words(&strip(&ghost)),
            "ghost · crashed — exited (code 7) · attempt #2"
        );
    }

    #[test]
    fn the_state_colors_speak_their_roles() {
        assert_eq!(state_style(State::Alive).fg, Some(Color::Green));
        assert_eq!(state_style(State::Summoning).fg, Some(Color::Cyan));
        assert_eq!(state_style(State::Rising).fg, Some(Color::Cyan));
        assert_eq!(
            state_style(State::Crashed(CrashReason::SpawnFailed)).fg,
            Some(Color::Yellow)
        );
        for quiet in [State::Idle, State::Banished, State::Dying] {
            let style = state_style(quiet);
            assert_eq!(style.fg, None);
            assert!(style.add_modifier.contains(Modifier::DIM));
        }
    }

    #[test]
    fn the_name_is_bold_and_the_state_carries_its_style() {
        let spans = strip(&summary("api", State::Alive));
        assert!(spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[2].style, state_style(State::Alive));
    }

    /// The rule as plain text — the glyphs are what the tests name.
    fn glyphs(line: &Line<'static>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.to_string())
            .collect()
    }

    /// The information the rules carve out — three styled spans, the
    /// strip's own shape.
    fn info() -> Vec<Span<'static>> {
        vec![
            Span::styled("api", Style::new().add_modifier(Modifier::BOLD)),
            Span::raw(" · "),
            Span::styled("alive", Style::new().fg(Color::Green)),
        ]
    }

    #[test]
    fn the_top_rule_hugs_the_strip_to_the_left_edge() {
        let line = top_border(Some(&info()), 80);
        // The ruling's shape: the strip hugs the left behind `==`, one
        // space of air each side, the fill running the rest of the way
        // to the right cap — 63 `=` for 11 cells of strip.
        assert_eq!(
            glyphs(&line),
            format!("─══ api · alive {}─", "═".repeat(63))
        );
        // The chrome recedes dim; the info spans keep the strip styles.
        let spans = &line.spans;
        assert_eq!(spans.len(), 9);
        for (at, what) in [
            (0, "cap"),
            (1, "left anchor"),
            (6, "right space"),
            (7, "fill"),
            (8, "cap"),
        ] {
            assert!(
                spans[at].style.add_modifier.contains(Modifier::DIM),
                "the {what} recedes dim"
            );
        }
        assert_eq!(spans[3].content, "api");
        assert!(spans[3].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[4].content, " · ");
        assert_eq!(spans[4].style, Style::new(), "raw spans ride raw");
        assert_eq!(spans[5].style, Style::new().fg(Color::Green));
    }

    #[test]
    fn the_bottom_rule_speaks_the_scroll_state_at_the_right_edge() {
        // At the present: the live tail. Walked back N rows: the arrow
        // names the walk. Both hug the right — the fill runs from the
        // left cap, `==` closes before the right one.
        assert_eq!(
            glyphs(&bottom_border(0, 80)),
            format!("─{} live tail ══─", "═".repeat(65))
        );
        assert_eq!(
            glyphs(&bottom_border(6, 80)),
            format!("─{} history ↑ 6 ══─", "═".repeat(63))
        );
        // The state is chrome-speak: dim like the fill it interrupts.
        let line = bottom_border(3, 80);
        let mid = line
            .spans
            .iter()
            .find(|span| span.content.contains("history"))
            .expect("the rule names the walk");
        assert!(mid.style.add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn narrow_widths_degrade_without_panic() {
        // At the rule's minimum shape the budget is spent: an 8-wide
        // pane keeps the `─══  ══─` skeleton and loses the words.
        let line = top_border(Some(&[Span::raw("api")]), 8);
        assert_eq!(glyphs(&line), "─══  ══─");
        // One col more buys one cell of words.
        assert_eq!(
            glyphs(&top_border(Some(&[Span::raw("api")]), 9)),
            "─══ a ══─"
        );
        // Below the shape the mid zone retires: bare body between the
        // caps, still honest, still dim.
        assert_eq!(glyphs(&top_border(None, 5)), "─═══─");
        assert_eq!(glyphs(&bottom_border(3, 5)), "─═══─");
        assert_eq!(glyphs(&top_border(None, 2)), "──");
        assert_eq!(glyphs(&top_border(None, 1)), "─");
    }

    #[test]
    fn the_cut_never_splits_a_glyph() {
        // The budget boundary can fall inside a multi-byte or wide
        // glyph: `unicode_truncate` keeps whole glyphs only, so the
        // rule's cells are exact and the pane never shows a broken
        // character.
        let line = top_border(Some(&[Span::raw("中中")]), 11);
        // Budget 3 fits one wide glyph (2 cells); the freed cell goes
        // back to the body — the rule stays cell-exact at 11.
        assert_eq!(glyphs(&line), "─══ 中 ═══─");
        let line = top_border(Some(&[Span::raw("history ↑ 12")]), 13);
        assert_eq!(glyphs(&line), "─══ histo ══─");
        // The mirror cuts the same way with the body on the left: the
        // scroll words are the bottom rule's narrow-pane victims.
        let line = bottom_border(3, 11);
        assert_eq!(glyphs(&line), "─══ his ══─");
    }

    #[test]
    fn the_span_truncation_keeps_whole_spans_then_cuts_one() {
        let info = info(); // "api" · " · " · "alive" — widths 3, 3, 5
        // A budget that swallows the first two spans whole and cuts
        // the third.
        let cut = truncate_spans(&info, 7);
        assert_eq!(
            cut.iter()
                .map(|s| s.content.to_string())
                .collect::<String>(),
            "api · a"
        );
        assert!(cut[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(cut[2].style, Style::new().fg(Color::Green));
        // An ample budget keeps everything; an empty one keeps nothing.
        assert_eq!(truncate_spans(&info, 80).len(), 3);
        assert!(truncate_spans(&info, 0).is_empty());
    }

    #[test]
    fn the_default_choice_is_the_first_of_the_sorted_list() {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        assert_eq!(
            pick_chosen(None, &summaries).expect("a catalog names a choice"),
            Some(ProcessName::new("api")),
            "no flag: the first name the server sorted to"
        );
    }

    #[test]
    fn the_flag_aims_the_pane_at_the_named_process() {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        assert_eq!(
            pick_chosen(Some("web"), &summaries).expect("web is configured"),
            Some(ProcessName::new("web")),
            "the flag wins over the list order"
        );
    }

    #[test]
    fn a_flag_the_catalog_does_not_hold_fails_the_ritual() {
        let summaries = vec![summary("api", State::Idle)];
        let err = pick_chosen(Some("ghost"), &summaries).expect_err("ghost is absent");
        assert!(
            err.to_string().contains("ghost"),
            "the error names the missing process: {err}"
        );
        // And an empty catalog cannot aim anywhere with a flag either.
        let err = pick_chosen(Some("api"), &[]).expect_err("no catalog, no target");
        assert!(err.to_string().contains("api"), "{err}");
    }

    #[test]
    fn an_empty_catalog_aims_at_nothing_honestly() {
        assert_eq!(pick_chosen(None, &[]).expect("no flag, no error"), None);
    }

    #[test]
    fn an_idle_world_schedules_no_beat() {
        // Uptime drifts only while alive; idle and crashed strips are
        // frozen facts, so the beat has nothing to tick — None means
        // the loop's timer arm sleeps forever.
        let mut api = summary("api", State::Idle);
        api.uptime_ms = Some(15_400);
        let mut ghost = summary("ghost", State::Crashed(CrashReason::Exited(Some(1))));
        ghost.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api, ghost]),
            None,
            "nothing alive, nothing to tick"
        );
    }

    #[test]
    fn the_beat_sleeps_to_the_next_humanize_boundary() {
        // The exact waits the strip's own words imply: `up 15s` turns
        // `up 16s` in 600ms; `up 1m` turns `up 2m` at the minute wall.
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(15_400);
        assert_eq!(
            beat_after(&[api]),
            Some(Duration::from_millis(600)),
            "second granularity below the minute"
        );
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api]),
            Some(Duration::from_millis(25_000)),
            "minute granularity above it"
        );
    }

    #[test]
    fn the_beat_takes_the_nearest_alive_boundary() {
        let mut api = summary("api", State::Alive);
        api.uptime_ms = Some(15_400);
        let mut web = summary("web", State::Alive);
        web.uptime_ms = Some(95_000);
        assert_eq!(
            beat_after(&[api, web]),
            Some(Duration::from_millis(600)),
            "the nearest boundary wins"
        );
        // An alive process whose uptime has not landed yet (a spawn in
        // flight) schedules nothing — the strip shows no uptime for it
        // to change.
        let bare = summary("bare", State::Alive);
        assert_eq!(beat_after(&[bare]), None);
    }

    /// A 6-row parser with 50 rows of scrollback, fed `lines` numbered
    /// verses — the wheel's testbed. The cursor rests on the last line's
    /// end.
    fn history(lines: usize) -> Parser {
        let mut parser = Parser::new(
            6.try_into().expect("test rows fit"),
            20.try_into().expect("test cols fit"),
            50,
        );
        let fed: Vec<String> = (1..=lines).map(|i| format!("line {i:02}")).collect();
        parser.process(fed.join("\r\n").as_bytes());
        parser
    }

    fn top_left(parser: &Parser) -> String {
        parser
            .screen()
            .cell(0, 0)
            .map(|cell| cell.contents().to_owned())
            .expect("the window's top-left holds a cell")
    }

    #[test]
    fn the_wheel_scrolls_into_the_history_and_back_to_the_tail() {
        // 20 lines over a 6-row screen spill 14 into scrollback; the
        // live window opens on `line 15`. Three rows up, the window
        // opens on `line 12` — history that had left the screen. All
        // the way down again, the live tail is exactly where it was.
        let parser = history(20);
        assert_eq!(parser.screen().scrollback_len(), 14);
        assert_eq!(top_left(&parser), "l", "line 15 tops the live window");
        assert_eq!(
            parser.screen().cell(0, 6).expect("the cell").contents(),
            "5",
            "…which is `line 15`"
        );

        let parser = Mutex::new(parser);
        scroll_parser(&parser, 3);
        let screen = parser.lock().screen().clone();
        assert_eq!(screen.scrollback(), 3);
        assert_eq!(
            screen.cell(0, 6).expect("the cell").contents(),
            "2",
            "three rows up, the window opens on `line 12`"
        );

        scroll_parser(&parser, -50);
        let screen = parser.lock().screen().clone();
        assert_eq!(screen.scrollback(), 0, "the wheel returns to the tail");
        assert_eq!(
            screen.cell(0, 6).expect("the cell").contents(),
            "5",
            "and the live window opens on `line 15` again"
        );
    }

    #[test]
    fn the_wheel_clamps_at_both_ends_of_the_history() {
        let parser = Mutex::new(history(20));
        scroll_parser(&parser, 1_000);
        let screen = parser.lock().screen().clone();
        assert_eq!(
            screen.scrollback(),
            screen.scrollback_len(),
            "far past the top, the window rests on the oldest row"
        );
        scroll_parser(&parser, -1_000);
        assert_eq!(
            parser.lock().screen().scrollback(),
            0,
            "far past the bottom, the live tail"
        );
        // The pure step underneath: saturating at zero, nothing fancy.
        assert_eq!(scrolled(5, -10), 0);
        assert_eq!(scrolled(5, 3), 8);
    }

    #[test]
    fn scrolling_stays_pinned_while_the_child_prints() {
        // THE UX LAW the whole wheel rides on, straight from vt100's
        // grid: while the user sits scrolled back, new output grows the
        // scrollback OFFSET by the same count instead of dragging the
        // view down — the window stays glued to the content it shows.
        // (At offset 0 the view follows the tail, as a tail should.)
        let parser = Mutex::new(history(20));
        scroll_parser(&parser, 5);
        {
            let screen = parser.lock().screen().clone();
            assert_eq!(screen.scrollback(), 5);
            assert_eq!(
                screen.cell(0, 6).expect("the cell").contents(),
                "0",
                "the window opens on `line 10`"
            );
        }
        // Three more lines arrive while scrolled: the window must not
        // move — same content, offset grown by the same three.
        {
            let mut parser = parser.lock();
            parser.process(b"line 21\r\nline 22\r\nline 23\r\n");
        }
        let screen = parser.lock().screen().clone();
        assert_eq!(
            screen.scrollback(),
            8,
            "the offset grew with the scroll so the view stays pinned"
        );
        assert_eq!(
            screen.cell(0, 6).expect("the cell").contents(),
            "0",
            "still `line 10` at the top: nothing the child printed moved the view"
        );
    }
}
