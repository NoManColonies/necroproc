//! The window's application state: the select loop's locals lifted
//! into one struct — DISTINCT from [`super::monitor::Monitor`], which
//! stays the daemon's mirror. The loop owns the machinery (the
//! terminal, the event stream, the lifecycle stream); this owns the
//! meaning. What is NOT here: the screens' own deadline arms — those
//! live in the drivers ([`super::driver`]), one per landing screen,
//! swapped by the active tab below.

use std::future::Future;
use std::pin::Pin;

use crossterm::terminal::size;
use ratatui::layout::Rect;

use crate::error::client::ClientError;
use crate::wire::OperationView;

use super::SeatToken;
use super::driver::Tab;
use super::modal::Kind;
use super::monitor::Settled;
use super::note::Note;

/// The window's application state: what one open window means, as
/// distinct from what the daemon is doing (the monitor's charge) and
/// how a frame is painted (the drawer's).
pub(super) struct Session {
    /// WHICH LANDING SCREEN is up: the dashboard or the monitor. The
    /// no-flag landing is the dashboard; `--process` keeps the aimed
    /// landing. The loop's single driver arm matches on it — a hidden
    /// page's tick computation is never invoked (its futures are not
    /// even built), and a modal gates the swap like any other key.
    pub(super) active: Tab,
    // THE OPERATIONS REGISTRY'S MIRROR: the in-flight entries as the
    // feed spoke them — the seed (the snapshot at connect), a
    // registration's push, a conclusion's removal. Two readers: the
    // summary line's background throbber counts them
    // ([`Session::background`]), and the operation summary (`o`)
    // seeds its sections from them — one section per entry, fresh at
    // every open. Loop-level state, not a landing screen's — the
    // summary line rides above both pages.
    pub(super) operations: Vec<OperationView>,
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
    // THE TAB STRIP'S CLICK TARGETS: one rect per label, written at
    // every render (the scroll math settles inside the render, the
    // one site that always runs) — a MouseDown routes by label. Empty
    // before the first frame (a click routed nowhere).
    pub(super) strip_hits: Vec<(Rect, Tab)>,
    // THE HINTS' CLICK TARGETS: every hint site's leg targets,
    // recorded at render (the strip_hits law — the geometry settles
    // at the one site that always runs), cleared and refilled each
    // frame — a MouseDown on a rect fires the leg's keybind through
    // the real dispatch. Empty before the first frame.
    pub(super) hint_hits: Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
    // THE HINTS' HOVER: the leg under the pointer — (surface, leg
    // index) — set by the mouse's Moved arm, read by the render
    // (the leg's spans wear BOLD). Pure sight: it seats nothing and
    // dispatches nothing.
    pub(super) hint_hover: Option<(crate::tui::hint::HintSurface, usize)>,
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
    // Whether the verb in flight is a QUIET one ([`Flow::Quiet`]): its
    // `Streaming` settle keeps the seed for the ring's pump but never
    // rises the dialog — the tree speaks the walk. Set at install
    // (every install sets it), read at the settle, reset with the
    // slot.
    pub(super) control_quiet: bool,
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
    // THE RESTART MARK: the version dialog's restart choice is in
    // flight — the shutdown settle it commands ends the window loop
    // with [`super::ending::Ending::Restart`] (the boot re-runs above
    // it, the fresh summon landing matched) instead of the goodbye.
    // False for every other shutdown: the settle is the ordinary
    // goodbye.
    pub(super) restarting: bool,
    // THE PAGER'S FLIGHT: armed by the screen switch (the keys, the
    // strip's label clicks — one convergence point), it carries the
    // page axis' transition — the page leaving, the page arriving,
    // the clock the easing reads ([`super::pager::Pager`]). `None`
    // is the settled glass: one page whole. Mid-flight BOTH pages
    // render live (the drivers persist; the camera composes the
    // band); the completion lands the ARRIVAL — the incoming driver
    // re-syncs from the current summaries (the activation rule), the
    // pager retires.
    pub(super) pager: Option<super::pager::Pager>,
    // The slide's stored wake: the tick's absolute instant, armed at
    // the arm/flip/step moments only (the beat_deadline discipline —
    // unrelated wakeups never restart the cadence). `None` is the
    // quiet glass.
    pub(super) pager_at: Option<tokio::time::Instant>,
}

impl Session {
    /// The note's fade re-arm: the ONE re-derivation of the stored
    /// deadline — every note-speaker calls this right after speaking
    /// (the footer's printable width is the walk's bound; nowhere
    /// else fires it, so unrelated wakeups never restart the
    /// carousel's cadence).
    pub(super) fn rearm_note(&mut self) {
        self.advance_at = self.note.as_ref().and_then(|walk| {
            walk.next_wake(super::view::footer_printable(self.cols).saturating_sub(2) as usize)
        });
    }
    /// The registry's in-flight count — the summary line's background
    /// throbber's whole truth: present exactly while it counts, gone
    /// the moment it reads zero.
    pub(super) fn background(&self) -> usize {
        self.operations.len()
    }

    /// The loop's opening state: the landing screen (the dashboard
    /// unless `--process` aimed one), the width from the live terminal
    /// (80 when the size read fails), and everything else at its idle
    /// value — no modal, no note, no verb in flight, unfrozen. The
    /// screens' beat deadlines are the drivers' business (each derives
    /// fresh at its construction and its activation).
    pub(super) fn new(seat_token: SeatToken, landing: Tab) -> Self {
        Self {
            active: landing,
            operations: Vec::new(),
            frozen: false,
            modal: None,
            note: None,
            advance_at: None,
            strip_hits: Vec::new(),
            hint_hits: Vec::new(),
            hint_hover: None,
            cols: size().map_or(80, |(found, _)| found),
            control: Box::pin(std::future::pending()),
            control_quiet: false,
            seat_token,
            config_gate: false,
            restarting: false,
            pager: None,
            pager_at: None,
        }
    }
}
