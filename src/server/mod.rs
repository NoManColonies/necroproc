//! Axum server: router, REST handlers, SSE streams. The read surface
//! (`GET /processes`, output dump, both SSE streams, broadcast hub,
//! snapshot-before-subscribe) lands in phase 8; the write endpoints
//! (`POST /pin`, unpin, restart) in phase 10 with the logic they serve.
//!
//! Phase 7 holds only the barebone router and its health route — the first
//! thing a client (or an auto-summoning CLI, phase 11) can poll to learn
//! that a daemon is alive on the other end of the socket.

use axum::Json;
use axum::Router;
use axum::routing::get;
use serde_json::json;

/// The barebone router (§15 phase 7). Phase 8 threads the supervisor's
/// shared state in through extension; for now the router is stateless.
pub fn router() -> Router {
    Router::new().route("/health", get(health))
}

/// `GET /health` — liveness probe. Deliberately shapeless for now (`Value`,
/// not a wire DTO): phase 8's `wire/` layer formalizes response shapes, and
/// this route gains whatever the auto-summon poll ends up needing.
async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok" }))
}
