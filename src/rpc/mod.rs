//! Client transport (§14): reqwest `ClientBuilder::unix_socket` for JSON
//! calls, manual SSE parsing from `bytes_stream()`, connect retry/backoff
//! (+ jitter). Filled in phase 11.
