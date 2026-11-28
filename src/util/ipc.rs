//! Socket-path helpers for the rpc layer (§14) — path resolution/choice
//! between the default and any client-side override. Filled in phase 11 when
//! the first client connects; kept in `util` because it only ever handles
//! plain paths, never entity/config types.
