//! The window's boot-stage plumbing: the raise's subscriptions and
//! fetches in one place, and the resize's seat post — lifted beside
//! the loop so the loop file stays the loop (the file law's own
//! split). Every refusal here is a warn and a retirement (or an
//! empty catalog), never a dead window — the same discipline the
//! ended streams follow in the loop.

use std::pin::Pin;

use futures_core::Stream;

use crate::error::client::ClientError;
use crate::rpc::Client;
use crate::rpc::sse::SseEvent;
use crate::wire::CategoriesResponse;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;

use super::CHROME_ROWS;
use super::LOG_TARGET;
use super::monitor::Monitor;
use super::operations::OperationsFeed;
use super::session::Session;

/// The raise's subscriptions and fetches, in one place: the stats
/// stream (the dashboard's driver arm), the operations feed (the
/// loop-level arm), and the category catalog (the sidebar's
/// persistent face — the boot fetch beside `/processes`; the item-50
/// dialog keeps its fetch-at-open, both faces reading the same
/// endpoint). A refusal to open any of them (a daemon that died
/// between the raise and now) is a warn and a retirement or an empty
/// catalog, never a dead window — the same discipline the ended
/// streams follow in the loop.
pub(super) async fn boot_arms(
    client: &Client,
) -> (
    Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    OperationsFeed,
    Vec<crate::wire::CategorySummary>,
) {
    let stats: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>> =
        match client.sse("/sse/stats").await {
            Ok(stream) => Box::pin(stream),
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, "the stats stream did not open: {err}");
                Box::pin(tokio_stream::pending())
            }
        };
    let operations = match client.sse("/sse/operations").await {
        Ok(stream) => OperationsFeed::new(Box::pin(stream)),
        Err(err) => {
            tracing::warn!(target: LOG_TARGET, "the operations feed did not open: {err}");
            let mut retired = OperationsFeed::new(Box::pin(tokio_stream::pending()));
            retired.retire();
            retired
        }
    };
    let categories: Vec<crate::wire::CategorySummary> =
        match client.get_json::<CategoriesResponse>("/categories").await {
            Ok(reply) => reply.categories,
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, "the category catalog did not load: {err}");
                Vec::new()
            }
        };
    (stats, operations, categories)
}

/// The resize's seat post: the holder speaks under its AIMED
/// process's name — the seat conversation names its process; the
/// resize still lands on the whole world. Fire-and-forget: the post's
/// failure warns and moves on (the window's truth drives the daemon's
/// geometry next frame either way).
pub(super) fn post_resize_seat(
    client: &Client,
    state: &Session,
    monitor: &Monitor,
    rows: u16,
    cols: u16,
) {
    let Some(token) = state.seat_token.lock().clone() else {
        return;
    };
    let Some(name) = monitor.chosen.clone() else {
        return;
    };
    let request = ResizeRequest {
        process: name,
        rows: rows.saturating_sub(CHROME_ROWS).max(1),
        cols: cols.max(1),
        token,
    };
    let poster = client.clone();
    tokio::spawn(async move {
        if let Err(err) = poster
            .post_json::<ResizeRequest, ResizeResponse>("/resize", &request)
            .await
        {
            tracing::warn!(target: LOG_TARGET, "the resize did not land: {err}");
        }
    });
}

/// THE WINDOW'S GEOMETRY MOVED — the resize arm's whole body, the
/// one site that absorbs a SIGWINCH: the session's width updates
/// first (the gates' arithmetic reads it), the swap's canvas stops
/// naming the panel (the sweep drops whole; the fresh body stands at
/// the next paint), the holder posts its AIMED process's truth (the
/// seat conversation names its process; the resize still lands on
/// the whole world — [`post_resize_seat`]), and BOTH carousels
/// re-derive their stored wakes at the fresh truth — a static note
/// can start walking on a shrink, a walker go static on a grow (the
/// gate is the geometry's, and the strip's window moved with the
/// row).
pub(super) fn window_resized(
    client: &Client,
    state: &mut Session,
    monitor: &mut Monitor,
    rows: u16,
    cols: u16,
) {
    state.cols = cols;
    monitor.swap.reset();
    if let Some(page) = &mut monitor.search {
        page.resize(rows.saturating_sub(CHROME_ROWS).max(1), cols.max(1));
    }
    post_resize_seat(client, state, monitor, rows, cols);
    state.rearm_note();
    state.rearm_strip_note(super::dashboard::strip_note_window(
        state.cols,
        monitor.chosen.as_ref(),
    ));
    // THE PAGE'S RE-ARM: the sentence's window moved with the row —
    // a parked title can start walking on a grow, a walker park on
    // a shrink (the gate is the geometry's).
    state.rearm_page();
}
