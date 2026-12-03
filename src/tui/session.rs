//! The window's application state: the select loop's locals lifted
//! into one struct — DISTINCT from [`super::monitor::Monitor`], which
//! stays the daemon's mirror. The loop owns the machinery (the
//! terminal, the event stream, the lifecycle stream); this owns the
//! meaning.

use std::future::Future;
use std::pin::Pin;

use crossterm::terminal::size;

use crate::error::client::ClientError;
use crate::wire::ProcessSummary;

use super::SeatToken;
use super::modal::Kind;
use super::monitor::Settled;
use super::monitor::beat_deadline;
use super::note::Note;

/// The window's application state: what one open window means, as
/// distinct from what the daemon is doing (the monitor's charge) and
/// how a frame is painted (the drawer's).
pub(super) struct Session {
    // The uptime beat's stored deadline, re-derived from the fresh
    // truth at every sync and every lifecycle transition.
    pub(super) beat_at: Option<tokio::time::Instant>,
    // The freeze: true while the hardcopy page is on
    // the real screen. The loop keeps consuming every trigger — SSE
    // bytes, ring lines, the beat, lifecycle transitions — but paints
    // nothing; the panes live on the alt screen we have left.
    pub(super) frozen: bool,
    // The modals (dropdown, picker, diary — with their key remaps): the
    // dropdown (Tab) as a centered LIVE chooser — its rows repaint
    // from the synced summaries every frame, the cursor anchored by
    // name — the preset picker (`space`) as a centered snapshot, and
    // the log modal (`L`) as a NEAR-FULL LIVE overlay —
    // each TOGGLING: the opening key's second press closes its own
    // modal; Esc closes any. While one is up it owns every keypress
    // but ctrl-c — arrows move the choosers' cursors (wrapping around
    // the ends) and scroll the diary's seat (end-anchored, `G`/
    // End releasing it back to the tail), Enter acts on the choosers
    // and no-ops on the diary; the OTHER toggle keys
    // are swallowed, and so is every verb key — `p` inside a modal is
    // swallowed, never a pin. `q` waits behind the close, because a
    // stray quit from inside a list being browsed is how windows lose
    // work.
    pub(super) modal: Option<Kind>,
    // The last refused verb's footer note (the themed error in
    // the footer). Set when a control call settles wrong; cleared by
    // the NEXT keypress — acknowledgement, not a timer (the
    // deferred-render law has no clock for it). The note
    // carries the carousel: a WIDE note breathes at the head, walks
    // its window one char per [`CAROUSEL_STEP`], breathes at the
    // tail, restarts — LATEST-WINS.
    pub(super) note: Option<Note>,
    // The carousel's stored wake: an ABSOLUTE instant,
    // re-derived only at the mutation moments (arrival,
    // acknowledgement, an advance step, a resize) — the
    // `beat_deadline` discipline — so wakeups from other arms never
    // restart the countdown. `None` is the ADVANCE GATE: note-free or
    // a static-width note owes no wake, and the loop falls back to
    // the ordinary idle tick.
    pub(super) advance_at: Option<tokio::time::Instant>,
    // The progress dialog's throbber pulse: the stored deadline, the
    // note arm's own discipline — armed when the dialog rises,
    // re-derived ONLY at the pulse (and disarmed by it the moment the
    // walk concluded or the dialog closed), so unrelated wakeups never
    // restart the cadence. `None` is the disarmed gate: no live
    // dialog, no pulse, no wake.
    pub(super) throb_at: Option<tokio::time::Instant>,
    // The window's live width, for the gate's printable-space
    // arithmetic. Seeded once at the loop's start and kept fresh by
    // the resize arm — the only thing that can move it.
    pub(super) cols: u16,
    // One control verb in flight: the pin/unpin future the
    // key arm installed, polled by its own select arm. The daemon's
    // health gate can outlast a keystroke's patience — awaiting the
    // call IN the key arm would freeze every trigger for up to the
    // gate's window — so the call runs OUTSIDE the arms and the loop
    // keeps living until it settles. Idle between verbs: a future that
    // never completes (the lifecycle arm's own retirement idiom).
    pub(super) control: Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>,
    // The resize seat's shared cell: the claim task writes the
    // granted token, the loop's resize arm reads it — the holder
    // speaks under its aimed process's name.
    pub(super) seat_token: SeatToken,
    // THE CONFIG GATE: a pending change's footer note owns the
    // keyboard. While it is up, `a` (apply) and `d` (discard) are the
    // only keys that act — every OTHER keybind is swallowed (no verb,
    // no modal, no note-clear; the note cannot be dismissed any other
    // way) and the world waits for the acknowledge. Ctrl-c alone keeps
    // its reflex (the panicking-operator law holds under every state).
    // The gate rises with a `ConfigChanged` event (or a boot-time
    // pending discovery) and lifts ONLY when an acknowledge settles —
    // or when a refusal proves the pending is already gone elsewhere.
    pub(super) config_gate: bool,
}

impl Session {
    /// The loop's opening state: the beat armed from the boot
    /// summaries, the width from the live terminal (80 when the size
    /// read fails), and everything else at its idle value — no modal,
    /// no note, no verb in flight, unfrozen.
    pub(super) fn new(seat_token: SeatToken, summaries: &[ProcessSummary]) -> Self {
        Self {
            beat_at: beat_deadline(summaries),
            frozen: false,
            modal: None,
            note: None,
            advance_at: None,
            throb_at: None,
            cols: size().map_or(80, |(found, _)| found),
            control: Box::pin(std::future::pending()),
            seat_token,
            config_gate: false,
        }
    }
}
