//! Socket-path helpers for the rpc layer — path resolution/choice
//! between the default and any client-side override, used when
//! the first client connects; kept in `util` because it only ever handles
//! plain paths, never entity/config types.
