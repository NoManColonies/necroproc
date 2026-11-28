//! Shared HTTP DTOs: request/response types + the SSE event enum. Imported
//! by `server` (serialize) AND `rpc` (deserialize) so the two halves can
//! never lie about the protocol; sits just above `entity` since snapshots
//! embed `State` and names. Filled in phase 8.
