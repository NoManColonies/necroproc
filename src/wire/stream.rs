//! The octet-stream output route: its path and its media type — the
//! shared truth the daemon answers and the client reads, so the two
//! halves never drift (`sse` is the same compact for the base64 face).
//!
//! THE CONTRACT (docs/protocol.md): `GET /stream/{name}/output` answers
//! `200` with [`OUTPUT_MEDIA_TYPE`], chunked, open for the daemon's
//! lifetime. The body is the TAPE — with `?history=true` the snapshot
//! render (the same bytes the old route base64s) then every live chunk
//! verbatim in pump order; without it the live chunks alone. NO
//! FRAMING: no SSE fields, no base64, no record header — a consumer
//! feeds the body to its terminal or writes it out.
//!
//! A lagged subscriber obeys THE QUIET WINDOW (both routes, one law):
//! the ring is pushed through, and the body ends only after 500 ms of
//! quiet — never mid-flood. The goodbye outranks the window.

/// The route, in the router's own syntax — the daemon registers THIS
/// exact string; the client's form comes from [`output_route`].
pub const OUTPUT_ROUTE: &str = "/stream/{name}/output";

/// The route's answer body: raw PTY bytes, `Content-Type` verbatim —
/// no encoding, no event names, no base64.
pub const OUTPUT_MEDIA_TYPE: &str = "application/octet-stream";

/// The client's form of the route: the template's seat filled with the
/// process's name.
pub fn output_route(name: &str) -> String {
    format!("/stream/{}/output", super::encoded(name))
}

#[cfg(test)]
mod tests {
    use super::output_route;

    #[test]
    fn the_route_fills_the_seat_with_the_name() {
        assert_eq!(output_route("api"), "/stream/api/output");
    }
}
